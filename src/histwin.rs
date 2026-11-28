//! The clipboard history panel: recent screenshots with real thumbnails, in a
//! small window near the tray (a bit like Windows' Win+V). Click one to copy
//! it again. Follows the system dark/light theme. Closes on Esc, a click
//! elsewhere, or after copying.

use crate::brand;
use crate::font::Font;
use crate::history::{self, Recent, THUMB_H, THUMB_W};
use crate::overlay::rrect;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use tiny_skia::{FillRule, Paint, Pixmap, PixmapPaint, Rect, Transform};
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event_loop::ActiveEventLoop;
use winit::window::{CursorIcon, Window, WindowAttributes, WindowLevel};

const ROWS: usize = 8;
const ROW_H: f32 = 82.0;
const PAD: f32 = 12.0;
const HEADER: f32 = 48.0;

struct Colors {
    bg: [u8; 4],
    row_hover: [u8; 4],
    text: [u8; 4],
    muted: [u8; 4],
    stroke: [u8; 4],
}

pub enum HistOut {
    Nothing,
    Copy(PathBuf),
    OpenFolder,
    Close,
}

pub struct HistWin {
    pub window: Rc<Window>,
    _ctx: softbuffer::Context<Rc<Window>>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    items: Vec<(Recent, Option<(u32, u32)>)>,
    font: Font,
    bold: Font,
    colors: Colors,
    accent: [u8; 4],
    mouse: (f32, f32),
    shown_once: bool,
}

impl HistWin {
    pub fn open(el: &ActiveEventLoop, accent: [u8; 4]) -> Option<HistWin> {
        let items: Vec<(Recent, Option<(u32, u32)>)> = history::recent(ROWS)
            .into_iter()
            .map(|r| {
                let size = history::png_size(&r.path);
                (r, size)
            })
            .collect();
        let (lw, lh) = panel_size(items.len());
        let attrs = WindowAttributes::default()
            .with_title(format!("{} history", brand::NAME))
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_inner_size(LogicalSize::new(lw, lh));
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs.with_skip_taskbar(true)
        };
        let window = Rc::new(el.create_window(attrs).ok()?);
        crate::platform::no_window_transitions(&window);
        let dark = crate::platform::prefers_dark();
        crate::platform::dark_title_bar(&window, dark);
        // Bottom-right of the main monitor, above the taskbar, like the tray menu.
        if let Some(m) = el.primary_monitor().or_else(|| window.current_monitor()) {
            let s = window.outer_size();
            let k = m.scale_factor();
            let x = m.position().x + m.size().width as i32 - s.width as i32 - (12.0 * k) as i32;
            let y = m.position().y + m.size().height as i32 - s.height as i32 - (60.0 * k) as i32;
            window.set_outer_position(PhysicalPosition::new(x, y));
        }
        let ctx = softbuffer::Context::new(window.clone()).ok()?;
        let surface = softbuffer::Surface::new(&ctx, window.clone()).ok()?;
        let colors = Colors::new(dark);
        let mut w = HistWin {
            window,
            _ctx: ctx,
            surface,
            items,
            font: Font::load(None),
            bold: crate::settings::bold_font(),
            colors,
            accent,
            mouse: (-1.0, -1.0),
            shown_once: false,
        };
        w.paint();
        w.window.set_visible(true);
        w.window.focus_window();
        w.shown_once = true;
        Some(w)
    }

    fn u(&self) -> f32 {
        self.window.scale_factor() as f32
    }

    fn row_rect(&self, i: usize) -> Option<Rect> {
        row_rect(self.window.inner_size().width as f32, self.u(), i)
    }

    fn folder_rect(&self) -> Option<Rect> {
        folder_rect(self.window.inner_size().width as f32, self.u())
    }

    fn hit_row(&self) -> Option<usize> {
        let (x, y) = self.mouse;
        (0..self.items.len()).find(|i| {
            self.row_rect(*i)
                .is_some_and(|r| x >= r.left() && x < r.right() && y >= r.top() && y < r.bottom())
        })
    }

    fn on_folder(&self) -> bool {
        let (x, y) = self.mouse;
        self.folder_rect()
            .is_some_and(|r| x >= r.left() && x < r.right() && y >= r.top() && y < r.bottom())
    }

    pub fn mouse_move(&mut self, p: (f32, f32)) {
        let before = (self.hit_row(), self.on_folder());
        self.mouse = p;
        let now = (self.hit_row(), self.on_folder());
        let pointer = now.0.is_some() || now.1;
        self.window.set_cursor(if pointer {
            CursorIcon::Pointer
        } else {
            CursorIcon::Default
        });
        if before != now {
            self.paint();
        }
    }

    pub fn click(&mut self) -> HistOut {
        if self.on_folder() {
            return HistOut::OpenFolder;
        }
        match self.hit_row() {
            Some(i) => HistOut::Copy(self.items[i].0.path.clone()),
            None => HistOut::Nothing,
        }
    }

    pub fn focus_lost(&mut self) -> HistOut {
        // Clicking anywhere else closes it, like a menu.
        if self.shown_once {
            HistOut::Close
        } else {
            HistOut::Nothing
        }
    }

    pub fn paint(&mut self) {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        let Some(mut pm) = Pixmap::new(size.width, size.height) else {
            return;
        };
        let look = Look {
            u: self.u(),
            hover: self.hit_row(),
            on_folder: self.on_folder(),
            colors: &self.colors,
            accent: self.accent,
        };
        draw(&mut pm, &look, &self.items, &mut self.font, &mut self.bold);
        if self.surface.resize(w, h).is_ok()
            && let Ok(mut buf) = self.surface.buffer_mut()
        {
            for (d, s) in buf.iter_mut().zip(pm.pixels()) {
                *d = (s.red() as u32) << 16 | (s.green() as u32) << 8 | s.blue() as u32;
            }
            let _ = buf.present();
        }
    }
}

