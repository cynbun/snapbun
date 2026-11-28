// A few helpers (kind, elapsed, extension, default fps) are API for later UI.
#![allow(dead_code)]
//! Screen recording to GIF and MP4.
//!
//! Windows does everything in-process: GDI grabs the frames, Media Foundation
//! encodes H.264 and AAC straight into the .mp4, WASAPI loopback supplies the
//! sound, and the `gif` crate writes GIFs. Linux drives `wf-recorder`
//! (Wayland) or `ffmpeg` (X11), and makes GIFs from a temporary MP4 with
//! ffmpeg.
//!
//! Every recording runs on its own threads, so `Recorder::start` returns at
//! once and `Recorder::stop` only waits for the encoder to finish.

// Remove once the UI calls into this module.

use anyhow::{Result, bail};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Gif,
    Mp4,
}

impl Kind {
    pub fn extension(self) -> &'static str {
        match self {
            Kind::Gif => "gif",
            Kind::Mp4 => "mp4",
        }
    }

    /// Frame rate to use when the user hasn't picked one.
    pub fn default_fps(self) -> u32 {
        match self {
            Kind::Gif => 15,
            Kind::Mp4 => 30,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub fps: u32,
    /// Record system sound (MP4 only; ignored for GIF).
    pub audio: bool,
    /// Stop on its own after this many seconds. 0 = no limit.
    pub max_seconds: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            fps: 15,
            audio: false,
            max_seconds: 0,
        }
    }
}

/// Screen rect in physical screen coordinates (can be negative on Windows
/// multi-monitor). On Wayland these are compositor layout coordinates, the
/// same ones `slurp` prints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

/// A running capture. Dropping it without `stop` still ends the recording
/// and finishes the file in the background.
pub struct Recorder {
    kind: Kind,
    out: PathBuf,
    imp: imp::Session,
}

impl Recorder {
    pub fn start(kind: Kind, area: Area, opts: Options, out_path: PathBuf) -> Result<Recorder> {
        if area.w < 2 || area.h < 2 {
            bail!("the area is too small to record");
        }
        if let Some(dir) = out_path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir)?;
        }
        let imp = imp::Session::start(kind, area, opts, &out_path)?;
        Ok(Recorder {
            kind,
            out: out_path,
            imp,
        })
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Time recorded so far. Stops counting once the recording has ended.
    pub fn elapsed(&self) -> Duration {
        self.imp.shared().elapsed()
    }

    /// Ends the recording and finishes the file. Can take a moment for GIF
    /// on Linux (the ffmpeg conversion runs here).
    pub fn stop(mut self) -> Result<PathBuf> {
        self.imp.stop()?;
        Ok(self.out.clone())
    }

    /// False once it hit `max_seconds` or failed. Call `stop` to get the
    /// file (or the error).
    pub fn is_running(&self) -> bool {
        self.imp.shared().running.load(Ordering::SeqCst)
    }
}

/// What this machine supports, for showing friendly errors in the UI.
/// Missing sound is not an error: the recording goes ahead without it.
pub fn check(kind: Kind, audio: bool) -> Result<(), String> {
    imp::check(kind, audio)
}

/// State shared between the recorder and its threads.
struct Shared {
    stop: AtomicBool,
    running: AtomicBool,
    clock: Mutex<(Instant, Option<Duration>)>,
}

impl Shared {
    fn new() -> std::sync::Arc<Shared> {
        std::sync::Arc::new(Shared {
            stop: AtomicBool::new(false),
            running: AtomicBool::new(true),
            clock: Mutex::new((Instant::now(), None)),
        })
    }

    fn restart_clock(&self) {
        *self.clock.lock().unwrap_or_else(|e| e.into_inner()) = (Instant::now(), None);
    }

    fn elapsed(&self) -> Duration {
        let c = self.clock.lock().unwrap_or_else(|e| e.into_inner());
        c.1.unwrap_or_else(|| c.0.elapsed())
    }

    fn stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// Recording is over (stopped, time limit, or failure).
    fn end(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.running.store(false, Ordering::SeqCst);
        let mut c = self.clock.lock().unwrap_or_else(|e| e.into_inner());
        if c.1.is_none() {
            c.1 = Some(c.0.elapsed());
        }
    }
}

fn even(v: u32) -> u32 {
    v & !1
}

// ---------------------------------------------------------------------------
// GIF writer (used on Windows; Linux converts with ffmpeg instead)

/// Streams RGBA frames into a GIF. Identical frames only stretch the delay of
/// the previous one, and changed frames are cropped to the part that changed,
/// so a mostly still screen stays small.
#[cfg(any(windows, test))]
struct GifWriter<W: std::io::Write> {
    enc: gif::Encoder<W>,
    w: u16,
    h: u16,
    /// The last frame received, full size.
    last: Vec<u8>,
    pending: Option<PendingFrame>,
    /// Sum of delays written so far, in centiseconds.
    written_cs: u64,
}

#[cfg(any(windows, test))]
struct PendingFrame {
    left: u16,
    top: u16,
    w: u16,
    h: u16,
    rgba: Vec<u8>,
}

#[cfg(any(windows, test))]
impl<W: std::io::Write> GifWriter<W> {
    fn new(out: W, w: u16, h: u16) -> Result<Self> {
        let mut enc = gif::Encoder::new(out, w, h, &[])?;
        enc.set_repeat(gif::Repeat::Infinite)?;
        Ok(GifWriter {
            enc,
            w,
            h,
            last: Vec::new(),
            pending: None,
            written_cs: 0,
        })
    }

    /// Adds a frame that appears `t_ms` after the start.
    fn push(&mut self, rgba: Vec<u8>, t_ms: u64) -> Result<()> {
        if self.last.is_empty() {
            self.pending = Some(PendingFrame {
                left: 0,
                top: 0,
                w: self.w,
                h: self.h,
                rgba: rgba.clone(),
            });
            self.last = rgba;
            return Ok(());
        }
        let Some((x0, y0, x1, y1)) = diff_rect(&self.last, &rgba, self.w as usize, self.h as usize)
        else {
            return Ok(());
        };
        self.flush(t_ms)?;
        let stride = self.w as usize * 4;
        let mut sub = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
        for y in y0..y1 {
            sub.extend_from_slice(&rgba[y * stride + x0 * 4..y * stride + x1 * 4]);
        }
        self.pending = Some(PendingFrame {
            left: x0 as u16,
            top: y0 as u16,
            w: (x1 - x0) as u16,
            h: (y1 - y0) as u16,
            rgba: sub,
        });
        self.last = rgba;
        Ok(())
    }

    /// Writes the pending frame, shown until `end_ms`.
    fn flush(&mut self, end_ms: u64) -> Result<()> {
        let Some(mut p) = self.pending.take() else {
            return Ok(());
        };
        // Track the total so rounding to centiseconds doesn't drift.
        let end_cs = end_ms.div_ceil(10);
        let delay = end_cs
            .saturating_sub(self.written_cs)
            .clamp(2, u16::MAX as u64);
        self.written_cs += delay;
        // Speed 10 is gif's default trade-off; bigger frames get a faster pass.
        let speed = if (p.w as usize * p.h as usize) > 800_000 {
            20
        } else {
            10
        };
        let mut frame = gif::Frame::from_rgba_speed(p.w, p.h, &mut p.rgba, speed);
        frame.left = p.left;
        frame.top = p.top;
        frame.delay = delay as u16;
        frame.dispose = gif::DisposalMethod::Keep;
        self.enc.write_frame(&frame)?;
        Ok(())
    }

    fn finish(mut self, end_ms: u64) -> Result<W> {
        self.flush(end_ms)?;
        Ok(self.enc.into_inner()?)
    }
}

/// Bounding box `(x0, y0, x1, y1)` (exclusive end) of the pixels that differ,
/// or None when the frames are the same.
#[cfg(any(windows, test))]
fn diff_rect(a: &[u8], b: &[u8], w: usize, h: usize) -> Option<(usize, usize, usize, usize)> {
    let stride = w * 4;
    let row_same = |y: usize| a[y * stride..(y + 1) * stride] == b[y * stride..(y + 1) * stride];
    let y0 = (0..h).find(|&y| !row_same(y))?;
    let y1 = (y0..h).rev().find(|&y| !row_same(y))? + 1;
    let col_same = |x: usize| {
        (y0..y1).all(|y| {
            let i = y * stride + x * 4;
            a[i..i + 3] == b[i..i + 3]
        })
    };
    let x0 = (0..w).find(|&x| !col_same(x))?;
    let x1 = (x0..w).rev().find(|&x| !col_same(x))? + 1;
    Some((x0, y0, x1, y1))
}

// ---------------------------------------------------------------------------
// Pixel and sample helpers for the Windows MP4 path

/// BGRA (top-down, `stride` bytes per row) to NV12 with BT.709 limited-range
/// coefficients. `w` and `h` must be even.
#[cfg(any(windows, test))]
fn bgra_to_nv12(src: &[u8], stride: usize, w: usize, h: usize, out: &mut Vec<u8>) {
    out.resize(w * h * 3 / 2, 0);
    let (luma, chroma) = out.split_at_mut(w * h);
    for y in 0..h {
        let row = &src[y * stride..y * stride + w * 4];
        let dst = &mut luma[y * w..(y + 1) * w];
        for (d, p) in dst.iter_mut().zip(row.as_chunks::<4>().0) {
            let (b, g, r) = (p[0] as i32, p[1] as i32, p[2] as i32);
            *d = (((47 * r + 157 * g + 16 * b + 128) >> 8) + 16) as u8;
        }
    }
    for y in (0..h).step_by(2) {
        let r0 = &src[y * stride..];
        let r1 = &src[(y + 1) * stride..];
        let dst = &mut chroma[(y / 2) * w..(y / 2 + 1) * w];
        for x in (0..w).step_by(2) {
            let i = x * 4;
            let sum = |c: usize| {
                r0[i + c] as i32 + r0[i + 4 + c] as i32 + r1[i + c] as i32 + r1[i + 4 + c] as i32
            };
            let (b, g, r) = (sum(0), sum(1), sum(2));
            let u = ((-26 * r - 86 * g + 112 * b + 512) >> 10) + 128;
            let v = ((112 * r - 102 * g - 10 * b + 512) >> 10) + 128;
            dst[x] = u.clamp(0, 255) as u8;
            dst[x + 1] = v.clamp(0, 255) as u8;
        }
    }
}

