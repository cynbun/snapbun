//! Live colour picker (Windows): the screen keeps running while you pick.
//!
//! A full-screen window at 1/255 opacity catches clicks and keys (you can't
//! see it), and a small magnifier window follows the cursor, refreshed from
//! the live screen. Both are excluded from screen capture, so the magnifier
//! never samples itself.

use crate::color::Rgb;
use crate::font::Font;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};
use tiny_skia::{Paint, Pixmap, Rect, Transform};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Window, WindowAttributes, WindowLevel};

const CELLS: i32 = 11;

pub enum PickOut {
    Nothing,
    /// Shift+click keeps the picker open (the picker handles that itself).
    Copy {
        text: String,
        color: Rgb,
        #[allow(dead_code)]
        keep_open: bool,
    },
    Close,
}

pub struct LivePick {
    pub catcher: Rc<Window>,
    _c_ctx: softbuffer::Context<Rc<Window>>,
    c_surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    pub loupe: Rc<Window>,
    _l_ctx: softbuffer::Context<Rc<Window>>,
    l_surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,

    desk: (i32, i32, i32, i32),
    cursor: (i32, i32),
    mods: ModifiersState,
    cells: Vec<[u8; 3]>,
    font: Font,
    history: Vec<Rgb>,
    click_fmt: String,
    right_fmt: String,
    upper: bool,
    copied: Option<(String, Rgb, Instant)>,
    loupe_pos: (i32, i32),
}

fn make_layered(window: &Window) {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    if let Ok(h) = window.window_handle()
        && let RawWindowHandle::Win32(w) = h.as_raw()
    {
        let hwnd = w.hwnd.get() as _;
        unsafe {
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
            SetWindowLongW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED as i32);
            // 1 out of 255: invisible, but still gets the mouse.
            SetLayeredWindowAttributes(hwnd, 0, 1, LWA_ALPHA);
        }
    }
}

fn set_cursor_pos(x: i32, y: i32) {
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::SetCursorPos(x, y);
    }
}

