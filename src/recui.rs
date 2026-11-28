//! The small "recording" pill: a red dot, the time and a Stop button while a
//! GIF or video records, then "Saved, click to open" for a few seconds. It is
//! hidden from screen capture on Windows, so it never shows up in the result.

use crate::brand;
use crate::font::Font;
use crate::overlay::{RecKind, rrect};
use crate::record::{Area, Kind, Options, Recorder};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes, WindowLevel};

enum State {
    Recording(Recorder),
    Saving(mpsc::Receiver<Result<PathBuf, String>>),
    Saved(PathBuf, Instant),
    Failed(String, Instant),
}

pub struct RecUi {
    pub window: Rc<Window>,
    _context: softbuffer::Context<Rc<Window>>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    pub kind: RecKind,
    state: State,
    started: Instant,
    font: Font,
    frame: Pixmap,
    stop_rect: Option<Rect>,
    mouse: (f32, f32),
    shown: bool,
}

/// Where recordings go: <screenshots folder>/Recordings.
pub fn out_path(cfg: &crate::config::Config, kind: RecKind) -> PathBuf {
    let dir = cfg.save_folder().join("Recordings");
    let _ = std::fs::create_dir_all(&dir);
    let ext = if kind == RecKind::Gif { "gif" } else { "mp4" };
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S");
    let mut p = dir.join(format!("{}_{stamp}.{ext}", brand::FILE_PREFIX));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{}_{stamp}_{n}.{ext}", brand::FILE_PREFIX));
        n += 1;
    }
    p
}