impl Colors {
    fn new(dark: bool) -> Colors {
        if dark {
            Colors {
                bg: [32, 32, 32, 255],
                row_hover: [255, 255, 255, 18],
                text: [255, 255, 255, 255],
                muted: [200, 200, 200, 255],
                stroke: [64, 64, 64, 255],
            }
        } else {
            Colors {
                bg: [249, 249, 249, 255],
                row_hover: [0, 0, 0, 14],
                text: [27, 27, 27, 255],
                muted: [96, 96, 96, 255],
                stroke: [220, 220, 220, 255],
            }
        }
    }
}

/// Window size in logical pixels for `n` shots.
fn panel_size(n: usize) -> (f64, f64) {
    let rows = n.max(1) as f64;
    (380.0, HEADER as f64 + rows * ROW_H as f64 + PAD as f64)
}

fn row_rect(w: f32, u: f32, i: usize) -> Option<Rect> {
    Rect::from_xywh(
        PAD * u * 0.5,
        (HEADER + i as f32 * ROW_H) * u,
        w - PAD * u,
        (ROW_H - 4.0) * u,
    )
}

fn folder_rect(w: f32, u: f32) -> Option<Rect> {
    Rect::from_xywh(w - 112.0 * u, 12.0 * u, 100.0 * u, 26.0 * u)
}

/// What `draw` needs besides the items and fonts.
struct Look<'a> {
    u: f32,
    hover: Option<usize>,
    on_folder: bool,
    colors: &'a Colors,
    accent: [u8; 4],
}

