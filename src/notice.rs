//! A quiet notice in the corner of the screen, used instead of message boxes
//! (which make Windows play its "ding"). Fades out after a few seconds and
//! closes when clicked. It never takes focus away from what you're doing.

use crate::brand;
use crate::font::Font;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};
use tiny_skia::{Pixmap, Rect, Transform};
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event_loop::ActiveEventLoop;
use winit::window::{Window, WindowAttributes, WindowLevel};

pub struct Notice {
    pub window: Rc<Window>,
    _context: softbuffer::Context<Rc<Window>>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    lines: Vec<String>,
    font: Font,
    bold: Font,
    accent: [u8; 4],
    shown_at: Instant,
    closed: bool,
}

const WIDTH: f64 = 380.0;
const LIFE: Duration = Duration::from_secs(9);

/// Splits `text` into lines that fit `max` pixels.
fn wrap(font: &mut Font, text: &str, size: f32, max: f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{line} {word}")
            };
            if font.measure(&candidate, size).0 > max && !line.is_empty() {
                out.push(std::mem::take(&mut line));
                line = word.to_string();
            } else {
                line = candidate;
            }
        }
        out.push(line);
    }
    out
}

impl Notice {
    pub fn show(el: &ActiveEventLoop, text: &str, accent: [u8; 4]) -> Option<Notice> {
        let mut font = Font::load(None);
        // Measure at 1x first; the window is sized in logical pixels.
        let lines = wrap(&mut font, text, 13.0, (WIDTH - 40.0) as f32);
        let height = 46.0 + lines.len() as f64 * 18.0;
        let attrs = WindowAttributes::default()
            .with_title(brand::NAME)
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_active(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_inner_size(LogicalSize::new(WIDTH, height));
        #[cfg(windows)]
        let attrs = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs.with_skip_taskbar(true)
        };
        let window = Rc::new(el.create_window(attrs).ok()?);
        crate::platform::no_window_transitions(&window);
        crate::platform::exclude_from_capture(&window);
        // Bottom-right of the main monitor, above the taskbar.
        if let Some(m) = el.primary_monitor().or_else(|| window.current_monitor()) {
            let s = window.inner_size();
            let (mx, my) = (m.position().x, m.position().y);
            let (mw, mh) = (m.size().width as i32, m.size().height as i32);
            let pad = (24.0 * m.scale_factor()) as i32;
            let taskbar = (56.0 * m.scale_factor()) as i32;
            window.set_outer_position(PhysicalPosition::new(
                mx + mw - s.width as i32 - pad,
                my + mh - s.height as i32 - pad - taskbar,
            ));
        }
        let context = softbuffer::Context::new(window.clone()).ok()?;
        let surface = softbuffer::Surface::new(&context, window.clone()).ok()?;
        let mut n = Notice {
            window,
            _context: context,
            surface,
            lines,
            bold: crate::settings::bold_font(),
            font,
            accent,
            shown_at: Instant::now(),
            closed: false,
        };
        n.paint();
        n.window.set_visible(true);
        Some(n)
    }

    pub fn close(&mut self) {
        self.closed = true;
    }

    pub fn done(&self) -> bool {
        self.closed || self.shown_at.elapsed() > LIFE
    }

    pub fn paint(&mut self) {
        let size = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        let u = self.window.scale_factor() as f32;
        let Some(mut pm) = Pixmap::new(size.width, size.height) else {
            return;
        };
        pm.fill(tiny_skia::Color::from_rgba8(32, 32, 32, 255));
        // Accent strip on the left, like a Windows toast.
        if let Some(r) = Rect::from_xywh(0.0, 0.0, 4.0 * u, size.height as f32) {
            let mut p = tiny_skia::Paint::default();
            p.set_color_rgba8(self.accent[0], self.accent[1], self.accent[2], 255);
            pm.fill_rect(r, &p, Transform::identity(), None);
        }
        self.bold.draw(
            &mut pm,
            brand::NAME,
            20.0 * u,
            12.0 * u,
            13.0 * u,
            [255, 255, 255, 255],
        );
        let mut y = 32.0 * u;
        for line in &self.lines {
            self.font
                .draw(&mut pm, line, 20.0 * u, y, 13.0 * u, [210, 210, 210, 255]);
            y += 18.0 * u;
        }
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
