//! Developer aid: draws the images for the README (banner and screenshots)
//! with the app's own UI code, on a made-up desktop so no real screen
//! content ends up in the repository. Run: `snapbun __readme-art docs`.
//! The tray menu image is a capture of the real menu instead, from
//! `snapbun __menu-shot docs/tray.png` (Windows only).

use crate::capture::Shot;
use crate::color::Rgb;
use crate::config::Config;
use crate::font::Font;
use crate::overlay::{Mode, Overlay};
use crate::store::Store;
use std::path::Path;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};
use winit::keyboard::Key;

const BG: [u8; 4] = [28, 26, 34, 255];
const PINK: [u8; 4] = [255, 111, 145, 255];
const TEXT: [u8; 4] = [236, 232, 240, 255];
const MUTED: [u8; 4] = [160, 154, 170, 255];

fn paint(c: [u8; 4]) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c[0], c[1], c[2], c[3]);
    p.anti_alias = true;
    p
}

fn rrect(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, c: [u8; 4]) {
    if let Some(rect) = Rect::from_xywh(x, y, w, h)
        && let Some(p) = crate::overlay::rrect(rect, r)
    {
        pm.fill_path(
            &p,
            &paint(c),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn save(pm: &Pixmap, path: &Path) {
    let rgba: Vec<u8> = pm
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    let _ = crate::output::write_png(path, pm.width(), pm.height(), &rgba);
}

/// A soft plum-to-rose wallpaper with a few pixel sparkles.
fn wallpaper(w: u32, h: u32) -> Pixmap {
    let mut pm = Pixmap::new(w, h).expect("wallpaper");
    {
        let d = pm.data_mut();
        for y in 0..h {
            let t = y as f32 / h as f32;
            let top = [43.0, 29.0, 58.0];
            let bot = [120.0, 52.0, 88.0];
            for x in 0..w {
                let s = x as f32 / w as f32 * 0.25;
                let i = ((y * w + x) * 4) as usize;
                for c in 0..3 {
                    d[i + c] = (top[c] + (bot[c] - top[c]) * (t * 0.8 + s)).min(255.0) as u8;
                }
                d[i + 3] = 255;
            }
        }
    }
    // Pixel sparkles, placed by a fixed pattern so the image is the same every run.
    let mut seed: u32 = 7;
    for _ in 0..60 {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let x = (seed >> 8) % w;
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let y = (seed >> 8) % h;
        let s = 3.0 + (seed % 3) as f32;
        if let Some(r) = Rect::from_xywh(x as f32, y as f32, s, s) {
            pm.fill_rect(r, &paint([255, 214, 226, 140]), Transform::identity(), None);
        }
    }
    pm
}

/// The wallpaper with a made-up app window on it, so the overlay has
/// something to frame.
fn fake_desktop(w: u32, h: u32) -> Pixmap {
    let mut pm = wallpaper(w, h);
    // The made-up window.
    let (wx, wy, ww, wh) = (
        w as f32 * 0.16,
        h as f32 * 0.14,
        w as f32 * 0.54,
        h as f32 * 0.66,
    );
    rrect(&mut pm, wx + 6.0, wy + 10.0, ww, wh, 12.0, [0, 0, 0, 70]);
    rrect(&mut pm, wx, wy, ww, wh, 12.0, [37, 34, 46, 255]);
    rrect(&mut pm, wx, wy, ww, 40.0, 12.0, [30, 27, 38, 255]);
    for (i, c) in [[255, 95, 87, 255], [254, 188, 46, 255], [40, 200, 64, 255]]
        .iter()
        .enumerate()
    {
        if let Some(p) = PathBuilder::from_circle(wx + 22.0 + i as f32 * 20.0, wy + 20.0, 6.0) {
            pm.fill_path(
                &p,
                &paint(*c),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
    // Text lines and a picture block.
    let lines = [0.62, 0.48, 0.55, 0.30];
    for (i, f) in lines.iter().enumerate() {
        rrect(
            &mut pm,
            wx + 28.0,
            wy + 70.0 + i as f32 * 26.0,
            ww * f,
            12.0,
            6.0,
            [86, 80, 102, 255],
        );
    }
    let (px, py, pw, ph) = (wx + 28.0, wy + 190.0, ww * 0.5, wh - 230.0);
    rrect(&mut pm, px, py, pw, ph, 10.0, [255, 143, 171, 255]);
    rrect(
        &mut pm,
        px + pw * 0.12,
        py + ph * 0.18,
        pw * 0.76,
        ph * 0.64,
        8.0,
        [255, 196, 210, 255],
    );
    let logo = crate::logo::rgba_at(160);
    if let Some(lp) = Pixmap::from_vec(logo, tiny_skia::IntSize::from_wh(160, 160).expect("size")) {
        pm.draw_pixmap(
            (px + pw / 2.0 - 80.0) as i32,
            (py + ph / 2.0 - 80.0) as i32,
            lp.as_ref(),
            &tiny_skia::PixmapPaint {
                quality: tiny_skia::FilterQuality::Nearest,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
    }
    for i in 0..5 {
        rrect(
            &mut pm,
            px + pw + 24.0,
            py + 8.0 + i as f32 * 30.0,
            ww * 0.3,
            12.0,
            6.0,
            [70, 65, 86, 255],
        );
    }
    pm
}

fn shot_of(pm: &Pixmap) -> Shot {
    Shot {
        x: 0,
        y: 0,
        width: pm.width(),
        height: pm.height(),
        rgba: pm.data().to_vec(),
    }
}

fn crop(pm: &Pixmap, x: u32, y: u32, w: u32, h: u32) -> Pixmap {
    pm.clone_rect(tiny_skia::IntRect::from_xywh(x as i32, y as i32, w, h).expect("crop"))
        .expect("crop")
}

fn key(o: &mut Overlay, k: &str) {
    o.key(&Key::Character(k.into()), Some(k));
}

pub fn write_all(dir: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    let mut cfg = Config::default();
    cfg.look.animations = false;
    let mut store = Store::default();
    store.recent = vec![Rgb(255, 111, 145), Rgb(30, 136, 229), Rgb(67, 160, 71)];
    store.saved = vec![
        Rgb(255, 111, 145),
        Rgb(253, 216, 53),
        Rgb(142, 36, 170),
        Rgb(30, 136, 229),
    ];
    store.picked = vec![
        Rgb(255, 111, 145),
        Rgb(255, 196, 210),
        Rgb(43, 29, 58),
        Rgb(40, 200, 64),
    ];
    store.current = Rgb(255, 111, 145);
    store.width = 5.0;

    let (w, h) = (1400u32, 860u32);
    let desk = fake_desktop(w, h);

    // 1. Drawing on a selection.
    let mut o = Overlay::new(
        Mode::Capture,
        cfg.clone(),
        store.clone(),
        shot_of(&desk),
        w,
        h,
        1.0,
        vec![],
    );
    o.mouse_move((180.0, 108.0));
    o.mouse_down(false);
    o.mouse_move((1000.0, 690.0));
    o.mouse_up();
    key(&mut o, "a");
    o.mouse_move((912.0, 336.0));
    o.mouse_down(false);
    o.mouse_move((562.0, 452.0));
    o.mouse_up();
    key(&mut o, "n");
    o.mouse_move((940.0, 316.0));
    o.mouse_down(false);
    o.mouse_up();
    key(&mut o, "r");
    o.mouse_move((343.0, 381.0));
    o.mouse_down(false);
    o.mouse_move((539.0, 577.0));
    o.mouse_up();
    key(&mut o, "t");
    o.mouse_move((745.0, 186.0));
    o.mouse_down(false);
    o.mouse_up();
    for c in "look, a bunny".chars() {
        let s = c.to_string();
        o.key(&Key::Character(s.as_str().into()), Some(&s));
    }
    o.key(&Key::Named(winit::keyboard::NamedKey::Escape), None);
    o.mouse_move((1300.0, 820.0));
    o.render();
    save(&o.frame, &dir.join("draw.png"));
    let drawn = crop(&o.frame, 180, 108, 820, 582);

    // 2. The colour panel.
    key(&mut o, "c");
    o.mouse_move((1300.0, 820.0));
    o.render();
    save(
        &crop(&o.frame, 330, 260, 1070, 600),
        &dir.join("colours.png"),
    );

    // 3. Colour picker with its magnifier.
    let mut p = Overlay::new(
        Mode::Pick,
        cfg.clone(),
        store.clone(),
        shot_of(&desk),
        w,
        h,
        1.0,
        vec![],
    );
    // On the pink lining of the right ear, next to the white, so the
    // magnifier shows both.
    p.mouse_move((464.0, 447.0));
    p.render();
    save(&crop(&p.frame, 250, 330, 560, 440), &dir.join("picker.png"));

    // 4. Settings window.
    let mut s = crate::settings::Settings::new(cfg.clone(), 900, 640, 1.0);
    s.show_page(crate::settings::Settings::pages()[1]);
    s.render();
    save(&s.frame, &dir.join("settings.png"));

    // 5. The clipboard history panel, with thumbnails made from the images
    // above. The tray menu image (tray.png) is a real capture instead; see
    // `__menu-shot`.
    let thumbs = [
        drawn,
        crop(&o.frame, 330, 260, 1070, 600),
        crop(&p.frame, 250, 330, 560, 440),
        s.frame.clone(),
    ];
    history_panel(&dir.join("history.png"), &cfg, &thumbs);

    banner(&dir.join("banner.png"))?;
    Ok(())
}

/// The header image: the badge, the name, a line about it, and a toolbar
/// drawn with the same icons the app uses.
fn banner(path: &Path) -> anyhow::Result<()> {
    let (w, h) = (1280u32, 400u32);
    let mut pm = Pixmap::new(w, h).expect("banner");
    pm.fill(tiny_skia::Color::from_rgba8(BG[0], BG[1], BG[2], 255));
    // Faint pixel grid, a nod to the pixel logo.
    for y in (0..h).step_by(16) {
        for x in (0..w).step_by(16) {
            if (x / 16 + y / 16) % 2 == 0
                && let Some(r) = Rect::from_xywh(x as f32, y as f32, 16.0, 16.0)
            {
                pm.fill_rect(r, &paint([255, 255, 255, 5]), Transform::identity(), None);
            }
        }
    }
    // Selection frame with handles around the whole composition.
    let (sx, sy, sw, sh) = (70.0, 60.0, 1140.0, 280.0);
    let frame = PathBuilder::from_rect(Rect::from_xywh(sx, sy, sw, sh).expect("frame"));
    let mut pk = paint(PINK);
    pk.anti_alias = false;
    pm.stroke_path(
        &frame,
        &pk,
        &tiny_skia::Stroke {
            width: 2.0,
            ..Default::default()
        },
        Transform::identity(),
        None,
    );
    for (hx, hy) in [
        (sx, sy),
        (sx + sw, sy),
        (sx, sy + sh),
        (sx + sw, sy + sh),
        (sx + sw / 2.0, sy),
        (sx + sw / 2.0, sy + sh),
        (sx, sy + sh / 2.0),
        (sx + sw, sy + sh / 2.0),
    ] {
        if let Some(r) = Rect::from_xywh(hx - 5.0, hy - 5.0, 10.0, 10.0) {
            pm.fill_rect(r, &paint([255, 255, 255, 255]), Transform::identity(), None);
            let p = PathBuilder::from_rect(r);
            pm.stroke_path(
                &p,
                &pk,
                &tiny_skia::Stroke {
                    width: 2.0,
                    ..Default::default()
                },
                Transform::identity(),
                None,
            );
        }
    }
    // Size label, like the real one.
    let mut font = Font::load(None);
    let mut bold = crate::settings::bold_font();
    rrect(&mut pm, sx, sy - 34.0, 120.0, 26.0, 6.0, [40, 37, 48, 255]);
    font.draw(
        &mut pm,
        "1140 \u{00d7} 280",
        sx + 12.0,
        sy - 30.0,
        14.0,
        TEXT,
    );

    // Badge.
    let logo = crate::logo::rgba_at(200);
    let lp =
        Pixmap::from_vec(logo, tiny_skia::IntSize::from_wh(200, 200).expect("size")).expect("logo");
    pm.draw_pixmap(
        120,
        100,
        lp.as_ref(),
        &tiny_skia::PixmapPaint {
            quality: tiny_skia::FilterQuality::Nearest,
            ..Default::default()
        },
        Transform::identity(),
        None,
    );

    bold.draw(&mut pm, "Snapbun", 360.0, 108.0, 84.0, TEXT);
    font.draw(
        &mut pm,
        "Quick screenshots, scribbles, recordings and colour picks.",
        364.0,
        214.0,
        24.0,
        MUTED,
    );

    // A toolbar pill with the real icons.
    let tools = [
        crate::shapes::Tool::Pen,
        crate::shapes::Tool::Arrow,
        crate::shapes::Tool::Rect,
        crate::shapes::Tool::Text,
        crate::shapes::Tool::Pixelate,
        crate::shapes::Tool::Counter,
    ];
    let (tx, ty, bs) = (364.0, 262.0, 40.0);
    let n = tools.len() as f32 + 3.0;
    rrect(
        &mut pm,
        tx,
        ty,
        n * (bs + 4.0) + 12.0,
        bs + 12.0,
        12.0,
        [40, 37, 48, 255],
    );
    let mut x = tx + 8.0;
    for (i, t) in tools.iter().enumerate() {
        if i == 0 {
            rrect(&mut pm, x, ty + 6.0, bs, bs, 8.0, PINK);
        }
        let fg = if i == 0 { [20, 20, 24, 255] } else { TEXT };
        crate::icons::draw(
            Transform::identity(),
            &mut pm,
            crate::icons::Icon::Tool(*t),
            x + 7.0,
            ty + 13.0,
            bs - 14.0,
            fg,
        );
        x += bs + 4.0;
    }
    for icon in [
        crate::icons::Icon::Dropper,
        crate::icons::Icon::Gif,
        crate::icons::Icon::Video,
    ] {
        crate::icons::draw(
            Transform::identity(),
            &mut pm,
            icon,
            x + 7.0,
            ty + 13.0,
            bs - 14.0,
            TEXT,
        );
        x += bs + 4.0;
    }
    font.draw(
        &mut pm,
        "Windows  \u{00b7}  Linux  \u{00b7}  2 MB  \u{00b7}  Rust",
        364.0 + n * (bs + 4.0) + 40.0,
        ty + 16.0,
        18.0,
        MUTED,
    );
    save(&pm, path);
    Ok(())
}

/// The clipboard history panel, drawn by the panel's own code, with
/// thumbnails made from the other README images.
fn history_panel(path: &Path, cfg: &Config, sources: &[Pixmap]) {
    let labels = [
        "Today 14:31:52",
        "Today 14:28:10",
        "Today 13:05:47",
        "27 Nov 22:14",
    ];
    let items: Vec<_> = sources
        .iter()
        .zip(labels)
        .map(|(src, label)| {
            let thumb = crate::history::thumbnail(src.width(), src.height(), src.data());
            let shot = crate::history::Recent {
                path: std::path::PathBuf::new(),
                label: label.into(),
                thumb: Some(thumb),
            };
            (shot, Some((src.width(), src.height())))
        })
        .collect();
    let a = Rgb::parse(&cfg.look.accent).unwrap_or(Rgb(255, 111, 145));
    if let Some(pm) = crate::histwin::render(&items, true, [a.0, a.1, a.2, 255], 1.5, Some(0)) {
        save(&pm, path);
    }
}

#[cfg(windows)]
fn hline(pm: &mut Pixmap, x: f32, y: f32, w: f32, t: f32, c: [u8; 4]) {
    if let Some(r) = Rect::from_xywh(x, y, w, t) {
        pm.fill_rect(r, &paint(c), Transform::identity(), None);
    }
}

#[cfg(windows)]
fn stroke_line(pm: &mut Pixmap, pts: &[(f32, f32)], width: f32, c: [u8; 4]) {
    let mut pb = PathBuilder::new();
    for (i, (x, y)) in pts.iter().enumerate() {
        if i == 0 {
            pb.move_to(*x, *y);
        } else {
            pb.line_to(*x, *y);
        }
    }
    if let Some(p) = pb.finish() {
        let st = tiny_skia::Stroke {
            width,
            line_cap: tiny_skia::LineCap::Round,
            line_join: tiny_skia::LineJoin::Round,
            ..Default::default()
        };
        pm.stroke_path(&p, &paint(c), &st, Transform::identity(), None);
    }
}

/// A Windows 11 style taskbar strip along the bottom of `pm` with the tray
/// corner: overflow chevron, the bunny and the clock. `u` is the display
/// scale. Returns the bunny's centre x.
#[cfg(windows)]
fn taskbar(pm: &mut Pixmap, u: f32) -> f32 {
    let (wf, hf) = (pm.width() as f32, pm.height() as f32);
    let mut font = Font::load(None);
    let tb = menu_shot::TASKBAR as f32 * u;
    hline(pm, 0.0, hf - tb, wf, tb, [30, 29, 36, 255]);
    hline(pm, 0.0, hf - tb, wf, u, [58, 56, 66, 255]);
    let ty = hf - tb / 2.0;
    let cs = 12.0 * u;
    let clock_r = wf - 14.0 * u;
    for (t, yy) in [("14:32", ty - font.line_height(cs)), ("28-11-2026", ty)] {
        let tw = font.measure(t, cs).0;
        font.draw(pm, t, clock_r - tw, yy, cs, TEXT);
    }
    let icon_c = clock_r - font.measure("28-11-2026", cs).0 - 30.0 * u;
    rrect(
        pm,
        icon_c - 16.0 * u,
        ty - 18.0 * u,
        32.0 * u,
        36.0 * u,
        5.0 * u,
        [255, 255, 255, 22],
    );
    let isz = (24.0 * u).round() as u32;
    let logo = crate::logo::rgba_at(isz);
    if let Some(lp) = Pixmap::from_vec(logo, tiny_skia::IntSize::from_wh(isz, isz).expect("size")) {
        pm.draw_pixmap(
            (icon_c - isz as f32 / 2.0) as i32,
            (ty - isz as f32 / 2.0) as i32,
            lp.as_ref(),
            &tiny_skia::PixmapPaint {
                quality: tiny_skia::FilterQuality::Nearest,
                ..Default::default()
            },
            Transform::identity(),
            None,
        );
    }
    let chev_x = icon_c - 40.0 * u;
    stroke_line(
        pm,
        &[
            (chev_x - 5.0 * u, ty + 2.5 * u),
            (chev_x, ty - 2.5 * u),
            (chev_x + 5.0 * u, ty + 2.5 * u),
        ],
        1.4 * u,
        TEXT,
    );
    icon_c
}

/// Photographs the real tray menu for the README: opens it over a made-up
/// desktop in a window of our own and grabs that window's part of the
/// screen. Run: `snapbun __menu-shot docs/tray.png`.
#[cfg(windows)]
pub fn menu_shot(path: &Path) -> anyhow::Result<()> {
    crate::platform::follow_system_menu_theme();
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let el = winit::event_loop::EventLoop::new()?;
    let mut app = menu_shot::App::new(path)?;
    el.run_app(&mut app)?;
    app.result
        .unwrap_or_else(|| Err(anyhow::anyhow!("the window closed before the menu opened")))
}

#[cfg(not(windows))]
pub fn menu_shot(_path: &Path) -> anyhow::Result<()> {
    anyhow::bail!("__menu-shot only works on Windows")
}

#[cfg(windows)]
mod menu_shot {
    use super::*;
    use anyhow::{Context, anyhow, bail};
    use std::num::NonZeroU32;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};
    use tray_icon::menu::{CheckMenuItem, ContextMenu, Menu, Submenu};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    use winit::application::ApplicationHandler;
    use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition};
    use winit::event::WindowEvent;
    use winit::event_loop::{ActiveEventLoop, ControlFlow};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use winit::window::{Window, WindowAttributes, WindowId, WindowLevel};

    const W: f64 = 900.0;
    const H: f64 = 560.0;
    pub const TASKBAR: f64 = 48.0;

    pub struct App {
        path: PathBuf,
        menu: Menu,
        _autostart: CheckMenuItem,
        _colors: Submenu,
        window: Option<Rc<Window>>,
        _ctx: Option<softbuffer::Context<Rc<Window>>>,
        surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
        /// The bunny's centre, in window pixels.
        icon_x: f32,
        painted: Option<Instant>,
        pub result: Option<anyhow::Result<()>>,
    }

    impl App {
        pub fn new(path: &Path) -> anyhow::Result<App> {
            use crate::app::Job;
            let cfg = Config::default();
            let keys = [
                (Job::Capture, cfg.hotkeys.capture.clone()),
                (Job::Pick, cfg.hotkeys.pick_color.clone()),
                (Job::FullToClipboard, cfg.hotkeys.full_to_clipboard.clone()),
            ];
            let (menu, autostart, colors) = crate::tray::build_menu(&keys, true)?;
            let picked = [
                Rgb(255, 111, 145),
                Rgb(30, 136, 229),
                Rgb(67, 160, 71),
                Rgb(253, 216, 53),
                Rgb(142, 36, 170),
            ];
            crate::tray::fill_colors(&colors, &picked, cfg.picker.uppercase_hex);
            Ok(App {
                path: path.to_path_buf(),
                menu,
                _autostart: autostart,
                _colors: colors,
                window: None,
                _ctx: None,
                surface: None,
                icon_x: 0.0,
                painted: None,
                result: None,
            })
        }

        fn paint(&mut self) {
            let (Some(window), Some(surface)) = (&self.window, &mut self.surface) else {
                return;
            };
            let size = window.inner_size();
            let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
            else {
                return;
            };
            let mut pm = wallpaper(size.width, size.height);
            self.icon_x = taskbar(&mut pm, window.scale_factor() as f32);
            if surface.resize(w, h).is_ok()
                && let Ok(mut buf) = surface.buffer_mut()
            {
                for (d, s) in buf.iter_mut().zip(pm.pixels()) {
                    *d = (s.red() as u32) << 16 | (s.green() as u32) << 8 | s.blue() as u32;
                }
                let _ = buf.present();
            }
        }

        fn shoot(&mut self) -> anyhow::Result<()> {
            let window = self.window.clone().context("no window")?;
            let hwnd = match window.window_handle()?.as_raw() {
                RawWindowHandle::Win32(h) => h.hwnd.get(),
                _ => bail!("not a Win32 window"),
            };
            let k = window.scale_factor();
            let tid = unsafe { GetCurrentThreadId() };

            // First open it out of the way, only to learn its size.
            let menus = self.show(hwnd, tid, (8.0, 8.0), None)?;
            let m = menus.first().context("the menu did not open")?;
            let (mw, mh) = ((m.right - m.left) as f64 / k, (m.bottom - m.top) as f64 / k);

            // Then where Windows puts a tray menu: its bottom-right corner
            // just above the tray icon.
            let wh = window.inner_size().height as f64 / k;
            let x = self.icon_x as f64 / k + 16.0 - mw;
            let y = wh - TASKBAR - 12.0 - mh;
            self.show(hwnd, tid, (x, y), Some((self.path.clone(), k)))?;
            Ok(())
        }

        /// Shows the menu at `pos` (logical, in the window) while a worker
        /// thread measures or saves it and then closes it. A menu closes as
        /// soon as another window takes the focus, so this tries a few times.
        fn show(
            &self,
            hwnd: isize,
            tid: u32,
            pos: (f64, f64),
            save: Option<(PathBuf, f64)>,
        ) -> anyhow::Result<Vec<RECT>> {
            for _ in 0..5 {
                let work = worker(hwnd, tid, save.clone());
                unsafe {
                    self.menu.show_context_menu_for_hwnd(
                        hwnd,
                        Some(LogicalPosition::new(pos.0, pos.1).into()),
                    );
                }
                let result = work
                    .join()
                    .map_err(|_| anyhow!("the capture thread failed"))?;
                if let Some(menus) = result? {
                    return Ok(menus);
                }
                thread::sleep(Duration::from_millis(300));
            }
            bail!("the menu kept closing (did another window take the focus?)")
        }
    }

    impl ApplicationHandler for App {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            if self.window.is_some() {
                return;
            }
            use winit::platform::windows::WindowAttributesExtWindows;
            let mut attrs = WindowAttributes::default()
                .with_title("menu shot")
                .with_decorations(false)
                .with_resizable(false)
                .with_visible(false)
                .with_window_level(WindowLevel::AlwaysOnTop)
                .with_skip_taskbar(true)
                .with_inner_size(LogicalSize::new(W, H));
            // Against the right edge of the main monitor, so the colour
            // submenu has to open to the left, as it does from the real tray.
            if let Some(m) = el.primary_monitor() {
                let k = m.scale_factor();
                let x = m.position().x + m.size().width as i32 - (W * k).round() as i32;
                let y = m.position().y + ((m.size().height as f64 - H * k) / 2.0) as i32;
                attrs = attrs.with_position(PhysicalPosition::new(x, y));
            }
            let window = match el.create_window(attrs) {
                Ok(w) => Rc::new(w),
                Err(e) => {
                    self.result = Some(Err(e.into()));
                    el.exit();
                    return;
                }
            };
            crate::platform::no_window_transitions(&window);
            let ctx = softbuffer::Context::new(window.clone()).ok();
            self.surface = ctx
                .as_ref()
                .and_then(|c| softbuffer::Surface::new(c, window.clone()).ok());
            self._ctx = ctx;
            window.set_visible(true);
            window.request_redraw();
            self.window = Some(window);
        }

        fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::RedrawRequested => {
                    self.paint();
                    if self.painted.is_none() {
                        self.painted = Some(Instant::now());
                    }
                }
                WindowEvent::CloseRequested => el.exit(),
                _ => {}
            }
        }

        fn about_to_wait(&mut self, el: &ActiveEventLoop) {
            let Some(t) = self.painted else { return };
            if self.result.is_some() {
                el.exit();
                return;
            }
            // Give the window a moment to be on screen.
            let ready = t + Duration::from_millis(400);
            if Instant::now() < ready {
                el.set_control_flow(ControlFlow::WaitUntil(ready));
                return;
            }
            self.result = Some(self.shoot());
            el.exit();
        }
    }

    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> i32 {
        let out = unsafe { &mut *(data as *mut Vec<(isize, RECT)>) };
        let mut class = [0u16; 32];
        let n = unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), 32) } as usize;
        let mut r: RECT = unsafe { std::mem::zeroed() };
        if String::from_utf16_lossy(&class[..n]) == "#32768"
            && unsafe { IsWindowVisible(hwnd) } != 0
            && unsafe { GetWindowRect(hwnd, &mut r) } != 0
        {
            out.push((hwnd as isize, r));
        }
        1
    }

    /// The open pop-up menus of thread `tid`, bottom-most (the main menu) first.
    fn menu_windows(tid: u32) -> Vec<(isize, RECT)> {
        let mut out: Vec<(isize, RECT)> = Vec::new();
        unsafe {
            EnumThreadWindows(tid, Some(collect), &mut out as *mut _ as LPARAM);
        }
        // EnumThreadWindows lists the top-most first.
        out.reverse();
        out
    }

    /// Waits for the menu to finish fading in, then measures it or (with
    /// `save`) opens the colour submenu and saves the picture, and closes
    /// the menu again. Returns the menus' screen rectangles, or None when
    /// the menu never opened.
    fn worker(
        hwnd: isize,
        tid: u32,
        save: Option<(PathBuf, f64)>,
    ) -> JoinHandle<anyhow::Result<Option<Vec<RECT>>>> {
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(700));
            let result = (|| {
                if menu_windows(tid).is_empty() {
                    return Ok(None);
                }
                if let Some((path, k)) = &save {
                    open_colours(tid);
                    let rects =
                        || -> Vec<RECT> { menu_windows(tid).into_iter().map(|m| m.1).collect() };
                    let menus = rects();
                    if menus.is_empty() {
                        return Ok(None);
                    }
                    let (w, h, rgba) = grab_window(hwnd, &menus, *k)?;
                    // Something took the focus and closed the menu while we looked.
                    let same = |a: &RECT, b: &RECT| {
                        (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom)
                    };
                    let after = rects();
                    if after.len() != menus.len()
                        || !after.iter().zip(&menus).all(|(a, b)| same(a, b))
                    {
                        return Ok(None);
                    }
                    crate::output::write_png(path, w, h, &rgba)?;
                    return Ok(Some(menus));
                }
                Ok(Some(menu_windows(tid).into_iter().map(|m| m.1).collect()))
            })();
            for _ in 0..20 {
                if menu_windows(tid).is_empty() {
                    break;
                }
                unsafe {
                    PostMessageW(hwnd as HWND, WM_CANCELMODE, 0, 0);
                }
                thread::sleep(Duration::from_millis(100));
            }
            result
        })
    }

    /// Opens "Picked colours" by telling our own menu window to select it
    /// and open it, the way it does on hover (the real mouse and keyboard
    /// are left alone).
    fn open_colours(tid: u32) {
        let Some((menu, _)) = menu_windows(tid).first().copied() else {
            return;
        };
        // Menu window messages, not in the SDK headers.
        const MN_SELECTITEM: u32 = 0x01E5;
        const MN_OPENHIERARCHY: u32 = 0x01E3;
        // Position 5 counts the separator above "Clipboard history...".
        unsafe {
            SendMessageW(menu as HWND, MN_SELECTITEM, 5, 0);
            SendMessageW(menu as HWND, MN_OPENHIERARCHY, 0, 0);
        }
        thread::sleep(Duration::from_millis(600));
    }

    /// Grabs our window's part of the screen, cropped around the menus.
    /// Refuses when the menus (with room for their shadow) are not fully
    /// over our window, or another window covers it, so nothing of the real
    /// desktop gets in.
    fn grab_window(hwnd: isize, menus: &[RECT], k: f64) -> anyhow::Result<(u32, u32, Vec<u8>)> {
        let mut wr: RECT = unsafe { std::mem::zeroed() };
        if unsafe { GetWindowRect(hwnd as HWND, &mut wr) } == 0 {
            bail!("could not read the window position");
        }
        let inset = 2;
        let (l, t, r, b) = (
            wr.left + inset,
            wr.top + inset,
            wr.right - inset,
            wr.bottom - inset,
        );
        let ml = menus.iter().map(|m| m.left).min().context("no menu")?;
        let mt = menus.iter().map(|m| m.top).min().context("no menu")?;
        let mr = menus.iter().map(|m| m.right).max().context("no menu")?;
        let mb = menus.iter().map(|m| m.bottom).max().context("no menu")?;
        let pad = (24.0 * k) as i32;
        if ml - pad < l || mt - pad < t || mr + pad > r || mb + pad > b {
            bail!("the menu is not fully inside the window, not saving");
        }
        // From a little above-left of the menus to the window's bottom-right
        // corner, so the tray corner of the taskbar is in the picture.
        let margin = (56.0 * k) as i32;
        let (cl, ct) = ((ml - margin).max(l), (mt - margin).max(t));
        for (x, y) in [(cl, ct), (r - 1, ct), (cl, b - 1), (r - 1, b - 1)] {
            let on = unsafe { WindowFromPoint(POINT { x, y }) };
            if on as isize != hwnd {
                bail!("another window covers part of the picture, not saving");
            }
        }
        let (w, h) = (r - cl, b - ct);
        let rgba = grab(cl, ct, w, h)?;
        Ok((w as u32, h as u32, rgba))
    }

    /// One rectangle of the screen as RGBA, with layered windows (the menu's
    /// shadow) included.
    fn grab(x: i32, y: i32, w: i32, h: i32) -> anyhow::Result<Vec<u8>> {
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            if screen.is_null() {
                bail!("GetDC failed");
            }
            let mem = CreateCompatibleDC(screen);
            let bmp = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(mem, bmp as _);
            let ok = BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT);
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let lines = GetDIBits(
                mem,
                bmp,
                0,
                h as u32,
                buf.as_mut_ptr() as _,
                &mut info,
                DIB_RGB_COLORS,
            );
            SelectObject(mem, old);
            DeleteObject(bmp as _);
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);
            if ok == 0 || lines == 0 {
                bail!("screen copy failed");
            }
            for px in buf.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
                px[3] = 255;
            }
            Ok(buf)
        }
    }
}
