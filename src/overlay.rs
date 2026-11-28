//! The full-screen overlay: region selection, drawing tools, colour panel and
//! the colour picker. It knows nothing about windows; the app feeds it input
//! and copies its frame to the screen.

use crate::capture::Shot;
use crate::color::Rgb;
use crate::config::Config;
use crate::font::Font;
use crate::icons::{self, Icon};
use crate::keys::{Binding, key_name};
use crate::shapes::{self, Shape, Tool};
use crate::store::Store;
use std::time::{Duration, Instant};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform};
use winit::keyboard::{Key, ModifiersState, NamedKey};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Capture,
    Pick,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecKind {
    Gif,
    Video,
}

pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub enum Outcome {
    /// Keep going, maybe redraw.
    Continue,
    Cancel,
    Copy(Image),
    Save(Image),
    SaveAs(Image),
    /// Picker: copy this text; `keep_open` when shift-clicking.
    CopyColor {
        text: String,
        color: Rgb,
        keep_open: bool,
    },
    /// Picker: nudge the OS cursor by this many window pixels.
    MoveCursor(f64, f64),
    /// Record this area (in screenshot pixels) as a GIF or video.
    Record {
        kind: RecKind,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Btn {
    Tool(Tool),
    Color,
    Fill,
    Dropper,
    Undo,
    Redo,
    Copy,
    Save,
    Close,
    Settings,
    RecGif,
    RecVideo,
}

impl Btn {
    fn icon(self) -> Option<Icon> {
        Some(match self {
            Btn::Tool(t) => Icon::Tool(t),
            Btn::Fill => Icon::Fill,
            Btn::Dropper => Icon::Dropper,
            Btn::Undo => Icon::Undo,
            Btn::Redo => Icon::Redo,
            Btn::Copy => Icon::Copy,
            Btn::Save => Icon::Save,
            Btn::Close => Icon::Close,
            Btn::Settings => Icon::Sliders,
            Btn::RecGif => Icon::Gif,
            Btn::RecVideo => Icon::Video,
            Btn::Color => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Handle {
    N,
    S,
    E,
    W,
    NE,
    NW,
    SE,
    SW,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    None,
    Select { from: (f32, f32) },
    Move { grab: (f32, f32), orig: Rect },
    Resize { handle: Handle, orig: Rect },
    Draw,
    Wheel,
    Value,
    Width,
    Dim,
    Blur,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum PanelHit {
    Swatch(Rgb, bool),
    AddSaved,
    Dropper,
    Wheel,
    Value,
    Width,
    Inside,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum SettingsHit {
    Dim,
    Blur,
    Anim,
    Inside,
}

struct SettingsLayout {
    rect: Rect,
    dim: Rect,
    blur: Rect,
    anim: Rect,
}

struct PanelLayout {
    rect: Rect,
    swatches: Vec<(Rect, Rgb, bool)>,
    add: Rect,
    /// "Pick a colour from the screen" button.
    dropper: Rect,
    wheel: Rect,
    value: Rect,
    preview: Rect,
    width: Rect,
    labels: Vec<(f32, f32, &'static str)>,
}

struct Keymap {
    tools: Vec<(Binding, Tool)>,
    colors: Option<Binding>,
    fill: Option<Binding>,
    dropper: Option<Binding>,
    undo: Option<Binding>,
    redo: Option<Binding>,
    copy: Option<Binding>,
    save: Option<Binding>,
    save_as: Option<Binding>,
    cancel: Option<Binding>,
    rec_gif: Option<Binding>,
    rec_video: Option<Binding>,
}

impl Keymap {
    fn from(cfg: &Config) -> Keymap {
        let k = &cfg.keys;
        let p = |s: &str| Binding::parse(s);
        let tools = [
            (&k.pen, Tool::Pen),
            (&k.line, Tool::Line),
            (&k.arrow, Tool::Arrow),
            (&k.rect, Tool::Rect),
            (&k.ellipse, Tool::Ellipse),
            (&k.marker, Tool::Marker),
            (&k.text, Tool::Text),
            (&k.pixelate, Tool::Pixelate),
            (&k.counter, Tool::Counter),
        ]
        .into_iter()
        .filter_map(|(s, t)| p(s).map(|b| (b, t)))
        .collect();
        Keymap {
            tools,
            colors: p(&k.colors),
            fill: p(&k.toggle_fill),
            dropper: p(&k.eyedropper),
            undo: p(&k.undo),
            redo: p(&k.redo),
            copy: p(&k.copy),
            save: p(&k.save),
            save_as: p(&k.save_as),
            cancel: p(&k.cancel),
            rec_gif: p(&k.record_gif),
            rec_video: p(&k.record_video),
        }
    }

    fn label_for(&self, btn: Btn) -> String {
        let b = match btn {
            Btn::Tool(t) => self.tools.iter().find(|(_, x)| *x == t).map(|(b, _)| b),
            Btn::Color => self.colors.as_ref(),
            Btn::Fill => self.fill.as_ref(),
            Btn::Dropper => self.dropper.as_ref(),
            Btn::Undo => self.undo.as_ref(),
            Btn::Redo => self.redo.as_ref(),
            Btn::Copy => self.copy.as_ref(),
            Btn::Save => self.save.as_ref(),
            Btn::Close => self.cancel.as_ref(),
            Btn::Settings => None,
            Btn::RecGif => self.rec_gif.as_ref(),
            Btn::RecVideo => self.rec_video.as_ref(),
        };
        b.map(|b| b.label()).unwrap_or_default()
    }
}

const UI_BG: [u8; 4] = [28, 26, 34, 242];
const UI_HOVER: [u8; 4] = [255, 255, 255, 26];
const UI_TEXT: [u8; 4] = [236, 232, 240, 255];
const UI_MUTED: [u8; 4] = [160, 154, 170, 255];

pub struct Overlay {
    pub mode: Mode,
    cfg: Config,
    keys: Keymap,
    pub store: Store,
    accent: Rgb,
    shot: Shot,
    /// Screenshot at window resolution, premultiplied.
    base: Pixmap,
    pub frame: Pixmap,
    /// Shot pixels per window pixel.
    scale: f32,
    scale_y: f32,
    ui: f32,
    monitors: Vec<Rect>,
    font: Font,

    sel: Option<Rect>,
    drag: Drag,
    tool: Option<Tool>,
    color: Rgb,
    width: f32,
    filled: bool,
    hsv: (f32, f32, f32),
    shapes: Vec<Shape>,
    redo: Vec<Shape>,
    current: Option<Shape>,
    editing_text: bool,
    counter: u32,

    mouse: (f32, f32),
    mods: ModifiersState,
    hover: Option<Btn>,
    hover_since: Instant,
    panel_open: bool,
    eyedrop: bool,
    loupe_zoom: u32,

    opened: Instant,
    toolbar_at: Option<Instant>,
    panel_at: Instant,
    size_hint_at: Option<Instant>,
    toast: Option<(String, Option<Rgb>, Instant)>,
    closing: Option<Instant>,
    wheel_cache: Option<(f32, Pixmap)>,
    dirty: bool,
    full_w: u32,
    full_h: u32,
    /// Maps screen coordinates into whatever is being drawn (the full frame or a damage tile).
    xf: Transform,
    /// Areas the UI covered last frame, so they get repainted when it moves.
    prev_rects: Vec<Rect>,
    /// Region changed by the last render, None meaning the whole frame.
    last_damage: Option<(u32, u32, u32, u32)>,
    full_dirty: bool,
    shapes_seen: usize,
    settings_open: bool,
    settings_at: Instant,
    /// Blurred copy of the screen, made only when blur is on.
    blurred: Option<Pixmap>,
    blur_done_at: Option<Instant>,
    blur_was_on: bool,
    /// Selection glides from this rect when it jumps (click-to-monitor, arrow keys).
    sel_anim: Option<(Rect, Instant)>,
    /// Set when opened from a record hotkey.
    record_mode: Option<RecKind>,
    quick_mode: bool,
    /// Show the colour panel again after an eyedropper pick started from it.
    reopen_panel: bool,
    /// Windows under the overlay (topmost first), for click-to-capture.
    windows: Vec<Rect>,
    /// Window under the cursor before anything is selected, and the one last drawn.
    hover_win: Option<Rect>,
    hover_win_drawn: Option<Rect>,
    /// Window under the cursor and since when, before it gets highlighted.
    win_candidate: Option<Rect>,
    win_since: Instant,
    /// Toolbar highlight slides from this button rect to the new tool.
    tool_anim: Option<(Rect, Instant)>,
    /// The sliders changed a setting that should be written back.
    cfg_changed: bool,
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn rect_contains(r: &Rect, p: (f32, f32)) -> bool {
    p.0 >= r.left() && p.0 < r.right() && p.1 >= r.top() && p.1 < r.bottom()
}

pub(crate) fn rrect(r: Rect, radius: f32) -> Option<tiny_skia::Path> {
    let rad = radius.min(r.width() / 2.0).min(r.height() / 2.0);
    let (l, t, rt, b) = (r.left(), r.top(), r.right(), r.bottom());
    let k = 0.4477 * rad; // close enough to a circle for small radii
    let mut pb = PathBuilder::new();
    pb.move_to(l + rad, t);
    pb.line_to(rt - rad, t);
    pb.cubic_to(rt - k, t, rt, t + k, rt, t + rad);
    pb.line_to(rt, b - rad);
    pb.cubic_to(rt, b - k, rt - k, b, rt - rad, b);
    pb.line_to(l + rad, b);
    pb.cubic_to(l + k, b, l, b - k, l, b - rad);
    pb.line_to(l, t + rad);
    pb.cubic_to(l, t + k, l + k, t, l + rad, t);
    pb.close();
    pb.finish()
}

fn fill_rrect(xf: Transform, pm: &mut Pixmap, r: Rect, radius: f32, c: [u8; 4]) {
    if let Some(p) = rrect(r, radius) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
        paint.anti_alias = true;
        pm.fill_path(&p, &paint, FillRule::Winding, xf, None);
    }
}

fn stroke_rrect(xf: Transform, pm: &mut Pixmap, r: Rect, radius: f32, width: f32, c: [u8; 4]) {
    if let Some(p) = rrect(r, radius) {
        let mut paint = Paint::default();
        paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
        paint.anti_alias = true;
        let s = Stroke {
            width,
            ..Stroke::default()
        };
        pm.stroke_path(&p, &paint, &s, xf, None);
    }
}

fn fill_rect(xf: Transform, pm: &mut Pixmap, r: Rect, c: [u8; 4]) {
    let mut paint = Paint::default();
    paint.set_color_rgba8(c[0], c[1], c[2], c[3]);
    // tiny-skia uses a different (path) rasteriser for rects drawn with a
    // transform; shift the rect instead so tiles match full repaints exactly.
    if let Some(moved) = Rect::from_xywh(r.x() + xf.tx, r.y() + xf.ty, r.width(), r.height()) {
        pm.fill_rect(moved, &paint, Transform::identity(), None);
    }
}

fn with_alpha(c: [u8; 4], a: f32) -> [u8; 4] {
    [c[0], c[1], c[2], (c[3] as f32 * a.clamp(0.0, 1.0)) as u8]
}

fn rgba(c: Rgb, a: f32) -> [u8; 4] {
    [c.0, c.1, c.2, (255.0 * a.clamp(0.0, 1.0)) as u8]
}

impl Overlay {
    /// `win_w/win_h` is the window's inner size in physical pixels, `ui` its scale factor,
    /// `monitors` the monitor rectangles in window coordinates.
    pub fn new(
        mode: Mode,
        cfg: Config,
        store: Store,
        shot: Shot,
        win_w: u32,
        win_h: u32,
        ui: f32,
        monitors: Vec<Rect>,
    ) -> Overlay {
        let base = make_base(&shot, win_w, win_h);
        let scale = shot.width as f32 / win_w.max(1) as f32;
        let scale_y = shot.height as f32 / win_h.max(1) as f32;
        let frame = Pixmap::new(win_w.max(1), win_h.max(1)).expect("frame");
        let accent = Rgb::parse(&cfg.look.accent).unwrap_or(Rgb(255, 111, 145));
        let tool = Tool::from_id(&store.tool);
        let color = store.current;
        let hsv = color.to_hsv();
        let keys = Keymap::from(&cfg);
        let now = Instant::now();
        let mut o = Overlay {
            mode,
            keys,
            accent,
            shot,
            base,
            frame,
            scale,
            scale_y,
            ui: ui.max(1.0),
            monitors,
            font: Font::load(None),
            sel: None,
            drag: Drag::None,
            // Start without a tool so dragging inside the selection moves it;
            // the last tool is one key or click away.
            tool: if mode == Mode::Capture { None } else { tool },
            color,
            width: store.width.clamp(1.0, 40.0),
            filled: store.filled,
            hsv,
            shapes: vec![],
            redo: vec![],
            current: None,
            editing_text: false,
            counter: 1,
            mouse: (-1000.0, -1000.0),
            mods: ModifiersState::empty(),
            hover: None,
            hover_since: now,
            panel_open: false,
            eyedrop: false,
            loupe_zoom: 12,
            opened: now,
            toolbar_at: None,
            panel_at: now,
            size_hint_at: None,
            toast: None,
            closing: None,
            wheel_cache: None,
            dirty: true,
            full_w: win_w.max(1),
            full_h: win_h.max(1),
            xf: Transform::identity(),
            prev_rects: vec![],
            last_damage: None,
            full_dirty: true,
            shapes_seen: 0,
            settings_open: false,
            settings_at: now,
            blurred: None,
            blur_done_at: None,
            blur_was_on: false,
            sel_anim: None,
            record_mode: None,
            quick_mode: false,
            reopen_panel: false,
            windows: vec![],
            hover_win: None,
            hover_win_drawn: None,
            win_candidate: None,
            win_since: now,
            tool_anim: None,
            cfg_changed: false,
            cfg,
            store,
        };
        o.drop_shot_copy();
        o
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 || (w == self.full_w && h == self.full_h) {
            return;
        }
        let fx = w as f32 / self.full_w as f32;
        let fy = h as f32 / self.full_h as f32;
        self.restore_shot();
        self.base = make_base(&self.shot, w, h);
        self.scale = self.shot.width as f32 / w as f32;
        self.scale_y = self.shot.height as f32 / h as f32;
        self.frame = Pixmap::new(w, h).expect("frame");
        self.full_w = w;
        self.full_h = h;
        self.full_dirty = true;
        self.drop_shot_copy();
        self.sel = self
            .sel
            .and_then(|r| Rect::from_xywh(r.x() * fx, r.y() * fy, r.width() * fx, r.height() * fy));
        self.dirty = true;
    }

    /// When the window matches the screenshot 1:1, `base` already holds the same
    /// pixels (opaque, so premultiplied == straight). Keeping both would double
    /// the memory for nothing.
    fn drop_shot_copy(&mut self) {
        if self.base.width() == self.shot.width && self.base.height() == self.shot.height {
            self.shot.rgba = Vec::new();
        }
    }

    fn restore_shot(&mut self) {
        if self.shot.rgba.is_empty() {
            self.shot.rgba = self.base.data().to_vec();
        }
    }

    fn src_rgba(&self) -> &[u8] {
        if self.shot.rgba.is_empty() {
            self.base.data()
        } else {
            &self.shot.rgba
        }
    }

    fn px(&self, x: u32, y: u32) -> [u8; 3] {
        if x >= self.shot.width || y >= self.shot.height {
            return [0, 0, 0];
        }
        let i = ((y * self.shot.width + x) * 4) as usize;
        let s = self.src_rgba();
        [s[i], s[i + 1], s[i + 2]]
    }

    pub fn full_size(&self) -> (u32, u32) {
        (self.full_w, self.full_h)
    }

    pub fn set_ui(&mut self, ui: f32) {
        self.ui = ui.max(1.0);
        self.full_dirty = true;
        self.dirty = true;
    }

    pub fn set_windows(&mut self, w: Vec<Rect>) {
        self.windows = w.into_iter().filter_map(|r| self.clamp_sel(r)).collect();
    }

    fn window_at(&self, p: (f32, f32)) -> Option<Rect> {
        self.windows.iter().find(|r| rect_contains(r, p)).copied()
    }

    pub fn set_monitors(&mut self, m: Vec<Rect>) {
        self.monitors = m;
    }

    fn anim(&self) -> bool {
        self.cfg.look.animations
    }

    pub fn needs_redraw(&mut self) -> bool {
        std::mem::take(&mut self.dirty) || self.wake() == Wake::Now
    }

    /// The closing animation finished.
    pub fn finished(&self) -> bool {
        self.closing.is_some()
    }

    // ---------- geometry ----------

    fn handles(&self, r: Rect) -> Vec<(Handle, (f32, f32))> {
        let (l, t, rt, b) = (r.left(), r.top(), r.right(), r.bottom());
        let (cx, cy) = ((l + rt) / 2.0, (t + b) / 2.0);
        vec![
            (Handle::NW, (l, t)),
            (Handle::N, (cx, t)),
            (Handle::NE, (rt, t)),
            (Handle::E, (rt, cy)),
            (Handle::SE, (rt, b)),
            (Handle::S, (cx, b)),
            (Handle::SW, (l, b)),
            (Handle::W, (l, cy)),
        ]
    }

    fn hit_handle(&self, p: (f32, f32)) -> Option<Handle> {
        let r = self.sel?;
        let reach = 8.0 * self.ui;
        for (h, (x, y)) in self.handles(r) {
            if (p.0 - x).abs() <= reach && (p.1 - y).abs() <= reach {
                return Some(h);
            }
        }
        // Edges are grabbable too, not just the little squares.
        let edge = 4.0 * self.ui;
        let inside_y = p.1 > r.top() && p.1 < r.bottom();
        let inside_x = p.0 > r.left() && p.0 < r.right();
        if inside_y && (p.0 - r.left()).abs() < edge {
            return Some(Handle::W);
        }
        if inside_y && (p.0 - r.right()).abs() < edge {
            return Some(Handle::E);
        }
        if inside_x && (p.1 - r.top()).abs() < edge {
            return Some(Handle::N);
        }
        if inside_x && (p.1 - r.bottom()).abs() < edge {
            return Some(Handle::S);
        }
        None
    }

    fn buttons(&self) -> Vec<Btn> {
        let mut v: Vec<Btn> = Tool::ALL.iter().map(|t| Btn::Tool(*t)).collect();
        v.push(Btn::Color);
        if matches!(self.tool, Some(Tool::Rect) | Some(Tool::Ellipse)) {
            v.push(Btn::Fill);
        }
        v.push(Btn::Dropper);
        v.push(Btn::Settings);
        v.extend([Btn::Undo, Btn::Redo, Btn::Copy, Btn::Save]);
        v
    }

    /// Main toolbar rect plus every button (main bar and the small record bar).
    /// The main bar sits under the selection's right edge; the record bar sits
    /// above its top-right corner. Both stay on the selection's monitor: when
    /// there is no room outside the selection (a full-screen capture), they
    /// move inside it instead of off the screen.
    fn toolbar(&self) -> Option<(Rect, Vec<(Btn, Rect)>)> {
        let (bar, _, out) = self.bars()?;
        Some((bar, out))
    }

    /// The small pills above the selection: record (GIF / video), then close.
    fn top_bars(&self) -> Vec<Rect> {
        self.bars().map(|(_, t, _)| t).unwrap_or_default()
    }

    /// The record pill, for tests.
    #[cfg(test)]
    fn recbar_rect(&self) -> Option<Rect> {
        self.top_bars().first().copied()
    }

    /// (main toolbar, the top-right pills, every button with its rect)
    #[allow(clippy::type_complexity)]
    fn bars(&self) -> Option<(Rect, Vec<Rect>, Vec<(Btn, Rect)>)> {
        let sel = self.sel?;
        if matches!(self.drag, Drag::Select { .. }) || self.mode == Mode::Pick {
            return None;
        }
        let u = self.ui;
        let bs = 32.0 * u;
        let gap = 2.0 * u;
        let pad = 5.0 * u;
        let sep = 9.0 * u;
        let margin = 8.0 * u;
        let h = bs + pad * 2.0;
        // The monitor the selection is on; bars never leave it.
        let mon = self.monitor_at((
            sel.left() + sel.width() / 2.0,
            sel.top() + sel.height() / 2.0,
        ));
        let fit_x = |want: f32, w: f32| {
            want.clamp(
                mon.left() + margin,
                (mon.right() - w - margin).max(mon.left() + margin),
            )
        };

        // Main bar: below, else above, else inside the bottom edge.
        let btns = self.buttons();
        let seps = 2.0; // after the tools, after the colour group
        let w = btns.len() as f32 * bs + (btns.len() - 1) as f32 * gap + pad * 2.0 + seps * sep;
        let x = fit_x(sel.right() - w, w);
        let y = if sel.bottom() + margin + h <= mon.bottom() - margin {
            sel.bottom() + margin
        } else if sel.top() - margin - h >= mon.top() + margin {
            sel.top() - margin - h
        } else {
            (sel.bottom() - h - margin).clamp(
                mon.top() + margin,
                (mon.bottom() - h - margin).max(mon.top() + margin),
            )
        };
        let bar = Rect::from_xywh(x, y, w, h)?;
        let mut out = Vec::new();
        let mut cx = x + pad;
        for b in btns {
            if b == Btn::Color || b == Btn::Undo {
                cx += sep;
            }
            out.push((b, Rect::from_xywh(cx, y + pad, bs, bs)?));
            cx += bs + gap;
        }

        // Top-right: the record pill, then the close button in a pill of its
        // own at the very right. Above the selection, else inside its top edge.
        let rw = 2.0 * bs + gap + pad * 2.0;
        let cw = bs + pad * 2.0;
        let split = 6.0 * u;
        let total = rw + split + cw;
        let tx = fit_x(sel.right() - total, total);
        let mut ty = if sel.top() - margin - h >= mon.top() + margin {
            sel.top() - margin - h
        } else {
            (sel.top() + margin).min(mon.bottom() - h - margin)
        };
        // Never on top of the main bar (tiny selections, or both inside).
        if ty < bar.bottom() && ty + h > bar.top() && tx < bar.right() && tx + total > bar.left() {
            ty = if bar.top() - h - gap >= mon.top() {
                bar.top() - h - gap
            } else {
                bar.bottom() + gap
            };
        }
        let rec = Rect::from_xywh(tx, ty, rw, h)?;
        let close = Rect::from_xywh(tx + rw + split, ty, cw, h)?;
        out.push((Btn::RecGif, Rect::from_xywh(tx + pad, ty + pad, bs, bs)?));
        out.push((
            Btn::RecVideo,
            Rect::from_xywh(tx + pad + bs + gap, ty + pad, bs, bs)?,
        ));
        out.push((
            Btn::Close,
            Rect::from_xywh(close.left() + pad, ty + pad, bs, bs)?,
        ));
        Some((bar, vec![rec, close], out))
    }

    fn panel(&self) -> Option<PanelLayout> {
        if !self.panel_open {
            return None;
        }
        let (bar, btns) = self.toolbar()?;
        let anchor = btns.iter().find(|(b, _)| *b == Btn::Color)?.1;
        let u = self.ui;
        let sw = 22.0 * u;
        let gap = 6.0 * u;
        let pad = 12.0 * u;
        let cols = 8.0;
        let inner_w = cols * sw + (cols - 1.0) * gap;
        let label_h = 16.0 * u;
        let wheel = 112.0 * u;
        let saved_rows = ((self.store.saved.len() + 1) as f32 / cols).ceil().max(1.0);
        let h = pad
            + label_h
            + sw
            + gap
            + label_h
            + sw
            + gap
            + label_h
            + saved_rows * (sw + gap)
            + gap
            + wheel
            + gap * 2.0
            + label_h
            + 14.0 * u
            + pad;
        let w = inner_w + pad * 2.0;
        let (fw, fh) = (self.full_w as f32, self.full_h as f32);
        let x =
            (anchor.left() - w / 2.0 + anchor.width() / 2.0).clamp(4.0, (fw - w - 4.0).max(4.0));
        let mut y = bar.top() - h - 6.0 * u;
        if y < 4.0 {
            y = (bar.bottom() + 6.0 * u).min(fh - h - 4.0).max(4.0);
        }
        let rect = Rect::from_xywh(x, y, w, h)?;
        let mut swatches = Vec::new();
        let mut labels = Vec::new();
        let left = x + pad;
        let mut cy = y + pad;

        labels.push((left, cy, "Colours"));
        cy += label_h;
        let palette: Vec<Rgb> = self
            .cfg
            .look
            .palette
            .iter()
            .filter_map(|s| Rgb::parse(s))
            .collect();
        for (i, c) in palette.iter().take(8).enumerate() {
            swatches.push((
                Rect::from_xywh(left + i as f32 * (sw + gap), cy, sw, sw)?,
                *c,
                false,
            ));
        }
        cy += sw + gap;

        labels.push((left, cy, "Recent"));
        cy += label_h;
        for (i, c) in self.store.recent.iter().take(8).enumerate() {
            swatches.push((
                Rect::from_xywh(left + i as f32 * (sw + gap), cy, sw, sw)?,
                *c,
                false,
            ));
        }
        cy += sw + gap;

        labels.push((left, cy, "Saved  (right-click to remove)"));
        cy += label_h;
        let mut i = 0usize;
        for c in &self.store.saved {
            let (col, row) = (i % 8, i / 8);
            swatches.push((
                Rect::from_xywh(
                    left + col as f32 * (sw + gap),
                    cy + row as f32 * (sw + gap),
                    sw,
                    sw,
                )?,
                *c,
                true,
            ));
            i += 1;
        }
        let (col, row) = (i % 8, i / 8);
        let add = Rect::from_xywh(
            left + col as f32 * (sw + gap),
            cy + row as f32 * (sw + gap),
            sw,
            sw,
        )?;
        cy += saved_rows * (sw + gap) + gap;

        let wheel_r = Rect::from_xywh(left, cy, wheel, wheel)?;
        let value = Rect::from_xywh(left + wheel + gap * 2.0, cy, 14.0 * u, wheel)?;
        let preview = Rect::from_xywh(
            value.right() + gap * 2.0,
            cy,
            inner_w - wheel - gap * 4.0 - 14.0 * u,
            44.0 * u,
        )?;
        cy += wheel + gap * 2.0;
        labels.push((left, cy, "Size"));
        cy += label_h;
        let width = Rect::from_xywh(left, cy, inner_w, 14.0 * u)?;

        // Eyedropper under the hex code, in the preview column.
        let dropper = Rect::from_xywh(preview.x(), preview.y() + 84.0 * u, 26.0 * u, 26.0 * u)?;
        Some(PanelLayout {
            rect,
            swatches,
            add,
            dropper,
            wheel: wheel_r,
            value,
            preview,
            width,
            labels,
        })
    }

    fn panel_hit(&self, p: (f32, f32)) -> Option<PanelHit> {
        let pl = self.panel()?;
        if !rect_contains(&pl.rect, p) {
            return None;
        }
        for (r, c, saved) in &pl.swatches {
            if rect_contains(r, p) {
                return Some(PanelHit::Swatch(*c, *saved));
            }
        }
        if rect_contains(&pl.add, p) {
            return Some(PanelHit::AddSaved);
        }
        if rect_contains(&pl.dropper, p) {
            return Some(PanelHit::Dropper);
        }
        let (cx, cy) = (
            pl.wheel.left() + pl.wheel.width() / 2.0,
            pl.wheel.top() + pl.wheel.height() / 2.0,
        );
        if ((p.0 - cx).powi(2) + (p.1 - cy).powi(2)).sqrt() <= pl.wheel.width() / 2.0 {
            return Some(PanelHit::Wheel);
        }
        if rect_contains(&pl.value, p) {
            return Some(PanelHit::Value);
        }
        let mut wr = pl.width;
        wr = Rect::from_xywh(wr.x(), wr.y() - 6.0, wr.width(), wr.height() + 12.0).unwrap_or(wr);
        if rect_contains(&wr, p) {
            return Some(PanelHit::Width);
        }
        Some(PanelHit::Inside)
    }

    fn set_color(&mut self, c: Rgb, from_wheel: bool) {
        self.color = c;
        // Remembered right away, so it survives a cancel or a restart.
        self.store.current = c;
        if !from_wheel {
            self.hsv = c.to_hsv();
        }
        self.dirty = true;
    }

    fn commit_color_use(&mut self) {
        self.store.use_color(self.color);
    }

    fn wheel_pick(&mut self, p: (f32, f32)) {
        let Some(pl) = self.panel() else { return };
        let r = pl.wheel.width() / 2.0;
        let (cx, cy) = (pl.wheel.left() + r, pl.wheel.top() + r);
        let (dx, dy) = (p.0 - cx, p.1 - cy);
        let h = dy.atan2(dx).to_degrees().rem_euclid(360.0);
        let s = ((dx * dx + dy * dy).sqrt() / r).min(1.0);
        self.hsv = (h, s, self.hsv.2.max(0.05));
        let c = Rgb::from_hsv(self.hsv.0, self.hsv.1, self.hsv.2);
        self.set_color(c, true);
    }

    fn value_pick(&mut self, p: (f32, f32)) {
        let Some(pl) = self.panel() else { return };
        let v = 1.0 - ((p.1 - pl.value.top()) / pl.value.height()).clamp(0.0, 1.0);
        self.hsv.2 = v;
        let c = Rgb::from_hsv(self.hsv.0, self.hsv.1, v);
        self.set_color(c, true);
    }

    fn width_pick(&mut self, p: (f32, f32)) {
        let Some(pl) = self.panel() else { return };
        let k = ((p.0 - pl.width.left()) / pl.width.width()).clamp(0.0, 1.0);
        self.width = (1.0 + k * 39.0).round();
        self.size_hint_at = Some(Instant::now());
        self.dirty = true;
    }

    /// The monitor under `p`, clipped to the overlay, or the whole overlay.
    fn monitor_at(&self, p: (f32, f32)) -> Rect {
        let full =
            Rect::from_xywh(0.0, 0.0, self.full_w as f32, self.full_h as f32).expect("frame rect");
        self.monitors
            .iter()
            .find(|r| rect_contains(r, p))
            .and_then(|r| self.clamp_sel(*r))
            .unwrap_or(full)
    }

    fn clamp_sel(&self, r: Rect) -> Option<Rect> {
        let (fw, fh) = (self.full_w as f32, self.full_h as f32);
        Rect::from_ltrb(
            r.left().max(0.0),
            r.top().max(0.0),
            r.right().min(fw),
            r.bottom().min(fh),
        )
    }

    fn sample(&self, p: (f32, f32)) -> Rgb {
        let (x, y) = ((p.0 * self.scale) as i64, (p.1 * self.scale_y) as i64);
        if x < 0 || y < 0 {
            return Rgb::BLACK;
        }
        let px = self.px(x as u32, y as u32);
        Rgb(px[0], px[1], px[2])
    }

    // ---------- shapes ----------

    fn start_shape(&mut self, tool: Tool, p: (f32, f32)) {
        // Sizes are in screen pixels, so scale them up on high-DPI screens.
        let (c, w) = (self.color, self.width * self.ui);
        self.current = Some(match tool {
            Tool::Pen => Shape::Pen {
                pts: vec![p],
                color: c,
                width: w,
            },
            Tool::Marker => Shape::Marker {
                pts: vec![p],
                color: c,
                width: w,
            },
            Tool::Line => Shape::Line {
                a: p,
                b: p,
                color: c,
                width: w,
            },
            Tool::Arrow => Shape::Arrow {
                a: p,
                b: p,
                color: c,
                width: w,
            },
            Tool::Rect => Shape::Rect {
                a: p,
                b: p,
                color: c,
                width: w,
                filled: self.filled,
            },
            Tool::Ellipse => Shape::Ellipse {
                a: p,
                b: p,
                color: c,
                width: w,
                filled: self.filled,
            },
            Tool::Pixelate => Shape::Pixelate {
                a: p,
                b: p,
                block: (6.0 + w * 1.5) as u32,
            },
            Tool::Text => {
                self.editing_text = true;
                Shape::Text {
                    pos: p,
                    text: String::new(),
                    color: c,
                    size: shapes::text_size(self.width) * self.ui,
                }
            }
            Tool::Counter => {
                let s = Shape::Counter {
                    at: p,
                    n: self.counter,
                    color: c,
                    size: 18.0 + w * 3.0,
                };
                self.counter += 1;
                self.shapes.push(s);
                self.redo.clear();
                self.commit_color_use();
                return;
            }
        });
        self.commit_color_use();
    }

    fn update_shape(&mut self, p: (f32, f32)) {
        let shift = self.mods.shift_key();
        match &mut self.current {
            Some(Shape::Pen { pts, .. }) | Some(Shape::Marker { pts, .. }) => {
                if let Some(last) = pts.last()
                    && (last.0 - p.0).abs() + (last.1 - p.1).abs() >= 1.5
                {
                    pts.push(p);
                }
            }
            Some(Shape::Line { a, b, .. }) | Some(Shape::Arrow { a, b, .. }) => {
                *b = if shift {
                    shapes::constrain(*a, p, false)
                } else {
                    p
                };
            }
            Some(Shape::Rect { a, b, .. })
            | Some(Shape::Ellipse { a, b, .. })
            | Some(Shape::Pixelate { a, b, .. }) => {
                *b = if shift {
                    shapes::constrain(*a, p, true)
                } else {
                    p
                };
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn finish_shape(&mut self) {
        if self.editing_text {
            return;
        }
        if let Some(s) = self.current.take()
            && !s.is_empty()
        {
            self.shapes.push(s);
            self.redo.clear();
        }
        self.dirty = true;
    }

    fn commit_text(&mut self) {
        if self.editing_text {
            self.editing_text = false;
            if let Some(s) = self.current.take()
                && !s.is_empty()
            {
                self.shapes.push(s);
                self.redo.clear();
            }
            self.dirty = true;
        }
    }

    fn undo(&mut self) {
        if self.editing_text {
            self.editing_text = false;
            self.current = None;
        } else if let Some(s) = self.shapes.pop() {
            if matches!(s, Shape::Counter { .. }) {
                self.counter = self.counter.saturating_sub(1).max(1);
            }
            self.redo.push(s);
        }
        self.dirty = true;
    }

    fn redo(&mut self) {
        if let Some(s) = self.redo.pop() {
            if matches!(s, Shape::Counter { .. }) {
                self.counter += 1;
            }
            self.shapes.push(s);
        }
        self.dirty = true;
    }

    /// Final image: the selected region at full screenshot resolution, with drawings.
    pub fn export(&mut self) -> Option<Image> {
        self.commit_text();
        let sel = self.sel?;
        let (s, sy) = (self.scale, self.scale_y);
        let x = ((sel.left() * s).round().max(0.0) as u32).min(self.shot.width.saturating_sub(1));
        let y = ((sel.top() * sy).round().max(0.0) as u32).min(self.shot.height.saturating_sub(1));
        let w = ((sel.width() * s).round() as u32)
            .min(self.shot.width.saturating_sub(x))
            .max(1);
        let h = ((sel.height() * sy).round() as u32)
            .min(self.shot.height.saturating_sub(y))
            .max(1);
        let mut out = Pixmap::new(w, h)?;
        // Copy the original pixels straight across.
        {
            let dst = out.data_mut();
            for row in 0..h {
                let src_i = (((y + row) * self.shot.width + x) * 4) as usize;
                let dst_i = (row * w * 4) as usize;
                dst[dst_i..dst_i + (w * 4) as usize]
                    .copy_from_slice(&self.src_rgba()[src_i..src_i + (w * 4) as usize]);
            }
        }
        let t = Transform::from_row(s, 0.0, 0.0, sy, -(x as f32), -(y as f32));
        for shape in &self.shapes {
            shape.draw(&mut out, t, &mut self.font, &self.base);
        }
        // Back to straight alpha for PNG/clipboard (all opaque anyway).
        let rgba = out
            .pixels()
            .iter()
            .flat_map(|p| {
                let c = p.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect();
        Some(Image {
            width: w,
            height: h,
            rgba,
        })
    }

    fn remember(&mut self) {
        self.store.current = self.color;
        self.store.width = self.width;
        self.store.filled = self.filled;
        self.store.tool = self.tool.map(|t| t.id().to_string()).unwrap_or_default();
    }

    pub fn toast(&mut self, text: impl Into<String>, swatch: Option<Rgb>) {
        self.toast = Some((text.into(), swatch, Instant::now()));
        self.dirty = true;
    }

    /// Start the short fade-out. Used after a picker copy so you see what was copied.
    pub fn close_soon(&mut self) {
        self.closing = Some(Instant::now());
        self.dirty = true;
    }

    fn finish(&mut self, which: fn(Image) -> Outcome) -> Outcome {
        self.remember();
        match self.export() {
            Some(img) => which(img),
            None => Outcome::Continue,
        }
    }

    fn press_button(&mut self, b: Btn) -> Outcome {
        match b {
            Btn::Tool(t) => {
                self.commit_text();
                // Slide the highlight over from the tool that was active.
                let from = self.tool.and_then(|old| {
                    self.toolbar()?
                        .1
                        .into_iter()
                        .find(|(b, _)| *b == Btn::Tool(old))
                        .map(|(_, r)| r)
                });
                self.tool = if self.tool == Some(t) { None } else { Some(t) };
                self.store.tool = self.tool.map(|t| t.id().to_string()).unwrap_or_default();
                self.tool_anim = match (from, self.tool) {
                    (Some(r), Some(_)) => Some((r, Instant::now())),
                    _ => None,
                };
                self.eyedrop = false;
                self.reopen_panel = false;
            }
            Btn::Color => {
                self.panel_open = !self.panel_open;
                self.settings_open = false;
                self.panel_at = Instant::now();
            }
            Btn::Fill => self.filled = !self.filled,
            Btn::Dropper => {
                self.eyedrop = !self.eyedrop;
                self.reopen_panel = false;
            }
            Btn::Undo => self.undo(),
            Btn::Redo => self.redo(),
            Btn::Copy => return self.finish(Outcome::Copy),
            Btn::Save => return self.finish(Outcome::Save),
            Btn::Close => return Outcome::Cancel,
            Btn::RecGif => return self.record_outcome(RecKind::Gif),
            Btn::RecVideo => return self.record_outcome(RecKind::Video),
            Btn::Settings => {
                self.settings_open = !self.settings_open;
                self.panel_open = false;
                self.settings_at = Instant::now();
            }
        }
        self.dirty = true;
        Outcome::Continue
    }

    // ---------- darken / blur panel ----------

    fn settings_panel(&self) -> Option<SettingsLayout> {
        if !self.settings_open {
            return None;
        }
        let (bar, btns) = self.toolbar()?;
        let anchor = btns.iter().find(|(b, _)| *b == Btn::Settings)?.1;
        let u = self.ui;
        let pad = 14.0 * u;
        let w = 250.0 * u;
        let row = 46.0 * u;
        let h = pad * 2.0 + row * 2.0 + 30.0 * u;
        let (fw, fh) = (self.full_w as f32, self.full_h as f32);
        let x =
            (anchor.left() + anchor.width() / 2.0 - w / 2.0).clamp(4.0, (fw - w - 4.0).max(4.0));
        let mut y = bar.top() - h - 6.0 * u;
        if y < 4.0 {
            y = (bar.bottom() + 6.0 * u).min(fh - h - 4.0).max(4.0);
        }
        let rect = Rect::from_xywh(x, y, w, h)?;
        let left = x + pad;
        let inner = w - pad * 2.0;
        let dim = Rect::from_xywh(left, y + pad + 20.0 * u, inner, 14.0 * u)?;
        let blur = Rect::from_xywh(left, y + pad + row + 20.0 * u, inner, 14.0 * u)?;
        let anim = Rect::from_xywh(left, y + pad + row * 2.0 + 4.0 * u, inner, 22.0 * u)?;
        Some(SettingsLayout {
            rect,
            dim,
            blur,
            anim,
        })
    }

    fn settings_hit(&self, p: (f32, f32)) -> Option<SettingsHit> {
        let sp = self.settings_panel()?;
        if !rect_contains(&sp.rect, p) {
            return None;
        }
        let grow = |r: Rect| {
            Rect::from_xywh(
                r.x() - 6.0,
                r.y() - 8.0,
                r.width() + 12.0,
                r.height() + 16.0,
            )
            .unwrap_or(r)
        };
        Some(if rect_contains(&grow(sp.dim), p) {
            SettingsHit::Dim
        } else if rect_contains(&grow(sp.blur), p) {
            SettingsHit::Blur
        } else if rect_contains(&sp.anim, p) {
            SettingsHit::Anim
        } else {
            SettingsHit::Inside
        })
    }

    fn settings_click(&mut self, hit: SettingsHit, p: (f32, f32)) {
        match hit {
            SettingsHit::Dim => {
                self.drag = Drag::Dim;
                self.dim_pick(p);
            }
            SettingsHit::Blur => {
                self.drag = Drag::Blur;
                self.blur_pick(p, false);
            }
            SettingsHit::Anim => {
                self.cfg.look.animations = !self.cfg.look.animations;
                self.cfg_changed = true;
            }
            SettingsHit::Inside => {}
        }
        self.dirty = true;
    }

    fn slider_value(r: Rect, p: (f32, f32)) -> f32 {
        ((p.0 - r.left()) / r.width()).clamp(0.0, 1.0)
    }

    fn dim_pick(&mut self, p: (f32, f32)) {
        let Some(sp) = self.settings_panel() else {
            return;
        };
        // 0 to 90%: fully black would hide what you're selecting around.
        let v = (Self::slider_value(sp.dim, p) * 0.9 * 100.0).round() / 100.0;
        if (v - self.cfg.look.dim).abs() > f32::EPSILON {
            self.cfg.look.dim = v;
            self.cfg_changed = true;
            self.full_dirty = true;
        }
    }

    /// `done` is true on mouse release, which always applies the final value.
    fn blur_pick(&mut self, p: (f32, f32), done: bool) {
        let Some(sp) = self.settings_panel() else {
            return;
        };
        let v = (Self::slider_value(sp.blur, p) * 40.0).round() as u32;
        if v != self.cfg.look.blur {
            self.cfg.look.blur = v;
            self.cfg_changed = true;
        }
        // Rebuilding the blur costs a few tens of ms, so while dragging only
        // do it every so often.
        let due = self
            .blur_done_at
            .is_none_or(|t| t.elapsed() > Duration::from_millis(90));
        if done || due {
            self.blurred = None;
            self.full_dirty = true;
        }
    }

    /// Settings changed with the sliders, to be saved by the app.
    pub fn changed_config(&self) -> Option<&Config> {
        self.cfg_changed.then_some(&self.cfg)
    }

    fn ensure_blur(&mut self) {
        let want = self.cfg.look.blur > 0 && self.sel.is_some();
        if !want {
            return;
        }
        if self.blurred.is_none() {
            self.blurred = Some(crate::blur::blur(&self.base, self.cfg.look.blur));
            self.blur_done_at = Some(Instant::now());
        }
    }

    /// Fills `dst` (a `w`x`h` region at (x, y) of the screen) with the
    /// background: blurred outside the selection when blur is on.
    fn paint_background(&self, dst: &mut [u8], x: u32, y: u32, w: u32, h: u32) {
        let fw = self.full_w;
        match (&self.blurred, self.shown_sel()) {
            (Some(bl), Some(sel)) if self.cfg.look.blur > 0 => {
                copy_rect(bl.data(), fw, (x, y), dst, w, (0, 0), (w, h));
                // Sharp pixels inside the selection.
                let l = (sel.left().floor().max(x as f32) as u32).min(x + w);
                let t = (sel.top().floor().max(y as f32) as u32).min(y + h);
                let r = (sel.right().ceil().max(0.0) as u32).min(x + w);
                let b = (sel.bottom().ceil().max(0.0) as u32).min(y + h);
                if r > l && b > t {
                    copy_rect(
                        self.base.data(),
                        fw,
                        (l, t),
                        dst,
                        w,
                        (l - x, t - y),
                        (r - l, b - t),
                    );
                }
            }
            _ => copy_rect(self.base.data(), fw, (x, y), dst, w, (0, 0), (w, h)),
        }
    }

    fn draw_settings(&mut self) {
        let Some(sp) = self.settings_panel() else {
            return;
        };
        let u = self.ui;
        let k = 1.0;
        let dy = 0.0;
        let shift =
            |r: Rect| Rect::from_xywh(r.x(), r.y() + dy, r.width(), r.height()).unwrap_or(r);
        fill_rrect(
            self.xf,
            &mut self.frame,
            shift(sp.rect),
            10.0 * u,
            with_alpha(UI_BG, k),
        );
        let fs = 12.0 * u;
        let dim_label = format!(
            "Darken outside   {}%",
            (self.cfg.look.dim * 100.0).round() as u32
        );
        let blur_label = if self.cfg.look.blur == 0 {
            "Blur outside   off".to_string()
        } else {
            format!("Blur outside   {}", self.cfg.look.blur)
        };
        let dim_v = self.cfg.look.dim / 0.9;
        let blur_v = self.cfg.look.blur as f32 / 40.0;
        for (r, label, v) in [(sp.dim, dim_label, dim_v), (sp.blur, blur_label, blur_v)] {
            let r = shift(r);
            self.font.draw(
                &mut self.frame,
                &label,
                r.x(),
                r.y() - 19.0 * u,
                fs,
                with_alpha(UI_TEXT, k),
            );
            let track = Rect::from_xywh(
                r.x(),
                r.y() + r.height() / 2.0 - 2.0 * u,
                r.width(),
                4.0 * u,
            )
            .unwrap_or(r);
            fill_rrect(
                self.xf,
                &mut self.frame,
                track,
                2.0 * u,
                [255, 255, 255, (50.0 * k) as u8],
            );
            let filled = Rect::from_xywh(
                track.x(),
                track.y(),
                (track.width() * v).max(1.0),
                track.height(),
            )
            .unwrap_or(track);
            fill_rrect(
                self.xf,
                &mut self.frame,
                filled,
                2.0 * u,
                rgba(self.accent, 0.8 * k),
            );
            let kx = r.x() + v.clamp(0.0, 1.0) * r.width();
            if let Some(c) = PathBuilder::from_circle(kx, r.y() + r.height() / 2.0, 6.5 * u) {
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(255, 255, 255, (255.0 * k) as u8);
                self.frame
                    .fill_path(&c, &p, FillRule::Winding, self.xf, None);
            }
        }
        // Animations toggle as a small switch.
        let a = shift(sp.anim);
        self.font.draw(
            &mut self.frame,
            "Animations",
            a.x(),
            a.y() + 3.0 * u,
            fs,
            with_alpha(UI_TEXT, k),
        );
        let sw =
            Rect::from_xywh(a.right() - 36.0 * u, a.y() + 2.0 * u, 36.0 * u, 18.0 * u).unwrap_or(a);
        let on = self.cfg.look.animations;
        let bg = if on {
            rgba(self.accent, k)
        } else {
            [255, 255, 255, (50.0 * k) as u8]
        };
        fill_rrect(self.xf, &mut self.frame, sw, 9.0 * u, bg);
        let kx = if on {
            sw.right() - 9.0 * u
        } else {
            sw.left() + 9.0 * u
        };
        if let Some(c) = PathBuilder::from_circle(kx, sw.y() + 9.0 * u, 6.5 * u) {
            let mut p = Paint::default();
            p.anti_alias = true;
            p.set_color_rgba8(255, 255, 255, (255.0 * k) as u8);
            self.frame
                .fill_path(&c, &p, FillRule::Winding, self.xf, None);
        }
    }

    /// Mouse cursor that fits what a click would do here.
    pub fn cursor(&self) -> winit::window::CursorIcon {
        use winit::window::CursorIcon as C;
        let p = self.mouse;
        if self.mode == Mode::Pick || self.eyedrop {
            return C::Crosshair;
        }
        let handle_icon = |h: Handle| match h {
            Handle::N | Handle::S => C::NsResize,
            Handle::E | Handle::W => C::EwResize,
            Handle::NE | Handle::SW => C::NeswResize,
            Handle::NW | Handle::SE => C::NwseResize,
        };
        match self.drag {
            Drag::Move { .. } => return C::Grabbing,
            Drag::Resize { handle, .. } => return handle_icon(handle),
            Drag::Select { .. } | Drag::Draw => return C::Crosshair,
            Drag::Wheel | Drag::Value | Drag::Width | Drag::Dim | Drag::Blur => return C::Default,
            Drag::None => {}
        }
        if self.panel_hit(p).is_some()
            || self
                .toolbar()
                .is_some_and(|(bar, _)| rect_contains(&bar, p))
            || self.top_bars().iter().any(|r| rect_contains(r, p))
        {
            return if self.hover.is_some() {
                C::Pointer
            } else {
                C::Default
            };
        }
        if let Some(h) = self.hit_handle(p) {
            return handle_icon(h);
        }
        if self.sel.is_some_and(|r| rect_contains(&r, p)) {
            return match self.tool {
                None => C::Move,
                Some(Tool::Text) => C::Text,
                Some(_) => C::Crosshair,
            };
        }
        C::Crosshair
    }

    // ---------- input ----------

    /// Opens the darken/blur sliders (used by the preview renderer).
    pub fn open_settings(&mut self) {
        self.press_button(Btn::Settings);
    }

    /// Selection as drawn: mid-glide when it just jumped, otherwise the real one.
    fn shown_sel(&self) -> Option<Rect> {
        match (self.sel, self.sel_anim) {
            (Some(to), Some((from, at))) if self.anim() => {
                let k = at.elapsed().as_secs_f32() / (SEL_ANIM_MS as f32 / 1000.0);
                if k >= 1.0 {
                    Some(to)
                } else {
                    Some(lerp_rect(from, to, ease(k)))
                }
            }
            (s, _) => s,
        }
    }

    /// Move the selection somewhere new with a short glide.
    fn glide_to(&mut self, new: Rect) {
        let from = self.shown_sel().or_else(|| {
            let (x, y) = self.mouse;
            Rect::from_xywh(x, y, 1.0, 1.0)
        });
        self.sel_anim = from.map(|f| (f, Instant::now()));
        self.sel = Some(new);
    }

    /// Opened from a record hotkey: recording starts as soon as an area is picked.
    /// Opened from the quick-screenshot hotkey: copy as soon as an area is picked.
    pub fn set_quick_mode(&mut self) {
        self.quick_mode = true;
    }

    pub fn set_record_mode(&mut self, kind: RecKind) {
        self.record_mode = Some(kind);
    }

    /// The selected area in screenshot pixels, for recording.
    fn record_outcome(&mut self, kind: RecKind) -> Outcome {
        self.commit_text();
        let Some(sel) = self.sel else {
            return Outcome::Continue;
        };
        let (s, sy) = (self.scale, self.scale_y);
        let x = ((sel.left() * s).round().max(0.0) as u32).min(self.shot.width.saturating_sub(1));
        let y = ((sel.top() * sy).round().max(0.0) as u32).min(self.shot.height.saturating_sub(1));
        let w = ((sel.width() * s).round() as u32)
            .min(self.shot.width.saturating_sub(x))
            .max(2);
        let h = ((sel.height() * sy).round() as u32)
            .min(self.shot.height.saturating_sub(y))
            .max(2);
        self.remember();
        Outcome::Record { kind, x, y, w, h }
    }

    pub fn mouse_pos(&self) -> (f32, f32) {
        self.mouse
    }

    pub fn modifiers(&mut self, m: ModifiersState) {
        self.mods = m;
    }

    pub fn mouse_move(&mut self, p: (f32, f32)) -> Outcome {
        self.mouse = p;
        if self.closing.is_some() {
            return Outcome::Continue;
        }
        if self.mode == Mode::Capture && self.sel.is_none() && self.drag == Drag::None {
            // The window under the cursor only lights up after 2 seconds on it,
            // so it doesn't get in the way while aiming for a selection.
            let w = self.window_at(p);
            if w != self.win_candidate {
                self.win_candidate = w;
                self.win_since = Instant::now();
                if self.hover_win.is_some() {
                    self.hover_win = None;
                    self.dirty = true;
                }
            }
        }
        match self.drag {
            Drag::Select { from } => {
                self.sel = Rect::from_ltrb(
                    from.0.min(p.0),
                    from.1.min(p.1),
                    from.0.max(p.0).max(from.0.min(p.0) + 1.0),
                    from.1.max(p.1).max(from.1.min(p.1) + 1.0),
                )
                .and_then(|r| self.clamp_sel(r));
            }
            Drag::Move { grab, orig } => {
                let (fw, fh) = (self.full_w as f32, self.full_h as f32);
                let nx = (orig.left() + p.0 - grab.0).clamp(0.0, (fw - orig.width()).max(0.0));
                let ny = (orig.top() + p.1 - grab.1).clamp(0.0, (fh - orig.height()).max(0.0));
                self.sel = Rect::from_xywh(nx, ny, orig.width(), orig.height());
            }
            Drag::Resize { handle, orig } => {
                let (mut l, mut t, mut r, mut b) =
                    (orig.left(), orig.top(), orig.right(), orig.bottom());
                match handle {
                    Handle::N => t = p.1,
                    Handle::S => b = p.1,
                    Handle::E => r = p.0,
                    Handle::W => l = p.0,
                    Handle::NE => {
                        t = p.1;
                        r = p.0
                    }
                    Handle::NW => {
                        t = p.1;
                        l = p.0
                    }
                    Handle::SE => {
                        b = p.1;
                        r = p.0
                    }
                    Handle::SW => {
                        b = p.1;
                        l = p.0
                    }
                }
                // Dragging past the opposite edge flips, like every image editor.
                let (l, r) = (l.min(r), l.max(r).max(l.min(r) + 1.0));
                let (t, b) = (t.min(b), t.max(b).max(t.min(b) + 1.0));
                self.sel = Rect::from_ltrb(l, t, r, b).and_then(|r| self.clamp_sel(r));
            }
            Drag::Draw => self.update_shape(p),
            Drag::Wheel => self.wheel_pick(p),
            Drag::Value => self.value_pick(p),
            Drag::Width => self.width_pick(p),
            Drag::Dim => self.dim_pick(p),
            Drag::Blur => self.blur_pick(p, false),
            Drag::None => {}
        }
        let hover = self.toolbar().and_then(|(_, btns)| {
            btns.into_iter()
                .find(|(_, r)| rect_contains(r, p))
                .map(|(b, _)| b)
        });
        if hover != self.hover {
            self.hover = hover;
            self.hover_since = Instant::now();
        }
        self.dirty = true;
        Outcome::Continue
    }

    pub fn mouse_down(&mut self, right: bool) -> Outcome {
        let p = self.mouse;
        if self.closing.is_some() {
            return Outcome::Continue;
        }
        if self.mode == Mode::Pick {
            let c = self.sample(p);
            let fmt = if right {
                &self.cfg.picker.right_click_format
            } else {
                &self.cfg.picker.click_format
            };
            return Outcome::CopyColor {
                text: c.format(fmt, self.cfg.picker.uppercase_hex),
                color: c,
                keep_open: self.mods.shift_key(),
            };
        }
        if self.eyedrop && !right {
            let c = self.sample(p);
            self.set_color(c, false);
            self.commit_color_use();
            self.store.add_picked(c, self.cfg.picker.history_size);
            self.eyedrop = false;
            if std::mem::take(&mut self.reopen_panel) {
                self.panel_open = true;
                self.panel_at = Instant::now();
            }
            self.toast(
                format!("Picked {}", c.hex(self.cfg.picker.uppercase_hex)),
                Some(c),
            );
            return Outcome::Continue;
        }
        if let Some(hit) = self.settings_hit(p) {
            self.settings_click(hit, p);
            return Outcome::Continue;
        }
        // Colour panel first: it floats above everything.
        if let Some(hit) = self.panel_hit(p) {
            match hit {
                PanelHit::Swatch(c, saved) => {
                    if right && saved {
                        self.store.toggle_saved(c);
                    } else if !right {
                        self.set_color(c, false);
                        self.commit_color_use();
                    }
                }
                PanelHit::Dropper => {
                    // Hide the panel so the whole screen is visible; it comes back
                    // after the pick.
                    self.panel_open = false;
                    self.eyedrop = true;
                    self.reopen_panel = true;
                }
                PanelHit::AddSaved => {
                    if !self.store.saved.contains(&self.color) {
                        self.store.toggle_saved(self.color);
                    }
                }
                PanelHit::Wheel => {
                    self.drag = Drag::Wheel;
                    self.wheel_pick(p);
                }
                PanelHit::Value => {
                    self.drag = Drag::Value;
                    self.value_pick(p);
                }
                PanelHit::Width => {
                    self.drag = Drag::Width;
                    self.width_pick(p);
                }
                PanelHit::Inside => {}
            }
            self.dirty = true;
            return Outcome::Continue;
        }
        if let Some((bar, btns)) = self.toolbar()
            && (rect_contains(&bar, p) || self.top_bars().iter().any(|r| rect_contains(r, p)))
        {
            if right {
                return Outcome::Continue;
            }
            if let Some((b, _)) = btns.into_iter().find(|(_, r)| rect_contains(r, p)) {
                return self.press_button(b);
            }
            return Outcome::Continue;
        }
        if self.panel_open || self.settings_open {
            self.panel_open = false;
            self.settings_open = false;
            self.dirty = true;
            return Outcome::Continue;
        }
        if right {
            // Right click: with nothing selected it takes the monitor under the
            // cursor; otherwise it drops the current tool.
            self.commit_text();
            if self.sel.is_none() {
                self.sel = Some(self.monitor_at(p));
                self.hover_win = None;
                self.toolbar_at = Some(Instant::now());
                if let Some(k) = self.record_mode {
                    return self.record_outcome(k);
                }
                if self.quick_mode {
                    return self.finish(Outcome::Copy);
                }
                if self.tool.is_none() {
                    self.tool = Tool::from_id(&self.store.tool);
                }
            } else if self.tool.is_some() {
                self.tool = None;
            }
            self.dirty = true;
            return Outcome::Continue;
        }
        if let Some(h) = self.hit_handle(p) {
            self.commit_text();
            self.drag = Drag::Resize {
                handle: h,
                orig: self.sel.expect("sel"),
            };
            return Outcome::Continue;
        }
        let inside = self.sel.is_some_and(|r| rect_contains(&r, p));
        if inside {
            if let Some(t) = self.tool {
                self.commit_text();
                self.start_shape(t, p);
                if t != Tool::Text && t != Tool::Counter {
                    self.drag = Drag::Draw;
                }
            } else {
                self.drag = Drag::Move {
                    grab: p,
                    orig: self.sel.expect("sel"),
                };
            }
            self.dirty = true;
            return Outcome::Continue;
        }
        self.commit_text();
        self.drag = Drag::Select { from: p };
        self.hover_win = None;
        self.dirty = true;
        Outcome::Continue
    }

    pub fn mouse_up(&mut self) -> Outcome {
        let was = self.drag;
        let picked = matches!(was, Drag::Select { .. });
        let record_now = picked && self.record_mode.is_some();
        let quick_now = picked && self.quick_mode;
        self.drag = Drag::None;
        match was {
            Drag::Blur => {
                let p = self.mouse;
                self.blur_pick(p, true);
            }
            Drag::Select { from } => {
                let tiny = self.sel.is_none_or(|r| r.width() < 4.0 && r.height() < 4.0)
                    || ((self.mouse.0 - from.0).abs() < 4.0 && (self.mouse.1 - from.1).abs() < 4.0);
                if tiny {
                    // A click takes the window under the cursor, or the monitor
                    // when there is no window there.
                    let m = self
                        .window_at(self.mouse)
                        .unwrap_or_else(|| self.monitor_at(self.mouse));
                    self.sel = Some(m);
                    self.hover_win = None;
                }
                self.toolbar_at = Some(Instant::now());
                // Pick up where you left off: the tool you used last is ready.
                if self.tool.is_none() {
                    self.tool = Tool::from_id(&self.store.tool);
                }
            }
            Drag::Draw => {
                self.finish_shape();
            }
            Drag::Resize { .. } | Drag::Move { .. } => {}
            _ => {}
        }
        self.dirty = true;
        if record_now && let Some(k) = self.record_mode {
            return self.record_outcome(k);
        }
        if quick_now {
            return self.finish(Outcome::Copy);
        }
        Outcome::Continue
    }

    pub fn scroll(&mut self, lines: f32) -> Outcome {
        if self.mode == Mode::Pick || self.eyedrop {
            let z = self.loupe_zoom as f32 + lines.signum() * 2.0;
            self.loupe_zoom = z.clamp(4.0, 30.0) as u32;
        } else {
            self.width = (self.width + lines.signum()).clamp(1.0, 40.0);
            // Scrolling mid-shape (or mid-text) resizes what you're making, live.
            let w = self.width * self.ui;
            match &mut self.current {
                Some(Shape::Text { size, .. }) => *size = shapes::text_size(self.width) * self.ui,
                Some(Shape::Pen { width, .. })
                | Some(Shape::Marker { width, .. })
                | Some(Shape::Line { width, .. })
                | Some(Shape::Arrow { width, .. })
                | Some(Shape::Rect { width, .. })
                | Some(Shape::Ellipse { width, .. }) => *width = w,
                Some(Shape::Pixelate { block, .. }) => *block = (6.0 + w * 1.5) as u32,
                _ => {}
            }
            // The size preview only helps when nothing is being made; otherwise
            // the shape or text itself already shows the new size.
            if self.current.is_none() {
                self.size_hint_at = Some(Instant::now());
            } else {
                self.size_hint_at = None;
            }
        }
        self.dirty = true;
        Outcome::Continue
    }

    pub fn key(&mut self, key: &Key, text: Option<&str>) -> Outcome {
        self.key_with(key, text, None)
    }

    /// `physical` is the key's US-layout letter, used when the layout gives a
    /// non-Latin character (see `keys::physical_name`).
    pub fn key_with(&mut self, key: &Key, text: Option<&str>, physical: Option<String>) -> Outcome {
        if self.closing.is_some() {
            return Outcome::Continue;
        }
        let name = key_name(key).filter(|n| n.is_ascii()).or(physical);
        let mods = self.mods;
        let is = |b: &Option<Binding>| match (b, &name) {
            (Some(b), Some(n)) => b.matches(n, mods),
            _ => false,
        };

        if self.editing_text {
            let ctrl = mods.control_key() || mods.super_key();
            match key {
                Key::Named(NamedKey::Escape) => {
                    self.commit_text();
                    return Outcome::Continue;
                }
                Key::Named(NamedKey::Enter) if ctrl => {
                    self.commit_text();
                    return Outcome::Continue;
                }
                Key::Named(NamedKey::Enter) => {
                    if let Some(Shape::Text { text, .. }) = &mut self.current {
                        text.push('\n');
                    }
                }
                Key::Named(NamedKey::Backspace) => {
                    if let Some(Shape::Text { text, .. }) = &mut self.current {
                        text.pop();
                    }
                }
                // AltGr arrives as Ctrl+Alt on Windows; when it produced a character
                // (@, €, {, [ ...) it is typing, not a shortcut.
                _ if ctrl
                    && !(mods.alt_key()
                        && text.is_some_and(|t| t.chars().any(|c| !c.is_control()))) =>
                {
                    // Let shortcuts like Ctrl+C through while typing.
                    if is(&self.keys.copy) {
                        return self.finish(Outcome::Copy);
                    }
                    if is(&self.keys.save_as) {
                        return self.finish(Outcome::SaveAs);
                    }
                    if is(&self.keys.save) {
                        return self.finish(Outcome::Save);
                    }
                    if is(&self.keys.undo)
                        && let Some(Shape::Text { text, .. }) = &mut self.current
                    {
                        text.clear();
                    }
                }
                _ => {
                    if let Some(t) = text
                        && let Some(Shape::Text { text: s, .. }) = &mut self.current
                    {
                        s.extend(t.chars().filter(|c| !c.is_control()));
                    }
                }
            }
            self.dirty = true;
            return Outcome::Continue;
        }

        if self.mode == Mode::Pick {
            let step = if mods.shift_key() { 10.0 } else { 1.0 };
            match key {
                Key::Named(NamedKey::Escape) => return Outcome::Cancel,
                Key::Named(NamedKey::ArrowLeft) => return Outcome::MoveCursor(-step, 0.0),
                Key::Named(NamedKey::ArrowRight) => return Outcome::MoveCursor(step, 0.0),
                Key::Named(NamedKey::ArrowUp) => return Outcome::MoveCursor(0.0, -step),
                Key::Named(NamedKey::ArrowDown) => return Outcome::MoveCursor(0.0, step),
                Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space) => {
                    return self.mouse_down(false);
                }
                _ => {}
            }
            if is(&self.keys.copy) {
                return self.mouse_down(false);
            }
            if let Some(n) = &name
                && let Ok(d) = n.parse::<usize>()
                && (1..=9).contains(&d)
                && let Some(c) = self.store.picked.get(d - 1).copied()
            {
                return Outcome::CopyColor {
                    text: c.format(&self.cfg.picker.click_format, self.cfg.picker.uppercase_hex),
                    color: c,
                    keep_open: false,
                };
            }
            return Outcome::Continue;
        }

        if is(&self.keys.cancel) {
            if self.panel_open || self.settings_open {
                self.panel_open = false;
                self.settings_open = false;
            } else if self.eyedrop {
                self.eyedrop = false;
                self.reopen_panel = false;
                if std::mem::take(&mut self.reopen_panel) {
                    self.panel_open = true;
                }
            } else if self.tool.is_some() && self.sel.is_some() {
                self.tool = None;
            } else {
                return Outcome::Cancel;
            }
            self.dirty = true;
            return Outcome::Continue;
        }
        if matches!(key, Key::Named(NamedKey::Enter)) && self.sel.is_some() {
            return if self.cfg.save.enter_action == "save" {
                self.finish(Outcome::Save)
            } else {
                self.finish(Outcome::Copy)
            };
        }
        if self.sel.is_some() {
            if is(&self.keys.rec_gif) {
                return self.record_outcome(RecKind::Gif);
            }
            if is(&self.keys.rec_video) {
                return self.record_outcome(RecKind::Video);
            }
        }
        if self.sel.is_some() {
            if is(&self.keys.copy) {
                return self.finish(Outcome::Copy);
            }
            if is(&self.keys.save_as) {
                return self.finish(Outcome::SaveAs);
            }
            if is(&self.keys.save) {
                return self.finish(Outcome::Save);
            }
        }
        if is(&self.keys.undo) {
            self.undo();
            return Outcome::Continue;
        }
        if is(&self.keys.redo)
            || (name.as_deref() == Some("z")
                && (mods.control_key() || mods.super_key())
                && mods.shift_key())
        {
            self.redo();
            return Outcome::Continue;
        }
        if is(&self.keys.colors) && self.sel.is_some() {
            return self.press_button(Btn::Color);
        }
        if is(&self.keys.fill) {
            self.filled = !self.filled;
            self.dirty = true;
            return Outcome::Continue;
        }
        if is(&self.keys.dropper) {
            self.eyedrop = !self.eyedrop;
            self.reopen_panel = false;
            self.dirty = true;
            return Outcome::Continue;
        }
        if let Some(n) = &name {
            let hit = self
                .keys
                .tools
                .iter()
                .find(|(b, _)| b.matches(n, mods))
                .map(|(_, t)| *t);
            if let Some(t) = hit {
                if self.sel.is_none() {
                    // Pick a tool before selecting: select the monitor under the cursor first.
                    let m = self.monitor_at(self.mouse);
                    self.sel = Some(m);
                    self.toolbar_at = Some(Instant::now());
                }
                return self.press_button(Btn::Tool(t));
            }
        }
        // Arrow keys nudge the selection, Shift for 10px, Ctrl to resize instead.
        if let (Some(sel), Some(n)) = (self.sel, &name) {
            let step = if mods.shift_key() { 10.0 } else { 1.0 };
            let (dx, dy) = match n.as_str() {
                "left" => (-step, 0.0),
                "right" => (step, 0.0),
                "up" => (0.0, -step),
                "down" => (0.0, step),
                _ => return Outcome::Continue,
            };
            let r = if mods.control_key() {
                Rect::from_xywh(
                    sel.x(),
                    sel.y(),
                    (sel.width() + dx).max(1.0),
                    (sel.height() + dy).max(1.0),
                )
            } else {
                Rect::from_xywh(sel.x() + dx, sel.y() + dy, sel.width(), sel.height())
            };
            if let Some(new) = r.and_then(|r| self.clamp_sel(r)) {
                self.glide_to(new);
            }
            self.dirty = true;
        }
        Outcome::Continue
    }

    // ---------- drawing ----------

    /// Everything on screen that can change from frame to frame, as rough
    /// rectangles. Repainting their old and new spots is enough to keep the
    /// frame correct, so most frames touch a small part of the screen.
    fn ui_rects(&mut self) -> Vec<Rect> {
        let u = self.ui;
        let inflate = |r: Rect, l: f32, t: f32, rr: f32, b: f32| {
            Rect::from_ltrb(r.left() - l, r.top() - t, r.right() + rr, r.bottom() + b)
        };
        let mut v = Vec::new();
        if let Some(s) = self.sel {
            v.extend(inflate(s, 12.0 * u, 48.0 * u, 12.0 * u, 12.0 * u));
        }
        if let Some(s) = self.shown_sel() {
            v.extend(inflate(s, 12.0 * u, 48.0 * u, 12.0 * u, 12.0 * u));
        }
        // The hovered window only needs repainting when it changes.
        if self.hover_win != self.hover_win_drawn {
            v.extend(self.hover_win.and_then(|r| inflate(r, 4.0, 4.0, 4.0, 4.0)));
            v.extend(
                self.hover_win_drawn
                    .and_then(|r| inflate(r, 4.0, 4.0, 4.0, 4.0)),
            );
            self.hover_win_drawn = self.hover_win;
        }
        if let Some((bar, _)) = self.toolbar() {
            v.extend(inflate(bar, 160.0 * u, 60.0 * u, 160.0 * u, 60.0 * u));
        }
        for r in self.top_bars() {
            // Room for its tooltip below it as well.
            v.extend(inflate(r, 160.0 * u, 60.0 * u, 160.0 * u, 60.0 * u));
        }
        if let Some(sp) = self.settings_panel() {
            v.extend(inflate(sp.rect, 4.0 * u, 12.0 * u, 4.0 * u, 12.0 * u));
        }
        if let Some(pl) = self.panel() {
            v.extend(inflate(pl.rect, 4.0 * u, 12.0 * u, 4.0 * u, 12.0 * u));
        }
        let (mx, my) = self.mouse;
        if self.mode == Mode::Pick || self.eyedrop {
            let reach = 11.0 * self.loupe_zoom as f32 * u.min(2.0) + 90.0 * u;
            v.extend(Rect::from_ltrb(
                mx - reach,
                my - reach,
                mx + reach,
                my + reach,
            ));
        }
        if self.size_hint_at.is_some() {
            let r = (shapes::text_size(self.width) + self.width * 3.5) * u + 30.0 * u;
            v.extend(Rect::from_ltrb(mx - r, my - r, mx + r, my + r));
        }
        let mon = self.monitor_at(self.mouse);
        // Hint pills along the top while they are showing; toasts (and the
        // picker history strip, which only changes with a toast) at the bottom.
        let hint_up = (self.mode == Mode::Capture && self.sel.is_none())
            || (self.mode == Mode::Pick && self.opened.elapsed() < Duration::from_millis(3700));
        if hint_up {
            v.extend(Rect::from_xywh(
                mon.left(),
                mon.top(),
                mon.width(),
                100.0 * u,
            ));
        }
        if self.toast.is_some() {
            v.extend(Rect::from_ltrb(
                mon.left(),
                mon.bottom() - 200.0 * u,
                mon.right(),
                mon.bottom(),
            ));
        }
        if let Some(shape) = &self.current {
            v.extend(
                shape_bounds(shape, &mut self.font)
                    .and_then(|r| inflate(r, 30.0, 30.0, 30.0, 30.0)),
            );
        }
        v
    }

    /// Pixel region the last `render` changed, or None for the whole frame.
    pub fn last_damage(&self) -> Option<(u32, u32, u32, u32)> {
        self.last_damage
    }

    pub fn render(&mut self) {
        let now = Instant::now();
        if self.sel.is_none()
            && self.drag == Drag::None
            && self.win_candidate.is_some()
            && self.hover_win != self.win_candidate
            && self.win_since.elapsed() >= HOVER_DELAY
        {
            self.hover_win = self.win_candidate;
        }
        // No opening or closing effect; things just appear and go.
        let fade = 1.0;

        let blur_on = self.cfg.look.blur > 0 && self.sel.is_some();
        if blur_on != self.blur_was_on {
            self.blur_was_on = blur_on;
            self.full_dirty = true;
        }
        self.ensure_blur();

        // Work out how much needs repainting.
        let rects = self.ui_rects();
        let shapes_changed = self.shapes.len() != self.shapes_seen;
        self.shapes_seen = self.shapes.len();
        let full = std::mem::take(&mut self.full_dirty) || shapes_changed || fade < 1.0;
        let damage = if full {
            None
        } else {
            let mut all = rects.iter().chain(self.prev_rects.iter());
            all.next().map(|first| {
                let (mut l, mut t, mut r, mut b) =
                    (first.left(), first.top(), first.right(), first.bottom());
                for x in all {
                    l = l.min(x.left());
                    t = t.min(x.top());
                    r = r.max(x.right());
                    b = b.max(x.bottom());
                }
                let l = (l.floor().max(0.0) as u32).min(self.full_w - 1);
                let t = (t.floor().max(0.0) as u32).min(self.full_h - 1);
                let r = (r.ceil().max(0.0) as u32).min(self.full_w);
                let b = (b.ceil().max(0.0) as u32).min(self.full_h);
                (l, t, r.saturating_sub(l).max(1), b.saturating_sub(t).max(1))
            })
        };
        self.prev_rects = rects;

        if let Some((x, y, w, h)) = damage {
            let mut tile = Pixmap::new(w, h).expect("tile");
            self.paint_background(tile.data_mut(), x, y, w, h);
            let full_frame = std::mem::replace(&mut self.frame, tile);
            self.xf = Transform::from_translate(-(x as f32), -(y as f32));
            self.font.offset = (x as f32, y as f32);
            self.paint_layers(now, fade);
            self.xf = Transform::identity();
            self.font.offset = (0.0, 0.0);
            let tile = std::mem::replace(&mut self.frame, full_frame);
            let fw = self.full_w;
            copy_rect(
                tile.data(),
                w,
                (0, 0),
                self.frame.data_mut(),
                fw,
                (x, y),
                (w, h),
            );
            self.last_damage = Some((x, y, w, h));
        } else {
            let (fw, fh) = (self.full_w, self.full_h);
            let mut frame = std::mem::replace(&mut self.frame, Pixmap::new(1, 1).expect("px"));
            self.paint_background(frame.data_mut(), 0, 0, fw, fh);
            self.frame = frame;
            self.paint_layers(now, fade);
            self.last_damage = None;
        }
    }

    fn paint_layers(&mut self, now: Instant, fade: f32) {
        let t = self.xf;
        for s in &self.shapes {
            s.draw(&mut self.frame, t, &mut self.font, &self.base);
        }
        if let Some(s) = &self.current {
            s.draw(&mut self.frame, t, &mut self.font, &self.base);
        }
        // Pixelated areas get a thin outline while editing, so they are easy to
        // find again. It is not part of the copied or saved image.
        let areas: Vec<Rect> = self
            .shapes
            .iter()
            .chain(self.current.iter())
            .filter_map(|s| match s {
                Shape::Pixelate { a, b, .. } => {
                    Rect::from_ltrb(a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
                }
                _ => None,
            })
            .collect();
        for r in areas {
            let p = PathBuilder::from_rect(r);
            let mut paint = Paint::default();
            // Dark under light, so it shows on any background.
            paint.set_color_rgba8(0, 0, 0, 150);
            self.frame.stroke_path(
                &p,
                &paint,
                &Stroke {
                    width: 2.0 * self.ui,
                    ..Stroke::default()
                },
                self.xf,
                None,
            );
            paint.set_color_rgba8(255, 255, 255, 220);
            self.frame.stroke_path(
                &p,
                &paint,
                &Stroke {
                    width: 1.0 * self.ui,
                    ..Stroke::default()
                },
                self.xf,
                None,
            );
        }
        if self.mode == Mode::Capture {
            self.draw_dim(fade);
            self.draw_selection(fade);
            self.draw_text_caret();
            self.draw_toolbar(fade);
            self.draw_panel();
            self.draw_settings();
            self.draw_size_hint(now);
            if self.sel.is_none() && self.drag == Drag::None {
                self.draw_start_hint(now);
            }
        } else {
            self.draw_pick_help(fade, now);
            self.draw_history_strip(fade);
        }
        if self.mode == Mode::Pick || self.eyedrop {
            self.draw_loupe(fade);
        }
        self.draw_toast(now);
    }

    /// When the next frame is needed without any input. Continuous phases
    /// (fades, slides) ask for frames now; otherwise sleep until the next
    /// phase starts, or until there's input.
    pub fn wake(&self) -> Wake {
        let now = Instant::now();
        let ms = |t: Instant, a: u64| t + Duration::from_millis(a);
        let mut spans: Vec<(Instant, Instant)> = Vec::new();
        let anim = self.anim();
        let o = self.opened;
        // No opening effect: the overlay appears as-is, instantly.
        if self.sel.is_none()
            && self.win_candidate.is_some()
            && self.hover_win != self.win_candidate
        {
            let at = self.win_since + HOVER_DELAY;
            spans.push((at, at));
        }
        if anim && let Some((_, t)) = self.sel_anim {
            spans.push((t, ms(t, SEL_ANIM_MS)));
        }
        if anim && let Some((_, t)) = self.tool_anim {
            spans.push((t, ms(t, TOOL_ANIM_MS)));
        }
        if self.mode == Mode::Capture && self.sel.is_none() {
            if anim {
                spans.push((ms(o, 2600), ms(o, 3150)));
            } else {
                spans.push((ms(o, 3000), ms(o, 3000)));
            }
        }
        if self.mode == Mode::Pick {
            spans.push((ms(o, 3000), ms(o, if anim { 3550 } else { 3000 })));
        }
        if let Some(t) = self.size_hint_at {
            spans.push((ms(t, if anim { 500 } else { 900 }), ms(t, 950)));
        }
        if let Some((_, _, t)) = &self.toast {
            if anim {
                spans.push((*t, ms(*t, 130)));
                spans.push((ms(*t, 1100), ms(*t, 1450)));
            } else {
                spans.push((ms(*t, 1400), ms(*t, 1450)));
            }
        }
        if self.hover.is_some() {
            let h = self.hover_since;
            if anim {
                spans.push((h, ms(h, 110)));
                spans.push((ms(h, 350), ms(h, 480)));
            } else {
                spans.push((ms(h, 350), ms(h, 360)));
            }
        }
        if self.editing_text {
            // Caret blink: wake at the next half-period boundary.
            let period = 530u128;
            let next = (o.elapsed().as_millis() / period + 1) * period;
            let at = o + Duration::from_millis(next as u64);
            spans.push((at, at));
        }
        if spans.iter().any(|(a, b)| *a <= now && now < *b) {
            return Wake::Now;
        }
        match spans.iter().map(|(a, _)| *a).filter(|a| *a > now).min() {
            Some(t) => Wake::At(t),
            None => Wake::Idle,
        }
    }

    fn draw_dim(&mut self, k: f32) {
        let a = (self.cfg.look.dim.clamp(0.0, 0.95) * k * 255.0) as u8;
        let (fw, fh) = (self.full_w as f32, self.full_h as f32);
        let tint = Rgb::parse(&self.cfg.look.dim_color).unwrap_or(Rgb::BLACK);
        let c = [tint.0, tint.1, tint.2, a];
        // Before anything is selected, the window under the cursor shows through.
        let hole = self.shown_sel().or(if self.drag == Drag::None {
            self.hover_win
        } else {
            None
        });
        match hole {
            None => {
                if let Some(r) = Rect::from_xywh(0.0, 0.0, fw, fh) {
                    fill_rect(self.xf, &mut self.frame, r, c);
                }
            }
            Some(s) => {
                for r in [
                    Rect::from_ltrb(0.0, 0.0, fw, s.top()),
                    Rect::from_ltrb(0.0, s.bottom(), fw, fh),
                    Rect::from_ltrb(0.0, s.top(), s.left(), s.bottom()),
                    Rect::from_ltrb(s.right(), s.top(), fw, s.bottom()),
                ]
                .into_iter()
                .flatten()
                {
                    fill_rect(self.xf, &mut self.frame, r, c);
                }
            }
        }
    }

    fn draw_selection(&mut self, k: f32) {
        if self.sel.is_none()
            && self.drag == Drag::None
            && let Some(w) = self.hover_win
        {
            let acc = rgba(self.accent, k);
            let mut paint = Paint::default();
            paint.set_color_rgba8(acc[0], acc[1], acc[2], acc[3]);
            let inner = Rect::from_ltrb(
                w.left() + 1.0,
                w.top() + 1.0,
                w.right() - 1.0,
                w.bottom() - 1.0,
            )
            .unwrap_or(w);
            let p = PathBuilder::from_rect(inner);
            self.frame.stroke_path(
                &p,
                &paint,
                &Stroke {
                    width: 2.0 * self.ui,
                    ..Stroke::default()
                },
                self.xf,
                None,
            );
        }
        let Some(s) = self.shown_sel() else { return };
        let u = self.ui;
        let acc = rgba(self.accent, k);
        let mut paint = Paint::default();
        paint.set_color_rgba8(acc[0], acc[1], acc[2], acc[3]);
        paint.anti_alias = false;
        let p = PathBuilder::from_rect(s);
        self.frame.stroke_path(
            &p,
            &paint,
            &Stroke {
                width: 1.5 * u,
                ..Stroke::default()
            },
            self.xf,
            None,
        );
        if !matches!(self.drag, Drag::Select { .. }) {
            let hs = 4.0 * u;
            for (_, (x, y)) in self.handles(s) {
                if let Some(r) = Rect::from_xywh(x - hs, y - hs, hs * 2.0, hs * 2.0) {
                    fill_rect(
                        self.xf,
                        &mut self.frame,
                        r,
                        with_alpha([255, 255, 255, 255], k),
                    );
                    let p = PathBuilder::from_rect(r);
                    self.frame.stroke_path(
                        &p,
                        &paint,
                        &Stroke {
                            width: 1.2 * u,
                            ..Stroke::default()
                        },
                        self.xf,
                        None,
                    );
                }
            }
        }
        if self.cfg.look.show_size {
            let w = (s.width() * self.scale).round() as u32;
            let h = (s.height() * self.scale_y).round() as u32;
            let label = format!("{w} \u{00d7} {h}");
            let fs = 12.0 * u;
            let (tw, th) = self.font.measure(&label, fs);
            let pad = 6.0 * u;
            let mut y = s.top() - th - pad * 2.0 - 4.0 * u;
            if y < 2.0 {
                y = s.top() + 4.0 * u;
            }
            let x = s.left().max(2.0);
            if let Some(r) = Rect::from_xywh(x, y, tw + pad * 2.0, th + pad * 1.2) {
                fill_rrect(self.xf, &mut self.frame, r, 5.0 * u, with_alpha(UI_BG, k));
                self.font.draw(
                    &mut self.frame,
                    &label,
                    x + pad,
                    y + pad * 0.6,
                    fs,
                    with_alpha(UI_TEXT, k),
                );
            }
        }
    }

    fn draw_text_caret(&mut self) {
        if !self.editing_text {
            return;
        }
        if let Some(Shape::Text {
            pos,
            text,
            size,
            color,
        }) = &self.current
        {
            let (w, h) = self
                .font
                .measure(if text.is_empty() { " " } else { text }, *size);
            let lh = self.font.line_height(*size);
            let last = text.rsplit('\n').next().unwrap_or("");
            let (lw, _) = self.font.measure(last, *size);
            let lines = text.matches('\n').count() as f32;
            let blink = (self.opened.elapsed().as_millis() / 530).is_multiple_of(2);
            let u = self.ui;
            if let Some(r) = Rect::from_xywh(
                pos.0 - 4.0 * u,
                pos.1 - 3.0 * u,
                w.max(lw) + 10.0 * u,
                h + 6.0 * u,
            ) {
                stroke_rrect(
                    self.xf,
                    &mut self.frame,
                    r,
                    3.0 * u,
                    1.0 * u,
                    [255, 255, 255, 120],
                );
            }
            if blink
                && let Some(r) = Rect::from_xywh(
                    pos.0 + lw + 1.0,
                    pos.1 + lines * lh,
                    (1.5 * u).max(1.0),
                    lh * 0.92,
                )
            {
                fill_rect(self.xf, &mut self.frame, r, rgba(*color, 1.0));
            }
        }
    }

    fn draw_toolbar(&mut self, k: f32) {
        let Some((bar, btns)) = self.toolbar() else {
            return;
        };
        let u = self.ui;
        let appear = k;
        fill_rrect(
            self.xf,
            &mut self.frame,
            bar,
            9.0 * u,
            with_alpha(UI_BG, appear),
        );
        for rb in self.top_bars() {
            fill_rrect(
                self.xf,
                &mut self.frame,
                rb,
                9.0 * u,
                with_alpha(UI_BG, appear),
            );
        }
        let acc = self.accent;
        for (b, r) in &btns {
            let active = match b {
                Btn::Tool(t) => self.tool == Some(*t),
                Btn::Fill => self.filled,
                Btn::Dropper => self.eyedrop,
                Btn::Color => self.panel_open,
                Btn::Settings => self.settings_open,
                _ => false,
            };
            let hovered = self.hover == Some(*b);
            if active {
                // A newly picked tool's highlight slides over from the old one.
                let pill = match (b, self.tool_anim) {
                    (Btn::Tool(_), Some((from, at))) if self.anim() => {
                        let k = at.elapsed().as_secs_f32() / (TOOL_ANIM_MS as f32 / 1000.0);
                        if k < 1.0 {
                            lerp_rect(from, *r, ease(k))
                        } else {
                            *r
                        }
                    }
                    _ => *r,
                };
                fill_rrect(
                    self.xf,
                    &mut self.frame,
                    pill,
                    6.0 * u,
                    rgba(acc, 0.9 * appear),
                );
            } else if hovered {
                let hk = if self.anim() {
                    ease(self.hover_since.elapsed().as_secs_f32() / 0.1)
                } else {
                    1.0
                };
                fill_rrect(
                    self.xf,
                    &mut self.frame,
                    *r,
                    6.0 * u,
                    with_alpha(UI_HOVER, hk * appear),
                );
            }
            let disabled = (*b == Btn::Undo && self.shapes.is_empty() && self.current.is_none())
                || (*b == Btn::Redo && self.redo.is_empty());
            let fg = if active {
                rgba(acc.contrast_text(), appear)
            } else if disabled {
                with_alpha(UI_MUTED, 0.45 * appear)
            } else {
                with_alpha(UI_TEXT, appear)
            };
            if *b == Btn::Color {
                let c = Rgb::from_hsv(0.0, 0.0, 0.0);
                let _ = c;
                let d = r.width() * 0.5;
                if let Some(circle) = PathBuilder::from_circle(
                    r.left() + r.width() / 2.0,
                    r.top() + r.height() / 2.0,
                    d / 2.0,
                ) {
                    let mut p = Paint::default();
                    let cc = rgba(self.color, appear);
                    p.set_color_rgba8(cc[0], cc[1], cc[2], cc[3]);
                    p.anti_alias = true;
                    self.frame
                        .fill_path(&circle, &p, FillRule::Winding, self.xf, None);
                    p.set_color_rgba8(255, 255, 255, (200.0 * appear) as u8);
                    self.frame.stroke_path(
                        &circle,
                        &p,
                        &Stroke {
                            width: 1.5 * u,
                            ..Stroke::default()
                        },
                        self.xf,
                        None,
                    );
                }
            } else if let Some(icon) = b.icon() {
                let pad = r.width() * 0.17;
                icons::draw(
                    self.xf,
                    &mut self.frame,
                    icon,
                    r.left() + pad,
                    r.top() + pad,
                    r.width() - pad * 2.0,
                    fg,
                );
            }
        }
        // Tooltip after a short hover.
        if let Some(b) = self.hover
            && self.hover_since.elapsed() > Duration::from_millis(350)
            && let Some((_, r)) = btns.iter().find(|(x, _)| *x == b)
        {
            let name = match b {
                Btn::Tool(t) => t.name().to_string(),
                Btn::Color => "Colour and size".into(),
                Btn::Fill => "Filled shapes".into(),
                Btn::Dropper => "Pick colour from screen".into(),
                Btn::Undo => "Undo".into(),
                Btn::Redo => "Redo".into(),
                Btn::Copy => "Copy to clipboard".into(),
                Btn::Save => "Save".into(),
                Btn::Close => "Close".into(),
                Btn::Settings => "Darken and blur".into(),
                Btn::RecGif => "Record a GIF".into(),
                Btn::RecVideo => "Record a video".into(),
            };
            let key = self.keys.label_for(b);
            let label = if key.is_empty() {
                name
            } else {
                format!("{name}   {key}")
            };
            let tk = if self.anim() {
                ease((self.hover_since.elapsed().as_secs_f32() - 0.35) / 0.12)
            } else {
                1.0
            };
            let fs = 12.0 * u;
            let (tw, th) = self.font.measure(&label, fs);
            let pad = 7.0 * u;
            let w = tw + pad * 2.0;
            let h = th + pad * 1.2;
            let x = (r.left() + r.width() / 2.0 - w / 2.0)
                .clamp(2.0, (self.full_w as f32 - w - 2.0).max(2.0));
            // Record-bar buttons get their tooltip below that bar; the main bar's
            // go above it (or below when there is no room).
            let own = self
                .top_bars()
                .into_iter()
                .find(|t| rect_contains(t, (r.left() + 1.0, r.top() + 1.0)))
                .unwrap_or(bar);
            let mut y = own.top() - h - 6.0 * u;
            if y < 2.0 || own != bar {
                y = own.bottom() + 6.0 * u;
            }
            if let Some(rr) = Rect::from_xywh(x, y, w, h) {
                fill_rrect(self.xf, &mut self.frame, rr, 5.0 * u, with_alpha(UI_BG, tk));
                self.font.draw(
                    &mut self.frame,
                    &label,
                    x + pad,
                    y + pad * 0.6,
                    fs,
                    with_alpha(UI_TEXT, tk),
                );
            }
        }
    }

    fn wheel_pixmap(&mut self, size: u32, v: f32) -> Pixmap {
        if let Some((cv, pm)) = &self.wheel_cache
            && (*cv - v).abs() < 0.004
            && pm.width() == size
        {
            return pm.clone();
        }
        let mut pm = Pixmap::new(size, size).expect("wheel");
        let r = size as f32 / 2.0;
        {
            let px = pm.pixels_mut();
            for y in 0..size {
                for x in 0..size {
                    let (dx, dy) = (x as f32 + 0.5 - r, y as f32 + 0.5 - r);
                    let d = (dx * dx + dy * dy).sqrt();
                    if d > r {
                        continue;
                    }
                    let h = dy.atan2(dx).to_degrees().rem_euclid(360.0);
                    let c = Rgb::from_hsv(h, d / r, v);
                    // Soft 1px edge.
                    let a = ((r - d).clamp(0.0, 1.0) * 255.0) as u8;
                    let pre = |ch: u8| (ch as u32 * a as u32 / 255) as u8;
                    if let Some(p) =
                        tiny_skia::PremultipliedColorU8::from_rgba(pre(c.0), pre(c.1), pre(c.2), a)
                    {
                        px[(y * size + x) as usize] = p;
                    }
                }
            }
        }
        self.wheel_cache = Some((v, pm.clone()));
        pm
    }

    fn draw_panel(&mut self) {
        let Some(pl) = self.panel() else { return };
        let u = self.ui;
        // Panels open in place, no fade or slide.
        let k = 1.0;
        let grow = 0.0;
        let rect = Rect::from_xywh(
            pl.rect.x(),
            pl.rect.y() + grow,
            pl.rect.width(),
            pl.rect.height(),
        )
        .unwrap_or(pl.rect);
        fill_rrect(
            self.xf,
            &mut self.frame,
            rect,
            10.0 * u,
            with_alpha(UI_BG, k),
        );
        let dy = grow;
        let fs = 11.0 * u;
        for (x, y, text) in &pl.labels {
            self.font.draw(
                &mut self.frame,
                text,
                *x,
                *y + dy,
                fs,
                with_alpha(UI_MUTED, k),
            );
        }
        for (r, c, _) in &pl.swatches {
            let r = Rect::from_xywh(r.x(), r.y() + dy, r.width(), r.height()).unwrap_or(*r);
            fill_rrect(self.xf, &mut self.frame, r, 5.0 * u, rgba(*c, k));
            if *c == self.color {
                let ring = Rect::from_xywh(
                    r.x() - 2.5 * u,
                    r.y() - 2.5 * u,
                    r.width() + 5.0 * u,
                    r.height() + 5.0 * u,
                )
                .unwrap_or(r);
                stroke_rrect(
                    self.xf,
                    &mut self.frame,
                    ring,
                    7.0 * u,
                    1.6 * u,
                    with_alpha(UI_TEXT, k),
                );
            } else {
                stroke_rrect(
                    self.xf,
                    &mut self.frame,
                    r,
                    5.0 * u,
                    1.0,
                    [255, 255, 255, (40.0 * k) as u8],
                );
            }
        }
        let add = Rect::from_xywh(pl.add.x(), pl.add.y() + dy, pl.add.width(), pl.add.height())
            .unwrap_or(pl.add);
        stroke_rrect(
            self.xf,
            &mut self.frame,
            add,
            5.0 * u,
            1.2 * u,
            with_alpha(UI_MUTED, k),
        );
        icons::draw(
            self.xf,
            &mut self.frame,
            Icon::Plus,
            add.x() + 3.0 * u,
            add.y() + 3.0 * u,
            add.width() - 6.0 * u,
            with_alpha(UI_MUTED, k),
        );
        // Eyedropper: pick any pixel on the screen as the drawing colour.
        let dr = Rect::from_xywh(
            pl.dropper.x(),
            pl.dropper.y() + dy,
            pl.dropper.width(),
            pl.dropper.height(),
        )
        .unwrap_or(pl.dropper);
        let over = rect_contains(&dr, self.mouse);
        fill_rrect(
            self.xf,
            &mut self.frame,
            dr,
            5.0 * u,
            if over {
                with_alpha(UI_HOVER, k * 2.0)
            } else {
                [255, 255, 255, (18.0 * k) as u8]
            },
        );
        icons::draw(
            self.xf,
            &mut self.frame,
            Icon::Dropper,
            dr.x() + 4.0 * u,
            dr.y() + 4.0 * u,
            dr.width() - 8.0 * u,
            with_alpha(UI_TEXT, k),
        );

        // Colour wheel with the current point marked.
        let size = pl.wheel.width().round() as u32;
        let wheel = self.wheel_pixmap(size, self.hsv.2.max(0.05));
        self.frame.draw_pixmap(
            pl.wheel.x() as i32,
            (pl.wheel.y() + dy) as i32,
            wheel.as_ref(),
            &PixmapPaint {
                opacity: k,
                ..PixmapPaint::default()
            },
            self.xf,
            None,
        );
        let rr = pl.wheel.width() / 2.0;
        let ang = self.hsv.0.to_radians();
        let (mx, my) = (
            pl.wheel.x() + rr + ang.cos() * self.hsv.1 * rr,
            pl.wheel.y() + dy + rr + ang.sin() * self.hsv.1 * rr,
        );
        if let Some(c) = PathBuilder::from_circle(mx, my, 5.0 * u) {
            let mut p = Paint::default();
            p.anti_alias = true;
            p.set_color_rgba8(255, 255, 255, (255.0 * k) as u8);
            self.frame.stroke_path(
                &c,
                &p,
                &Stroke {
                    width: 2.0 * u,
                    ..Stroke::default()
                },
                self.xf,
                None,
            );
        }
        // Brightness slider.
        let vr = Rect::from_xywh(
            pl.value.x(),
            pl.value.y() + dy,
            pl.value.width(),
            pl.value.height(),
        )
        .unwrap_or(pl.value);
        let steps = 24;
        for i in 0..steps {
            let v = 1.0 - i as f32 / (steps - 1) as f32;
            let c = Rgb::from_hsv(self.hsv.0, self.hsv.1, v);
            let h = vr.height() / steps as f32;
            if let Some(cell) = Rect::from_xywh(vr.x(), vr.y() + i as f32 * h, vr.width(), h + 0.5)
            {
                fill_rect(self.xf, &mut self.frame, cell, rgba(c, k));
            }
        }
        let ky = vr.y() + (1.0 - self.hsv.2) * vr.height();
        if let Some(knob) = Rect::from_xywh(
            vr.x() - 2.0 * u,
            ky - 2.0 * u,
            vr.width() + 4.0 * u,
            4.0 * u,
        ) {
            stroke_rrect(
                self.xf,
                &mut self.frame,
                knob,
                2.0 * u,
                1.5 * u,
                with_alpha([255, 255, 255, 255], k),
            );
        }
        // Preview and hex.
        let pv = Rect::from_xywh(
            pl.preview.x(),
            pl.preview.y() + dy,
            pl.preview.width(),
            pl.preview.height(),
        )
        .unwrap_or(pl.preview);
        fill_rrect(self.xf, &mut self.frame, pv, 6.0 * u, rgba(self.color, k));
        let hex = self.color.hex(self.cfg.picker.uppercase_hex);
        self.font.draw(
            &mut self.frame,
            &hex,
            pv.x(),
            pv.bottom() + 6.0 * u,
            13.0 * u,
            with_alpha(UI_TEXT, k),
        );
        let rgb = format!("{}, {}, {}", self.color.0, self.color.1, self.color.2);
        self.font.draw(
            &mut self.frame,
            &rgb,
            pv.x(),
            pv.bottom() + 24.0 * u,
            11.0 * u,
            with_alpha(UI_MUTED, k),
        );
        // Size slider.
        let wr = Rect::from_xywh(
            pl.width.x(),
            pl.width.y() + dy,
            pl.width.width(),
            pl.width.height(),
        )
        .unwrap_or(pl.width);
        let track = Rect::from_xywh(
            wr.x(),
            wr.y() + wr.height() / 2.0 - 2.0 * u,
            wr.width(),
            4.0 * u,
        )
        .unwrap_or(wr);
        fill_rrect(
            self.xf,
            &mut self.frame,
            track,
            2.0 * u,
            [255, 255, 255, (50.0 * k) as u8],
        );
        let kx = wr.x() + (self.width - 1.0) / 39.0 * wr.width();
        if let Some(c) = PathBuilder::from_circle(kx, wr.y() + wr.height() / 2.0, 6.0 * u) {
            let mut p = Paint::default();
            p.anti_alias = true;
            let a = rgba(self.accent, k);
            p.set_color_rgba8(a[0], a[1], a[2], a[3]);
            self.frame
                .fill_path(&c, &p, FillRule::Winding, self.xf, None);
        }
        let label = format!("{} px", self.width as u32);
        let (tw, _) = self.font.measure(&label, 11.0 * u);
        self.font.draw(
            &mut self.frame,
            &label,
            wr.right() - tw,
            wr.y() - 16.0 * u,
            11.0 * u,
            with_alpha(UI_MUTED, k),
        );
    }

    fn draw_size_hint(&mut self, now: Instant) {
        let Some(t) = self.size_hint_at else { return };
        let age = now.duration_since(t).as_secs_f32();
        if age > 0.9 {
            self.size_hint_at = None;
            return;
        }
        let k = if age < 0.5 || !self.anim() {
            1.0
        } else {
            1.0 - (age - 0.5) / 0.4
        };
        let (x, y) = self.mouse;
        let r = match self.tool {
            Some(Tool::Marker) => self.width * self.ui * 3.5 / 2.0,
            Some(Tool::Text) => shapes::text_size(self.width) * self.ui / 2.0,
            _ => self.width * self.ui / 2.0,
        }
        .max(1.5);
        if let Some(c) = PathBuilder::from_circle(x, y, r) {
            let mut p = Paint::default();
            p.anti_alias = true;
            let cc = rgba(self.color, 0.8 * k);
            p.set_color_rgba8(cc[0], cc[1], cc[2], cc[3]);
            self.frame
                .fill_path(&c, &p, FillRule::Winding, self.xf, None);
            p.set_color_rgba8(255, 255, 255, (200.0 * k) as u8);
            self.frame.stroke_path(
                &c,
                &p,
                &Stroke {
                    width: 1.0,
                    ..Stroke::default()
                },
                self.xf,
                None,
            );
        }
    }

    fn center_pill(&mut self, text: &str, y: f32, k: f32) {
        let u = self.ui;
        let fs = 13.0 * u;
        let (tw, th) = self.font.measure(text, fs);
        let pad = 10.0 * u;
        let w = tw + pad * 2.0;
        let mon = self.monitor_at(self.mouse);
        let x = mon.left() + mon.width() / 2.0 - w / 2.0;
        let y = mon.top() + y;
        if let Some(r) = Rect::from_xywh(x, y, w, th + pad * 1.3) {
            fill_rrect(self.xf, &mut self.frame, r, 8.0 * u, with_alpha(UI_BG, k));
            self.font.draw(
                &mut self.frame,
                text,
                x + pad,
                y + pad * 0.65,
                fs,
                with_alpha(UI_TEXT, k),
            );
        }
    }

    fn draw_start_hint(&mut self, now: Instant) {
        let age = now.duration_since(self.opened).as_secs_f32();
        let k = if !self.anim() {
            if age < 3.0 { 1.0 } else { 0.0 }
        } else if age < 0.0 {
            0.0
        } else if age < 2.6 {
            1.0
        } else {
            1.0 - ease((age - 2.6) / 0.5)
        };
        if k > 0.01 {
            let text = match self.record_mode {
                Some(RecKind::Gif) => {
                    "Record a GIF:   drag an area   \u{00b7}   click a window   \u{00b7}   right-click for this monitor   \u{00b7}   Esc to cancel"
                }
                Some(RecKind::Video) => {
                    "Record a video:   drag an area   \u{00b7}   click a window   \u{00b7}   right-click for this monitor   \u{00b7}   Esc to cancel"
                }
                None if self.quick_mode => {
                    "Quick screenshot:   drag an area   \u{00b7}   click a window   \u{00b7}   right-click for this monitor   \u{00b7}   copied right away"
                }
                None => {
                    "Drag to select   \u{00b7}   Click a window   \u{00b7}   Right-click for this monitor   \u{00b7}   Esc to cancel"
                }
            };
            self.center_pill(text, 40.0 * self.ui, k);
        }
    }

    fn draw_pick_help(&mut self, k: f32, now: Instant) {
        let age = now.duration_since(self.opened).as_secs_f32();
        let fadeout = if age < 3.0 {
            1.0
        } else {
            (1.0 - (age - 3.0) / 0.5).max(0.35)
        };
        self.center_pill(
            "Click: copy   \u{00b7}   Right-click: other format   \u{00b7}   Shift+click: keep picking   \u{00b7}   1-9: copy from history",
            40.0 * self.ui,
            k * fadeout,
        );
    }

    fn draw_history_strip(&mut self, k: f32) {
        if self.store.picked.is_empty() {
            return;
        }
        let u = self.ui;
        let sw = 26.0 * u;
        let gap = 6.0 * u;
        let pad = 8.0 * u;
        let n = self.store.picked.len().min(9);
        let mon = self.monitor_at(self.mouse);
        let w = n as f32 * sw + (n - 1) as f32 * gap + pad * 2.0;
        let h = sw + pad * 2.0 + 14.0 * u;
        let x = mon.left() + 16.0 * u;
        let y = mon.bottom() - h - 16.0 * u;
        if let Some(r) = Rect::from_xywh(x, y, w, h) {
            fill_rrect(self.xf, &mut self.frame, r, 9.0 * u, with_alpha(UI_BG, k));
        }
        for i in 0..n {
            let c = self.store.picked[i];
            let sx = x + pad + i as f32 * (sw + gap);
            if let Some(r) = Rect::from_xywh(sx, y + pad, sw, sw) {
                fill_rrect(self.xf, &mut self.frame, r, 5.0 * u, rgba(c, k));
            }
            let label = (i + 1).to_string();
            let (tw, _) = self.font.measure(&label, 10.0 * u);
            self.font.draw(
                &mut self.frame,
                &label,
                sx + sw / 2.0 - tw / 2.0,
                y + pad + sw + 2.0 * u,
                10.0 * u,
                with_alpha(UI_MUTED, k),
            );
        }
    }

    fn draw_loupe(&mut self, k: f32) {
        let u = self.ui;
        let (mx, my) = self.mouse;
        if mx < 0.0 || my < 0.0 {
            return;
        }
        let cells: i32 = 11;
        let zoom = self.loupe_zoom as f32 * u.min(2.0);
        let size = cells as f32 * zoom;
        let (fw, fh) = (self.full_w as f32, self.full_h as f32);
        let off = 22.0 * u;
        let mut x = mx + off;
        let mut y = my + off;
        if x + size > fw - 4.0 {
            x = mx - off - size;
        }
        if y + size + 40.0 * u > fh - 4.0 {
            y = my - off - size - 40.0 * u;
        }
        let Some(frame_r) =
            Rect::from_xywh(x - 3.0 * u, y - 3.0 * u, size + 6.0 * u, size + 40.0 * u)
        else {
            return;
        };
        fill_rrect(
            self.xf,
            &mut self.frame,
            frame_r,
            8.0 * u,
            with_alpha(UI_BG, k),
        );
        let half = cells / 2;
        for j in 0..cells {
            for i in 0..cells {
                let p = (
                    mx + (i - half) as f32 * self.scale.recip().max(1.0),
                    my + (j - half) as f32 * self.scale.recip().max(1.0),
                );
                let sx = ((mx * self.scale) as i32 + i - half).max(0) as u32;
                let sy = ((my * self.scale_y) as i32 + j - half).max(0) as u32;
                let _ = p;
                let px = self.px(sx, sy);
                if let Some(cell) =
                    Rect::from_xywh(x + i as f32 * zoom, y + j as f32 * zoom, zoom, zoom)
                {
                    fill_rect(
                        self.xf,
                        &mut self.frame,
                        cell,
                        [px[0], px[1], px[2], (255.0 * k) as u8],
                    );
                }
            }
        }
        if let Some(center) =
            Rect::from_xywh(x + half as f32 * zoom, y + half as f32 * zoom, zoom, zoom)
        {
            let c = self.sample(self.mouse);
            let ring = if c.luma() > 140.0 {
                [0, 0, 0, 255]
            } else {
                [255, 255, 255, 255]
            };
            let p = PathBuilder::from_rect(center);
            let mut paint = Paint::default();
            paint.set_color_rgba8(ring[0], ring[1], ring[2], (255.0 * k) as u8);
            self.frame.stroke_path(
                &p,
                &paint,
                &Stroke {
                    width: 1.5 * u,
                    ..Stroke::default()
                },
                self.xf,
                None,
            );
            let hex = c.hex(self.cfg.picker.uppercase_hex);
            let sw = Rect::from_xywh(x, y + size + 8.0 * u, 22.0 * u, 22.0 * u);
            if let Some(sw) = sw {
                fill_rrect(self.xf, &mut self.frame, sw, 4.0 * u, rgba(c, k));
            }
            self.font.draw(
                &mut self.frame,
                &hex,
                x + 30.0 * u,
                y + size + 6.0 * u,
                13.0 * u,
                with_alpha(UI_TEXT, k),
            );
            let rgb = format!("{}, {}, {}", c.0, c.1, c.2);
            self.font.draw(
                &mut self.frame,
                &rgb,
                x + 30.0 * u,
                y + size + 21.0 * u,
                10.5 * u,
                with_alpha(UI_MUTED, k),
            );
        }
    }

    fn draw_toast(&mut self, now: Instant) {
        let Some((text, swatch, at)) = self.toast.clone() else {
            return;
        };
        let age = now.duration_since(at).as_secs_f32();
        let life = 1.4;
        if age > life {
            self.toast = None;
            return;
        }
        let k = if !self.anim() {
            1.0
        } else if age < 0.12 {
            ease(age / 0.12)
        } else if age > life - 0.3 {
            1.0 - ease((age - (life - 0.3)) / 0.3)
        } else {
            1.0
        };
        let u = self.ui;
        let fs = 14.0 * u;
        let (tw, th) = self.font.measure(&text, fs);
        let pad = 12.0 * u;
        let sw = if swatch.is_some() {
            20.0 * u + 8.0 * u
        } else {
            0.0
        };
        let w = tw + pad * 2.0 + sw;
        let h = th.max(20.0 * u) + pad * 1.2;
        let mon = self.monitor_at(self.mouse);
        let x = mon.left() + mon.width() / 2.0 - w / 2.0;
        let rise = 0.0;
        let y = mon.bottom() - h - 60.0 * u + rise;
        if let Some(r) = Rect::from_xywh(x, y, w, h) {
            fill_rrect(self.xf, &mut self.frame, r, 10.0 * u, with_alpha(UI_BG, k));
        }
        let mut tx = x + pad;
        if let Some(c) = swatch
            && let Some(r) = Rect::from_xywh(tx, y + h / 2.0 - 10.0 * u, 20.0 * u, 20.0 * u)
        {
            fill_rrect(self.xf, &mut self.frame, r, 5.0 * u, rgba(c, k));
            tx += sw;
        }
        self.font.draw(
            &mut self.frame,
            &text,
            tx,
            y + h / 2.0 - th / 2.0,
            fs,
            with_alpha(UI_TEXT, k),
        );
    }
}

/// When the overlay next needs a frame without input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wake {
    Now,
    At(Instant),
    Idle,
}

/// Copies a `size` block of RGBA pixels between two buffers of different widths.
fn copy_rect(
    src: &[u8],
    src_w: u32,
    from: (u32, u32),
    dst: &mut [u8],
    dst_w: u32,
    to: (u32, u32),
    size: (u32, u32),
) {
    let row = (size.0 * 4) as usize;
    for r in 0..size.1 {
        let s = (((from.1 + r) * src_w + from.0) * 4) as usize;
        let d = (((to.1 + r) * dst_w + to.0) * 4) as usize;
        if s + row <= src.len() && d + row <= dst.len() {
            dst[d..d + row].copy_from_slice(&src[s..s + row]);
        }
    }
}

/// Rough screen bounds of a shape, for damage tracking.
fn shape_bounds(shape: &Shape, font: &mut Font) -> Option<Rect> {
    let pad = |w: f32| w * 2.0 + 4.0;
    let from_pts = |pts: &[(f32, f32)], w: f32| {
        let (mut l, mut t, mut r, mut b) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in pts {
            l = l.min(p.0);
            t = t.min(p.1);
            r = r.max(p.0);
            b = b.max(p.1);
        }
        Rect::from_ltrb(l - pad(w), t - pad(w), r + pad(w), b + pad(w))
    };
    match shape {
        Shape::Pen { pts, width, .. } => from_pts(pts, *width),
        Shape::Marker { pts, width, .. } => from_pts(pts, width * 3.5),
        Shape::Line { a, b, width, .. } | Shape::Arrow { a, b, width, .. } => {
            from_pts(&[*a, *b], width * 3.0 + 10.0)
        }
        Shape::Rect { a, b, width, .. } | Shape::Ellipse { a, b, width, .. } => {
            from_pts(&[*a, *b], *width)
        }
        Shape::Pixelate { a, b, block } => from_pts(&[*a, *b], *block as f32),
        Shape::Text {
            pos, text, size, ..
        } => {
            let (w, h) = font.measure(if text.is_empty() { " " } else { text }, *size);
            Rect::from_xywh(pos.0 - 10.0, pos.1 - 10.0, w + 30.0, h + size + 20.0)
        }
        Shape::Counter { at, size, .. } => from_pts(&[*at], *size),
    }
}

/// Premultiplied copy of the shot scaled (nearest) to the window size.
fn make_base(shot: &Shot, w: u32, h: u32) -> Pixmap {
    let (w, h) = (w.max(1), h.max(1));
    let mut pm = Pixmap::new(w, h).expect("base");
    let dst = pm.data_mut();
    if w == shot.width && h == shot.height {
        dst.copy_from_slice(&shot.rgba);
    } else {
        for y in 0..h {
            let sy = (y as u64 * shot.height as u64 / h as u64) as u32;
            for x in 0..w {
                let sx = (x as u64 * shot.width as u64 / w as u64) as u32;
                let s = ((sy * shot.width + sx) * 4) as usize;
                let d = ((y * w + x) * 4) as usize;
                dst[d..d + 4].copy_from_slice(&shot.rgba[s..s + 4]);
            }
        }
    }
    pm
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot(w: u32, h: u32) -> Shot {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[(x % 256) as u8, (y % 256) as u8, 100, 255]);
            }
        }
        Shot {
            x: 0,
            y: 0,
            width: w,
            height: h,
            rgba,
        }
    }

    fn overlay() -> Overlay {
        Overlay::new(
            Mode::Capture,
            Config::default(),
            Store::default(),
            shot(400, 300),
            400,
            300,
            1.0,
            vec![],
        )
    }

    #[test]
    fn drag_select_then_copy_exports_region() {
        let mut o = overlay();
        o.mouse_move((10.0, 20.0));
        o.mouse_down(false);
        o.mouse_move((110.0, 70.0));
        o.mouse_up();
        let sel = o.sel.unwrap();
        assert_eq!((sel.width() as u32, sel.height() as u32), (100, 50));
        o.render();
        let img = o.export().unwrap();
        assert_eq!((img.width, img.height), (100, 50));
        // Top-left pixel comes from (10, 20) in the shot.
        assert_eq!(&img.rgba[0..4], &[10, 20, 100, 255]);
    }

    #[test]
    fn click_selects_whole_screen() {
        let mut o = overlay();
        o.mouse_move((50.0, 50.0));
        o.mouse_down(false);
        o.mouse_up();
        let s = o.sel.unwrap();
        assert_eq!((s.width(), s.height()), (400.0, 300.0));
    }

    #[test]
    fn drawing_and_undo() {
        let mut o = overlay();
        o.mouse_move((0.0, 0.0));
        o.mouse_down(false);
        o.mouse_up(); // whole screen
        o.key(&Key::Character("r".into()), Some("r"));
        assert_eq!(o.tool, Some(Tool::Rect));
        o.mouse_move((20.0, 20.0));
        o.mouse_down(false);
        o.mouse_move((80.0, 60.0));
        o.mouse_up();
        assert_eq!(o.shapes.len(), 1);
        o.render();
        o.undo();
        assert!(o.shapes.is_empty());
        o.redo();
        assert_eq!(o.shapes.len(), 1);
    }

    #[test]
    fn typing_text() {
        let mut o = overlay();
        o.mouse_down(false);
        o.mouse_up();
        o.key(&Key::Character("t".into()), Some("t"));
        o.mouse_move((30.0, 30.0));
        o.mouse_down(false);
        o.mouse_up();
        for c in ["h", "i"] {
            o.key(&Key::Character(c.into()), Some(c));
        }
        o.key(&Key::Named(NamedKey::Escape), None);
        assert!(matches!(&o.shapes[0], Shape::Text { text, .. } if text == "hi"));
        // Escape again drops the tool, the next one closes.
        assert!(matches!(
            o.key(&Key::Named(NamedKey::Escape), None),
            Outcome::Continue
        ));
        assert!(matches!(
            o.key(&Key::Named(NamedKey::Escape), None),
            Outcome::Cancel
        ));
    }

    #[test]
    fn picker_copies_hex() {
        let mut o = Overlay::new(
            Mode::Pick,
            Config::default(),
            Store::default(),
            shot(400, 300),
            400,
            300,
            1.0,
            vec![],
        );
        o.mouse_move((255.0, 16.0));
        match o.mouse_down(false) {
            Outcome::CopyColor { text, .. } => assert_eq!(text, "#ff1064"),
            _ => panic!("expected a colour"),
        }
        o.render();
    }

    #[test]
    fn resize_flips_past_edge() {
        let mut o = overlay();
        o.mouse_move((100.0, 100.0));
        o.mouse_down(false);
        o.mouse_move((200.0, 200.0));
        o.mouse_up();
        // Grab the right edge and drag it past the left edge.
        o.mouse_move((200.0, 150.0));
        o.mouse_down(false);
        o.mouse_move((50.0, 150.0));
        o.mouse_up();
        let s = o.sel.unwrap();
        assert_eq!((s.left(), s.right()), (50.0, 100.0));
    }
}

#[cfg(test)]
mod dim_tests {
    use super::*;

    #[test]
    fn outside_is_dimmed() {
        let shot = Shot {
            x: 0,
            y: 0,
            width: 100,
            height: 80,
            rgba: vec![255; 100 * 80 * 4],
        };
        let mut o = Overlay::new(
            Mode::Capture,
            Config::default(),
            Store::default(),
            shot,
            100,
            80,
            1.0,
            vec![],
        );
        o.opened = Instant::now() - Duration::from_secs(1);
        o.render();
        let p = o.frame.pixels()[5 * 100 + 5];
        assert!(p.red() < 200, "red {}", p.red());
    }
}

#[cfg(test)]
mod damage_tests {
    use super::*;

    fn noisy_shot(w: u32, h: u32) -> Shot {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[
                    (x * 7 % 256) as u8,
                    (y * 3 % 256) as u8,
                    ((x ^ y) % 256) as u8,
                    255,
                ]);
            }
        }
        Shot {
            x: 0,
            y: 0,
            width: w,
            height: h,
            rgba,
        }
    }

    /// Partial repaints must end up identical to a full repaint.
    #[test]
    fn incremental_matches_full() {
        let mut cfg = Config::default();
        cfg.look.animations = false;
        let mut o = Overlay::new(
            Mode::Capture,
            cfg,
            Store::default(),
            noisy_shot(900, 700),
            900,
            700,
            1.0,
            vec![],
        );
        o.opened = Instant::now() - Duration::from_secs(10);
        o.render();
        let steps: Vec<Box<dyn Fn(&mut Overlay)>> = vec![
            Box::new(|o| {
                o.mouse_move((100.0, 100.0));
                o.mouse_down(false);
            }),
            Box::new(|o| {
                o.mouse_move((300.0, 250.0));
            }),
            Box::new(|o| {
                o.mouse_move((500.0, 400.0));
            }),
            Box::new(|o| {
                o.mouse_up();
            }),
            Box::new(|o| {
                o.key(&Key::Character("p".into()), Some("p"));
            }),
            Box::new(|o| {
                o.mouse_move((150.0, 150.0));
                o.mouse_down(false);
            }),
            Box::new(|o| {
                o.mouse_move((250.0, 220.0));
            }),
            Box::new(|o| {
                o.mouse_move((350.0, 160.0));
            }),
            Box::new(|o| {
                o.mouse_up();
            }),
            Box::new(|o| {
                o.key(&Key::Character("c".into()), Some("c"));
            }),
            Box::new(|o| {
                o.mouse_move((420.0, 380.0));
            }),
            Box::new(|o| {
                o.scroll(1.0);
            }),
            Box::new(|o| {
                o.key(&Key::Character("c".into()), Some("c"));
            }),
            Box::new(|o| {
                o.mouse_move((200.0, 200.0));
                o.mouse_down(false);
                o.mouse_move((260.0, 230.0));
            }),
            Box::new(|o| {
                o.key(&Key::Character("b".into()), Some("b"));
                o.mouse_move((300.0, 300.0));
                o.mouse_down(false);
                o.mouse_move((370.0, 350.0));
                o.mouse_up();
            }),
            Box::new(|o| {
                o.press_button(Btn::Settings);
            }),
            Box::new(|o| {
                let sp = o.settings_panel().unwrap();
                o.mouse_move((sp.blur.x() + sp.blur.width() * 0.3, sp.blur.y() + 5.0));
                o.mouse_down(false);
                o.mouse_up();
            }),
            Box::new(|o| {
                o.mouse_move((480.0, 120.0));
            }),
            Box::new(|o| {
                o.mouse_up();
            }),
        ];
        for (i, step) in steps.into_iter().enumerate() {
            step(&mut o);
            // The size preview expires on a timer; keep it only on the scroll step
            // so the two renders below can't straddle its expiry.
            if i != 11 {
                o.size_hint_at = None;
            }
            o.render();
            let partial = o.frame.data().to_vec();
            o.full_dirty = true;
            o.render();
            if partial != o.frame.data() {
                let diff: Vec<usize> = partial
                    .iter()
                    .zip(o.frame.data())
                    .enumerate()
                    .filter(|(_, (a, b))| a != b)
                    .map(|(j, _)| j / 4)
                    .collect();
                let first = (diff[0] % 900, diff[0] / 900);
                let last = (diff[diff.len() - 1] % 900, diff[diff.len() - 1] / 900);
                if let Ok(dir) = std::env::var("SNAPBUN_TEST_DUMP") {
                    let d = std::path::Path::new(&dir);
                    let _ = crate::output::write_png(&d.join("partial.png"), 900, 700, &partial);
                    let _ = crate::output::write_png(&d.join("full.png"), 900, 700, o.frame.data());
                }
                panic!(
                    "step {i}: partial repaint differs from full: {} px, {first:?}..{last:?}",
                    diff.len()
                );
            }
        }
    }
}

const SEL_ANIM_MS: u64 = 130;
const TOOL_ANIM_MS: u64 = 140;

fn lerp_rect(a: Rect, b: Rect, k: f32) -> Rect {
    let l = |x: f32, y: f32| x + (y - x) * k;
    Rect::from_ltrb(
        l(a.left(), b.left()),
        l(a.top(), b.top()),
        l(a.right(), b.right()),
        l(a.bottom(), b.bottom()),
    )
    .unwrap_or(b)
}

#[cfg(test)]
mod tool_memory_tests {
    use super::*;

    #[test]
    fn last_tool_is_ready_after_selecting() {
        let mut store = Store::default();
        store.tool = "arrow".into();
        let shot = Shot {
            x: 0,
            y: 0,
            width: 300,
            height: 200,
            rgba: vec![255; 300 * 200 * 4],
        };
        let mut o = Overlay::new(
            Mode::Capture,
            Config::default(),
            store,
            shot,
            300,
            200,
            1.0,
            vec![],
        );
        assert_eq!(o.tool, None);
        o.mouse_move((10.0, 10.0));
        o.mouse_down(false);
        o.mouse_move((200.0, 150.0));
        o.mouse_up();
        assert_eq!(o.tool, Some(Tool::Arrow));
        // Turning the tool off is remembered too.
        o.press_button(Btn::Tool(Tool::Arrow));
        assert_eq!(o.store.tool, "");
    }
}

#[cfg(test)]
mod live_size_tests {
    use super::*;

    #[test]
    fn scrolling_mid_shape_resizes_it() {
        let shot = Shot {
            x: 0,
            y: 0,
            width: 300,
            height: 200,
            rgba: vec![255; 300 * 200 * 4],
        };
        let mut o = Overlay::new(
            Mode::Capture,
            Config::default(),
            Store::default(),
            shot,
            300,
            200,
            1.0,
            vec![],
        );
        o.mouse_down(false);
        o.mouse_up(); // whole screen
        o.key(&Key::Character("r".into()), Some("r"));
        o.mouse_move((20.0, 20.0));
        o.mouse_down(false);
        o.mouse_move((80.0, 60.0));
        let before = o.width;
        o.scroll(1.0);
        o.scroll(1.0);
        match &o.current {
            Some(Shape::Rect { width, .. }) => assert_eq!(*width, before + 2.0),
            _ => panic!("expected a rectangle in progress"),
        }
        o.mouse_up();
    }
}

#[cfg(test)]
mod click_tests {
    use super::*;

    fn overlay() -> Overlay {
        let shot = Shot {
            x: 0,
            y: 0,
            width: 400,
            height: 300,
            rgba: vec![200; 400 * 300 * 4],
        };
        let mut o = Overlay::new(
            Mode::Capture,
            Config::default(),
            Store::default(),
            shot,
            400,
            300,
            1.0,
            vec![],
        );
        o.set_windows(vec![
            Rect::from_xywh(50.0, 40.0, 120.0, 90.0).unwrap(),
            Rect::from_xywh(30.0, 20.0, 300.0, 200.0).unwrap(),
        ]);
        o
    }

    #[test]
    fn left_click_takes_topmost_window() {
        let mut o = overlay();
        o.mouse_move((60.0, 50.0));
        // Not highlighted yet (that waits 2 s), but a click still takes the window.
        assert!(o.win_candidate.is_some() && o.hover_win.is_none());
        o.mouse_down(false);
        o.mouse_up();
        let s = o.sel.unwrap();
        assert_eq!(
            (s.x(), s.y(), s.width(), s.height()),
            (50.0, 40.0, 120.0, 90.0)
        );
    }

    #[test]
    fn right_click_takes_monitor() {
        let mut o = overlay();
        o.mouse_move((60.0, 50.0));
        assert!(matches!(o.mouse_down(true), Outcome::Continue));
        let s = o.sel.unwrap();
        assert_eq!((s.width(), s.height()), (400.0, 300.0));
    }

    #[test]
    fn esc_closes_when_idle_and_after_dropping_tool() {
        let mut o = overlay();
        assert!(matches!(
            o.key(&Key::Named(NamedKey::Escape), None),
            Outcome::Cancel
        ));
        let mut o = overlay();
        o.mouse_down(true); // monitor
        o.key(&Key::Character("p".into()), Some("p"));
        assert!(matches!(
            o.key(&Key::Named(NamedKey::Escape), None),
            Outcome::Continue
        ));
        assert!(matches!(
            o.key(&Key::Named(NamedKey::Escape), None),
            Outcome::Cancel
        ));
    }
}

#[cfg(test)]
mod quick_tests {
    use super::*;

    #[test]
    fn quick_mode_copies_right_after_selecting() {
        let shot = Shot {
            x: 0,
            y: 0,
            width: 300,
            height: 200,
            rgba: vec![90; 300 * 200 * 4],
        };
        let mut o = Overlay::new(
            Mode::Capture,
            Config::default(),
            Store::default(),
            shot,
            300,
            200,
            1.0,
            vec![],
        );
        o.set_quick_mode();
        o.mouse_move((10.0, 10.0));
        o.mouse_down(false);
        o.mouse_move((110.0, 60.0));
        match o.mouse_up() {
            Outcome::Copy(img) => assert_eq!((img.width, img.height), (100, 50)),
            _ => panic!("quick mode should copy at once"),
        }
    }
}

#[cfg(test)]
mod bar_tests {
    use super::*;

    fn on_screen(r: Rect, w: f32, h: f32) -> bool {
        r.left() >= 0.0 && r.top() >= 0.0 && r.right() <= w && r.bottom() <= h
    }

    #[test]
    fn bars_stay_on_screen_for_a_full_screen_selection() {
        for (w, h) in [(1920u32, 1080u32), (1366, 768), (800, 600)] {
            let shot = Shot {
                x: 0,
                y: 0,
                width: w,
                height: h,
                rgba: vec![50; (w * h * 4) as usize],
            };
            let mut o = Overlay::new(
                Mode::Capture,
                Config::default(),
                Store::default(),
                shot,
                w,
                h,
                1.0,
                vec![],
            );
            o.mouse_down(true); // right-click: whole monitor
            let (bar, btns) = o.toolbar().unwrap();
            let rec = o.recbar_rect().unwrap();
            let (fw, fh) = (w as f32, h as f32);
            assert!(on_screen(bar, fw, fh), "{w}x{h}: main bar {bar:?}");
            assert!(on_screen(rec, fw, fh), "{w}x{h}: record bar {rec:?}");
            for (_, r) in btns {
                assert!(on_screen(r, fw, fh), "{w}x{h}: button {r:?}");
            }
            // Record bar is in the top-right, main bar at the bottom.
            assert!(rec.top() < fh / 2.0 && rec.right() > fw / 2.0);
            assert!(bar.top() > fh / 2.0);
        }
    }

    #[test]
    fn record_bar_sits_above_a_small_selection() {
        let shot = Shot {
            x: 0,
            y: 0,
            width: 1000,
            height: 800,
            rgba: vec![50; 1000 * 800 * 4],
        };
        let mut o = Overlay::new(
            Mode::Capture,
            Config::default(),
            Store::default(),
            shot,
            1000,
            800,
            1.0,
            vec![],
        );
        o.mouse_move((300.0, 300.0));
        o.mouse_down(false);
        o.mouse_move((700.0, 500.0));
        o.mouse_up();
        let tops = o.top_bars();
        let (rec, close) = (tops[0], tops[1]);
        assert!(rec.bottom() <= 300.0, "above the selection: {rec:?}");
        // Close is its own pill, right-most, flush with the selection's edge.
        assert!(
            (close.right() - 700.0).abs() < 1.0,
            "close right-aligned: {close:?}"
        );
        assert!(
            rec.right() < close.left(),
            "separate pills: {rec:?} {close:?}"
        );
        let (_, btns) = o.toolbar().unwrap();
        let c = btns.iter().find(|(b, _)| *b == Btn::Close).unwrap().1;
        assert!(c.left() >= close.left() && c.right() <= close.right());
    }
}

#[cfg(test)]
mod panel_dropper_tests {
    use super::*;

    #[test]
    fn dropper_in_panel_picks_any_pixel_and_reopens_panel() {
        // Left half red, right half blue.
        let (w, h) = (800u32, 600u32);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for _y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(if x < w / 2 {
                    &[200, 30, 30, 255]
                } else {
                    &[30, 30, 200, 255]
                });
            }
        }
        let shot = Shot {
            x: 0,
            y: 0,
            width: w,
            height: h,
            rgba,
        };
        let mut o = Overlay::new(
            Mode::Capture,
            Config::default(),
            Store::default(),
            shot,
            w,
            h,
            1.0,
            vec![],
        );
        // Select a box on the left, open the colour panel.
        o.mouse_move((100.0, 100.0));
        o.mouse_down(false);
        o.mouse_move((300.0, 300.0));
        o.mouse_up();
        o.key(&Key::Character("c".into()), Some("c"));
        let d = o.panel().unwrap().dropper;
        o.mouse_move((d.left() + 2.0, d.top() + 2.0));
        o.mouse_down(false);
        assert!(o.eyedrop && !o.panel_open);
        // Pick a pixel far outside the selection, on the blue half.
        o.mouse_move((700.0, 550.0));
        o.mouse_down(false);
        assert_eq!(o.color, Rgb(30, 30, 200));
        assert!(o.panel_open, "panel comes back after the pick");
        o.render();
    }
}

/// How long the cursor rests on a window before it gets highlighted.
const HOVER_DELAY: Duration = Duration::from_secs(2);
