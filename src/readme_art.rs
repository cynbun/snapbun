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

/// A soft plum-to-rose wallpaper with a few pixel sparkles, and a made-up app
/// window on it, so the overlay has something to frame.
fn fake_desktop(w: u32, h: u32) -> Pixmap {
    let mut pm = Pixmap::new(w, h).expect("desktop");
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
    o.mouse_move((180.0, 150.0));
    o.mouse_down(false);
    o.mouse_move((1000.0, 690.0));
    o.mouse_up();
    key(&mut o, "a");
    o.mouse_move((900.0, 270.0));
    o.mouse_down(false);
    o.mouse_move((690.0, 420.0));
    o.mouse_up();
    key(&mut o, "n");
    o.mouse_move((925.0, 250.0));
    o.mouse_down(false);
    o.mouse_up();
    key(&mut o, "r");
    o.mouse_move((262.0, 314.0));
    o.mouse_down(false);
    o.mouse_move((660.0, 640.0));
    o.mouse_up();
    key(&mut o, "t");
    o.mouse_move((710.0, 470.0));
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
    p.mouse_move((470.0, 488.0));
    p.render();
    save(&crop(&p.frame, 250, 330, 560, 440), &dir.join("picker.png"));

    // 4. Settings window.
    let mut s = crate::settings::Settings::new(cfg, 900, 600, 1.0);
    s.show_page(crate::settings::Settings::pages()[1]);
    s.render();
    save(&s.frame, &dir.join("settings.png"));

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