/// How the loopback device hands us samples.
#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum SampleKind {
    F32,
    I16,
    I24,
    I32,
}

/// Interleaved device samples to interleaved stereo f32. More than two
/// channels get a rough downmix (centre and, for 5.1/7.1, the rear pair).
#[cfg(any(windows, test))]
fn to_stereo(data: &[u8], channels: usize, kind: SampleKind) -> Vec<f32> {
    let size = match kind {
        SampleKind::I16 => 2,
        SampleKind::I24 => 3,
        SampleKind::F32 | SampleKind::I32 => 4,
    };
    let read = |i: usize| -> f32 {
        let b = &data[i * size..];
        match kind {
            SampleKind::F32 => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            SampleKind::I16 => i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0,
            SampleKind::I24 => i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 2_147_483_648.0,
            SampleKind::I32 => {
                i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0
            }
        }
    };
    let channels = channels.max(1);
    let frames = data.len() / (size * channels);
    let mut out = Vec::with_capacity(frames * 2);
    for f in 0..frames {
        let s = |c: usize| read(f * channels + c);
        let (mut l, mut r) = if channels == 1 {
            (s(0), s(0))
        } else {
            (s(0), s(1))
        };
        if channels >= 3 {
            l += 0.7 * s(2);
            r += 0.7 * s(2);
        }
        if channels >= 6 {
            l += 0.7 * s(4);
            r += 0.7 * s(5);
        }
        out.push(l.clamp(-1.0, 1.0));
        out.push(r.clamp(-1.0, 1.0));
    }
    out
}

/// Linear resampler for interleaved stereo, used when the device runs at a
/// rate the AAC encoder doesn't take (it wants 44.1 or 48 kHz).
#[cfg(any(windows, test))]
struct Resampler {
    /// Input frames per output frame.
    step: f64,
    /// Position in the current input block; -1..0 means between the last
    /// frame of the previous block and the first of this one.
    pos: f64,
    prev: [f32; 2],
}

#[cfg(any(windows, test))]
impl Resampler {
    fn new(from: u32, to: u32) -> Self {
        Resampler {
            step: from as f64 / to as f64,
            pos: 0.0,
            prev: [0.0; 2],
        }
    }

    fn process(&mut self, input: &[f32]) -> Vec<f32> {
        let n = input.len() / 2;
        if n == 0 {
            return Vec::new();
        }
        let frame = |i: isize| -> [f32; 2] {
            if i < 0 {
                self.prev
            } else {
                [input[i as usize * 2], input[i as usize * 2 + 1]]
            }
        };
        let mut out = Vec::with_capacity((n as f64 / self.step) as usize * 2 + 4);
        while self.pos + 1.0 <= (n - 1) as f64 + 1e-9 {
            let i = self.pos.floor() as isize;
            let t = (self.pos - i as f64) as f32;
            let (a, b) = (frame(i), frame(i + 1));
            out.push(a[0] + (b[0] - a[0]) * t);
            out.push(a[1] + (b[1] - a[1]) * t);
            self.pos += self.step;
        }
        self.pos -= n as f64;
        self.prev = frame(n as isize - 1);
        out
    }
}

#[cfg(any(windows, test))]
fn to_i16(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|&s| (s * 32767.0).round().clamp(-32768.0, 32767.0) as i16)
        .collect()
}

/// Video bitrate in bits per second for a given size and frame rate. Screen
/// content compresses well, so about 0.1 bit per pixel is plenty.
#[cfg(any(windows, test))]
fn video_bitrate(w: u32, h: u32, fps: u32) -> u32 {
    let bits = w as f64 * h as f64 * fps as f64 * 0.1;
    bits.clamp(1_000_000.0, 40_000_000.0) as u32
}

// ---------------------------------------------------------------------------
// Windows

#[cfg(windows)]
mod imp {
    use super::*;
    use anyhow::{Context, anyhow};
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
    use std::thread::JoinHandle;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::*;
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::core::{GUID, HSTRING};

    const HNS: i64 = 10_000_000;
    /// Most video frames allowed to wait for the encoder before new ones are
    /// dropped. Keeps memory bounded if the encoder falls behind.
    const MAX_QUEUED_FRAMES: usize = 3;

    pub struct Session {
        shared: Arc<Shared>,
        threads: Vec<(&'static str, JoinHandle<Result<()>>)>,
    }

    impl Session {
        pub fn start(kind: Kind, area: Area, opts: Options, out: &Path) -> Result<Session> {
            match kind {
                Kind::Gif => start_gif(area, opts, out),
                Kind::Mp4 => start_mp4(area, opts, out),
            }
        }

        pub(super) fn shared(&self) -> &Shared {
            &self.shared
        }

        pub fn stop(&mut self) -> Result<()> {
            self.shared.end();
            let mut first_err = None;
            for (name, t) in self.threads.drain(..) {
                let r = t
                    .join()
                    .unwrap_or_else(|_| Err(anyhow!("the {name} thread crashed")));
                if let Err(e) = r
                    && first_err.is_none()
                {
                    first_err = Some(e);
                }
            }
            first_err.map_or(Ok(()), Err)
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            // Threads finish the file on their own once told to stop.
            self.shared.end();
        }
    }

    pub fn check(kind: Kind, _audio: bool) -> Result<(), String> {
        if kind == Kind::Gif {
            return Ok(());
        }
        // Run on a fresh thread so we never touch the caller's COM state.
        let found = std::thread::spawn(|| unsafe { h264_encoder_present() })
            .join()
            .unwrap_or_else(|_| Err(anyhow!("check crashed")));
        match found {
            Ok(true) => Ok(()),
            _ => Err(
                "MP4 recording needs Windows Media Foundation, which this Windows \
                      doesn't have. On N editions, add \"Media Feature Pack\" under \
                      Settings > Apps > Optional features, then try again. GIF recording \
                      works without it."
                    .into(),
            ),
        }
    }

    unsafe fn h264_encoder_present() -> Result<bool> {
        let _com = Com::init()?;
        let _mf = Mf::start()?;
        let info = MFT_REGISTER_TYPE_INFO {
            guidMajorType: MFMediaType_Video,
            guidSubtype: MFVideoFormat_H264,
        };
        let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut n = 0u32;
        unsafe {
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_ENCODER,
                MFT_ENUM_FLAG_ALL,
                None,
                Some(&info),
                &mut list,
                &mut n,
            )?;
            if !list.is_null() {
                for i in 0..n as usize {
                    drop(std::ptr::read(list.add(i)));
                }
                CoTaskMemFree(Some(list as _));
            }
        }
        Ok(n > 0)
    }

    struct Com;
    impl Com {
        fn init() -> Result<Com> {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
                .ok()
                .context("COM setup failed")?;
            Ok(Com)
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    struct Mf;
    impl Mf {
        fn start() -> Result<Mf> {
            unsafe { MFStartup((MF_SDK_VERSION << 16) | MF_API_VERSION, MFSTARTUP_LITE) }
                .context("Media Foundation is not available")?;
            Ok(Mf)
        }
    }
    impl Drop for Mf {
        fn drop(&mut self) {
            let _ = unsafe { MFShutdown() };
        }
    }

    /// QueryPerformanceCounter in 100 ns units: the clock WASAPI stamps its
    /// packets with, so audio and video share one timeline.
    fn now_hns() -> i64 {
        static FREQ: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
        let freq = *FREQ.get_or_init(|| {
            let mut f = 0i64;
            let _ = unsafe { QueryPerformanceFrequency(&mut f) };
            f.max(1)
        });
        let mut c = 0i64;
        let _ = unsafe { QueryPerformanceCounter(&mut c) };
        (c as i128 * HNS as i128 / freq as i128) as i64
    }

    // ---- frame grabbing ---------------------------------------------------

    /// Copies one screen area into a DIB section, cursor included.
    struct Grabber {
        screen: HDC,
        mem: HDC,
        bmp: HBITMAP,
        old: HGDIOBJ,
        bits: *const u8,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        /// Last cursor handle and its hotspot, so GetIconInfo runs only when
        /// the cursor shape changes.
        cursor: Option<(HCURSOR, i32, i32)>,
    }

    impl Grabber {
        fn new(x: i32, y: i32, w: u32, h: u32) -> Result<Grabber> {
            let (w, h) = (w as i32, h as i32);
            unsafe {
                let screen = GetDC(None);
                if screen.is_invalid() {
                    bail!("can't open the screen for recording");
                }
                let mem = CreateCompatibleDC(Some(screen));
                let mut info = BITMAPINFO::default();
                info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                info.bmiHeader.biWidth = w;
                info.bmiHeader.biHeight = -h; // top-down rows
                info.bmiHeader.biPlanes = 1;
                info.bmiHeader.biBitCount = 32;
                info.bmiHeader.biCompression = BI_RGB.0;
                let mut bits = std::ptr::null_mut();
                let bmp =
                    match CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                        Ok(b) if !bits.is_null() => b,
                        _ => {
                            let _ = DeleteDC(mem);
                            ReleaseDC(None, screen);
                            bail!("not enough memory for a {w}x{h} recording buffer");
                        }
                    };
                let old = SelectObject(mem, bmp.into());
                Ok(Grabber {
                    screen,
                    mem,
                    bmp,
                    old,
                    bits: bits as *const u8,
                    x,
                    y,
                    w,
                    h,
                    cursor: None,
                })
            }
        }

        /// Grabs a frame. BGRA, top-down, `w * 4` bytes per row; alpha is junk.
        fn grab(&mut self) -> Result<&[u8]> {
            unsafe {
                BitBlt(
                    self.mem,
                    0,
                    0,
                    self.w,
                    self.h,
                    Some(self.screen),
                    self.x,
                    self.y,
                    SRCCOPY | CAPTUREBLT,
                )
                .context("screen copy failed")?;
                self.draw_cursor();
                let _ = GdiFlush();
                Ok(std::slice::from_raw_parts(
                    self.bits,
                    self.w as usize * self.h as usize * 4,
                ))
            }
        }

        unsafe fn draw_cursor(&mut self) {
            unsafe {
                let mut ci = CURSORINFO {
                    cbSize: std::mem::size_of::<CURSORINFO>() as u32,
                    ..Default::default()
                };
                if GetCursorInfo(&mut ci).is_err()
                    || ci.flags.0 & CURSOR_SHOWING.0 == 0
                    || ci.hCursor.is_invalid()
                {
                    return;
                }
                let icon = HICON(ci.hCursor.0);
                let (hx, hy) = match self.cursor {
                    Some((c, hx, hy)) if c == ci.hCursor => (hx, hy),
                    _ => {
                        let mut ii = ICONINFO::default();
                        if GetIconInfo(icon, &mut ii).is_err() {
                            return;
                        }
                        if !ii.hbmMask.is_invalid() {
                            let _ = DeleteObject(ii.hbmMask.into());
                        }
                        if !ii.hbmColor.is_invalid() {
                            let _ = DeleteObject(ii.hbmColor.into());
                        }
                        let hot = (ii.xHotspot as i32, ii.yHotspot as i32);
                        self.cursor = Some((ci.hCursor, hot.0, hot.1));
                        hot
                    }
                };
                let _ = DrawIconEx(
                    self.mem,
                    ci.ptScreenPos.x - hx - self.x,
                    ci.ptScreenPos.y - hy - self.y,
                    icon,
                    0,
                    0,
                    0,
                    None,
                    DI_NORMAL,
                );
            }
        }
    }

