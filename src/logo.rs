//! The logo: a pixel bunny on a dark rounded badge, drawn by hand. The bunny
//! is a 16x14 grid; the badge is generated around it. Everything (window icon,
//! tray icon, PNG/ICO files) comes from here, so editing the art means
//! editing these rows.

const BUNNY: [&str; 14] = [
    "....kk....kk....",
    "...kwwk..kwwk...",
    "...kwpk..kpwk...",
    "...kwpk..kpwk...",
    "...kwpkkkkpwk...",
    "..kwwwwwwwwwwk..",
    "..kwwwwwwwwwwk..",
    ".kwwkwwwwwwkwwk.",
    ".kwwkwwwwwwkwwk.",
    ".kwpwwwkkwwwpwk.",
    ".kwwwwwwwwwwwwk.",
    "..kwwwwwwwwwwk..",
    "...kkwwwwwwkk...",
    ".....kkkkkk.....",
];

fn color(ch: char) -> [u8; 4] {
    match ch {
        'k' => [42, 34, 51, 255],    // outline, dark plum
        'w' => [255, 246, 248, 255], // fur
        'p' => [255, 143, 171, 255], // ears and cheeks
        'd' => [58, 40, 64, 255],    // badge
        _ => [0, 0, 0, 0],
    }
}

/// The logo as a character grid: an `n`x`n` badge with cut corners and the
/// bunny placed at (ox, oy). Two layouts: 20 with breathing room, and a
/// tight 16 for tiny icons where every pixel counts.
fn grid(n: usize) -> Vec<Vec<char>> {
    let (ox, oy, cut) = if n >= 20 { (2, 3, 3) } else { (0, 1, 2) };
    let mut g = vec![vec!['.'; n]; n];
    for (y, row) in g.iter_mut().enumerate() {
        for (x, c) in row.iter_mut().enumerate() {
            let dx = x.min(n - 1 - x);
            let dy = y.min(n - 1 - y);
            if dx + dy >= cut {
                *c = 'd';
            }
        }
    }
    for (y, row) in BUNNY.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            if ch != '.' {
                g[oy + y][ox + x] = ch;
            }
        }
    }
    g
}

/// Logo at `size` pixels: the 16 layout for icons under 20 px, the 20 layout
/// otherwise, scaled by a whole number and centred so it stays crisp.
pub fn rgba_at(size: u32) -> Vec<u8> {
    // Small icons: whichever layout fills the square best at a whole-number
    // scale (32 px gets the tight 16 at 2x). Big ones get the roomy 20.
    let fill = |n: u32| (size / n).max(1) * n;
    let n: u32 = if size > 48 || fill(20) > fill(16) {
        20
    } else {
        16
    };
    let g = grid(n as usize);
    let scale = (size / n).max(1);
    let art = n * scale;
    let off = size.saturating_sub(art) / 2;
    let mut out = vec![0u8; (size * size * 4) as usize];
    for (y, row) in g.iter().enumerate() {
        for (x, ch) in row.iter().enumerate() {
            let c = color(*ch);
            for dy in 0..scale {
                for dx in 0..scale {
                    let px = off + x as u32 * scale + dx;
                    let py = off + y as u32 * scale + dy;
                    if px < size && py < size {
                        let i = ((py * size + px) * 4) as usize;
                        out[i..i + 4].copy_from_slice(&c);
                    }
                }
            }
        }
    }
    out
}

/// Square logo for window and tray icons.
pub fn rgba(size: u32) -> (u32, u32, Vec<u8>) {
    (size, size, rgba_at(size))
}

/// .ico with PNG-compressed entries (Windows Vista and later read these).
pub fn ico() -> anyhow::Result<Vec<u8>> {
    let sizes = [16u32, 24, 32, 48, 64, 128, 256];
    let pngs: Vec<Vec<u8>> = sizes
        .iter()
        .map(|&s| crate::output::encode_png(s, s, &rgba_at(s)))
        .collect::<anyhow::Result<_>>()?;
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (s, png) in sizes.iter().zip(&pngs) {
        let b = if *s >= 256 { 0 } else { *s as u8 };
        out.extend_from_slice(&[b, b, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bpp
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for png in pngs {
        out.extend_from_slice(&png);
    }
    Ok(out)
}

/// Writes icon.png (256), icon.ico, logo-16.png and a big banner-friendly logo-512.png.
pub fn write_assets(dir: &std::path::Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    crate::output::write_png(&dir.join("icon.png"), 256, 256, &rgba_at(256))?;
    crate::output::write_png(&dir.join("logo-512.png"), 512, 512, &rgba_at(512))?;
    crate::output::write_png(&dir.join("logo-16.png"), 16, 16, &rgba_at(16))?;
    std::fs::write(dir.join("icon.ico"), ico()?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bunny_rows_line_up() {
        for row in BUNNY {
            assert_eq!(row.chars().count(), 16, "{row}");
        }
        assert_eq!(grid(16)[15][8], 'd');
        assert_eq!(grid(20)[0][0], '.');
    }

    #[test]
    fn ico_header() {
        let ico = ico().unwrap();
        assert_eq!(&ico[0..4], &[0, 0, 1, 0]);
        assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), 7);
    }
}
