//! The settings window, laid out like Windows 11 Settings: pages on the
//! left, cards with a title, a short explanation and a control on the right.
//! Drawn with the same small renderer as the overlay, so it costs a few
//! hundred kilobytes and looks the same on Linux. Changes apply right away.

use crate::brand;
use crate::color::Rgb;
use crate::config::Config;
use crate::font::Font;
use crate::overlay::rrect;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};
use winit::keyboard::{Key, ModifiersState, NamedKey, PhysicalKey};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    General,
    Hotkeys,
    Screenshot,
    Recording,
    Saving,
    History,
    Picker,
    About,
}

impl Page {
    const ALL: [Page; 8] = [
        Page::General,
        Page::Hotkeys,
        Page::Screenshot,
        Page::Recording,
        Page::Saving,
        Page::History,
        Page::Picker,
        Page::About,
    ];
    fn title(self) -> &'static str {
        match self {
            Page::General => "General",
            Page::Hotkeys => "Hotkeys",
            Page::Screenshot => "Screenshot",
            Page::Recording => "Recording",
            Page::Saving => "Saving",
            Page::History => "Clipboard history",
            Page::Picker => "Colour picker",
            Page::About => "About",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hk {
    Capture,
    Pick,
    Full,
    Quick,
    Gif,
    Video,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Tg {
    Autostart,
    Animations,
    ShowSize,
    SaveOnCopy,
    CopyOnSave,
    HistoryOn,
    UpperHex,
    Audio,
    AutoCheck,
    AutoInstall,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Sl {
    Dim,
    Blur,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Sg {
    Enter,
    ClickFmt,
    RightFmt,
    VideoFps,
    GifFps,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum St {
    HistItems,
    HistMb,
    Picked,
    GifLimit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Bt {
    ChangeFolder,
    OpenFolder,
    OpenHistory,
    ClearHistory,
    ClearPicked,
    OpenFile,
    OpenData,
    ResetAll,
    FreePrintScreen,
    CheckUpdates,
    InstallUpdate,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ctl {
    Nav(Page),
    Toggle(Tg),
    Slider(Sl),
    Hotkey(Hk),
    Seg(Sg, usize),
    Step(St, i32),
    Accent(usize),
    DimColor(usize),
    Btn(Bt),
}

/// What the app should do after an input event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Out {
    Nothing,
    /// Settings changed: save them. `hotkeys` means re-register too.
    Changed {
        hotkeys: bool,
    },
    /// Clear the colour picker history (it lives in the store, which the app owns).
    ClearPicked,
    /// Look for a new version now.
    CheckUpdates,
    /// Download and install the new version that was found.
    InstallUpdate,
}

const DIMS: [&str; 6] = [
    "#000000", "#1b1029", "#0b1d3a", "#0f2a1c", "#3a1020", "#ffffff",
];

const ACCENTS: [&str; 8] = [
    "#ff6f91", "#e94560", "#ff9f43", "#f6c90e", "#2ecc71", "#00a8e8", "#7c5cff", "#c0703a",
];

struct Theme {
    bg: [u8; 4],
    nav_sel: [u8; 4],
    card: [u8; 4],
    card_hover: [u8; 4],
    stroke: [u8; 4],
    text: [u8; 4],
    muted: [u8; 4],
    control: [u8; 4],
    control_hover: [u8; 4],
    danger: [u8; 4],
}

impl Theme {
    fn new(dark: bool) -> Theme {
        if dark {
            Theme {
                bg: [32, 32, 32, 255],
                nav_sel: [255, 255, 255, 15],
                card: [43, 43, 43, 255],
                card_hover: [50, 50, 50, 255],
                stroke: [29, 29, 29, 255],
                text: [255, 255, 255, 255],
                muted: [200, 200, 200, 255],
                control: [55, 55, 55, 255],
                control_hover: [62, 62, 62, 255],
                danger: [255, 153, 164, 255],
            }
        } else {
            Theme {
                bg: [243, 243, 243, 255],
                nav_sel: [0, 0, 0, 12],
                card: [251, 251, 251, 255],
                card_hover: [246, 246, 246, 255],
                stroke: [229, 229, 229, 255],
                text: [27, 27, 27, 255],
                muted: [96, 96, 96, 255],
                control: [254, 254, 254, 255],
                control_hover: [249, 249, 249, 255],
                danger: [196, 43, 28, 255],
            }
        }
    }
}

pub struct Settings {
    pub cfg: Config,
    page: Page,
    scroll: f32,
    content_h: f32,
    hits: Vec<(Rect, Ctl)>,
    /// Slider tracks from the last frame, for dragging.
    tracks: HashMap<Sl, Rect>,
    hover: Option<Ctl>,
    mouse: (f32, f32),
    mods: ModifiersState,
    dragging: Option<Sl>,
    /// Hotkey field waiting for a key combination.
    pub capturing: Option<Hk>,
    /// Messages under hotkey fields (e.g. "taken by Lightshot").
    pub hotkey_notes: HashMap<Hk, String>,
    /// Update status line, set by the app ("You have the latest version", ...).
    pub update_status: String,
    /// A newer version was found and can be installed from here.
    pub update_ready: bool,
    flips: HashMap<Tg, Instant>,
    armed: Option<(Bt, Instant)>,
    note: Option<(String, Instant)>,
    autostart: bool,
    theme: Theme,
    dark: bool,
    font: Font,
    bold: Font,
    ui: f32,
    pub frame: Pixmap,
    dirty: bool,
}

fn fill(pm: &mut Pixmap, r: Rect, radius: f32, c: [u8; 4]) {
    if let Some(p) = rrect(r, radius) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn outline(pm: &mut Pixmap, r: Rect, radius: f32, w: f32, c: [u8; 4]) {
    if let Some(p) = rrect(r, radius) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
        paint.anti_alias = true;
        let s = Stroke {
            width: w,
            ..Stroke::default()
        };
        pm.stroke_path(&p, &paint, &s, Transform::identity(), None);
    }
}

fn circle(pm: &mut Pixmap, x: f32, y: f32, r: f32, c: [u8; 4]) {
    if let Some(p) = PathBuilder::from_circle(x, y, r) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn contains(r: &Rect, p: (f32, f32)) -> bool {
    p.0 >= r.left() && p.0 < r.right() && p.1 >= r.top() && p.1 < r.bottom()
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// "Ctrl+Shift+PrintScreen" -> "Ctrl + Shift + Print Screen".
pub fn pretty_hotkey(s: &str) -> String {
    if s.trim().is_empty() {
        return "None".into();
    }
    s.split('+')
        .map(|p| match p.trim() {
            "PrintScreen" => "Print Screen".to_string(),
            "Control" => "Ctrl".to_string(),
            other => other.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

/// Turns a key press into a hotkey string that global-hotkey understands.
/// Returns None for modifier-only presses.
pub fn hotkey_from(physical: &PhysicalKey, mods: ModifiersState) -> Option<String> {
    let PhysicalKey::Code(code) = physical else {
        return None;
    };
    let name = format!("{code:?}");
    if name.contains("Shift")
        || name.contains("Control")
        || name.contains("Alt")
        || name.contains("Super")
        || name.contains("Meta")
    {
        return None;
    }
    let key = if let Some(l) = name.strip_prefix("Key").filter(|l| l.len() == 1) {
        l.to_string()
    } else if let Some(d) = name.strip_prefix("Digit") {
        d.to_string()
    } else {
        name
    };
    let mut parts = Vec::new();
    if mods.control_key() {
        parts.push("Ctrl".to_string());
    }
    if mods.alt_key() {
        parts.push("Alt".to_string());
    }
    if mods.shift_key() {
        parts.push("Shift".to_string());
    }
    if mods.super_key() {
        parts.push("Super".to_string());
    }
    parts.push(key);
    Some(parts.join("+"))
}

pub fn bold_font() -> Font {
    #[cfg(windows)]
    {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        let p = std::path::Path::new(&windir)
            .join("Fonts")
            .join("seguisb.ttf");
        Font::load(Some(&p.to_string_lossy()))
    }
    #[cfg(not(windows))]
    {
        let path = std::process::Command::new("fc-match")
            .args(["-f", "%{file}", "sans-serif:style=Bold"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        Font::load(Some(&path))
    }
}

impl Settings {
    pub fn new(cfg: Config, w: u32, h: u32, ui: f32) -> Settings {
        let dark = crate::platform::prefers_dark();
        Settings {
            cfg,
            page: Page::General,
            scroll: 0.0,
            content_h: 0.0,
            hits: vec![],
            tracks: HashMap::new(),
            hover: None,
            mouse: (-1.0, -1.0),
            mods: ModifiersState::empty(),
            dragging: None,
            capturing: None,
            hotkey_notes: HashMap::new(),
            update_status: format!("You have version {}.", env!("CARGO_PKG_VERSION")),
            update_ready: false,
            flips: HashMap::new(),
            armed: None,
            note: None,
            autostart: crate::platform::autostart_enabled(),
            theme: Theme::new(dark),
            dark,
            font: Font::load(None),
            bold: bold_font(),
            ui: ui.max(1.0),
            frame: Pixmap::new(w.max(1), h.max(1)).expect("settings frame"),
            dirty: true,
        }
    }

    pub fn dark(&self) -> bool {
        self.dark
    }

    pub fn resize(&mut self, w: u32, h: u32, ui: f32) {
        if w == 0 || h == 0 {
            return;
        }
        if w != self.frame.width() || h != self.frame.height() {
            self.frame = Pixmap::new(w, h).expect("settings frame");
        }
        self.ui = ui.max(1.0);
        self.dirty = true;
    }

    /// Every page, for the preview renderer.
    pub fn pages() -> [Page; 8] {
        Page::ALL
    }

    pub fn show_page(&mut self, p: Page) {
        self.page = p;
        self.scroll = 0.0;
        self.dirty = true;
    }

    /// Something is moving (a switch flipping), so keep drawing frames.
    pub fn animating(&self) -> bool {
        let quick = |t: &Instant| t.elapsed() < Duration::from_millis(160);
        self.flips.values().any(quick)
            || self
                .note
                .as_ref()
                .is_some_and(|(_, t)| t.elapsed() < Duration::from_millis(3200))
    }

    pub fn needs_redraw(&mut self) -> bool {
        std::mem::take(&mut self.dirty) || self.animating()
    }

    fn flash(&mut self, msg: impl Into<String>) {
        self.note = Some((msg.into(), Instant::now()));
        self.dirty = true;
    }

    // ---------- input ----------

    pub fn modifiers(&mut self, m: ModifiersState) {
        self.mods = m;
    }

    pub fn mouse_move(&mut self, p: (f32, f32)) -> Out {
        self.mouse = p;
        if let Some(sl) = self.dragging {
            return self.slide(sl, p.0);
        }
        let h = self.hit(p);
        if h != self.hover {
            self.hover = h;
            self.dirty = true;
        }
        Out::Nothing
    }

    pub fn cursor(&self) -> winit::window::CursorIcon {
        match self.hover {
            Some(_) => winit::window::CursorIcon::Pointer,
            None => winit::window::CursorIcon::Default,
        }
    }

    fn hit(&self, p: (f32, f32)) -> Option<Ctl> {
        self.hits
            .iter()
            .rev()
            .find(|(r, _)| contains(r, p))
            .map(|(_, c)| *c)
    }

    pub fn scroll(&mut self, lines: f32) {
        let view = self.frame.height() as f32 - self.header_h();
        let max = (self.content_h - view).max(0.0);
        self.scroll = (self.scroll - lines * 48.0 * self.ui).clamp(0.0, max);
        self.dirty = true;
    }

    pub fn mouse_up(&mut self) {
        self.dragging = None;
    }

    pub fn mouse_down(&mut self) -> Out {
        let p = self.mouse;
        // Clicking anywhere else stops waiting for a hotkey.
        let was_capturing = self.capturing.take().is_some();
        self.dirty = true;
        let Some(ctl) = self.hit(p) else {
            return Out::Nothing;
        };
        match ctl {
            Ctl::Nav(page) => self.show_page(page),
            Ctl::Toggle(t) => return self.toggle(t),
            Ctl::Slider(s) => {
                self.dragging = Some(s);
                return self.slide(s, p.0);
            }
            Ctl::Hotkey(h) => {
                if !was_capturing {
                    self.capturing = Some(h);
                    self.hotkey_notes.remove(&h);
                }
            }
            Ctl::Seg(s, i) => return self.segment(s, i),
            Ctl::Step(s, d) => return self.step(s, d),
            Ctl::DimColor(i) => {
                self.cfg.look.dim_color = DIMS[i].to_string();
                return Out::Changed { hotkeys: false };
            }
            Ctl::Accent(i) => {
                self.cfg.look.accent = ACCENTS[i].to_string();
                return Out::Changed { hotkeys: false };
            }
            Ctl::Btn(b) => return self.button(b),
        }
        Out::Nothing
    }

    /// Keys while a hotkey field is waiting. Returns Changed when one was set.
    pub fn key(&mut self, physical: &PhysicalKey, logical: &Key, pressed: bool) -> Out {
        let Some(field) = self.capturing else {
            return Out::Nothing;
        };
        // Windows only reports Print Screen when it's released.
        let is_print = matches!(logical, Key::Named(NamedKey::PrintScreen));
        if !pressed && !is_print {
            return Out::Nothing;
        }
        self.dirty = true;
        match logical {
            Key::Named(NamedKey::Escape) if self.mods.is_empty() => {
                self.capturing = None;
                return Out::Nothing;
            }
            Key::Named(NamedKey::Backspace) | Key::Named(NamedKey::Delete)
                if self.mods.is_empty() =>
            {
                self.capturing = None;
                self.set_hotkey(field, String::new());
                return Out::Changed { hotkeys: true };
            }
            _ => {}
        }
        let Some(combo) = hotkey_from(physical, self.mods) else {
            return Out::Nothing;
        };
        if combo.parse::<global_hotkey::hotkey::HotKey>().is_err() {
            self.hotkey_notes
                .insert(field, "That key can't be used as a hotkey.".into());
            self.capturing = None;
            return Out::Nothing;
        }
        self.capturing = None;
        self.set_hotkey(field, combo);
        Out::Changed { hotkeys: true }
    }

    fn set_hotkey(&mut self, f: Hk, v: String) {
        match f {
            Hk::Capture => self.cfg.hotkeys.capture = v,
            Hk::Pick => self.cfg.hotkeys.pick_color = v,
            Hk::Full => self.cfg.hotkeys.full_to_clipboard = v,
            Hk::Quick => self.cfg.hotkeys.quick_capture = v,
            Hk::Gif => self.cfg.hotkeys.record_gif = v,
            Hk::Video => self.cfg.hotkeys.record_video = v,
            Hk::Stop => self.cfg.hotkeys.stop_recording = v,
        }
    }

    fn hotkey_value(&self, f: Hk) -> &str {
        match f {
            Hk::Capture => &self.cfg.hotkeys.capture,
            Hk::Pick => &self.cfg.hotkeys.pick_color,
            Hk::Full => &self.cfg.hotkeys.full_to_clipboard,
            Hk::Quick => &self.cfg.hotkeys.quick_capture,
            Hk::Gif => &self.cfg.hotkeys.record_gif,
            Hk::Video => &self.cfg.hotkeys.record_video,
            Hk::Stop => &self.cfg.hotkeys.stop_recording,
        }
    }

    fn toggle(&mut self, t: Tg) -> Out {
        self.flips.insert(t, Instant::now());
        let c = &mut self.cfg;
        match t {
            Tg::Autostart => {
                let on = !self.autostart;
                match crate::platform::set_autostart(on) {
                    Ok(()) => self.autostart = on,
                    Err(e) => self.flash(format!("Couldn't change that: {e:#}")),
                }
                return Out::Nothing;
            }
            Tg::Animations => c.look.animations = !c.look.animations,
            Tg::ShowSize => c.look.show_size = !c.look.show_size,
            Tg::SaveOnCopy => c.save.save_on_copy = !c.save.save_on_copy,
            Tg::CopyOnSave => c.save.copy_on_save = !c.save.copy_on_save,
            Tg::HistoryOn => c.history.enabled = !c.history.enabled,
            Tg::UpperHex => c.picker.uppercase_hex = !c.picker.uppercase_hex,
            Tg::Audio => c.record.audio = !c.record.audio,
            Tg::AutoCheck => c.updates.auto_check = !c.updates.auto_check,
            Tg::AutoInstall => c.updates.auto_install = !c.updates.auto_install,
        }
        Out::Changed { hotkeys: false }
    }

    fn toggle_value(&self, t: Tg) -> bool {
        let c = &self.cfg;
        match t {
            Tg::Autostart => self.autostart,
            Tg::Animations => c.look.animations,
            Tg::ShowSize => c.look.show_size,
            Tg::SaveOnCopy => c.save.save_on_copy,
            Tg::CopyOnSave => c.save.copy_on_save,
            Tg::HistoryOn => c.history.enabled,
            Tg::UpperHex => c.picker.uppercase_hex,
            Tg::Audio => c.record.audio,
            Tg::AutoCheck => c.updates.auto_check,
            Tg::AutoInstall => c.updates.auto_install,
        }
    }

    fn slide(&mut self, s: Sl, x: f32) -> Out {
        let Some(track) = self.tracks.get(&s).copied() else {
            return Out::Nothing;
        };
        let k = ((x - track.left()) / track.width()).clamp(0.0, 1.0);
        match s {
            Sl::Dim => self.cfg.look.dim = (k * 0.9 * 100.0).round() / 100.0,
            Sl::Blur => self.cfg.look.blur = (k * 40.0).round() as u32,
        }
        self.dirty = true;
        Out::Changed { hotkeys: false }
    }

    fn slider_value(&self, s: Sl) -> (f32, String) {
        match s {
            Sl::Dim => (
                self.cfg.look.dim / 0.9,
                format!("{}%", (self.cfg.look.dim * 100.0).round() as u32),
            ),
            Sl::Blur => (
                self.cfg.look.blur as f32 / 40.0,
                if self.cfg.look.blur == 0 {
                    "Off".into()
                } else {
                    self.cfg.look.blur.to_string()
                },
            ),
        }
    }

    const FORMATS: [&'static str; 3] = ["hex", "rgb", "hsl"];
    const VIDEO_FPS: [u32; 3] = [24, 30, 60];
    const GIF_FPS: [u32; 3] = [10, 15, 30];

    fn segment(&mut self, s: Sg, i: usize) -> Out {
        match s {
            Sg::Enter => self.cfg.save.enter_action = ["copy", "save"][i.min(1)].to_string(),
            Sg::ClickFmt => self.cfg.picker.click_format = Self::FORMATS[i.min(2)].to_string(),
            Sg::RightFmt => {
                self.cfg.picker.right_click_format = Self::FORMATS[i.min(2)].to_string()
            }
            Sg::VideoFps => self.cfg.record.video_fps = Self::VIDEO_FPS[i.min(2)],
            Sg::GifFps => self.cfg.record.gif_fps = Self::GIF_FPS[i.min(2)],
        }
        Out::Changed { hotkeys: false }
    }

    fn segment_selected(&self, s: Sg) -> usize {
        let fmt = |f: &str| Self::FORMATS.iter().position(|x| *x == f).unwrap_or(0);
        match s {
            Sg::Enter => usize::from(self.cfg.save.enter_action == "save"),
            Sg::ClickFmt => fmt(&self.cfg.picker.click_format),
            Sg::RightFmt => fmt(&self.cfg.picker.right_click_format),
            Sg::VideoFps => Self::VIDEO_FPS
                .iter()
                .position(|f| *f == self.cfg.record.video_fps)
                .unwrap_or(1),
            Sg::GifFps => Self::GIF_FPS
                .iter()
                .position(|f| *f == self.cfg.record.gif_fps)
                .unwrap_or(1),
        }
    }

    fn step(&mut self, s: St, d: i32) -> Out {
        let c = &mut self.cfg;
        match s {
            St::HistItems => {
                c.history.max_items = (c.history.max_items as i32 + d * 10).clamp(10, 2000) as usize
            }
            St::HistMb => {
                c.history.max_mb =
                    (c.history.max_mb as i64 + d as i64 * 50).clamp(50, 10_000) as u64
            }
            St::Picked => {
                c.picker.history_size =
                    (c.picker.history_size as i32 + d * 10).clamp(10, 500) as usize
            }
            St::GifLimit => {
                c.record.gif_max_seconds =
                    (c.record.gif_max_seconds as i32 + d * 5).clamp(0, 300) as u32
            }
        }
        Out::Changed { hotkeys: false }
    }

    fn step_value(&self, s: St) -> String {
        match s {
            St::HistItems => format!("{} shots", self.cfg.history.max_items),
            St::HistMb => format!("{} MB", self.cfg.history.max_mb),
            St::Picked => format!("{} colours", self.cfg.picker.history_size),
            St::GifLimit => match self.cfg.record.gif_max_seconds {
                0 => "No limit".into(),
                s => format!("{s} seconds"),
            },
        }
    }

    /// Dangerous buttons need a second click within a few seconds.
    fn confirm(&mut self, b: Bt) -> bool {
        let ok = self
            .armed
            .is_some_and(|(x, t)| x == b && t.elapsed() < Duration::from_secs(4));
        self.armed = if ok { None } else { Some((b, Instant::now())) };
        ok
    }

    fn button(&mut self, b: Bt) -> Out {
        match b {
            Bt::ChangeFolder => match crate::output::ask_folder(&self.cfg.save_folder()) {
                Ok(Some(p)) => {
                    self.cfg.save.folder = p.display().to_string();
                    return Out::Changed { hotkeys: false };
                }
                Ok(None) => {}
                Err(e) => self.flash(format!("{e}")),
            },
            Bt::OpenFolder => {
                let f = self.cfg.save_folder();
                let _ = std::fs::create_dir_all(&f);
                crate::output::open_path(&f);
            }
            Bt::OpenHistory => {
                let d = crate::history::dir();
                let _ = std::fs::create_dir_all(&d);
                crate::output::open_path(&d);
            }
            Bt::ClearHistory => {
                if self.confirm(b) {
                    let n = crate::history::clear();
                    self.flash(format!("Deleted {n} shots from the history."));
                }
            }
            Bt::ClearPicked => {
                if self.confirm(b) {
                    self.flash("Picked colours cleared.");
                    return Out::ClearPicked;
                }
            }
            Bt::OpenFile => crate::platform::open_in_editor(&crate::config::config_path()),
            Bt::OpenData => {
                let d = crate::config::data_dir();
                let _ = std::fs::create_dir_all(&d);
                crate::output::open_path(&d);
            }
            Bt::ResetAll => {
                if self.confirm(b) {
                    self.cfg = Config::default();
                    self.flash("All settings are back to their defaults.");
                    return Out::Changed { hotkeys: true };
                }
            }
            Bt::CheckUpdates => {
                self.update_status = "Checking...".into();
                return Out::CheckUpdates;
            }
            Bt::InstallUpdate => return Out::InstallUpdate,
            Bt::FreePrintScreen => {
                if crate::platform::release_printscreen() {
                    self.flash("Done. Windows may need you to sign out and back in before Print Screen is free.");
                } else {
                    self.flash("Couldn't change it. Turn it off in Windows Settings > Accessibility > Keyboard.");
                }
            }
        }
        self.dirty = true;
        Out::Nothing
    }

    // ---------- drawing ----------

    fn nav_w(&self) -> f32 {
        236.0 * self.ui
    }

    fn header_h(&self) -> f32 {
        84.0 * self.ui
    }

    pub fn render(&mut self) {
        let t = &self.theme;
        let (bg, text, muted) = (t.bg, t.text, t.muted);
        self.frame
            .fill(tiny_skia::Color::from_rgba8(bg[0], bg[1], bg[2], 255));
        self.hits.clear();
        self.tracks.clear();
        let u = self.ui;
        let (fw, fh) = (self.frame.width() as f32, self.frame.height() as f32);

        // Page content first, so the fixed header can cover what scrolls under it.
        let left = self.nav_w() + 12.0 * u;
        let right = fw - 28.0 * u;
        let mut y = self.header_h() - self.scroll;
        let start = y;
        match self.page {
            Page::General => self.page_general(left, right, &mut y),
            Page::Hotkeys => self.page_hotkeys(left, right, &mut y),
            Page::Screenshot => self.page_screenshot(left, right, &mut y),
            Page::Recording => self.page_recording(left, right, &mut y),
            Page::Saving => self.page_saving(left, right, &mut y),
            Page::History => self.page_history(left, right, &mut y),
            Page::Picker => self.page_picker(left, right, &mut y),
            Page::About => self.page_about(left, right, &mut y),
        }
        self.content_h = y - start + 24.0 * u;
        // Hits under the header aren't reachable.
        let hh = self.header_h();
        self.hits.retain(|(r, _)| r.bottom() > hh);

        // Header band and page title.
        if let Some(r) = Rect::from_xywh(self.nav_w(), 0.0, fw - self.nav_w(), hh) {
            fill(&mut self.frame, r, 0.0, bg);
        }
        let title = self.page.title();
        self.bold
            .draw(&mut self.frame, title, left, 26.0 * u, 28.0 * u, text);

        // Navigation.
        let logo = crate::logo::rgba_at(32);
        if let Some(lp) = Pixmap::from_vec(logo, tiny_skia::IntSize::from_wh(32, 32).expect("size"))
        {
            let s = u;
            self.frame.draw_pixmap(
                0,
                0,
                lp.as_ref(),
                &tiny_skia::PixmapPaint {
                    quality: tiny_skia::FilterQuality::Nearest,
                    ..Default::default()
                },
                Transform::from_row(s, 0.0, 0.0, s, 18.0 * u, 22.0 * u),
                None,
            );
        }
        self.bold.draw(
            &mut self.frame,
            brand::NAME,
            60.0 * u,
            26.0 * u,
            15.0 * u,
            text,
        );
        self.font.draw(
            &mut self.frame,
            "Settings",
            60.0 * u,
            45.0 * u,
            12.0 * u,
            muted,
        );
        let mut ny = 88.0 * u;
        for p in Page::ALL {
            let r = Rect::from_xywh(8.0 * u, ny, self.nav_w() - 16.0 * u, 36.0 * u).expect("nav");
            let sel = p == self.page;
            let hov = self.hover == Some(Ctl::Nav(p));
            if sel || hov {
                fill(&mut self.frame, r, 5.0 * u, self.theme.nav_sel);
            }
            if sel {
                let pill =
                    Rect::from_xywh(r.left(), r.top() + 10.0 * u, 3.0 * u, 16.0 * u).expect("pill");
                {
                    let acc = self.accent_rgba();
                    fill(&mut self.frame, pill, 1.5 * u, acc);
                }
            }
            self.font.draw(
                &mut self.frame,
                p.title(),
                r.left() + 16.0 * u,
                r.top() + 9.0 * u,
                14.0 * u,
                text,
            );
            self.hits.push((r, Ctl::Nav(p)));
            ny += 40.0 * u;
        }

        // A short message at the bottom (e.g. after clearing history).
        if let Some((msg, at)) = self.note.clone() {
            let age = at.elapsed().as_secs_f32();
            if age < 3.2 {
                let k = if age > 2.8 {
                    1.0 - (age - 2.8) / 0.4
                } else {
                    1.0
                };
                let fs = 13.0 * u;
                let (tw, th) = self.font.measure(&msg, fs);
                let w = tw + 32.0 * u;
                let x = self.nav_w() + (fw - self.nav_w() - w) / 2.0;
                let r = Rect::from_xywh(x, fh - th - 40.0 * u, w, th + 18.0 * u).expect("note");
                let a = (255.0 * k) as u8;
                let c = self.theme.card;
                fill(&mut self.frame, r, 6.0 * u, [c[0], c[1], c[2], a]);
                outline(
                    &mut self.frame,
                    r,
                    6.0 * u,
                    1.0,
                    [
                        self.theme.stroke[0],
                        self.theme.stroke[1],
                        self.theme.stroke[2],
                        a,
                    ],
                );
                self.font.draw(
                    &mut self.frame,
                    &msg,
                    r.left() + 16.0 * u,
                    r.top() + 9.0 * u,
                    fs,
                    [text[0], text[1], text[2], a],
                );
            } else {
                self.note = None;
            }
        }
    }

    fn accent(&self) -> Rgb {
        Rgb::parse(&self.cfg.look.accent).unwrap_or(Rgb(255, 111, 145))
    }

    fn accent_rgba(&self) -> [u8; 4] {
        let a = self.accent();
        [a.0, a.1, a.2, 255]
    }

    fn section(&mut self, left: f32, y: &mut f32, title: &str) {
        let u = self.ui;
        *y += 14.0 * u;
        let c = self.theme.text;
        self.bold
            .draw(&mut self.frame, title, left + 2.0 * u, *y, 14.0 * u, c);
        *y += 28.0 * u;
    }

    /// One settings card. Returns the rect where the control goes (right side).
    fn card(&mut self, left: f32, right: f32, y: &mut f32, title: &str, desc: &str) -> Rect {
        let u = self.ui;
        let h = if desc.is_empty() { 52.0 * u } else { 68.0 * u };
        let r = Rect::from_xywh(left, *y, right - left, h).expect("card");
        let hov = contains(&r, self.mouse);
        let (card, stroke, text, muted) = (
            if hov {
                self.theme.card_hover
            } else {
                self.theme.card
            },
            self.theme.stroke,
            self.theme.text,
            self.theme.muted,
        );
        fill(&mut self.frame, r, 6.0 * u, card);
        outline(&mut self.frame, r, 6.0 * u, 1.0, stroke);
        let tx = left + 20.0 * u;
        if desc.is_empty() {
            self.font.draw(
                &mut self.frame,
                title,
                tx,
                r.top() + 16.0 * u,
                14.0 * u,
                text,
            );
        } else {
            self.font.draw(
                &mut self.frame,
                title,
                tx,
                r.top() + 14.0 * u,
                14.0 * u,
                text,
            );
            let max = (right - left) * 0.55;
            let d = self.ellipsize(desc, 12.0 * u, max);
            self.font
                .draw(&mut self.frame, &d, tx, r.top() + 36.0 * u, 12.0 * u, muted);
        }
        *y += h + 4.0 * u;
        r
    }

    fn ellipsize(&mut self, s: &str, size: f32, max: f32) -> String {
        if self.font.measure(s, size).0 <= max {
            return s.to_string();
        }
        let mut chars: Vec<char> = s.chars().collect();
        while chars.len() > 4 {
            chars.pop();
            let t: String = chars.iter().collect::<String>() + "...";
            if self.font.measure(&t, size).0 <= max {
                return t;
            }
        }
        s.to_string()
    }

    /// Long paths keep their end, which is the interesting part.
    fn ellipsize_start(&mut self, s: &str, size: f32, max: f32) -> String {
        if self.font.measure(s, size).0 <= max {
            return s.to_string();
        }
        let mut chars: Vec<char> = s.chars().collect();
        while chars.len() > 4 {
            chars.remove(0);
            let t: String = "...".to_string() + &chars.iter().collect::<String>();
            if self.font.measure(&t, size).0 <= max {
                return t;
            }
        }
        s.to_string()
    }

    fn toggle_at(&mut self, card: Rect, t: Tg) {
        let u = self.ui;
        let on = self.toggle_value(t);
        let w = 40.0 * u;
        let h = 20.0 * u;
        let x = card.right() - 20.0 * u - w;
        let y = card.top() + (card.height() - h) / 2.0;
        let r = Rect::from_xywh(x, y, w, h).expect("toggle");
        // The knob slides; everything else switches at once.
        let k = match self.flips.get(&t) {
            Some(at) if self.cfg.look.animations => ease(at.elapsed().as_secs_f32() / 0.14),
            _ => 1.0,
        };
        let pos = if on { k } else { 1.0 - k };
        let label = if on { "On" } else { "Off" };
        let text = self.theme.text;
        let (lw, _) = self.font.measure(label, 14.0 * u);
        self.font.draw(
            &mut self.frame,
            label,
            x - lw - 12.0 * u,
            y + 1.0 * u,
            14.0 * u,
            text,
        );
        if on {
            {
                let acc = self.accent_rgba();
                fill(&mut self.frame, r, h / 2.0, acc);
            }
        } else {
            let m = self.theme.muted;
            outline(&mut self.frame, r, h / 2.0, 1.0 * u, m);
        }
        let knob_r = if on { 6.0 * u } else { 5.0 * u };
        let kx = x + h / 2.0 + pos * (w - h);
        let kc = if on {
            [255, 255, 255, 255]
        } else {
            self.theme.muted
        };
        circle(&mut self.frame, kx, y + h / 2.0, knob_r, kc);
        let hit =
            Rect::from_xywh(card.left(), card.top(), card.width(), card.height()).expect("hit");
        self.hits.push((hit, Ctl::Toggle(t)));
    }

    fn slider_at(&mut self, card: Rect, s: Sl) {
        let u = self.ui;
        let (v, label) = self.slider_value(s);
        let w = 200.0 * u;
        let x = card.right() - 20.0 * u - w;
        let cy = card.top() + card.height() / 2.0;
        let track = Rect::from_xywh(x, cy - 2.0 * u, w, 4.0 * u).expect("track");
        let m = self.theme.stroke;
        let empty = if self.dark {
            [255, 255, 255, 60]
        } else {
            [0, 0, 0, 70]
        };
        let _ = m;
        fill(&mut self.frame, track, 2.0 * u, empty);
        if let Some(done) = Rect::from_xywh(x, cy - 2.0 * u, (w * v).max(1.0), 4.0 * u) {
            {
                let acc = self.accent_rgba();
                fill(&mut self.frame, done, 2.0 * u, acc);
            }
        }
        let kx = x + w * v.clamp(0.0, 1.0);
        let ring = if self.dark {
            [69, 69, 69, 255]
        } else {
            [255, 255, 255, 255]
        };
        circle(&mut self.frame, kx, cy, 10.0 * u, ring);
        {
            let acc = self.accent_rgba();
            circle(&mut self.frame, kx, cy, 6.0 * u, acc);
        }
        let text = self.theme.text;
        let (lw, _) = self.font.measure(&label, 14.0 * u);
        self.font.draw(
            &mut self.frame,
            &label,
            x - lw - 16.0 * u,
            cy - 9.0 * u,
            14.0 * u,
            text,
        );
        self.tracks.insert(s, track);
        let hit =
            Rect::from_xywh(x - 10.0 * u, card.top(), w + 20.0 * u, card.height()).expect("hit");
        self.hits.push((hit, Ctl::Slider(s)));
    }

    fn button_at(&mut self, x_right: f32, cy: f32, label: &str, b: Bt) -> f32 {
        let u = self.ui;
        let armed = self
            .armed
            .is_some_and(|(x, t)| x == b && t.elapsed() < Duration::from_secs(4));
        let label = if armed {
            "Click again to confirm"
        } else {
            label
        };
        let fs = 14.0 * u;
        let (tw, _) = self.font.measure(label, fs);
        let w = tw + 28.0 * u;
        let r = Rect::from_xywh(x_right - w, cy - 16.0 * u, w, 32.0 * u).expect("button");
        let hov = self.hover == Some(Ctl::Btn(b));
        let bg = if hov {
            self.theme.control_hover
        } else {
            self.theme.control
        };
        fill(&mut self.frame, r, 4.0 * u, bg);
        let s = self.theme.stroke;
        outline(
            &mut self.frame,
            r,
            4.0 * u,
            1.0,
            if self.dark { [70, 70, 70, 255] } else { s },
        );
        let c = if armed {
            self.theme.danger
        } else {
            self.theme.text
        };
        self.font.draw(
            &mut self.frame,
            label,
            r.left() + 14.0 * u,
            cy - 9.5 * u,
            fs,
            c,
        );
        self.hits.push((r, Ctl::Btn(b)));
        r.left()
    }

    fn segments_at(&mut self, card: Rect, s: Sg, options: &[&str]) {
        let u = self.ui;
        let sel = self.segment_selected(s);
        let fs = 14.0 * u;
        let widths: Vec<f32> = options
            .iter()
            .map(|o| self.font.measure(o, fs).0 + 28.0 * u)
            .collect();
        let total: f32 = widths.iter().sum();
        let mut x = card.right() - 20.0 * u - total;
        let cy = card.top() + card.height() / 2.0;
        let outer = Rect::from_xywh(x, cy - 16.0 * u, total, 32.0 * u).expect("seg");
        let bg = self.theme.control;
        fill(&mut self.frame, outer, 4.0 * u, bg);
        let st = if self.dark {
            [70, 70, 70, 255]
        } else {
            self.theme.stroke
        };
        outline(&mut self.frame, outer, 4.0 * u, 1.0, st);
        for (i, (o, w)) in options.iter().zip(widths).enumerate() {
            let r = Rect::from_xywh(x, cy - 16.0 * u, w, 32.0 * u).expect("seg");
            if i == sel {
                let inner =
                    Rect::from_xywh(r.left() + 2.0 * u, r.top() + 2.0 * u, w - 4.0 * u, 28.0 * u)
                        .expect("seg");
                {
                    let acc = self.accent_rgba();
                    fill(&mut self.frame, inner, 3.0 * u, acc);
                }
            } else if self.hover == Some(Ctl::Seg(s, i)) {
                let hv = self.theme.control_hover;
                fill(&mut self.frame, r, 4.0 * u, hv);
            }
            let c = if i == sel {
                self.accent().contrast_text()
            } else {
                Rgb(self.theme.text[0], self.theme.text[1], self.theme.text[2])
            };
            self.font.draw(
                &mut self.frame,
                o,
                x + 14.0 * u,
                cy - 9.5 * u,
                fs,
                [c.0, c.1, c.2, 255],
            );
            self.hits.push((r, Ctl::Seg(s, i)));
            x += w;
        }
    }

    fn stepper_at(&mut self, card: Rect, s: St) {
        let u = self.ui;
        let cy = card.top() + card.height() / 2.0;
        let x_right = card.right() - 20.0 * u;
        let plus =
            Rect::from_xywh(x_right - 32.0 * u, cy - 16.0 * u, 32.0 * u, 32.0 * u).expect("plus");
        let value = self.step_value(s);
        let fs = 14.0 * u;
        let vw = self.font.measure("2000 colours", fs).0 + 16.0 * u;
        let minus = Rect::from_xywh(
            plus.left() - vw - 32.0 * u,
            cy - 16.0 * u,
            32.0 * u,
            32.0 * u,
        )
        .expect("minus");
        for (r, d, sign) in [(minus, -1, "-"), (plus, 1, "+")] {
            let hov = self.hover == Some(Ctl::Step(s, d));
            let bg = if hov {
                self.theme.control_hover
            } else {
                self.theme.control
            };
            fill(&mut self.frame, r, 4.0 * u, bg);
            let st = if self.dark {
                [70, 70, 70, 255]
            } else {
                self.theme.stroke
            };
            outline(&mut self.frame, r, 4.0 * u, 1.0, st);
            let t = self.theme.text;
            let (sw, _) = self.font.measure(sign, 16.0 * u);
            self.font.draw(
                &mut self.frame,
                sign,
                r.left() + (r.width() - sw) / 2.0,
                cy - 11.0 * u,
                16.0 * u,
                t,
            );
            self.hits.push((r, Ctl::Step(s, d)));
        }
        let t = self.theme.text;
        let (tw, _) = self.font.measure(&value, fs);
        self.font.draw(
            &mut self.frame,
            &value,
            minus.right() + (vw - tw) / 2.0,
            cy - 9.5 * u,
            fs,
            t,
        );
    }

    fn hotkey_at(&mut self, card: Rect, f: Hk) {
        let u = self.ui;
        let w = 230.0 * u;
        let cy = card.top() + card.height() / 2.0;
        let r = Rect::from_xywh(card.right() - 20.0 * u - w, cy - 16.0 * u, w, 32.0 * u)
            .expect("hotkey");
        let waiting = self.capturing == Some(f);
        let hov = self.hover == Some(Ctl::Hotkey(f));
        let bg = if hov || waiting {
            self.theme.control_hover
        } else {
            self.theme.control
        };
        fill(&mut self.frame, r, 4.0 * u, bg);
        if waiting {
            {
                let acc = self.accent_rgba();
                outline(&mut self.frame, r, 4.0 * u, 2.0 * u, acc);
            }
        } else {
            let st = if self.dark {
                [70, 70, 70, 255]
            } else {
                self.theme.stroke
            };
            outline(&mut self.frame, r, 4.0 * u, 1.0, st);
        }
        let label = if waiting {
            "Press a key combination...".to_string()
        } else {
            pretty_hotkey(self.hotkey_value(f))
        };
        let c = if waiting {
            self.theme.muted
        } else {
            self.theme.text
        };
        self.font.draw(
            &mut self.frame,
            &label,
            r.left() + 12.0 * u,
            cy - 9.5 * u,
            14.0 * u,
            c,
        );
        self.hits.push((r, Ctl::Hotkey(f)));
    }

    fn note_under(&mut self, left: f32, y: &mut f32, msg: &str, warn: bool) {
        let u = self.ui;
        let c = if warn {
            self.theme.danger
        } else {
            self.theme.muted
        };
        self.font.draw(
            &mut self.frame,
            msg,
            left + 20.0 * u,
            *y + 2.0 * u,
            12.0 * u,
            c,
        );
        *y += 24.0 * u;
    }

    // ---------- pages ----------

    fn page_general(&mut self, l: f32, r: f32, y: &mut f32) {
        let os = if cfg!(windows) {
            "Windows"
        } else {
            "your session"
        };
        let c = self.card(
            l,
            r,
            y,
            &format!("Start with {os}"),
            "Run in the background so the hotkeys always work",
        );
        self.toggle_at(c, Tg::Autostart);
        let c = self.card(
            l,
            r,
            y,
            "Animations",
            "Small movements, like the tool highlight sliding",
        );
        self.toggle_at(c, Tg::Animations);
        self.section(l, y, "Appearance");
        let c = self.card(
            l,
            r,
            y,
            "Accent colour",
            "Selection outline, highlights and switches",
        );
        self.accents_at(c);
        self.section(l, y, "Updates");
        let status = self.update_status.clone();
        let c = self.card(
            l,
            r,
            y,
            &format!("{} {}", brand::NAME, env!("CARGO_PKG_VERSION")),
            &status,
        );
        let cy = c.top() + c.height() / 2.0;
        let x = self.button_at(
            c.right() - 20.0 * self.ui,
            cy,
            "Check for updates",
            Bt::CheckUpdates,
        );
        if self.update_ready {
            self.button_at(x - 8.0 * self.ui, cy, "Update now", Bt::InstallUpdate);
        }
        let c = self.card(
            l,
            r,
            y,
            "Check automatically",
            "Once a day; only tells you when there is a new version",
        );
        self.toggle_at(c, Tg::AutoCheck);
        let c = self.card(
            l,
            r,
            y,
            "Install updates automatically",
            "Download and install new versions without asking",
        );
        self.toggle_at(c, Tg::AutoInstall);
    }

    fn accents_at(&mut self, card: Rect) {
        let u = self.ui;
        let d = 24.0 * u;
        let gap = 8.0 * u;
        let mut x = card.right() - 20.0 * u - (ACCENTS.len() as f32 * (d + gap) - gap);
        let cy = card.top() + card.height() / 2.0;
        let cur = self.accent();
        for (i, hex) in ACCENTS.iter().enumerate() {
            let c = Rgb::parse(hex).expect("palette");
            if c == cur {
                circle(
                    &mut self.frame,
                    x + d / 2.0,
                    cy,
                    d / 2.0 + 3.0 * u,
                    self.theme.text,
                );
                circle(
                    &mut self.frame,
                    x + d / 2.0,
                    cy,
                    d / 2.0 + 1.5 * u,
                    self.theme.card,
                );
            }
            circle(
                &mut self.frame,
                x + d / 2.0,
                cy,
                d / 2.0,
                [c.0, c.1, c.2, 255],
            );
            if let Some(hit) = Rect::from_xywh(x - 2.0, cy - d / 2.0 - 2.0, d + 4.0, d + 4.0) {
                self.hits.push((hit, Ctl::Accent(i)));
            }
            x += d + gap;
        }
    }

    fn page_hotkeys(&mut self, l: f32, r: f32, y: &mut f32) {
        if crate::platform::is_wayland() {
            let c = self.card(
                l,
                r,
                y,
                "Wayland",
                "Hotkeys come from your compositor; see the README for Hyprland binds",
            );
            let _ = c;
        }
        let items = [
            (
                Hk::Capture,
                "Take a screenshot",
                "Opens the overlay to select, draw and copy",
            ),
            (
                Hk::Pick,
                "Pick a colour",
                "Magnifier that copies the colour under the cursor",
            ),
            (
                Hk::Full,
                "Copy the whole screen",
                "Straight to the clipboard, no overlay",
            ),
            (
                Hk::Quick,
                "Quick screenshot",
                "Pick an area, window or monitor and it is copied at once",
            ),
            (
                Hk::Gif,
                "Record a GIF",
                "Select an area, a window (click) or a monitor (right-click)",
            ),
            (
                Hk::Video,
                "Record a video",
                "Same, as an MP4. Press the hotkey again to stop",
            ),
            (
                Hk::Stop,
                "Stop recording",
                "Ends a GIF or video. Only taken while something is recording",
            ),
        ];
        for (f, title, desc) in items {
            let c = self.card(l, r, y, title, desc);
            self.hotkey_at(c, f);
            if let Some(n) = self.hotkey_notes.get(&f).cloned() {
                self.note_under(l, y, &n, true);
            }
        }
        self.note_under(
            l,
            y,
            "Click a box and press the keys. Backspace removes a hotkey, Esc cancels.",
            false,
        );
        if cfg!(windows) && crate::platform::printscreen_taken_by_windows() == Some(true) {
            self.section(l, y, "Windows");
            let c = self.card(
                l,
                r,
                y,
                "Print Screen opens the Snipping Tool",
                "Windows keeps the key for itself until this is turned off",
            );
            let cy = c.top() + c.height() / 2.0;
            self.button_at(
                c.right() - 20.0 * self.ui,
                cy,
                "Turn it off",
                Bt::FreePrintScreen,
            );
        }
    }

    fn page_screenshot(&mut self, l: f32, r: f32, y: &mut f32) {
        let c = self.card(
            l,
            r,
            y,
            "Darken outside",
            "How dark the area around your selection gets",
        );
        self.slider_at(c, Sl::Dim);
        let c = self.card(
            l,
            r,
            y,
            "Blur outside",
            "Blur the area around your selection",
        );
        self.slider_at(c, Sl::Blur);
        let c = self.card(
            l,
            r,
            y,
            "Darken colour",
            "Tint laid over the area around your selection",
        );
        self.dims_at(c);
        let c = self.card(
            l,
            r,
            y,
            "Show the size",
            "Width and height next to the selection",
        );
        self.toggle_at(c, Tg::ShowSize);
        let c = self.card(
            l,
            r,
            y,
            "Enter key",
            "What pressing Enter does with your selection",
        );
        self.segments_at(c, Sg::Enter, &["Copy", "Save"]);
        self.note_under(l, y, "Keys inside the overlay (P, L, A, R...) can be changed in the settings file, see About.", false);
    }

    fn page_recording(&mut self, l: f32, r: f32, y: &mut f32) {
        let c = self.card(
            l,
            r,
            y,
            "Record sound with videos",
            "What your computer plays goes into the MP4",
        );
        self.toggle_at(c, Tg::Audio);
        let c = self.card(
            l,
            r,
            y,
            "Video frame rate",
            "Higher is smoother, files get bigger",
        );
        self.segments_at(c, Sg::VideoFps, &["24", "30", "60"]);
        let c = self.card(
            l,
            r,
            y,
            "GIF frame rate",
            "GIFs grow fast; 15 is plenty for most things",
        );
        self.segments_at(c, Sg::GifFps, &["10", "15", "30"]);
        let c = self.card(
            l,
            r,
            y,
            "GIF length limit",
            "GIFs stop by themselves after this long",
        );
        self.stepper_at(c, St::GifLimit);
        self.note_under(
            l,
            y,
            "Recordings are saved in your screenshots folder, in Recordings.",
            false,
        );
    }

    fn dims_at(&mut self, card: Rect) {
        let u = self.ui;
        let d = 24.0 * u;
        let gap = 8.0 * u;
        let mut x = card.right() - 20.0 * u - (DIMS.len() as f32 * (d + gap) - gap);
        let cy = card.top() + card.height() / 2.0;
        let cur = Rgb::parse(&self.cfg.look.dim_color).unwrap_or(Rgb::BLACK);
        for (i, hex) in DIMS.iter().enumerate() {
            let c = Rgb::parse(hex).expect("palette");
            if c == cur {
                circle(
                    &mut self.frame,
                    x + d / 2.0,
                    cy,
                    d / 2.0 + 3.0 * u,
                    self.theme.text,
                );
                circle(
                    &mut self.frame,
                    x + d / 2.0,
                    cy,
                    d / 2.0 + 1.5 * u,
                    self.theme.card,
                );
            }
            circle(
                &mut self.frame,
                x + d / 2.0,
                cy,
                d / 2.0,
                [c.0, c.1, c.2, 255],
            );
            // A faint ring so black and white swatches don't vanish into the card.
            if let Some(p) = PathBuilder::from_circle(x + d / 2.0, cy, d / 2.0) {
                let mut paint = Paint::default();
                let m = self.theme.muted;
                paint.set_color_rgba8(m[0], m[1], m[2], 90);
                paint.anti_alias = true;
                self.frame.stroke_path(
                    &p,
                    &paint,
                    &Stroke {
                        width: 1.0,
                        ..Stroke::default()
                    },
                    Transform::identity(),
                    None,
                );
            }
            if let Some(hit) = Rect::from_xywh(x - 2.0, cy - d / 2.0 - 2.0, d + 4.0, d + 4.0) {
                self.hits.push((hit, Ctl::DimColor(i)));
            }
            x += d + gap;
        }
    }

    fn page_saving(&mut self, l: f32, r: f32, y: &mut f32) {
        let folder = self.cfg.save_folder().display().to_string();
        let u = self.ui;
        let max = (r - l) * 0.5;
        let shown = self.ellipsize_start(&folder, 12.0 * u, max);
        let c = self.card(l, r, y, "Screenshots folder", &shown);
        let cy = c.top() + c.height() / 2.0;
        let x = self.button_at(c.right() - 20.0 * u, cy, "Change...", Bt::ChangeFolder);
        self.button_at(x - 8.0 * u, cy, "Open", Bt::OpenFolder);
        let c = self.card(
            l,
            r,
            y,
            "Also save when copying",
            "Every copied screenshot also lands in the folder",
        );
        self.toggle_at(c, Tg::SaveOnCopy);
        let c = self.card(
            l,
            r,
            y,
            "Also copy when saving",
            "Saved screenshots go on the clipboard too",
        );
        self.toggle_at(c, Tg::CopyOnSave);
    }

    fn page_history(&mut self, l: f32, r: f32, y: &mut f32) {
        let c = self.card(
            l,
            r,
            y,
            "Keep a copy of everything copied",
            "So a screenshot isn't lost when you copy something else",
        );
        self.toggle_at(c, Tg::HistoryOn);
        let c = self.card(l, r, y, "Keep at most", "Oldest shots are removed first");
        self.stepper_at(c, St::HistItems);
        let c = self.card(l, r, y, "Size limit", "Total size of the history folder");
        self.stepper_at(c, St::HistMb);
        let n = crate::history::entries().len();
        let c = self.card(l, r, y, "History folder", &format!("{n} shots right now"));
        let cy = c.top() + c.height() / 2.0;
        let x = self.button_at(c.right() - 20.0 * self.ui, cy, "Clear", Bt::ClearHistory);
        self.button_at(x - 8.0 * self.ui, cy, "Open", Bt::OpenHistory);
    }

    fn page_picker(&mut self, l: f32, r: f32, y: &mut f32) {
        let c = self.card(
            l,
            r,
            y,
            "Click copies",
            "Format copied when you click a colour",
        );
        self.segments_at(c, Sg::ClickFmt, &["#hex", "rgb()", "hsl()"]);
        let c = self.card(
            l,
            r,
            y,
            "Right-click copies",
            "A second format, one click away",
        );
        self.segments_at(c, Sg::RightFmt, &["#hex", "rgb()", "hsl()"]);
        let c = self.card(l, r, y, "Uppercase hex", "#FF6F91 instead of #ff6f91");
        self.toggle_at(c, Tg::UpperHex);
        let c = self.card(l, r, y, "Remember", "Picked colours kept between runs");
        self.stepper_at(c, St::Picked);
        let c = self.card(
            l,
            r,
            y,
            "Picked colours",
            "Forget every colour picked so far",
        );
        let cy = c.top() + c.height() / 2.0;
        self.button_at(c.right() - 20.0 * self.ui, cy, "Clear", Bt::ClearPicked);
    }

    fn page_about(&mut self, l: f32, r: f32, y: &mut f32) {
        let u = self.ui;
        let c = self.card(
            l,
            r,
            y,
            &format!("{} {}", brand::NAME, env!("CARGO_PKG_VERSION")),
            brand::TAGLINE,
        );
        let _ = c;
        self.section(l, y, "Advanced");
        let c = self.card(
            l,
            r,
            y,
            "Settings file",
            "Every option, including the keys inside the overlay",
        );
        let cy = c.top() + c.height() / 2.0;
        self.button_at(c.right() - 20.0 * u, cy, "Open", Bt::OpenFile);
        let c = self.card(l, r, y, "Data folder", "Picked colours, clipboard history");
        let cy = c.top() + c.height() / 2.0;
        self.button_at(c.right() - 20.0 * u, cy, "Open", Bt::OpenData);
        let c = self.card(
            l,
            r,
            y,
            "Reset all settings",
            "Hotkeys, looks and saving go back to the defaults",
        );
        let cy = c.top() + c.height() / 2.0;
        self.button_at(c.right() - 20.0 * u, cy, "Reset", Bt::ResetAll);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_strings() {
        use winit::keyboard::KeyCode;
        let m = ModifiersState::CONTROL | ModifiersState::SHIFT;
        let s = hotkey_from(&PhysicalKey::Code(KeyCode::KeyS), m).unwrap();
        assert_eq!(s, "Ctrl+Shift+S");
        assert!(s.parse::<global_hotkey::hotkey::HotKey>().is_ok());
        let p = hotkey_from(
            &PhysicalKey::Code(KeyCode::PrintScreen),
            ModifiersState::empty(),
        )
        .unwrap();
        assert_eq!(p, "PrintScreen");
        assert!(p.parse::<global_hotkey::hotkey::HotKey>().is_ok());
        assert!(hotkey_from(&PhysicalKey::Code(KeyCode::ShiftLeft), m).is_none());
        assert_eq!(pretty_hotkey("Shift+PrintScreen"), "Shift + Print Screen");
        assert_eq!(pretty_hotkey(""), "None");
    }

    #[test]
    fn every_page_renders_and_has_controls() {
        let mut s = Settings::new(Config::default(), 900, 640, 1.0);
        for p in Page::ALL {
            s.show_page(p);
            s.render();
            assert!(s.hits.iter().any(|(_, c)| matches!(c, Ctl::Nav(_))));
        }
    }

    #[test]
    fn toggles_and_steppers_change_config() {
        let mut s = Settings::new(Config::default(), 900, 640, 1.0);
        s.show_page(Page::History);
        s.render();
        let before = s.cfg.history.max_items;
        assert_eq!(s.step(St::HistItems, 1), Out::Changed { hotkeys: false });
        assert_eq!(s.cfg.history.max_items, before + 10);
        let on = s.cfg.history.enabled;
        s.toggle(Tg::HistoryOn);
        assert_eq!(s.cfg.history.enabled, !on);
        s.segment(Sg::ClickFmt, 1);
        assert_eq!(s.cfg.picker.click_format, "rgb");
    }
}
