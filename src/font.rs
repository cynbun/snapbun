//! Text drawing with fontdue and a system font, so nothing big gets bundled.

use std::collections::HashMap;
use tiny_skia::{Pixmap, PremultipliedColorU8};

pub struct Font {
    font: Option<fontdue::Font>,
    cache: HashMap<(char, u32), (fontdue::Metrics, Vec<u8>)>,
    /// Subtracted from positions in `draw`, for rendering into an offset tile.
    pub offset: (f32, f32),
}

fn candidates() -> Vec<std::path::PathBuf> {
    let mut v: Vec<std::path::PathBuf> = Vec::new();
    #[cfg(windows)]
    {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
        for f in ["segoeui.ttf", "seguisb.ttf", "arial.ttf", "tahoma.ttf"] {
            v.push(std::path::Path::new(&windir).join("Fonts").join(f));
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(out) = std::process::Command::new("fc-match")
            .args(["-f", "%{file}", "sans-serif:style=Regular"])
            .output()
        {
            let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !p.is_empty() {
                v.push(p.into());
            }
        }
        for f in [
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/TTF/LiberationSans-Regular.ttf",
            "/System/Library/Fonts/Helvetica.ttc",
        ] {
            v.push(f.into());
        }
    }
    v
}

impl Font {
    pub fn load(custom: Option<&str>) -> Font {
        let mut paths = Vec::new();
        if let Some(c) = custom.filter(|c| !c.is_empty()) {
            paths.push(std::path::PathBuf::from(c));
        }
        paths.extend(candidates());
        for p in paths {
            // .ttc collections and variable fonts may not load; just try the next one.
            if let Ok(bytes) = std::fs::read(&p)
                && let Ok(f) = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
            {
                return Font {
                    font: Some(f),
                    cache: HashMap::new(),
                    offset: (0.0, 0.0),
                };
            }
        }
        Font {
            font: None,
            cache: HashMap::new(),
            offset: (0.0, 0.0),
        }
    }

    pub fn available(&self) -> bool {
        self.font.is_some()
    }

    fn glyph(&mut self, c: char, size: f32) -> Option<&(fontdue::Metrics, Vec<u8>)> {
        let font = self.font.as_ref()?;
        let key = (c, (size * 4.0) as u32);
        if !self.cache.contains_key(&key) {
            if self.cache.len() > 4000 {
                self.cache.clear();
            }
            self.cache.insert(key, font.rasterize(c, size));
        }
        self.cache.get(&key)
    }

    pub fn line_height(&self, size: f32) -> f32 {
        match &self.font {
            Some(f) => f
                .horizontal_line_metrics(size)
                .map(|m| m.new_line_size)
                .unwrap_or(size * 1.25),
            None => size * 1.25,
        }
    }

    fn ascent(&self, size: f32) -> f32 {
        match &self.font {
            Some(f) => f
                .horizontal_line_metrics(size)
                .map(|m| m.ascent)
                .unwrap_or(size * 0.8),
            None => size * 0.8,
        }
    }

    /// Width of the widest line and total height.
    pub fn measure(&mut self, text: &str, size: f32) -> (f32, f32) {
        let lh = self.line_height(size);
        let mut widest: f32 = 0.0;
        let mut lines = 0;
        for line in text.split('\n') {
            lines += 1;
            let mut w = 0.0;
            for c in line.chars() {
                if let Some((m, _)) = self.glyph(c, size) {
                    w += m.advance_width;
                }
            }
            widest = widest.max(w);
        }
        (widest, lh * lines.max(1) as f32)
    }

    /// Draws text with its top-left at (x, y) in screen coordinates.
    pub fn draw(
        &mut self,
        pm: &mut Pixmap,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        color: [u8; 4],
    ) -> (f32, f32) {
        let (ox, oy) = self.offset;
        self.draw_raw(pm, text, x - ox, y - oy, size, color)
    }

    /// Draws text at pixmap coordinates, ignoring `offset`.
    pub fn draw_raw(
        &mut self,
        pm: &mut Pixmap,
        text: &str,
        x: f32,
        y: f32,
        size: f32,
        color: [u8; 4],
    ) -> (f32, f32) {
        let lh = self.line_height(size);
        let asc = self.ascent(size);
        let (pw, ph) = (pm.width() as i32, pm.height() as i32);
        let mut cy = y;
        let mut cx = x;
        for (li, line) in text.split('\n').enumerate() {
            if li > 0 {
                cy += lh;
            }
            cx = x;
            for c in line.chars() {
                let Some((m, bitmap)) = self.glyph(c, size).cloned() else {
                    continue;
                };
                let gx = (cx + m.xmin as f32).round() as i32;
                let gy = (cy + asc - m.height as f32 - m.ymin as f32).round() as i32;
                let pixels = pm.pixels_mut();
                for row in 0..m.height as i32 {
                    let py = gy + row;
                    if py < 0 || py >= ph {
                        continue;
                    }
                    for col in 0..m.width as i32 {
                        let px = gx + col;
                        if px < 0 || px >= pw {
                            continue;
                        }
                        let cov = bitmap[(row * m.width as i32 + col) as usize] as u32;
                        if cov == 0 {
                            continue;
                        }
                        let a = cov * color[3] as u32 / 255;
                        blend(&mut pixels[(py * pw + px) as usize], color, a);
                    }
                }
                cx += m.advance_width;
            }
        }
        (cx, cy)
    }
}

/// Source-over blend of a straight-alpha colour with coverage `a` (0..255)
/// onto a premultiplied pixel.
pub fn blend(dst: &mut PremultipliedColorU8, c: [u8; 4], a: u32) {
    let inv = 255 - a;
    let mix = |s: u8, d: u8| ((s as u32 * a + d as u32 * inv + 127) / 255) as u8;
    let r = mix(c[0], dst.red());
    let g = mix(c[1], dst.green());
    let b = mix(c[2], dst.blue());
    let al = ((255 * a + dst.alpha() as u32 * inv + 127) / 255) as u8;
    if let Some(p) = PremultipliedColorU8::from_rgba(r.min(al), g.min(al), b.min(al), al) {
        *dst = p;
    }
}