/// Draws the whole panel into `pm`, which has the window's pixel size.
fn draw(
    pm: &mut Pixmap,
    look: &Look,
    items: &[(Recent, Option<(u32, u32)>)],
    font: &mut Font,
    bold: &mut Font,
) {
    let (pw, ph) = (pm.width() as f32, pm.height() as f32);
    let u = look.u;
    let c = look.colors;
    pm.fill(tiny_skia::Color::from_rgba8(c.bg[0], c.bg[1], c.bg[2], 255));
    let mut p = Paint::default();
    p.anti_alias = true;
    // Thin border, since the window has no frame.
    p.set_color_rgba8(c.stroke[0], c.stroke[1], c.stroke[2], 255);
    if let Some(r) = Rect::from_xywh(0.5, 0.5, pw - 1.0, ph - 1.0) {
        let path = tiny_skia::PathBuilder::from_rect(r);
        pm.stroke_path(
            &path,
            &p,
            &tiny_skia::Stroke {
                width: 1.0,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
    }
    bold.draw(
        pm,
        "Clipboard history",
        16.0 * u,
        14.0 * u,
        15.0 * u,
        c.text,
    );
    if let Some(fr) = folder_rect(pw, u) {
        if look.on_folder
            && let Some(path) = rrect(fr, 4.0 * u)
        {
            p.set_color_rgba8(
                c.row_hover[0],
                c.row_hover[1],
                c.row_hover[2],
                c.row_hover[3],
            );
            pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        }
        font.draw(
            pm,
            "Open folder",
            fr.left() + 12.0 * u,
            fr.top() + 5.0 * u,
            13.0 * u,
            look.accent,
        );
    }
    if items.is_empty() {
        font.draw(
            pm,
            "Nothing copied yet.",
            16.0 * u,
            (HEADER + 10.0) * u,
            13.0 * u,
            c.muted,
        );
    }
    for (i, (item, size)) in items.iter().enumerate() {
        let Some(r) = row_rect(pw, u, i) else {
            continue;
        };
        if look.hover == Some(i)
            && let Some(path) = rrect(r, 6.0 * u)
        {
            p.set_color_rgba8(
                c.row_hover[0],
                c.row_hover[1],
                c.row_hover[2],
                c.row_hover[3],
            );
            pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        }
        // Thumbnail (drawn at its pixel size, scaled to the row).
        let th = (ROW_H - 16.0) * u;
        let tw = th * THUMB_W as f32 / THUMB_H as f32;
        let (tx, ty) = (r.left() + 8.0 * u, r.top() + 6.0 * u);
        if let Some(thumb) = item.thumb.clone()
            && let Some(tp) = Pixmap::from_vec(
                thumb,
                tiny_skia::IntSize::from_wh(THUMB_W, THUMB_H).expect("thumb"),
            )
        {
            let sx = tw / THUMB_W as f32;
            pm.draw_pixmap(
                0,
                0,
                tp.as_ref(),
                &PixmapPaint {
                    quality: tiny_skia::FilterQuality::Bilinear,
                    ..Default::default()
                },
                Transform::from_row(sx, 0.0, 0.0, sx, tx, ty),
                None,
            );
        } else if let Some(box_r) = Rect::from_xywh(tx, ty, tw, th)
            && let Some(path) = rrect(box_r, 4.0 * u)
        {
            p.set_color_rgba8(c.stroke[0], c.stroke[1], c.stroke[2], 255);
            pm.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
        }
        let lx = tx + tw + 14.0 * u;
        font.draw(pm, &item.label, lx, r.top() + 18.0 * u, 14.0 * u, c.text);
        let sub = match size {
            Some((w, h)) => format!("{w} \u{00d7} {h}   \u{00b7}   click to copy"),
            None => "click to copy".to_string(),
        };
        font.draw(pm, &sub, lx, r.top() + 40.0 * u, 12.0 * u, c.muted);
    }
}

/// Draws the panel without a window, for the README image. `items` holds each
/// shot with its pixel size; `hover` highlights a row as if the mouse were on it.
pub fn render(
    items: &[(Recent, Option<(u32, u32)>)],
    dark: bool,
    accent: [u8; 4],
    scale: f32,
    hover: Option<usize>,
) -> Option<Pixmap> {
    let (lw, lh) = panel_size(items.len());
    let mut pm = Pixmap::new(
        (lw as f32 * scale).round() as u32,
        (lh as f32 * scale).round() as u32,
    )?;
    let colors = Colors::new(dark);
    let look = Look {
        u: scale,
        hover,
        on_folder: false,
        colors: &colors,
        accent,
    };
    draw(
        &mut pm,
        &look,
        items,
        &mut Font::load(None),
        &mut crate::settings::bold_font(),
    );
    Some(pm)
}
