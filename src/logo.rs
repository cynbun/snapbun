//! The logo: a pixel bunny inside viewfinder corners, drawn by hand on a
//! 16x16 grid. Everything (window icon, tray icon, PNG/ICO files) is made
//! from this grid, so editing the art means editing these rows.

const GRID: [&str; 16] = [
    "cc............cc",
    "c...kk....kk...c",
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
    "c....kkkkkk....c",
    "cc............cc",
];

fn color(ch: char) -> [u8; 4] {
    match ch {
        'k' => [42, 34, 51, 255],    // outline, dark plum
        'w' => [255, 246, 248, 255], // fur
        'p' => [255, 143, 171, 255], // ears and cheeks
        'c' => [255, 111, 145, 255], // viewfinder corners, the accent colour
        _ => [0, 0, 0, 0],
    }
}

pub const SIZE: u32 = 16;

/// The logo scaled up by an integer factor (nearest neighbour, stays crisp).
pub fn rgba(scale: u32) -> (u32, u32, Vec<u8>) {
    let s = scale.max(1);
    let n = SIZE * s;
    let mut out = vec![0u8; (n * n * 4) as usize];
    for (y, row) in GRID.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            let c = color(ch);
            for dy in 0..s {
                for dx in 0..s {
                    let px = x as u32 * s + dx;
                    let py = y as u32 * s + dy;
                    let i = ((py * n + px) * 4) as usize;
                    out[i..i + 4].copy_from_slice(&c);
                }
            }
        }
    }
    (n, n, out)
}

/// Logo at an arbitrary size with transparent padding so it's centred.
pub fn rgba_at(size: u32) -> Vec<u8> {
    let scale = (size / SIZE).max(1);
    let (n, _, art) = rgba(scale);
    if n == size {
        return art;
    }
    let mut out = vec![0u8; (size * size * 4) as usize];
    let off = (size.saturating_sub(n)) / 2;
    for y in 0..n.min(size) {
        for x in 0..n.min(size) {
            let s = ((y * n + x) * 4) as usize;
            let d = (((y + off) * size + x + off) * 4) as usize;
            out[d..d + 4].copy_from_slice(&art[s..s + 4]);
        }
    }
    out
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
    fn grid_is_square() {
        for row in GRID {
            assert_eq!(row.chars().count(), SIZE as usize, "{row}");
        }
    }

    #[test]
    fn ico_header() {
        let ico = ico().unwrap();
        assert_eq!(&ico[0..4], &[0, 0, 1, 0]);
        assert_eq!(u16::from_le_bytes([ico[4], ico[5]]), 7);
    }
}