fn cursor_pos() -> (i32, i32) {
    let mut p = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

impl LivePick {
    pub fn open(
        el: &ActiveEventLoop,
        cfg: &crate::config::Config,
        history: Vec<Rgb>,
    ) -> Option<LivePick> {
        use winit::platform::windows::WindowAttributesExtWindows;
        let desk = crate::capture::virtual_screen();
        let catcher = Rc::new(
            el.create_window(
                WindowAttributes::default()
                    .with_title(crate::brand::NAME)
                    .with_decorations(false)
                    .with_resizable(false)
                    .with_visible(false)
                    .with_window_level(WindowLevel::AlwaysOnTop)
                    .with_skip_taskbar(true)
                    .with_position(PhysicalPosition::new(desk.0, desk.1))
                    .with_inner_size(PhysicalSize::new(
                        desk.2.max(1) as u32,
                        desk.3.max(1) as u32,
                    )),
            )
            .ok()?,
        );
        crate::platform::no_window_transitions(&catcher);
        crate::platform::exclude_from_capture(&catcher);
        make_layered(&catcher);
        catcher.set_cursor(CursorIcon::Crosshair);
        let loupe = Rc::new(
            el.create_window(
                WindowAttributes::default()
                    .with_title(crate::brand::NAME)
                    .with_decorations(false)
                    .with_resizable(false)
                    .with_visible(false)
                    .with_active(false)
                    .with_window_level(WindowLevel::AlwaysOnTop)
                    .with_skip_taskbar(true)
                    .with_inner_size(winit::dpi::LogicalSize::new(156.0, 222.0)),
            )
            .ok()?,
        );
        crate::platform::no_window_transitions(&loupe);
        crate::platform::exclude_from_capture(&loupe);
        // The magnifier never takes the mouse; clicks and moves go to the catcher.
        let _ = loupe.set_cursor_hittest(false);
        let c_ctx = softbuffer::Context::new(catcher.clone()).ok()?;
        let c_surface = softbuffer::Surface::new(&c_ctx, catcher.clone()).ok()?;
        let l_ctx = softbuffer::Context::new(loupe.clone()).ok()?;
        let l_surface = softbuffer::Surface::new(&l_ctx, loupe.clone()).ok()?;
        let mut p = LivePick {
            catcher,
            _c_ctx: c_ctx,
            c_surface,
            loupe,
            _l_ctx: l_ctx,
            l_surface,

            desk,
            cursor: cursor_pos(),
            mods: ModifiersState::empty(),
            cells: vec![[0, 0, 0]; (CELLS * CELLS) as usize],
            font: Font::load(None),
            history,
            click_fmt: cfg.picker.click_format.clone(),
            right_fmt: cfg.picker.right_click_format.clone(),
            upper: cfg.picker.uppercase_hex,
            copied: None,
            loupe_pos: (i32::MIN, i32::MIN),
        };
        p.paint_catcher();
        p.catcher.set_visible(true);
        p.catcher.focus_window();
        p.refresh();
        p.loupe.set_visible(true);
        Some(p)
    }

    fn paint_catcher(&mut self) {
        let s = self.catcher.inner_size();
        if let (Some(w), Some(h)) = (NonZeroU32::new(s.width), NonZeroU32::new(s.height))
            && self.c_surface.resize(w, h).is_ok()
            && let Ok(mut buf) = self.c_surface.buffer_mut()
        {
            buf.fill(0);
            let _ = buf.present();
        }
    }

    fn color(&self) -> Rgb {
        let c = self.cells[(CELLS / 2 * CELLS + CELLS / 2) as usize];
        Rgb(c[0], c[1], c[2])
    }

    /// Re-sample the live screen around the cursor and redraw the magnifier.
    pub fn refresh(&mut self) {
        if self.copied.is_none() {
            let half = CELLS / 2;
            if let Ok(shot) =
                crate::capture::grab_plain(self.cursor.0 - half, self.cursor.1 - half, CELLS, CELLS)
            {
                for (i, px) in shot
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .enumerate()
                    .take(self.cells.len())
                {
                    self.cells[i] = [px[0], px[1], px[2]];
                }
            }
        }
        self.place_loupe();
        self.paint_loupe();
    }

    fn place_loupe(&mut self) {
        let s = self.loupe.outer_size();
        let (w, h) = (s.width as i32, s.height as i32);
        let off = 24;
        let (dx, dy, dw, dh) = self.desk;
        let mut x = self.cursor.0 + off;
        let mut y = self.cursor.1 + off;
        if x + w > dx + dw {
            x = self.cursor.0 - off - w;
        }
        if y + h > dy + dh {
            y = self.cursor.1 - off - h;
        }
        if (x, y) != self.loupe_pos {
            self.loupe_pos = (x, y);
            self.loupe.set_outer_position(PhysicalPosition::new(x, y));
        }
    }

    fn paint_loupe(&mut self) {
        let size = self.loupe.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        let Some(mut pm) = Pixmap::new(size.width, size.height) else {
            return;
        };
        let u = self.loupe.scale_factor() as f32;
        pm.fill(tiny_skia::Color::from_rgba8(28, 26, 34, 255));
        let pad = 8.0 * u;
        let cell = (size.width as f32 - pad * 2.0) / CELLS as f32;
        let mut paint = Paint::default();
        for j in 0..CELLS {
            for i in 0..CELLS {
                let c = self.cells[(j * CELLS + i) as usize];
                paint.set_color_rgba8(c[0], c[1], c[2], 255);
                if let Some(r) =
                    Rect::from_xywh(pad + i as f32 * cell, pad + j as f32 * cell, cell, cell)
                {
                    pm.fill_rect(r, &paint, Transform::identity(), None);
                }
            }
        }
        let c = self.color();
        // Centre pixel marker, dark or light depending on the colour under it.
        let ring = if c.luma() > 140.0 { 0 } else { 255 };
        paint.set_color_rgba8(ring, ring, ring, 255);
        paint.anti_alias = true;
        let mid = pad + (CELLS / 2) as f32 * cell;
        if let Some(r) = Rect::from_xywh(mid, mid, cell, cell) {
            let p = tiny_skia::PathBuilder::from_rect(r);
            pm.stroke_path(
                &p,
                &paint,
                &tiny_skia::Stroke {
                    width: 1.5 * u,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
        let grid_bottom = pad + CELLS as f32 * cell;
        let white = [236, 232, 240, 255];
        let muted = [160, 154, 170, 255];
        match &self.copied {
            Some((text, col, _)) => {
                paint.set_color_rgba8(col.0, col.1, col.2, 255);
                if let Some(r) = Rect::from_xywh(pad, grid_bottom + 8.0 * u, 22.0 * u, 22.0 * u) {
                    pm.fill_rect(r, &paint, Transform::identity(), None);
                }
                self.font.draw(
                    &mut pm,
                    "Copied",
                    pad + 30.0 * u,
                    grid_bottom + 6.0 * u,
                    12.0 * u,
                    muted,
                );
                self.font.draw(
                    &mut pm,
                    text,
                    pad + 30.0 * u,
                    grid_bottom + 21.0 * u,
                    12.0 * u,
                    white,
                );
            }
            None => {
                paint.set_color_rgba8(c.0, c.1, c.2, 255);
                if let Some(r) = Rect::from_xywh(pad, grid_bottom + 8.0 * u, 22.0 * u, 22.0 * u) {
                    pm.fill_rect(r, &paint, Transform::identity(), None);
                }
                self.font.draw(
                    &mut pm,
                    &c.hex(self.upper),
                    pad + 30.0 * u,
                    grid_bottom + 6.0 * u,
                    14.0 * u,
                    white,
                );
                let rgb = format!("{}, {}, {}", c.0, c.1, c.2);
                self.font.draw(
                    &mut pm,
                    &rgb,
                    pad + 30.0 * u,
                    grid_bottom + 23.0 * u,
                    11.0 * u,
                    muted,
                );
            }
        }
        self.font.draw(
            &mut pm,
            "click copies, Esc closes",
            pad,
            size.height as f32 - 20.0 * u,
            10.5 * u,
            muted,
        );
        if self.l_surface.resize(w, h).is_ok()
            && let Ok(mut buf) = self.l_surface.buffer_mut()
        {
            for (d, s) in buf.iter_mut().zip(pm.pixels()) {
                *d = (s.red() as u32) << 16 | (s.green() as u32) << 8 | s.blue() as u32;
            }
            let _ = buf.present();
        }
    }

    /// The short "Copied" display is over and the picker can close.
    pub fn finished(&self) -> bool {
        self.copied
            .as_ref()
            .is_some_and(|(_, _, t)| t.elapsed() > Duration::from_millis(550))
    }

    pub fn modifiers(&mut self, m: ModifiersState) {
        self.mods = m;
    }

    pub fn mouse_move(&mut self, _p: (f64, f64)) {
        // Ask Windows directly: client coordinates go wrong if the window was
        // moved or rescaled by a monitor with different scaling.
        self.cursor = cursor_pos();
        self.refresh();
    }

    fn copy(&mut self, right: bool) -> PickOut {
        let c = self.color();
        let fmt = if right {
            &self.right_fmt
        } else {
            &self.click_fmt
        };
        let text = c.format(fmt, self.upper);
        let keep_open = self.mods.shift_key();
        if !keep_open {
            self.copied = Some((text.clone(), c, Instant::now()));
            self.paint_loupe();
        }
        PickOut::Copy {
            text,
            color: c,
            keep_open,
        }
    }

    pub fn click(&mut self, right: bool) -> PickOut {
        if self.copied.is_some() {
            return PickOut::Nothing;
        }
        self.copy(right)
    }

    pub fn key(&mut self, key: &Key) -> PickOut {
        if self.copied.is_some() {
            return PickOut::Nothing;
        }
        let step = if self.mods.shift_key() { 10 } else { 1 };
        let (mut x, mut y) = self.cursor;
        match key {
            Key::Named(NamedKey::Escape) => return PickOut::Close,
            Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space) => return self.copy(false),
            Key::Named(NamedKey::ArrowLeft) => x -= step,
            Key::Named(NamedKey::ArrowRight) => x += step,
            Key::Named(NamedKey::ArrowUp) => y -= step,
            Key::Named(NamedKey::ArrowDown) => y += step,
            Key::Character(s) => {
                if let Ok(d) = s.parse::<usize>()
                    && (1..=9).contains(&d)
                    && let Some(c) = self.history.get(d - 1).copied()
                {
                    let text = c.format(&self.click_fmt, self.upper);
                    self.copied = Some((text.clone(), c, Instant::now()));
                    self.paint_loupe();
                    return PickOut::Copy {
                        text,
                        color: c,
                        keep_open: false,
                    };
                }
                return PickOut::Nothing;
            }
            _ => return PickOut::Nothing,
        }
        set_cursor_pos(x, y);
        self.cursor = (x, y);
        self.refresh();
        PickOut::Nothing
    }

    /// Position and size the catcher must keep (the whole desktop).
    pub fn desk(&self) -> (i32, i32, i32, i32) {
        self.desk
    }

    pub fn owns(&self, id: winit::window::WindowId) -> bool {
        self.catcher.id() == id || self.loupe.id() == id
    }
}