    impl Drop for Grabber {
        fn drop(&mut self) {
            unsafe {
                SelectObject(self.mem, self.old);
                let _ = DeleteObject(self.bmp.into());
                let _ = DeleteDC(self.mem);
                ReleaseDC(None::<HWND>, self.screen);
            }
        }
    }

    /// Grabs frames at `fps` until told to stop or the time limit is hit.
    /// `sink` gets each frame and its time since `t0` (100 ns units) and
    /// returns false to stop. Returns the end time.
    fn capture_loop(
        g: &mut Grabber,
        fps: u32,
        max_seconds: u32,
        shared: &Shared,
        t0: i64,
        mut sink: impl FnMut(&[u8], i64) -> Result<bool>,
    ) -> Result<i64> {
        let interval = HNS / fps as i64;
        let limit = max_seconds as i64 * HNS;
        let mut next = now_hns();
        loop {
            let now = now_hns();
            let t = now - t0;
            if shared.stopping() {
                return Ok(t);
            }
            if limit > 0 && t >= limit {
                shared.end();
                return Ok(t);
            }
            // The copy fails while the secure desktop is up (UAC, lock
            // screen). Skip those frames; the last good one stays on screen.
            if let Ok(frame) = g.grab()
                && !sink(frame, t.max(0))?
            {
                return Ok(t);
            }
            next += interval;
            let now = now_hns();
            if next < now {
                // Fell behind (slow machine or a long BitBlt): don't try to catch up.
                next = now + interval / 2;
            }
            std::thread::sleep(Duration::from_nanos(((next - now) * 100) as u64));
        }
    }

    fn set_dpi_aware() {
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }

    // ---- GIF --------------------------------------------------------------

    fn start_gif(area: Area, opts: Options, out: &Path) -> Result<Session> {
        if area.w > u16::MAX as u32 || area.h > u16::MAX as u32 {
            bail!("the area is too big for a GIF");
        }
        let fps = opts.fps.clamp(1, 50);
        let file = std::fs::File::create(out)
            .with_context(|| format!("can't create {}", out.display()))?;
        let shared = Shared::new();
        // Each message is a frame and its time in ms; an empty frame marks the end.
        let (tx, rx) = sync_channel::<(Vec<u8>, u64)>(2);
        let (w, h) = (area.w, area.h);

        let enc_shared = shared.clone();
        let encoder = std::thread::Builder::new()
            .name("snapbun-gif".into())
            .spawn(move || {
                let r = encode_gif(file, w as u16, h as u16, rx);
                if r.is_err() {
                    enc_shared.end();
                }
                r
            })?;

        let (ready_tx, ready_rx) = sync_channel::<Result<()>>(1);
        let cap_shared = shared.clone();
        let capture = std::thread::Builder::new()
            .name("snapbun-grab".into())
            .spawn(move || {
                set_dpi_aware();
                let mut g = match Grabber::new(area.x, area.y, w, h) {
                    Ok(g) => {
                        let _ = ready_tx.send(Ok(()));
                        g
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        cap_shared.end();
                        return Ok(());
                    }
                };
                let t0 = now_hns();
                let r = capture_loop(&mut g, fps, opts.max_seconds, &cap_shared, t0, |bgra, t| {
                    let mut rgba = bgra.to_vec();
                    for px in rgba.as_chunks_mut::<4>().0 {
                        px.swap(0, 2);
                        px[3] = 255;
                    }
                    match tx.try_send((rgba, (t / 10_000) as u64)) {
                        Ok(()) | Err(TrySendError::Full(_)) => Ok(true),
                        Err(TrySendError::Disconnected(_)) => Ok(false),
                    }
                });
                if r.is_err() {
                    cap_shared.end();
                }
                let end = r.as_ref().map(|t| *t).unwrap_or(0);
                let _ = tx.send((Vec::new(), (end / 10_000) as u64));
                r.map(|_| ())
            })?;

        let mut session = Session {
            shared,
            threads: vec![("capture", capture), ("GIF encoder", encoder)],
        };
        match ready_rx.recv() {
            Ok(Ok(())) => {
                session.shared.restart_clock();
                Ok(session)
            }
            Ok(Err(e)) => {
                let _ = session.stop();
                Err(e)
            }
            Err(_) => {
                let r = session.stop();
                Err(r.err().unwrap_or_else(|| anyhow!("recording didn't start")))
            }
        }
    }

    fn encode_gif(file: std::fs::File, w: u16, h: u16, rx: Receiver<(Vec<u8>, u64)>) -> Result<()> {
        let mut gw = GifWriter::new(std::io::BufWriter::new(file), w, h)?;
        let mut end = 0;
        let mut any = false;
        for (frame, t) in rx {
            end = end.max(t);
            if frame.is_empty() {
                break;
            }
            gw.push(frame, t)?;
            any = true;
        }
        if !any {
            bail!("no frames were recorded");
        }
        let mut out = gw.finish(end)?;
        std::io::Write::flush(&mut out)?;
        Ok(())
    }

    // ---- MP4 --------------------------------------------------------------

    enum Msg {
        Video { nv12: Vec<u8>, t: i64 },
        Audio { pcm: Vec<i16>, t: i64 },
    }

    #[derive(Clone, Copy)]
    struct AudioOut {
        rate: u32,
    }