impl RecUi {
    /// Starts recording `area` (screen pixels) and shows the pill next to it.
    pub fn start(
        el: &ActiveEventLoop,
        cfg: &crate::config::Config,
        kind: RecKind,
        area: Area,
    ) -> Result<RecUi, String> {
        let (k, opts) = match kind {
            RecKind::Gif => (
                Kind::Gif,
                Options {
                    fps: cfg.record.gif_fps,
                    audio: false,
                    max_seconds: cfg.record.gif_max_seconds,
                },
            ),
            RecKind::Video => (
                Kind::Mp4,
                Options {
                    fps: cfg.record.video_fps,
                    audio: cfg.record.audio,
                    max_seconds: 0,
                },
            ),
        };
        crate::record::check(k, opts.audio)?;
        let pill_at = (area.x, area.y, area.w, area.h);
        let rec =
            Recorder::start(k, area, opts, out_path(cfg, kind)).map_err(|e| format!("{e:#}"))?;

        let attrs = WindowAttributes::default()
            .with_title(format!("{} recording", brand::NAME))
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_inner_size(LogicalSize::new(230.0, 44.0));
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs.with_skip_taskbar(true)
        };
        let window = Rc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        crate::platform::no_window_transitions(&window);
        crate::platform::exclude_from_capture(&window);
        // Just below the area, or above it, or inside its top edge when there's no room.
        let size = window.inner_size();
        let (x, y, w, h) = pill_at;
        let px = x + (w as i32 - size.width as i32) / 2;
        let below = y + h as i32 + 10;
        let above = y - size.height as i32 - 10;
        let monitor_bottom = window
            .current_monitor()
            .map(|m| m.position().y + m.size().height as i32)
            .unwrap_or(i32::MAX);
        let py = if below + (size.height as i32) < monitor_bottom {
            below
        } else if above > 0 {
            above
        } else {
            y + 10
        };
        window.set_outer_position(PhysicalPosition::new(px, py));
        let context = softbuffer::Context::new(window.clone()).map_err(|e| e.to_string())?;
        let surface =
            softbuffer::Surface::new(&context, window.clone()).map_err(|e| e.to_string())?;
        let mut ui = RecUi {
            frame: Pixmap::new(size.width.max(1), size.height.max(1)).expect("pill"),
            window,
            _context: context,
            surface,
            kind,
            state: State::Recording(rec),
            started: Instant::now(),
            font: Font::load(None),
            stop_rect: None,
            mouse: (-1.0, -1.0),
            shown: false,
        };
        ui.paint();
        Ok(ui)
    }

    pub fn is_recording(&self) -> bool {
        matches!(self.state, State::Recording(_))
    }

    /// Stops and encodes on a helper thread; the pill shows "Saving..." meanwhile.
    pub fn stop(&mut self) {
        let old = std::mem::replace(
            &mut self.state,
            State::Failed(String::new(), Instant::now()),
        );
        if let State::Recording(rec) = old {
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(rec.stop().map_err(|e| format!("{e:#}")));
            });
            self.state = State::Saving(rx);
        } else {
            self.state = old;
        }
        self.window.request_redraw();
    }

    /// Called regularly: notices when saving finished or a GIF hit its limit.
    /// Returns the saved file once, so the app can put it on the clipboard.
    pub fn tick(&mut self) -> Option<PathBuf> {
        let mut saved = None;
        match &self.state {
            State::Recording(r) if !r.is_running() => self.stop(),
            State::Saving(rx) => {
                if let Ok(res) = rx.try_recv() {
                    self.state = match res {
                        Ok(p) => {
                            saved = Some(p.clone());
                            State::Saved(p, Instant::now())
                        }
                        Err(e) => State::Failed(e, Instant::now()),
                    };
                    self.window.request_redraw();
                }
            }
            _ => {}
        }
        saved
    }

    /// The pill has said what it had to say and can go.
    pub fn done(&self) -> bool {
        match &self.state {
            State::Saved(_, t) => t.elapsed() > Duration::from_secs(6),
            State::Failed(_, t) => t.elapsed() > Duration::from_secs(8),
            _ => false,
        }
    }

    pub fn mouse_move(&mut self, p: (f32, f32)) {
        self.mouse = p;
    }

    /// Click: Stop while recording, open the file once it's saved.
    pub fn click(&mut self) {
        match &self.state {
            State::Recording(_) => {
                if self.stop_rect.is_some_and(|r| inside(&r, self.mouse)) {
                    self.stop();
                }
            }
            State::Saved(p, _) => {
                crate::output::reveal(p);
                self.state = State::Saved(p.clone(), Instant::now() - Duration::from_secs(10));
            }
            _ => {}
        }
    }

    pub fn paint(&mut self) {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if self.frame.width() != size.width || self.frame.height() != size.height {
            self.frame = Pixmap::new(size.width, size.height).expect("pill");
        }
        let u = self.window.scale_factor() as f32;
        let (fw, fh) = (size.width as f32, size.height as f32);
        self.frame
            .fill(tiny_skia::Color::from_rgba8(28, 26, 34, 255));
        let white = [236, 232, 240, 255];
        let muted = [160, 154, 170, 255];
        let mut paint = Paint::default();
        paint.anti_alias = true;
        self.stop_rect = None;
        let what = if self.kind == RecKind::Gif {
            "GIF"
        } else {
            "Video"
        };
        match &self.state {
            State::Recording(_) => {
                paint.set_color_rgba8(235, 64, 82, 255);
                if let Some(c) = PathBuilder::from_circle(18.0 * u, fh / 2.0, 6.0 * u) {
                    self.frame.fill_path(
                        &c,
                        &paint,
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
                let s = self.started.elapsed().as_secs();
                let t = format!("{what}   {}:{:02}", s / 60, s % 60);
                self.font.draw(
                    &mut self.frame,
                    &t,
                    34.0 * u,
                    fh / 2.0 - 9.0 * u,
                    14.0 * u,
                    white,
                );
                let r =
                    Rect::from_xywh(fw - 78.0 * u, 8.0 * u, 70.0 * u, fh - 16.0 * u).expect("stop");
                let hov = inside(&r, self.mouse);
                paint.set_color_rgba8(255, 255, 255, if hov { 40 } else { 22 });
                if let Some(p) = rrect(r, 6.0 * u) {
                    self.frame.fill_path(
                        &p,
                        &paint,
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
                paint.set_color_rgba8(235, 64, 82, 255);
                if let Some(sq) =
                    Rect::from_xywh(r.left() + 12.0 * u, fh / 2.0 - 5.0 * u, 10.0 * u, 10.0 * u)
                {
                    self.frame
                        .fill_rect(sq, &paint, Transform::identity(), None);
                }
                self.font.draw(
                    &mut self.frame,
                    "Stop",
                    r.left() + 28.0 * u,
                    fh / 2.0 - 9.0 * u,
                    13.0 * u,
                    white,
                );
                self.stop_rect = Some(r);
            }
            State::Saving(_) => {
                self.font.draw(
                    &mut self.frame,
                    &format!("Saving {what}..."),
                    16.0 * u,
                    fh / 2.0 - 9.0 * u,
                    14.0 * u,
                    white,
                );
            }
            State::Saved(..) => {
                self.font.draw(
                    &mut self.frame,
                    "Saved and copied",
                    16.0 * u,
                    fh / 2.0 - 16.0 * u,
                    13.0 * u,
                    white,
                );
                self.font.draw(
                    &mut self.frame,
                    "Click to show it",
                    16.0 * u,
                    fh / 2.0 + 1.0 * u,
                    11.0 * u,
                    muted,
                );
            }
            State::Failed(e, _) => {
                let msg = if e.is_empty() {
                    "Recording failed".to_string()
                } else {
                    format!("Failed: {e}")
                };
                self.font.draw(
                    &mut self.frame,
                    &msg,
                    12.0 * u,
                    fh / 2.0 - 9.0 * u,
                    12.0 * u,
                    white,
                );
            }
        }
        if let Ok(()) = self.surface.resize(w, h)
            && let Ok(mut buf) = self.surface.buffer_mut()
        {
            for (d, s) in buf.iter_mut().zip(self.frame.pixels()) {
                *d = (s.red() as u32) << 16 | (s.green() as u32) << 8 | s.blue() as u32;
            }
            let _ = buf.present();
        }
        if !self.shown {
            self.shown = true;
            self.window.set_visible(true);
        }
    }
}

fn inside(r: &Rect, p: (f32, f32)) -> bool {
    p.0 >= r.left() && p.0 < r.right() && p.1 >= r.top() && p.1 < r.bottom()
}
