//! Cheap full-screen blur: shrink, box-blur the small copy, stretch back with
//! bilinear filtering. A 4K screen takes a few tens of milliseconds, and it
//! runs once per change, never per frame.

use tiny_skia::Pixmap;

/// `radius` is roughly the blur radius in screen pixels (1..=40).
pub fn blur(src: &Pixmap, radius: u32) -> Pixmap {
    let (w, h) = (src.width(), src.height());
    let factor = (radius / 3).clamp(2, 8);
    let sw = (w / factor).max(1);
    let sh = (h / factor).max(1);

    // Shrink by averaging factor x factor blocks.
    let s = src.data();
    let mut small = vec![0f32; (sw * sh * 3) as usize];
    for y in 0..sh {
        for x in 0..sw {
            let mut acc = [0u32; 3];
            let mut n = 0;
            for dy in 0..factor {
                let py = (y * factor + dy).min(h - 1);
                for dx in 0..factor {
                    let px = (x * factor + dx).min(w - 1);
                    let i = ((py * w + px) * 4) as usize;
                    acc[0] += s[i] as u32;
                    acc[1] += s[i + 1] as u32;
                    acc[2] += s[i + 2] as u32;
                    n += 1;
                }
            }
            let o = ((y * sw + x) * 3) as usize;
            for c in 0..3 {
                small[o + c] = acc[c] as f32 / n as f32;
            }
        }
    }

    // Three box passes look close to a gaussian.
    let r = ((radius as f32 / factor as f32).round() as usize).max(1);
    for _ in 0..3 {
        box_pass(&mut small, sw as usize, sh as usize, r, true);
        box_pass(&mut small, sw as usize, sh as usize, r, false);
    }

    // Stretch back up.
    let mut out = Pixmap::new(w, h).expect("blur target");
    let d = out.data_mut();
    let fx = sw as f32 / w as f32;
    let fy = sh as f32 / h as f32;
    for y in 0..h {
        let syf = ((y as f32 + 0.5) * fy - 0.5).max(0.0);
        let y0 = (syf as u32).min(sh - 1);
        let y1 = (y0 + 1).min(sh - 1);
        let ty = syf - y0 as f32;
        for x in 0..w {
            let sxf = ((x as f32 + 0.5) * fx - 0.5).max(0.0);
            let x0 = (sxf as u32).min(sw - 1);
            let x1 = (x0 + 1).min(sw - 1);
            let tx = sxf - x0 as f32;
            let at = |xx: u32, yy: u32, c: usize| small[((yy * sw + xx) * 3) as usize + c];
            let o = ((y * w + x) * 4) as usize;
            for c in 0..3 {
                let top = at(x0, y0, c) * (1.0 - tx) + at(x1, y0, c) * tx;
                let bot = at(x0, y1, c) * (1.0 - tx) + at(x1, y1, c) * tx;
                d[o + c] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
            }
            d[o + 3] = 255;
        }
    }
    out
}

/// One running-sum box blur pass, horizontal or vertical, edges clamped.
fn box_pass(buf: &mut [f32], w: usize, h: usize, r: usize, horizontal: bool) {
    let (len, lines) = if horizontal { (w, h) } else { (h, w) };
    let idx = |line: usize, i: usize| {
        if horizontal {
            (line * w + i) * 3
        } else {
            (i * w + line) * 3
        }
    };
    let mut tmp = vec![0f32; len * 3];
    let norm = 1.0 / (2 * r + 1) as f32;
    for line in 0..lines {
        for c in 0..3 {
            let get = |i: isize| buf[idx(line, i.clamp(0, len as isize - 1) as usize) + c];
            let mut sum = 0.0;
            for i in -(r as isize)..=(r as isize) {
                sum += get(i);
            }
            for i in 0..len {
                tmp[i * 3 + c] = sum * norm;
                sum += get(i as isize + r as isize + 1) - get(i as isize - r as isize);
            }
        }
        for i in 0..len {
            let o = idx(line, i);
            buf[o..o + 3].copy_from_slice(&tmp[i * 3..i * 3 + 3]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flat_image_stays_flat_and_edges_soften() {
        let (w, h) = (64, 32);
        let mut pm = Pixmap::new(w, h).unwrap();
        for (i, p) in pm.data_mut().chunks_exact_mut(4).enumerate() {
            let x = i as u32 % w;
            let v = if x < w / 2 { 0 } else { 255 };
            p.copy_from_slice(&[v, v, v, 255]);
        }
        let b = blur(&pm, 8);
        let px = |x: u32| b.data()[((10 * w + x) * 4) as usize];
        assert!(px(2) < 10, "far left stays dark");
        assert!(px(61) > 245, "far right stays light");
        let mid = px(w / 2);
        assert!(mid > 40 && mid < 215, "edge is softened, got {mid}");
    }
}