    fn start_mp4(area: Area, opts: Options, out: &Path) -> Result<Session> {
        let (w, h) = (even(area.w), even(area.h));
        if w < 16 || h < 16 {
            bail!("the area is too small for an MP4 (at least 16x16)");
        }
        let fps = opts.fps.clamp(1, 60);
        let shared = Shared::new();
        let (tx, rx) = sync_channel::<Msg>(64);
        let mut threads: Vec<(&'static str, JoinHandle<Result<()>>)> = Vec::new();

        // Sound first: the encoder needs its format before writing starts.
        let mut audio = None;
        let mut go_audio = None;
        if opts.audio {
            let (init_tx, init_rx) = sync_channel(1);
            let (go_tx, go_rx) = sync_channel(1);
            let a_tx = tx.clone();
            let a_shared = shared.clone();
            let t = std::thread::Builder::new()
                .name("snapbun-audio".into())
                .spawn(move || audio_thread(init_tx, go_rx, a_tx, &a_shared))?;
            threads.push(("audio", t));
            audio = init_rx.recv().ok().flatten();
            go_audio = Some(go_tx);
        }

        let (init_tx, init_rx) = sync_channel::<Result<(i64, bool)>>(1);
        let path = out.to_path_buf();
        let w_shared = shared.clone();
        let queued = Arc::new(AtomicUsize::new(0));
        let w_queued = queued.clone();
        let writer = std::thread::Builder::new()
            .name("snapbun-mp4".into())
            .spawn(move || {
                let r = writer_thread(&path, w, h, fps, audio, rx, init_tx, &w_queued);
                if r.is_err() {
                    w_shared.end();
                }
                r
            })?;
        threads.push(("MP4 encoder", writer));

        let started = init_rx.recv();
        let (t0, with_audio) = match started {
            Ok(Ok(v)) => v,
            other => {
                if let Some(g) = go_audio {
                    let _ = g.send(false);
                }
                drop(tx);
                let mut s = Session { shared, threads };
                let r = s.stop();
                return Err(match other {
                    Ok(Err(e)) => e,
                    _ => r
                        .err()
                        .unwrap_or_else(|| anyhow!("the MP4 encoder didn't start")),
                });
            }
        };
        if let Some(g) = go_audio {
            let _ = g.send(with_audio);
        }

        let (ready_tx, ready_rx) = sync_channel::<Result<()>>(1);
        let c_shared = shared.clone();
        let capture = std::thread::Builder::new()
            .name("snapbun-grab".into())
            .spawn(move || {
                set_dpi_aware();
                let mut g = match Grabber::new(area.x, area.y, w, h) {
                    Ok(g) => {
                        let _ = ready_tx.send(Ok(()));
                        g
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        c_shared.end();
                        return Ok(());
                    }
                };
                let stride = w as usize * 4;
                let r = capture_loop(&mut g, fps, opts.max_seconds, &c_shared, t0, |bgra, t| {
                    if queued.load(Ordering::SeqCst) >= MAX_QUEUED_FRAMES {
                        return Ok(true); // encoder is behind; skip this frame
                    }
                    let mut nv12 = Vec::new();
                    bgra_to_nv12(bgra, stride, w as usize, h as usize, &mut nv12);
                    queued.fetch_add(1, Ordering::SeqCst);
                    match tx.try_send(Msg::Video { nv12, t }) {
                        Ok(()) => Ok(true),
                        Err(TrySendError::Full(_)) => {
                            queued.fetch_sub(1, Ordering::SeqCst);
                            Ok(true)
                        }
                        Err(TrySendError::Disconnected(_)) => Ok(false),
                    }
                });
                if r.is_err() {
                    c_shared.end();
                }
                r.map(|_| ())
            })?;
        // Capture first in the join order: its error is the most telling.
        threads.insert(0, ("capture", capture));

        let mut session = Session { shared, threads };
        match ready_rx.recv() {
            Ok(Ok(())) => {
                session.shared.restart_clock();
                Ok(session)
            }
            Ok(Err(e)) => {
                let _ = session.stop();
                Err(e)
            }
            Err(_) => {
                let r = session.stop();
                Err(r.err().unwrap_or_else(|| anyhow!("recording didn't start")))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn writer_thread(
        path: &Path,
        w: u32,
        h: u32,
        fps: u32,
        audio: Option<AudioOut>,
        rx: Receiver<Msg>,
        init_tx: SyncSender<Result<(i64, bool)>>,
        queued: &AtomicUsize,
    ) -> Result<()> {
        let setup = Com::init().and_then(|c| Ok((c, Mf::start()?)));
        let (_com, _mf) = match setup {
            Ok(v) => v,
            Err(e) => {
                let _ = init_tx.send(Err(e));
                return Ok(());
            }
        };
        let mut wr = match Mp4Writer::create(path, w, h, fps, audio) {
            Ok(wr) => wr,
            Err(e) => {
                let _ = init_tx.send(Err(e));
                return Ok(());
            }
        };
        let t0 = now_hns();
        let _ = init_tx.send(Ok((t0, wr.audio.is_some())));

        let mut err: Option<anyhow::Error> = None;
        for msg in rx {
            let r = match msg {
                Msg::Video { nv12, t } => {
                    queued.fetch_sub(1, Ordering::SeqCst);
                    if err.is_some() {
                        continue;
                    }
                    wr.video(&nv12, t)
                }
                Msg::Audio { pcm, t } => {
                    if err.is_some() {
                        continue;
                    }
                    wr.audio(&pcm, t - t0)
                }
            };
            if let Err(e) = r {
                err = Some(e);
                // Dropping the receiver would make the other threads stop,
                // but keep draining so nobody blocks on a full channel.
            }
        }
        let fin = wr.finish();
        match err {
            Some(e) => Err(e),
            None => fin,
        }
    }

    /// Media Foundation Sink Writer with one H.264 stream and maybe one AAC
    /// stream.
    struct Mp4Writer {
        sw: IMFSinkWriter,
        video: u32,
        audio: Option<(u32, AudioOut)>,
        w: u32,
        h: u32,
        frame_dur: i64,
        last_video: Option<i64>,
        audio_frames: u64,
    }

    impl Mp4Writer {
        fn create(path: &Path, w: u32, h: u32, fps: u32, audio: Option<AudioOut>) -> Result<Self> {
            // Hardware encoders are lighter on the CPU but some refuse odd
            // sizes; fall back to the software one, then to video only.
            let mut tries = vec![(true, audio), (false, audio)];
            if audio.is_some() {
                tries.push((false, None));
            }
            let mut last = None;
            for (hw, a) in tries {
                let _ = std::fs::remove_file(path);
                match unsafe { Self::create_once(path, w, h, fps, a, hw) } {
                    Ok(wr) => return Ok(wr),
                    Err(e) => last = Some(e),
                }
            }
            let _ = std::fs::remove_file(path);
            Err(last
                .unwrap_or_else(|| anyhow!("unknown error"))
                .context("can't set up the MP4 encoder"))
        }

        unsafe fn create_once(
            path: &Path,
            w: u32,
            h: u32,
            fps: u32,
            audio: Option<AudioOut>,
            hw: bool,
        ) -> Result<Self> {
            unsafe {
                let mut attrs = None;
                MFCreateAttributes(&mut attrs, 3)?;
                let attrs = attrs.context("no attribute store")?;
                attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, hw as u32)?;
                attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
                let url = HSTRING::from(path.as_os_str());
                let sw = MFCreateSinkWriterFromURL(&url, None, &attrs)
                    .with_context(|| format!("can't create {}", path.display()))?;

                let size = pack(w, h);
                let rate = pack(fps, 1);
                let colour = |t: &IMFMediaType| -> Result<()> {
                    t.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
                    t.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
                    t.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
                    t.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
                    Ok(())
                };

                let vout = MFCreateMediaType()?;
                vout.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                vout.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
                vout.SetUINT32(&MF_MT_AVG_BITRATE, video_bitrate(w, h, fps))?;
                vout.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                vout.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
                vout.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
                vout.SetUINT64(&MF_MT_FRAME_RATE, rate)?;
                vout.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
                colour(&vout)?;
                let video = sw.AddStream(&vout)?;

                let vin = MFCreateMediaType()?;
                vin.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                vin.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
                vin.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                vin.SetUINT32(&MF_MT_DEFAULT_STRIDE, w)?;
                vin.SetUINT64(&MF_MT_FRAME_SIZE, size)?;
                vin.SetUINT64(&MF_MT_FRAME_RATE, rate)?;
                vin.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
                colour(&vin)?;
                sw.SetInputMediaType(video, &vin, None)
                    .context("the H.264 encoder doesn't take this size")?;

                let mut audio_stream = None;
                if let Some(a) = audio {
                    let aout = MFCreateMediaType()?;
                    aout.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                    aout.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
                    aout.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                    aout.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, a.rate)?;
                    aout.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                    aout.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 20_000)?; // 160 kbit/s
                    let idx = sw.AddStream(&aout)?;

                    let ain = MFCreateMediaType()?;
                    ain.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                    ain.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
                    ain.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                    ain.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, a.rate)?;
                    ain.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                    ain.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
                    ain.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, a.rate * 4)?;
                    sw.SetInputMediaType(idx, &ain, None)?;
                    audio_stream = Some((idx, a));
                }

                sw.BeginWriting()?;
                Ok(Mp4Writer {
                    sw,
                    video,
                    audio: audio_stream,
                    w,
                    h,
                    frame_dur: HNS / fps as i64,
                    last_video: None,
                    audio_frames: 0,
                })
            }
        }

        fn write(&self, stream: u32, data: &[u8], t: i64, dur: i64) -> Result<()> {
            unsafe {
                let buf = MFCreateMemoryBuffer(data.len() as u32)?;
                let mut p = std::ptr::null_mut();
                buf.Lock(&mut p, None, None)?;
                std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
                buf.Unlock()?;
                buf.SetCurrentLength(data.len() as u32)?;
                let s = MFCreateSample()?;
                s.AddBuffer(&buf)?;
                s.SetSampleTime(t)?;
                s.SetSampleDuration(dur)?;
                self.sw.WriteSample(stream, &s)?;
            }
            Ok(())
        }

        fn video(&mut self, nv12: &[u8], t: i64) -> Result<()> {
            debug_assert_eq!(nv12.len(), (self.w * self.h * 3 / 2) as usize);
            let t = match self.last_video {
                None if t < self.frame_dur => 0, // the very first frame starts the file
                Some(last) if t <= last => last + 1,
                _ => t,
            };
            self.write(self.video, nv12, t, self.frame_dur)
                .context("writing a video frame failed")?;
            self.last_video = Some(t);
            // Keep the sound track moving through quiet stretches (loopback
            // sends nothing while nothing plays).
            if self.audio.is_some() && t - self.audio_time() > HNS / 2 {
                self.silence_until(t - HNS / 5)?;
            }
            Ok(())
        }

        fn audio_time(&self) -> i64 {
            match self.audio {
                Some((_, a)) => (self.audio_frames as i128 * HNS as i128 / a.rate as i128) as i64,
                None => 0,
            }
        }

        /// Sound captured at `t` (100 ns since the start). Gaps are filled
        /// with silence and overlaps trimmed, so the track stays in sync with
        /// the shared clock.
        fn audio(&mut self, pcm: &[i16], t: i64) -> Result<()> {
            let Some((_, a)) = self.audio else {
                return Ok(());
            };
            let frames_for = |hns: i64| (hns as i128 * a.rate as i128 / HNS as i128) as usize;
            let mut pcm = pcm;
            let mut t = t;
            if t < 0 {
                let skip = frames_for(-t) * 2;
                if skip >= pcm.len() {
                    return Ok(());
                }
                pcm = &pcm[skip..];
                t = 0;
            }
            let tolerance = HNS / 50; // 20 ms
            let now = self.audio_time();
            if t > now + tolerance {
                self.silence_until(t)?;
            } else if t < now - tolerance {
                let skip = frames_for(now - t) * 2;
                if skip >= pcm.len() {
                    return Ok(());
                }
                pcm = &pcm[skip..];
            }
            self.pcm(pcm)
        }

        fn silence_until(&mut self, t: i64) -> Result<()> {
            let Some((_, a)) = self.audio else {
                return Ok(());
            };
            let chunk = vec![0i16; a.rate as usize / 10 * 2]; // 100 ms
            while self.audio_time() < t {
                let missing =
                    ((t - self.audio_time()) as i128 * a.rate as i128 / HNS as i128) as usize + 1;
                let n = (missing * 2).min(chunk.len());
                self.pcm(&chunk[..n])?;
            }
            Ok(())
        }

        fn pcm(&mut self, pcm: &[i16]) -> Result<()> {
            let Some((idx, a)) = self.audio else {
                return Ok(());
            };
            let frames = (pcm.len() / 2) as u64;
            if frames == 0 {
                return Ok(());
            }
            let t = self.audio_time();
            let dur = (frames as i128 * HNS as i128 / a.rate as i128) as i64;
            let bytes = unsafe {
                std::slice::from_raw_parts(pcm.as_ptr() as *const u8, frames as usize * 4)
            };
            self.write(idx, bytes, t, dur)
                .context("writing sound failed")?;
            self.audio_frames += frames;
            Ok(())
        }

