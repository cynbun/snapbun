//! Developer aid: draws the images for the README (banner and screenshots)
//! with the app's own UI code, on a made-up desktop so no real screen
//! content ends up in the repository. Run: `snapbun __readme-art docs`.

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
    let mut s = crate::settings::Settings::new(cfg, 900, 640, 1.0);
    s.show_page(crate::settings::Settings::pages()[1]);
    s.render();
    save(&s.frame, &dir.join("settings.png"));

    // 5. The tray menu, with thumbnails made from the images above.
    let thumbs = [
        drawn,
        crop(&o.frame, 330, 260, 1070, 600),
        crop(&desk, 224, 120, 756, 568),
        s.frame.clone(),
    ];
    tray_menu(&dir.join("tray.png"), &thumbs);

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

/// Scales `src` to fit a `w` x `h` box (centred, like the real history
/// thumbnails) on a dark background.
fn thumbnail(src: &Pixmap, w: u32, h: u32) -> Pixmap {
    let mut t = Pixmap::new(w, h).expect("thumb");
    t.fill(tiny_skia::Color::from_rgba8(24, 22, 30, 255));
    let k = (w as f32 / src.width() as f32).min(h as f32 / src.height() as f32);
    let ox = (w as f32 - src.width() as f32 * k) / 2.0;
    let oy = (h as f32 - src.height() as f32 * k) / 2.0;
    t.draw_pixmap(
        0,
        0,
        src.as_ref(),
        &tiny_skia::PixmapPaint {
            quality: tiny_skia::FilterQuality::Bicubic,
            ..Default::default()
        },
        Transform::from_row(k, 0.0, 0.0, k, ox, oy),
        None,
    );
    t
}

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

/// A soft drop shadow: a few stacked, growing rounded rectangles.
fn shadow(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32) {
    for i in 1..=8 {
        let g = i as f32 * 2.0;
        rrect(
            pm,
            x - g,
            y - g + 6.0,
            w + g * 2.0,
            h + g * 2.0,
            r + g,
            [0, 0, 0, 9],
        );
    }
}

/// A Windows 11 style dark menu frame.
fn menu_frame(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, u: f32) {
    shadow(pm, x, y, w, h, 8.0 * u);
    rrect(
        pm,
        x - u,
        y - u,
        w + 2.0 * u,
        h + 2.0 * u,
        9.0 * u,
        [70, 68, 76, 255],
    );
    rrect(pm, x, y, w, h, 8.0 * u, [44, 43, 48, 255]);
}

fn hline(pm: &mut Pixmap, x: f32, y: f32, w: f32, t: f32, c: [u8; 4]) {
    if let Some(r) = Rect::from_xywh(x, y, w, t) {
        pm.fill_rect(r, &paint(c), Transform::identity(), None);
    }
}

