//! Colour type, conversions and the formats the picker can copy.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const WHITE: Rgb = Rgb(255, 255, 255);
    pub const BLACK: Rgb = Rgb(0, 0, 0);

    pub fn parse(s: &str) -> Option<Rgb> {
        let h = s.trim().trim_start_matches('#');
        let h: String = match h.len() {
            3 => h.chars().flat_map(|c| [c, c]).collect(),
            6 => h.to_string(),
            _ => return None,
        };
        let v = u32::from_str_radix(&h, 16).ok()?;
        Some(Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
    }

    pub fn hex(self, upper: bool) -> String {
        let s = format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2);
        if upper { s.to_uppercase() } else { s }
    }

    pub fn rgb_string(self) -> String {
        format!("rgb({}, {}, {})", self.0, self.1, self.2)
    }

    pub fn hsl_string(self) -> String {
        let (h, s, l) = self.to_hsl();
        format!("hsl({:.0}, {:.0}%, {:.0}%)", h, s * 100.0, l * 100.0)
    }

    pub fn format(self, fmt: &str, upper: bool) -> String {
        match fmt {
            "rgb" => self.rgb_string(),
            "hsl" => self.hsl_string(),
            _ => self.hex(upper),
        }
    }

    pub fn to_skia(self, alpha: f32) -> tiny_skia::Color {
        tiny_skia::Color::from_rgba8(
            self.0,
            self.1,
            self.2,
            (alpha.clamp(0.0, 1.0) * 255.0) as u8,
        )
    }

    /// Relative brightness, used to pick black or white text on a swatch.
    pub fn luma(self) -> f32 {
        0.2126 * self.0 as f32 + 0.7152 * self.1 as f32 + 0.0722 * self.2 as f32
    }

    pub fn contrast_text(self) -> Rgb {
        if self.luma() > 150.0 {
            Rgb(20, 20, 24)
        } else {
            Rgb::WHITE
        }
    }

    /// h in degrees, s and v in 0..1
    pub fn from_hsv(h: f32, s: f32, v: f32) -> Rgb {
        let h = h.rem_euclid(360.0) / 60.0;
        let c = v * s;
        let x = c * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = v - c;
        let f = |u: f32| ((u + m) * 255.0).round().clamp(0.0, 255.0) as u8;
        Rgb(f(r), f(g), f(b))
    }

    pub fn to_hsv(self) -> (f32, f32, f32) {
        let (r, g, b) = (
            self.0 as f32 / 255.0,
            self.1 as f32 / 255.0,
            self.2 as f32 / 255.0,
        );
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let d = max - min;
        let h = if d == 0.0 {
            0.0
        } else if max == r {
            60.0 * (((g - b) / d).rem_euclid(6.0))
        } else if max == g {
            60.0 * ((b - r) / d + 2.0)
        } else {
            60.0 * ((r - g) / d + 4.0)
        };
        let s = if max == 0.0 { 0.0 } else { d / max };
        (h, s, max)
    }

    pub fn to_hsl(self) -> (f32, f32, f32) {
        let (h, s_v, v) = self.to_hsv();
        let l = v * (1.0 - s_v / 2.0);
        let s = if l == 0.0 || l == 1.0 {
            0.0
        } else {
            (v - l) / l.min(1.0 - l)
        };
        (h, s, l)
    }
}

impl From<Rgb> for String {
    fn from(c: Rgb) -> String {
        c.hex(false)
    }
}

impl TryFrom<String> for Rgb {
    type Error = String;
    fn try_from(s: String) -> Result<Rgb, String> {
        Rgb::parse(&s).ok_or_else(|| format!("not a colour: {s}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_round_trip() {
        let c = Rgb::parse("#ff6f91").unwrap();
        assert_eq!(c, Rgb(255, 111, 145));
        assert_eq!(c.hex(false), "#ff6f91");
        assert_eq!(c.hex(true), "#FF6F91");
        assert_eq!(Rgb::parse("abc"), Some(Rgb(0xaa, 0xbb, 0xcc)));
        assert_eq!(Rgb::parse("#12345"), None);
    }

    #[test]
    fn hsv_round_trip() {
        for c in [
            Rgb(255, 0, 0),
            Rgb(12, 200, 99),
            Rgb(40, 40, 40),
            Rgb(250, 240, 10),
        ] {
            let (h, s, v) = c.to_hsv();
            let back = Rgb::from_hsv(h, s, v);
            assert!((back.0 as i32 - c.0 as i32).abs() <= 1, "{c:?} -> {back:?}");
            assert!((back.1 as i32 - c.1 as i32).abs() <= 1);
            assert!((back.2 as i32 - c.2 as i32).abs() <= 1);
        }
    }

    #[test]
    fn formats() {
        let c = Rgb(255, 0, 0);
        assert_eq!(c.format("rgb", false), "rgb(255, 0, 0)");
        assert_eq!(c.format("hsl", false), "hsl(0, 100%, 50%)");
        assert_eq!(c.format("hex", true), "#FF0000");
    }
}