        fn finish(mut self) -> Result<()> {
            if self.last_video.is_none() {
                bail!("no frames were recorded");
            }
            let end = self.last_video.unwrap_or(0) + self.frame_dur;
            if self.audio.is_some() {
                self.silence_until(end)?;
            }
            unsafe { self.sw.Finalize() }.context("finishing the MP4 failed")?;
            Ok(())
        }
    }

    fn pack(hi: u32, lo: u32) -> u64 {
        ((hi as u64) << 32) | lo as u64
    }

    // ---- sound ------------------------------------------------------------

    const SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
    const SUBTYPE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

    struct Loopback {
        client: IAudioClient,
        cap: IAudioCaptureClient,
        channels: usize,
        kind: SampleKind,
        block: usize,
        resampler: Option<Resampler>,
        out: AudioOut,
    }

    /// Opens the default output device in loopback mode (what you hear).
    unsafe fn open_loopback() -> Result<Loopback> {
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let dev = en.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let p = client.GetMixFormat()?;
            let wf: WAVEFORMATEX = std::ptr::read_unaligned(p);
            let tag = wf.wFormatTag as u32;
            let bits = wf.wBitsPerSample;
            let float = if tag == 0xFFFE {
                // WAVE_FORMAT_EXTENSIBLE
                let ext: WAVEFORMATEXTENSIBLE = std::ptr::read_unaligned(p as *const _);
                let sub = ext.SubFormat;
                if sub == SUBTYPE_FLOAT {
                    Some(true)
                } else if sub == SUBTYPE_PCM {
                    Some(false)
                } else {
                    None
                }
            } else if tag == 3 {
                Some(true) // WAVE_FORMAT_IEEE_FLOAT
            } else if tag == 1 {
                Some(false) // WAVE_FORMAT_PCM
            } else {
                None
            };
            let kind = match (float, bits) {
                (Some(true), 32) => Some(SampleKind::F32),
                (Some(false), 16) => Some(SampleKind::I16),
                (Some(false), 24) => Some(SampleKind::I24),
                (Some(false), 32) => Some(SampleKind::I32),
                _ => None,
            };
            let r = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                HNS, // 1 s buffer
                0,
                p,
                None,
            );
            CoTaskMemFree(Some(p as _));
            r?;
            let kind = kind.context("the sound device uses a sample format we can't read")?;
            let cap: IAudioCaptureClient = client.GetService()?;
            let rate = wf.nSamplesPerSec;
            let (out_rate, resampler) = if rate == 44_100 || rate == 48_000 {
                (rate, None)
            } else {
                (48_000, Some(Resampler::new(rate, 48_000)))
            };
            Ok(Loopback {
                client,
                cap,
                channels: wf.nChannels as usize,
                kind,
                block: wf.nBlockAlign as usize,
                resampler,
                out: AudioOut { rate: out_rate },
            })
        }
    }

    /// Records system sound. Reports the output format (or None when there's
    /// no usable device), waits for the go-ahead, then sends packets until
    /// told to stop. Failures here only cost the sound, never the video.
    fn audio_thread(
        init_tx: SyncSender<Option<AudioOut>>,
        go_rx: Receiver<bool>,
        tx: SyncSender<Msg>,
        shared: &Shared,
    ) -> Result<()> {
        let Ok(_com) = Com::init() else {
            let _ = init_tx.send(None);
            return Ok(());
        };
        let mut lb = match unsafe { open_loopback() } {
            Ok(lb) => lb,
            Err(_) => {
                let _ = init_tx.send(None);
                return Ok(());
            }
        };
        let _ = init_tx.send(Some(lb.out));
        if !go_rx.recv().unwrap_or(false) {
            return Ok(());
        }
        if unsafe { lb.client.Start() }.is_err() {
            return Ok(());
        }
        while !shared.stopping() {
            std::thread::sleep(Duration::from_millis(10));
            if unsafe { drain(&mut lb, &tx) }.is_err() {
                break;
            }
        }
        let _ = unsafe { lb.client.Stop() };
        Ok(())
    }

    unsafe fn drain(lb: &mut Loopback, tx: &SyncSender<Msg>) -> Result<()> {
        unsafe {
            loop {
                if lb.cap.GetNextPacketSize()? == 0 {
                    return Ok(());
                }
                let mut data = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                let mut qpc = 0u64;
                lb.cap
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut qpc))?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                let stereo = if silent || data.is_null() {
                    vec![0.0f32; frames as usize * 2]
                } else {
                    let bytes = std::slice::from_raw_parts(data, frames as usize * lb.block);
                    to_stereo(bytes, lb.channels, lb.kind)
                };
                lb.cap.ReleaseBuffer(frames)?;
                let stereo = match lb.resampler.as_mut() {
                    Some(r) => r.process(&stereo),
                    None => stereo,
                };
                let msg = Msg::Audio {
                    pcm: to_i16(&stereo),
                    t: qpc as i64,
                };
                if tx.send(msg).is_err() {
                    bail!("encoder gone");
                }
            }
        }
    }

    // ---- test helpers -----------------------------------------------------

    #[cfg(test)]
    pub mod testing {
        use super::*;

        pub struct MfScope(Com, Mf);
        pub fn mf() -> MfScope {
            let c = Com::init().expect("COM");
            let m = Mf::start().expect("MF");
            MfScope(c, m)
        }

        /// Encodes synthetic BGRA frames through the real MP4 writer.
        /// `software` skips the hardware encoder, as on a machine without one.
        pub fn encode_frames(
            path: &Path,
            w: u32,
            h: u32,
            fps: u32,
            frames: &[Vec<u8>],
            software: bool,
        ) -> Result<()> {
            let mut wr = if software {
                unsafe { Mp4Writer::create_once(path, w, h, fps, None, false)? }
            } else {
                Mp4Writer::create(path, w, h, fps, None)?
            };
            let mut nv12 = Vec::new();
            for (i, f) in frames.iter().enumerate() {
                bgra_to_nv12(f, w as usize * 4, w as usize, h as usize, &mut nv12);
                wr.video(&nv12, i as i64 * HNS / fps as i64)?;
            }
            wr.finish()
        }

        pub struct Decoded {
            pub frames: usize,
            pub width: u32,
            pub height: u32,
            /// Y values of the first frame at the given points.
            pub luma: Vec<u8>,
            /// (U, V) at the given points.
            pub chroma: Vec<(u8, u8)>,
        }

        /// Decodes an MP4 with the Source Reader and samples the first frame.
        pub fn decode(path: &Path, points: &[(u32, u32)]) -> Result<Decoded> {
            unsafe {
                let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)?;
                let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
                reader.SetCurrentMediaType(stream, None, &t)?;
                let cur = reader.GetCurrentMediaType(stream)?;
                let size = cur.GetUINT64(&MF_MT_FRAME_SIZE)?;
                let (aw, ah) = ((size >> 32) as u32, size as u32);
                let mut out = Decoded {
                    frames: 0,
                    width: aw,
                    height: ah,
                    luma: Vec::new(),
                    chroma: Vec::new(),
                };
                loop {
                    let mut flags = 0u32;
                    let mut sample = None;
                    reader.ReadSample(
                        stream,
                        0,
                        None,
                        Some(&mut flags),
                        None,
                        Some(&mut sample),
                    )?;
                    if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                        break;
                    }
                    let Some(s) = sample else { continue };
                    out.frames += 1;
                    if out.frames > 1 {
                        continue;
                    }
                    let buf = s.ConvertToContiguousBuffer()?;
                    let mut p = std::ptr::null_mut();
                    let mut len = 0u32;
                    buf.Lock(&mut p, None, Some(&mut len))?;
                    // Contiguous NV12: rows of `aw` bytes (decoder may pad
                    // the height to `ah`), then the interleaved UV plane.
                    let data = std::slice::from_raw_parts(p, len as usize);
                    let pitch = aw as usize;
                    let uv0 = pitch * ah as usize;
                    for &(x, y) in points {
                        out.luma.push(data[y as usize * pitch + x as usize]);
                        let i = uv0 + (y as usize / 2) * pitch + (x as usize & !1);
                        out.chroma.push((data[i], data[i + 1]));
                    }
                    buf.Unlock()?;
                }
                Ok(out)
            }
        }

        /// Decodes the sound track to 16-bit PCM. Returns (rate, channels,
        /// samples with the time of the first one in seconds).
        pub fn decode_audio(path: &Path) -> Result<(u32, u32, f64, Vec<i16>)> {
            unsafe {
                let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None)?;
                let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
                let t = MFCreateMediaType()?;
                t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                t.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
                t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                reader.SetCurrentMediaType(stream, None, &t)?;
                let cur = reader.GetCurrentMediaType(stream)?;
                let rate = cur.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
                let ch = cur.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?;
                let mut first = None;
                let mut pcm = Vec::new();
                loop {
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample = None;
                    reader.ReadSample(
                        stream,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut ts),
                        Some(&mut sample),
                    )?;
                    if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                        break;
                    }
                    let Some(s) = sample else { continue };
                    first.get_or_insert(ts as f64 / HNS as f64);
                    let buf = s.ConvertToContiguousBuffer()?;
                    let mut p = std::ptr::null_mut();
                    let mut len = 0u32;
                    buf.Lock(&mut p, None, Some(&mut len))?;
                    let data = std::slice::from_raw_parts(p as *const i16, len as usize / 2);
                    pcm.extend_from_slice(data);
                    buf.Unlock()?;
                }
                Ok((rate, ch, first.unwrap_or(0.0), pcm))
            }
        }

        /// Plays a quiet sine on the default output for `secs`. Returns
        /// false if there's no device or it doesn't use float samples.
        pub fn play_tone(secs: f64, started: impl FnOnce()) -> Result<bool> {
            let _com = Com::init()?;
            unsafe {
                let en: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eConsole) else {
                    return Ok(false);
                };
                let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
                let p = client.GetMixFormat()?;
                let wf: WAVEFORMATEX = std::ptr::read_unaligned(p);
                let r = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, HNS / 5, 0, p, None);
                CoTaskMemFree(Some(p as _));
                r?;
                if wf.wBitsPerSample != 32 {
                    return Ok(false);
                }
                let rc: IAudioRenderClient = client.GetService()?;
                let size = client.GetBufferSize()?;
                let (rate, ch) = (wf.nSamplesPerSec as f64, wf.nChannels as usize);
                let total = (secs * rate) as u64;
                let mut n = 0u64;
                let mut started = Some(started);
                while n < total {
                    let free = size - client.GetCurrentPadding()?;
                    let k = (free as u64).min(total - n) as u32;
                    if k > 0 {
                        let buf = rc.GetBuffer(k)? as *mut f32;
                        let out = std::slice::from_raw_parts_mut(buf, k as usize * ch);
                        for (i, fr) in out.chunks_exact_mut(ch).enumerate() {
                            let t = (n + i as u64) as f64 / rate;
                            let v = (t * super::super::tests::TONE_HZ * std::f64::consts::TAU).sin()
                                as f32
                                * 0.05;
                            fr.fill(v);
                        }
                        rc.ReleaseBuffer(k, 0)?;
                        n += k as u64;
                    }
                    if let Some(f) = started.take() {
                        client.Start()?;
                        f();
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                std::thread::sleep(Duration::from_millis(250));
                client.Stop()?;
                Ok(true)
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Linux

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use anyhow::{Context, anyhow};
    use std::io::{Read, Write};
    use std::process::{Child, Command, Stdio};
    use std::sync::Arc;
    use std::thread::JoinHandle;

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Backend {
        Wayland,
        X11,
    }

    fn backend() -> Option<Backend> {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            Some(Backend::Wayland)
        } else if std::env::var_os("DISPLAY").is_some() {
            Some(Backend::X11)
        } else {
            None
        }
    }

    fn in_path(tool: &str) -> bool {
        std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).any(|d| d.join(tool).is_file()))
            .unwrap_or(false)
    }

    fn need(tool: &str, what: &str) -> Result<(), String> {
        if in_path(tool) {
            Ok(())
        } else {
            Err(format!(
                "{what} needs {tool}, which isn't installed. Install it with your package \
                 manager (for example `sudo pacman -S {tool}` or `sudo apt install {tool}`) \
                 and try again."
            ))
        }
    }

    pub fn check(kind: Kind, _audio: bool) -> Result<(), String> {
        match backend() {
            None => Err("Screen recording needs a running Wayland or X11 session.".into()),
            Some(Backend::Wayland) => {
                need("wf-recorder", "Screen recording on Wayland")?;
                if kind == Kind::Gif {
                    need("ffmpeg", "GIF recording")?;
                }
                Ok(())
            }
            Some(Backend::X11) => need("ffmpeg", "Screen recording on X11"),
        }
    }

    /// PulseAudio/PipeWire source that carries what the speakers play.
    fn monitor_source() -> Option<String> {
        let out = Command::new("pactl")
            .arg("get-default-sink")
            .output()
            .ok()?;
        let sink = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !sink.is_empty()).then(|| format!("{sink}.monitor"))
    }

    pub struct Session {
        shared: Arc<Shared>,
        monitor: Option<JoinHandle<Result<()>>>,
    }

    impl Session {
        pub fn start(kind: Kind, area: Area, opts: Options, out: &Path) -> Result<Session> {
            check(kind, opts.audio).map_err(|e| anyhow!(e))?;
            let be = backend().context("no display")?;
            let (w, h) = (even(area.w), even(area.h));
            let fps = opts.fps.clamp(1, 60);
            let audio = opts.audio && kind == Kind::Mp4;
            let video = if kind == Kind::Gif {
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                std::env::temp_dir().join(format!("snapbun-rec-{}-{nanos}.mp4", std::process::id()))
            } else {
                out.to_path_buf()
            };
            let _ = std::fs::remove_file(&video);

            let mut cmd;
            match be {
                Backend::Wayland => {
                    cmd = Command::new("wf-recorder");
                    cmd.arg("-g")
                        .arg(format!("{},{} {}x{}", area.x, area.y, w, h))
                        .args(["-x", "yuv420p"]);
                    if audio {
                        match monitor_source() {
                            Some(src) => cmd.arg(format!("--audio={src}")),
                            None => cmd.arg("--audio"),
                        };
                    }
                    cmd.arg("-f").arg(&video);
                    cmd.stdin(Stdio::null());
                }
                Backend::X11 => {
                    let display = std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into());
                    cmd = Command::new("ffmpeg");
                    cmd.args(["-hide_banner", "-loglevel", "error", "-nostats", "-y"])
                        .args(["-f", "x11grab", "-draw_mouse", "1"])
                        .args(["-framerate", &fps.to_string()])
                        .args(["-video_size", &format!("{w}x{h}")])
                        .args([
                            "-i",
                            &format!("{display}+{},{}", area.x.max(0), area.y.max(0)),
                        ]);
                    if audio {
                        let src = monitor_source().unwrap_or_else(|| "default".into());
                        cmd.args(["-f", "pulse", "-thread_queue_size", "1024", "-i", &src]);
                    }
                    cmd.args([
                        "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p",
                    ]);
                    if audio {
                        cmd.args(["-c:a", "aac", "-b:a", "160k"]);
                    }
                    cmd.arg(&video);
                    cmd.stdin(Stdio::piped());
                }
            }
            let tool = if be == Backend::Wayland {
                "wf-recorder"
            } else {
                "ffmpeg"
            };
            cmd.stdout(Stdio::null()).stderr(Stdio::piped());
            let mut child = cmd.spawn().with_context(|| format!("can't start {tool}"))?;
            let log = Arc::new(Mutex::new(String::new()));
            if let Some(mut err) = child.stderr.take() {
                let log = log.clone();
                std::thread::spawn(move || {
                    let mut buf = [0u8; 1024];
                    while let Ok(n) = err.read(&mut buf) {
                        if n == 0 {
                            break;
                        }
                        let mut l = log.lock().unwrap_or_else(|e| e.into_inner());
                        l.push_str(&String::from_utf8_lossy(&buf[..n]));
                        if l.len() > 8192 {
                            let cut = l.len() - 4096;
                            let cut = (cut..l.len()).find(|&i| l.is_char_boundary(i)).unwrap_or(0);
                            l.drain(..cut);
                        }
                    }
                });
            }

            // Catch bad geometry, missing codecs and the like right away.
            std::thread::sleep(Duration::from_millis(300));
            if child.try_wait()?.is_some() {
                std::thread::sleep(Duration::from_millis(50));
                bail!("{tool} stopped right away: {}", last_line(&log));
            }

            let shared = Shared::new();
            let m_shared = shared.clone();
            let out = out.to_path_buf();
            let max = opts.max_seconds;
            let monitor = std::thread::Builder::new()
                .name("snapbun-rec".into())
                .spawn(move || {
                    let r = run(child, be, tool, &m_shared, max, &video, &log);
                    m_shared.end();
                    let r = r.and_then(|_| {
                        if kind == Kind::Gif {
                            let r = to_gif(&video, &out, fps);
                            let _ = std::fs::remove_file(&video);
                            r
                        } else {
                            Ok(())
                        }
                    });
                    if r.is_err() && kind == Kind::Gif {
                        let _ = std::fs::remove_file(&video);
                    }
                    r
                })?;
            Ok(Session {
                shared,
                monitor: Some(monitor),
            })
        }

        pub(super) fn shared(&self) -> &Shared {
            &self.shared
        }

        pub fn stop(&mut self) -> Result<()> {
            self.shared.stop.store(true, Ordering::SeqCst);
            match self.monitor.take() {
                Some(t) => t
                    .join()
                    .unwrap_or_else(|_| Err(anyhow!("the recording thread crashed"))),
                None => Ok(()),
            }
        }
    }

    impl Drop for Session {
        fn drop(&mut self) {
            self.shared.stop.store(true, Ordering::SeqCst);
        }
    }

    fn last_line(log: &Mutex<String>) -> String {
        let l = log.lock().unwrap_or_else(|e| e.into_inner());
        l.lines()
            .rev()
            .find(|s| !s.trim().is_empty())
            .unwrap_or("no output")
            .trim()
            .to_string()
    }

    fn run(
        mut child: Child,
        be: Backend,
        tool: &str,
        shared: &Shared,
        max_seconds: u32,
        video: &Path,
        log: &Mutex<String>,
    ) -> Result<()> {
        let limit = Duration::from_secs(max_seconds as u64);
        loop {
            if shared.stopping()
                || (max_seconds > 0 && shared.elapsed() >= limit)
                || child.try_wait()?.is_some()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        shared.end();
        if child.try_wait()?.is_none() {
            match be {
                // wf-recorder finishes the file on SIGINT, like Ctrl+C.
                Backend::Wayland => unsafe {
                    libc::kill(child.id() as libc::pid_t, libc::SIGINT);
                },
                // ffmpeg finishes on `q`.
                Backend::X11 => {
                    if let Some(mut stdin) = child.stdin.take() {
                        let _ = stdin.write_all(b"q");
                    }
                }
            }
            let deadline = Instant::now() + Duration::from_secs(15);
            while child.try_wait()?.is_none() {
                if Instant::now() > deadline {
                    let _ = child.kill();
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let _ = child.wait();
        let size = std::fs::metadata(video).map(|m| m.len()).unwrap_or(0);
        if size == 0 {
            bail!("{tool} didn't write a video: {}", last_line(log));
        }
        Ok(())
    }

    fn to_gif(video: &Path, out: &Path, fps: u32) -> Result<()> {
        let fps = fps.clamp(1, 50);
        let filter = format!(
            "fps={fps},split[a][b];[a]palettegen=stats_mode=diff[p];\
             [b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle"
        );
        let res = Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
            .arg(video)
            .args(["-vf", &filter, "-loop", "0"])
            .arg(out)
            .stdin(Stdio::null())
            .output()
            .context("can't start ffmpeg to make the GIF")?;
        if !res.status.success() {
            bail!(
                "ffmpeg couldn't make the GIF: {}",
                String::from_utf8_lossy(&res.stderr).trim()
            );
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Other systems: nothing yet.

#[cfg(not(any(windows, target_os = "linux")))]
mod imp {
    use super::*;

    pub struct Session(std::sync::Arc<Shared>);

    impl Session {
        pub fn start(_: Kind, _: Area, _: Options, _: &Path) -> Result<Session> {
            bail!("screen recording isn't supported on this system yet")
        }
        pub(super) fn shared(&self) -> &Shared {
            &self.0
        }
        pub fn stop(&mut self) -> Result<()> {
            Ok(())
        }
    }

    pub fn check(_: Kind, _: bool) -> Result<(), String> {
        Err("Screen recording isn't supported on this system yet.".into())
    }
}

// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: usize, h: usize, rgba: [u8; 4]) -> Vec<u8> {
        rgba.iter().copied().cycle().take(w * h * 4).collect()
    }

    #[test]
    fn gif_skips_repeats_and_crops_changes() {
        let (w, h) = (40usize, 30usize);
        let a = solid(w, h, [10, 20, 30, 255]);
        let mut b = a.clone();
        for y in 5..9 {
            for x in 12..20 {
                b[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&[250, 0, 0, 255]);
            }
        }
        let mut gw = GifWriter::new(Vec::new(), w as u16, h as u16).unwrap();
        gw.push(a.clone(), 0).unwrap();
        gw.push(a.clone(), 100).unwrap();
        gw.push(a.clone(), 200).unwrap();
        gw.push(b, 300).unwrap();
        let bytes = gw.finish(500).unwrap();

        let mut opts = gif::DecodeOptions::new();
        opts.set_color_output(gif::ColorOutput::Indexed);
        let mut dec = opts.read_info(&bytes[..]).unwrap();
        let mut frames = Vec::new();
        while let Some(f) = dec.read_next_frame().unwrap() {
            frames.push((f.left, f.top, f.width, f.height, f.delay));
        }
        assert_eq!(frames, vec![(0, 0, 40, 30, 30), (12, 5, 8, 4, 20)]);
    }

    #[test]
    fn diff_rect_finds_box() {
        let a = solid(8, 8, [0, 0, 0, 255]);
        assert_eq!(diff_rect(&a, &a, 8, 8), None);
        let mut b = a.clone();
        b[(3 * 8 + 6) * 4] = 9;
        b[(7 * 8 + 1) * 4 + 2] = 9;
        assert_eq!(diff_rect(&a, &b, 8, 8), Some((1, 3, 7, 8)));
    }

    #[test]
    fn nv12_levels() {
        let mut out = Vec::new();
        bgra_to_nv12(&solid(4, 2, [255, 255, 255, 0]), 16, 4, 2, &mut out);
        assert_eq!(
            out,
            [235, 235, 235, 235, 235, 235, 235, 235, 128, 128, 128, 128]
        );
        bgra_to_nv12(&solid(2, 2, [0, 0, 0, 0]), 8, 2, 2, &mut out);
        assert_eq!(out, [16, 16, 16, 16, 128, 128]);
        // Pure red (BGRA order): Y about 63, U about 102, V about 240.
        bgra_to_nv12(&solid(2, 2, [0, 0, 255, 0]), 8, 2, 2, &mut out);
        assert!((out[0] as i32 - 63).abs() <= 1, "{out:?}");
        assert!((out[4] as i32 - 102).abs() <= 1, "{out:?}");
        assert!((out[5] as i32 - 240).abs() <= 1, "{out:?}");
    }

    #[test]
    fn downmix_and_formats() {
        let mono: Vec<u8> = [0.5f32, -0.25]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        assert_eq!(
            to_stereo(&mono, 1, SampleKind::F32),
            [0.5, 0.5, -0.25, -0.25]
        );
        let s16: Vec<u8> = [16384i16, -16384]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        assert_eq!(to_stereo(&s16, 2, SampleKind::I16), [0.5, -0.5]);
        let s24 = [0x00, 0x00, 0x40, 0x00, 0x00, 0xC0];
        assert_eq!(to_stereo(&s24, 2, SampleKind::I24), [0.5, -0.5]);
        // 5.1: centre and rears fold into left/right.
        let six: Vec<u8> = [0.1f32, 0.2, 0.1, 0.9, 0.1, 0.1]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        let st = to_stereo(&six, 6, SampleKind::F32);
        assert!(
            (st[0] - 0.24).abs() < 1e-5 && (st[1] - 0.34).abs() < 1e-5,
            "{st:?}"
        );
        assert_eq!(to_i16(&[1.0, -1.0, 0.0]), [32767, -32767, 0]);
    }

    #[test]
    fn resampler_keeps_rate_and_shape() {
        let mut r = Resampler::new(96_000, 48_000);
        let mut total = 0;
        for block in 0..10 {
            // A ramp, so the output should be a ramp too.
            let input: Vec<f32> = (0..960)
                .flat_map(|i| {
                    let v = (block * 960 + i) as f32;
                    [v, -v]
                })
                .collect();
            let out = r.process(&input);
            for pair in out.chunks(4).filter(|c| c.len() == 4) {
                assert!((pair[2] - pair[0] - 2.0).abs() < 1e-3, "{pair:?}");
            }
            total += out.len() / 2;
        }
        assert!((total as i32 - 4800).abs() <= 1, "{total}");
    }

    #[test]
    fn bitrate_is_sane() {
        assert_eq!(video_bitrate(16, 16, 1), 1_000_000);
        assert_eq!(video_bitrate(1920, 1080, 30), 6_220_800);
        assert_eq!(video_bitrate(7680, 4320, 60), 40_000_000);
    }

    pub(super) const TONE_HZ: f64 = 1234.0;

    // ---- MP4 box reading for the recording tests --------------------------

    /// Finds the first box of `kind` among the boxes in `data`.
    fn find_box<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
        let mut i = 0;
        while i + 8 <= data.len() {
            let size = u32::from_be_bytes(data[i..i + 4].try_into().ok()?) as usize;
            let (size, head) = match size {
                1 => (
                    u64::from_be_bytes(data[i + 8..i + 16].try_into().ok()?) as usize,
                    16,
                ),
                0 => (data.len() - i, 8),
                s => (s, 8),
            };
            if size < head || i + size > data.len() {
                return None;
            }
            if &data[i + 4..i + 8] == kind {
                return Some(&data[i + head..i + size]);
            }
            i += size;
        }
        None
    }

    fn count_boxes(data: &[u8], kind: &[u8; 4]) -> usize {
        let mut n = 0;
        let mut rest = data;
        while let Some(b) = find_box(rest, kind) {
            n += 1;
            let end = b.as_ptr() as usize + b.len() - rest.as_ptr() as usize;
            rest = &rest[end..];
        }
        n
    }

    /// (has ftyp, duration in seconds, track count) of an MP4 file.
    fn probe_mp4(bytes: &[u8]) -> (bool, f64, usize) {
        let ftyp = bytes.len() > 8 && &bytes[4..8] == b"ftyp";
        let moov = find_box(bytes, b"moov").expect("no moov box");
        let mvhd = find_box(moov, b"mvhd").expect("no mvhd box");
        let (scale, dur) = if mvhd[0] == 1 {
            (
                u32::from_be_bytes(mvhd[20..24].try_into().unwrap()) as f64,
                u64::from_be_bytes(mvhd[24..32].try_into().unwrap()) as f64,
            )
        } else {
            (
                u32::from_be_bytes(mvhd[12..16].try_into().unwrap()) as f64,
                u32::from_be_bytes(mvhd[16..20].try_into().unwrap()) as f64,
            )
        };
        (ftyp, dur / scale, count_boxes(moov, b"trak"))
    }

    // ---- real recordings (Windows, needs a desktop) ------------------------

    #[cfg(windows)]
    fn test_dir() -> PathBuf {
        let d = std::env::temp_dir().join("snapbun-record-test");
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(windows)]
    fn record(kind: Kind, opts: Options, name: &str, secs: f64) -> PathBuf {
        let out = test_dir().join(name);
        let _ = std::fs::remove_file(&out);
        let area = Area {
            x: 0,
            y: 0,
            w: 320,
            h: 200,
        };
        let t = Instant::now();
        let rec = Recorder::start(kind, area, opts, out.clone()).expect("start");
        eprintln!("{name}: start took {:?}", t.elapsed());
        assert!(rec.is_running());
        std::thread::sleep(Duration::from_secs_f64(secs));
        let el = rec.elapsed();
        let t = Instant::now();
        let path = rec.stop().expect("stop");
        eprintln!("{name}: recorded {el:?}, stop took {:?}", t.elapsed());
        assert_eq!(path, out);
        let len = std::fs::metadata(&path).unwrap().len();
        eprintln!("{name}: {len} bytes at {}", path.display());
        assert!(len > 1000, "file too small: {len}");
        path
    }

    #[cfg(windows)]
    fn check_mp4(path: &Path, want_secs: f64, want_tracks: usize) {
        let bytes = std::fs::read(path).unwrap();
        let (ftyp, dur, tracks) = probe_mp4(&bytes);
        eprintln!(
            "{}: ftyp={ftyp} duration={dur:.2}s tracks={tracks}",
            path.display()
        );
        assert!(ftyp, "no ftyp box");
        assert!((dur - want_secs).abs() < 0.5, "duration {dur}");
        assert_eq!(tracks, want_tracks);
        let _mf = imp::testing::mf();
        let d = imp::testing::decode(path, &[]).unwrap();
        eprintln!("decoded {} frames at {}x{}", d.frames, d.width, d.height);
        assert!(
            d.frames as f64 >= want_secs * 10.0,
            "only {} frames",
            d.frames
        );
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "records the screen"]
    fn record_gif() {
        let opts = Options {
            fps: 15,
            ..Default::default()
        };
        let path = record(Kind::Gif, opts, "rec.gif", 2.0);
        let file = std::fs::File::open(&path).unwrap();
        let mut dec = gif::DecodeOptions::new().read_info(file).unwrap();
        assert_eq!((dec.width(), dec.height()), (320, 200));
        let mut n = 0;
        let mut total_cs = 0u32;
        while let Some(f) = dec.read_next_frame().unwrap() {
            n += 1;
            total_cs += f.delay as u32;
        }
        eprintln!("gif: {n} frames, {total_cs} cs");
        assert!(n >= 1);
        assert!((total_cs as i32 - 200).abs() < 40, "{total_cs} cs");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "records the screen"]
    fn record_mp4_at_60fps() {
        let opts = Options {
            fps: 60,
            ..Default::default()
        };
        let path = record(Kind::Mp4, opts, "rec60.mp4", 2.0);
        check_mp4(&path, 2.0, 1);
        let _mf = imp::testing::mf();
        let d = imp::testing::decode(&path, &[]).expect("decode");
        // 2 seconds at 60 fps: allow a few frames of slack at the edges.
        assert!(d.frames >= 110, "only {} frames at 60 fps", d.frames);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "records the screen"]
    fn record_mp4() {
        let opts = Options {
            fps: 30,
            ..Default::default()
        };
        let path = record(Kind::Mp4, opts, "rec.mp4", 2.0);
        check_mp4(&path, 2.0, 1);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "records the screen and sound"]
    fn record_mp4_audio() {
        let opts = Options {
            fps: 30,
            audio: true,
            max_seconds: 0,
        };
        let path = record(Kind::Mp4, opts, "rec-audio.mp4", 2.0);
        // Two tracks when there's an output device; one if the machine has none.
        let bytes = std::fs::read(&path).unwrap();
        let tracks = probe_mp4(&bytes).2;
        check_mp4(&path, 2.0, tracks);
        assert!(tracks >= 1);
        eprintln!("audio tracks: {}", tracks - 1);
    }

    /// Full-HD area for 3 s, to see whether frames get dropped. Run with
    /// `--release` for numbers that mean something.
    #[cfg(windows)]
    #[test]
    #[ignore = "records the screen"]
    fn record_full_hd() {
        let area = Area {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        };
        for kind in [Kind::Mp4, Kind::Gif] {
            let out = test_dir().join(format!("fullhd.{}", kind.extension()));
            let opts = Options {
                fps: kind.default_fps(),
                audio: kind == Kind::Mp4,
                max_seconds: 0,
            };
            let rec = Recorder::start(kind, area, opts, out).unwrap();
            std::thread::sleep(Duration::from_secs(3));
            let t = Instant::now();
            let path = rec.stop().unwrap();
            let len = std::fs::metadata(&path).unwrap().len();
            eprintln!("{kind:?}: stop took {:?}, {len} bytes", t.elapsed());
            if kind == Kind::Mp4 {
                let _mf = imp::testing::mf();
                let d = imp::testing::decode(&path, &[]).unwrap();
                eprintln!("  {} frames (90 wanted)", d.frames);
            } else {
                let file = std::fs::File::open(&path).unwrap();
                let mut dec = gif::DecodeOptions::new().read_info(file).unwrap();
                let mut n = 0;
                while dec.read_next_frame().unwrap().is_some() {
                    n += 1;
                }
                eprintln!("  {n} distinct frames written");
            }
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "records the screen"]
    fn record_stops_at_limit() {
        let out = test_dir().join("limit.mp4");
        let opts = Options {
            fps: 20,
            audio: false,
            max_seconds: 1,
        };
        let area = Area {
            x: 0,
            y: 0,
            w: 101, // odd on purpose: gets cropped to 100
            h: 63,
        };
        let rec = Recorder::start(Kind::Mp4, area, opts, out).unwrap();
        std::thread::sleep(Duration::from_millis(2000));
        assert!(!rec.is_running());
        let el = rec.elapsed();
        assert!(el < Duration::from_millis(1300), "{el:?}");
        let path = rec.stop().unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let (_, dur, _) = probe_mp4(&bytes);
        assert!((dur - 1.0).abs() < 0.3, "duration {dur}");
        let _mf = imp::testing::mf();
        let d = imp::testing::decode(&path, &[]).unwrap();
        assert_eq!((d.width & !15, d.height & !15), (96, 48)); // 100x62, maybe padded
    }

    /// Feeds known frames through the encoder and decodes them again, to
    /// catch flipped images or swapped colours.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs Media Foundation"]
    fn mp4_keeps_orientation_and_colour() {
        let (w, h) = (320usize, 200usize);
        // Top half: white left, black right. Bottom half: red.
        let mut f = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let px = if y < h / 2 {
                    if x < w / 2 {
                        [255, 255, 255, 255]
                    } else {
                        [0, 0, 0, 255]
                    }
                } else {
                    [0, 0, 255, 255]
                };
                f[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&px);
            }
        }
        let frames = vec![f; 30];
        let path = test_dir().join("pattern.mp4");
        let _mf = imp::testing::mf();
        imp::testing::encode_frames(&path, w as u32, h as u32, 30, &frames, false).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let (ftyp, dur, tracks) = probe_mp4(&bytes);
        assert!(ftyp && tracks == 1 && (dur - 1.0).abs() < 0.1, "{dur}");
        let d = imp::testing::decode(&path, &[(40, 40), (280, 40), (160, 160)]).unwrap();
        eprintln!("luma {:?} chroma {:?}", d.luma, d.chroma);
        assert_eq!(d.frames, 30);
        assert!(d.luma[0] > 220, "top-left should be white");
        assert!(d.luma[1] < 30, "top-right should be black");
        let (u, v) = d.chroma[2];
        assert!(v > 220 && u < 120, "bottom should be red, got u={u} v={v}");
    }

    /// Whole-desktop sizes, including this machine's two stacked 1440p screens.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs Media Foundation"]
    fn mp4_large_areas() {
        let _mf = imp::testing::mf();
        let mut failed = Vec::new();
        for (w, h) in [
            (1920u32, 1080u32),
            (2560, 1440),
            (3840, 2160),
            (2560, 2880),
            (5120, 1440),
        ] {
            let frames = vec![vec![128u8; (w * h * 4) as usize]; 3];
            for software in [false, true] {
                let path = test_dir().join(format!("large-{w}x{h}-{software}.mp4"));
                let r = imp::testing::encode_frames(&path, w, h, 30, &frames, software);
                eprintln!(
                    "{w}x{h} software={software}: {:?}",
                    r.as_ref().map_err(|e| format!("{e:#}"))
                );
                if r.is_err() {
                    failed.push((w, h, software));
                }
            }
        }
        assert!(failed.is_empty(), "{failed:?}");
    }

    /// Plays a tone into the default output partway through an MP4 recording
    /// and checks that it lands at the right moment in the sound track.
    #[cfg(windows)]
    #[test]
    #[ignore = "records the screen and plays a quiet tone"]
    fn mp4_audio_lines_up() {
        let out = test_dir().join("tone.mp4");
        let opts = Options {
            fps: 30,
            audio: true,
            max_seconds: 0,
        };
        let area = Area {
            x: 0,
            y: 0,
            w: 320,
            h: 200,
        };
        let rec = std::sync::Arc::new(Recorder::start(Kind::Mp4, area, opts, out).unwrap());
        std::thread::sleep(Duration::from_millis(800));
        let r2 = rec.clone();
        let mut at = Duration::ZERO;
        let played = imp::testing::play_tone(0.5, || at = r2.elapsed()).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        drop(r2);
        let rec = std::sync::Arc::try_unwrap(rec).ok().unwrap();
        let path = rec.stop().unwrap();
        if !played {
            eprintln!("no float output device; skipping the timing check");
            return;
        }
        let _mf = imp::testing::mf();
        let (rate, ch, first, pcm) = imp::testing::decode_audio(&path).unwrap();
        let frames = pcm.len() / ch as usize;
        // Other sound may be playing, so look for the tone's frequency
        // (Goertzel over 50 ms windows, 10 ms apart, left channel) rather
        // than for any loud sample.
        let (win, hop) = (rate as usize / 20, rate as usize / 100);
        let left: Vec<f64> = pcm
            .iter()
            .step_by(ch as usize)
            .map(|&s| s as f64 / 32768.0)
            .collect();
        let k = 2.0 * (TONE_HZ * std::f64::consts::TAU / rate as f64).cos();
        let power: Vec<f64> = (0..left.len().saturating_sub(win))
            .step_by(hop)
            .map(|start| {
                let (mut s1, mut s2) = (0.0, 0.0);
                for &x in &left[start..start + win] {
                    let s = x + k * s1 - s2;
                    s2 = s1;
                    s1 = s;
                }
                (s1 * s1 + s2 * s2 - k * s1 * s2).sqrt() / win as f64
            })
            .collect();
        // Tone level from windows well inside the tone; the onset is where
        // a window is half full of it, i.e. half a window before its centre.
        let hop_at = |secs: f64| ((secs - first) * 100.0).max(0.0) as usize;
        let t0 = at.as_secs_f64();
        let mut inside: Vec<f64> =
            power[hop_at(t0 + 0.1)..hop_at(t0 + 0.35).min(power.len())].to_vec();
        inside.sort_by(f64::total_cmp);
        let level = inside.get(inside.len() / 2).copied().unwrap_or(0.0);
        let from = hop_at(t0 - 0.2);
        let onset = power
            .iter()
            .enumerate()
            .skip(from)
            .find(|&(_, &p)| p > level * 0.5)
            .map(|(i, _)| i * hop + win / 2);
        let peak = pcm.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        eprintln!(
            "rate {rate} ch {ch} first {first:.3}s length {:.3}s peak {peak} level {level:.4}, tone started at {at:?}, heard at {:?}",
            frames as f64 / rate as f64,
            onset.map(|i| first + i as f64 / rate as f64)
        );
        assert!(level > 0.005, "tone not in the recording");
        let heard = first + onset.expect("tone not in the recording") as f64 / rate as f64;
        let lag = heard - t0;
        assert!((-0.04..0.1).contains(&lag), "sound is off by {lag:.3}s");
        let len = frames as f64 / rate as f64;
        let (_, dur, tracks) = probe_mp4(&std::fs::read(&path).unwrap());
        assert_eq!(tracks, 2);
        eprintln!("file duration {dur:.3}s");
        assert!((len - dur).abs() < 0.2, "audio {len:.3}s vs file {dur:.3}s");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "needs Media Foundation"]
    fn check_reports_support() {
        assert_eq!(check(Kind::Gif, false), Ok(()));
        assert_eq!(check(Kind::Mp4, true), Ok(()));
    }
}