enum Row {
    Item(&'static str, &'static str),
    Sub(&'static str),
    Check(&'static str),
    Sep,
}

/// The tray menu with the Clipboard history submenu open, above a Windows 11
/// taskbar on the made-up wallpaper. Items and wording match src/tray.rs.
fn tray_menu(path: &Path, sources: &[Pixmap]) {
    let u = 1.5f32;
    let (w, h) = (1200u32, 720u32);
    let (wf, hf) = (w as f32, h as f32);
    let mut pm = wallpaper(w, h);
    let mut font = Font::load(None);
    let fs = 14.0 * u;
    let lh = font.line_height(fs);
    let hint = [170, 166, 178, 255];
    let sep = [64, 62, 70, 255];

    // Taskbar with the tray corner: overflow chevron, the bunny, the clock.
    let tb = 48.0 * u;
    hline(&mut pm, 0.0, hf - tb, wf, tb, [30, 29, 36, 255]);
    hline(&mut pm, 0.0, hf - tb, wf, u, [58, 56, 66, 255]);
    let ty = hf - tb / 2.0;
    let cs = 12.5 * u;
    let clock_r = wf - 14.0 * u;
    for (t, yy) in [("14:32", ty - font.line_height(cs)), ("28-11-2026", ty)] {
        let tw = font.measure(t, cs).0;
        font.draw(&mut pm, t, clock_r - tw, yy, cs, TEXT);
    }
    let icon_c = clock_r - font.measure("28-11-2026", cs).0 - 30.0 * u;
    rrect(
        &mut pm,
        icon_c - 17.0 * u,
        ty - 19.0 * u,
        34.0 * u,
        38.0 * u,
        5.0 * u,
        [255, 255, 255, 22],
    );
    let isz = (24.0 * u) as u32;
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
        &mut pm,
        &[
            (chev_x - 5.0 * u, ty + 2.5 * u),
            (chev_x, ty - 2.5 * u),
            (chev_x + 5.0 * u, ty + 2.5 * u),
        ],
        1.4 * u,
        TEXT,
    );

    // Main menu.
    let rows = [
        Row::Item("Take a screenshot", "PrintScreen"),
        Row::Item("Pick a colour", "Alt+Shift+C"),
        Row::Item("Copy the whole screen", "Ctrl+PrintScreen"),
        Row::Sep,
        Row::Sub("Clipboard history"),
        Row::Sub("Picked colours"),
        Row::Sep,
        Row::Item("Open screenshots folder", ""),
        Row::Sep,
        Row::Item("Settings...", ""),
        Row::Item("Reload settings", ""),
        Row::Check("Start with Windows"),
        Row::Sep,
        Row::Item("Quit Snapbun", ""),
    ];
    let ih = 30.0 * u;
    let sh = 9.0 * u;
    let pad = 4.0 * u;
    let mw = 310.0 * u;
    let mh: f32 = pad * 2.0
        + rows
            .iter()
            .map(|r| if matches!(r, Row::Sep) { sh } else { ih })
            .sum::<f32>();
    let mx = icon_c - mw + 40.0 * u;
    let my = hf - tb - mh - 10.0 * u;
    menu_frame(&mut pm, mx, my, mw, mh, u);
    let text_x = mx + 38.0 * u;
    let mut y = my + pad;
    let mut sub_y = y;
    for r in &rows {
        let text_y = y + (ih - lh) / 2.0;
        match r {
            Row::Sep => {
                hline(&mut pm, mx + u, y + sh / 2.0, mw - 2.0 * u, u, sep);
                y += sh;
                continue;
            }
            Row::Item(t, k) => {
                font.draw(&mut pm, t, text_x, text_y, fs, TEXT);
                if !k.is_empty() {
                    let kw = font.measure(k, fs).0;
                    font.draw(&mut pm, k, mx + mw - 20.0 * u - kw, text_y, fs, hint);
                }
            }
            Row::Sub(t) => {
                if *t == "Clipboard history" {
                    sub_y = y;
                    rrect(
                        &mut pm,
                        mx + pad,
                        y,
                        mw - pad * 2.0,
                        ih,
                        4.0 * u,
                        [255, 255, 255, 18],
                    );
                }
                font.draw(&mut pm, t, text_x, text_y, fs, TEXT);
                let (cx, cy) = (mx + mw - 22.0 * u, y + ih / 2.0);
                stroke_line(
                    &mut pm,
                    &[
                        (cx - 2.5 * u, cy - 5.0 * u),
                        (cx + 2.5 * u, cy),
                        (cx - 2.5 * u, cy + 5.0 * u),
                    ],
                    1.2 * u,
                    TEXT,
                );
            }
            Row::Check(t) => {
                let (cx, cy) = (mx + 20.0 * u, y + ih / 2.0);
                stroke_line(
                    &mut pm,
                    &[
                        (cx - 5.0 * u, cy),
                        (cx - 1.5 * u, cy + 3.5 * u),
                        (cx + 5.5 * u, cy - 4.5 * u),
                    ],
                    1.4 * u,
                    TEXT,
                );
                font.draw(&mut pm, t, text_x, text_y, fs, TEXT);
            }
        }
        y += ih;
    }

    // Clipboard history submenu, opened to the left because the tray sits
    // in the screen's corner.
    let (tw, th) = (48.0 * u, 32.0 * u);
    let sih = th + 10.0 * u;
    let labels = [
        "Today 14:31:52",
        "Today 14:28:10",
        "Today 13:05:47",
        "27 Nov 22:14",
    ];
    let sw = 250.0 * u;
    let shh = pad * 2.0 + sih * labels.len() as f32 + sh + ih;
    let sx = mx - sw + 2.0 * u;
    let sy = sub_y - pad;
    menu_frame(&mut pm, sx, sy, sw, shh, u);
    let label_x = sx + 28.0 * u + tw;
    let mut y = sy + pad;
    for (i, label) in labels.iter().enumerate() {
        if i == 0 {
            rrect(
                &mut pm,
                sx + pad,
                y,
                sw - pad * 2.0,
                sih,
                4.0 * u,
                [255, 255, 255, 18],
            );
        }
        if let Some(src) = sources.get(i) {
            let t = thumbnail(src, tw as u32, th as u32);
            pm.draw_pixmap(
                (sx + 14.0 * u) as i32,
                (y + (sih - th) / 2.0) as i32,
                t.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        font.draw(&mut pm, label, label_x, y + (sih - lh) / 2.0, fs, TEXT);
        y += sih;
    }
    hline(&mut pm, sx + u, y + sh / 2.0, sw - 2.0 * u, u, sep);
    y += sh;
    font.draw(
        &mut pm,
        "Open the folder",
        label_x,
        y + (ih - lh) / 2.0,
        fs,
        TEXT,
    );

    // Mouse pointer resting on the newest shot.
    let (px, py) = (sx + sw * 0.8, sy + pad + sih * 0.55);
    let s = u * 1.1;
    let arrow = [
        (0.0, 0.0),
        (0.0, 17.0),
        (4.0, 13.0),
        (7.0, 19.5),
        (9.5, 18.5),
        (6.5, 12.0),
        (12.0, 12.0),
    ];
    let mut pb = PathBuilder::new();
    for (i, (ax, ay)) in arrow.iter().enumerate() {
        let (qx, qy) = (px + ax * s, py + ay * s);
        if i == 0 {
            pb.move_to(qx, qy);
        } else {
            pb.line_to(qx, qy);
        }
    }
    pb.close();
    if let Some(p) = pb.finish() {
        pm.fill_path(
            &p,
            &paint([255, 255, 255, 255]),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        let st = tiny_skia::Stroke {
            width: 1.2 * u,
            line_join: tiny_skia::LineJoin::Round,
            ..Default::default()
        };
        pm.stroke_path(&p, &paint([0, 0, 0, 255]), &st, Transform::identity(), None);
    }

    save(&pm, path);
}
