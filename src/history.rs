//! Clipboard history: every screenshot that gets copied is also kept as a PNG
//! in the data folder, trimmed by count and total size. A small thumbnail of
//! each sits in `thumbs/` for the tray menu.

use crate::config::History;
use anyhow::Result;
use std::path::{Path, PathBuf};

pub fn dir() -> PathBuf {
    crate::config::data_dir().join("clipboard-history")
}

fn thumbs_dir() -> PathBuf {
    dir().join("thumbs")
}

fn thumb_path(shot: &Path) -> PathBuf {
    thumbs_dir().join(shot.file_name().unwrap_or_default())
}

/// Thumbnail size used in the history panel.
pub const THUMB_W: u32 = 144;
pub const THUMB_H: u32 = 90;

/// Shrinks an image to fit THUMB_W x THUMB_H (box average), centred on a
/// transparent canvas so every menu row lines up.
pub fn thumbnail(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; (THUMB_W * THUMB_H * 4) as usize];
    if width == 0 || height == 0 {
        return out;
    }
    let scale = (width as f32 / THUMB_W as f32)
        .max(height as f32 / THUMB_H as f32)
        .max(1.0);
    let tw = ((width as f32 / scale) as u32).clamp(1, THUMB_W);
    let th = ((height as f32 / scale) as u32).clamp(1, THUMB_H);
    let (ox, oy) = ((THUMB_W - tw) / 2, (THUMB_H - th) / 2);
    for ty in 0..th {
        for tx in 0..tw {
            let (x0, y0) = ((tx as f32 * scale) as u32, (ty as f32 * scale) as u32);
            let (x1, y1) = (
                (((tx + 1) as f32 * scale) as u32).min(width),
                (((ty + 1) as f32 * scale) as u32).min(height),
            );
            let mut acc = [0u32; 3];
            let mut n = 0u32;
            // Sample at most 4x4 points per cell; plenty for a 48 px picture.
            let sx = ((x1 - x0) / 4).max(1);
            let sy = ((y1 - y0) / 4).max(1);
            let mut y = y0;
            while y < y1.max(y0 + 1) {
                let mut x = x0;
                while x < x1.max(x0 + 1) {
                    let i = ((y.min(height - 1) * width + x.min(width - 1)) * 4) as usize;
                    acc[0] += rgba[i] as u32;
                    acc[1] += rgba[i + 1] as u32;
                    acc[2] += rgba[i + 2] as u32;
                    n += 1;
                    x += sx;
                }
                y += sy;
            }
            let o = (((oy + ty) * THUMB_W + ox + tx) * 4) as usize;
            out[o..o + 4].copy_from_slice(&[
                (acc[0] / n) as u8,
                (acc[1] / n) as u8,
                (acc[2] / n) as u8,
                255,
            ]);
        }
    }
    out
}

pub fn record(cfg: &History, width: u32, height: u32, rgba: &[u8]) -> Result<Option<PathBuf>> {
    if !cfg.enabled {
        return Ok(None);
    }
    let path = crate::output::save_png(&dir(), width, height, rgba)?;
    let _ = std::fs::create_dir_all(thumbs_dir());
    let _ = crate::output::write_png(
        &thumb_path(&path),
        THUMB_W,
        THUMB_H,
        &thumbnail(width, height, rgba),
    );
    prune(cfg);
    Ok(Some(path))
}

/// Entries newest first.
pub fn entries() -> Vec<(PathBuf, u64)> {
    let Ok(rd) = std::fs::read_dir(dir()) else {
        return vec![];
    };
    let mut v: Vec<(PathBuf, u64, std::time::SystemTime)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "png"))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            Some((e.path(), m.len(), m.modified().ok()?))
        })
        .collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.2));
    v.into_iter().map(|(p, s, _)| (p, s)).collect()
}

/// One row of the tray's history menu.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Recent {
    pub path: PathBuf,
    pub label: String,
    /// THUMB_W x THUMB_H RGBA, when a thumbnail exists.
    pub thumb: Option<Vec<u8>>,
}

/// The newest `n` shots with a readable time and their thumbnail.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn recent(n: usize) -> Vec<Recent> {
    let today = chrono::Local::now().date_naive();
    entries()
        .into_iter()
        .take(n)
        .map(|(path, _)| {
            let label = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .map(|t| {
                    let t: chrono::DateTime<chrono::Local> = t.into();
                    if t.date_naive() == today {
                        format!("Today {}", t.format("%H:%M:%S"))
                    } else {
                        t.format("%d %b %H:%M").to_string()
                    }
                })
                .unwrap_or_else(|_| {
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                });
            let thumb = std::fs::read(thumb_path(&path))
                .ok()
                .and_then(|b| crate::output::decode_png(&b).ok())
                .filter(|(w, h, _)| *w == THUMB_W && *h == THUMB_H)
                .map(|(_, _, rgba)| rgba);
            Recent { path, label, thumb }
        })
        .collect()
}

pub fn prune(cfg: &History) {
    let limit = cfg.max_mb.saturating_mul(1024 * 1024);
    let mut total = 0u64;
    for (i, (path, size)) in entries().into_iter().enumerate() {
        total += size;
        if i >= cfg.max_items.max(1) || (limit > 0 && total > limit) {
            let _ = std::fs::remove_file(thumb_path(&path));
            let _ = std::fs::remove_file(path);
        }
    }
}

pub fn clear() -> usize {
    let list = entries();
    let n = list.len();
    for (p, _) in list {
        let _ = std::fs::remove_file(thumb_path(&p));
        let _ = std::fs::remove_file(p);
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnail_keeps_aspect_and_size() {
        let (w, h) = (300u32, 100u32);
        let rgba = vec![200u8; (w * h * 4) as usize];
        let t = thumbnail(w, h, &rgba);
        assert_eq!(t.len(), (THUMB_W * THUMB_H * 4) as usize);
        // A wide picture leaves transparent bands above and below.
        assert_eq!(t[3], 0);
        let mid = ((THUMB_H / 2 * THUMB_W + THUMB_W / 2) * 4) as usize;
        assert_eq!(&t[mid..mid + 4], &[200, 200, 200, 255]);
    }
}

/// Makes thumbnails for shots that don't have one yet (older shots, or a
/// size change). Slow-ish for big screenshots, so call it off the UI thread.
pub fn fill_missing_thumbs() {
    let _ = std::fs::create_dir_all(thumbs_dir());
    for (path, _) in entries().into_iter().take(40) {
        let tp = thumb_path(&path);
        let ok = std::fs::read(&tp)
            .ok()
            .and_then(|b| crate::output::decode_png(&b).ok())
            .is_some_and(|(w, h, _)| w == THUMB_W && h == THUMB_H);
        if ok {
            continue;
        }
        if let Some((w, h, rgba)) = std::fs::read(&path)
            .ok()
            .and_then(|b| crate::output::decode_png(&b).ok())
        {
            let _ = crate::output::write_png(&tp, THUMB_W, THUMB_H, &thumbnail(w, h, &rgba));
        }
    }
}

/// Image size of a history PNG, read from its header only.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn png_size(path: &Path) -> Option<(u32, u32)> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 24];
    std::io::Read::read_exact(&mut f, &mut head).ok()?;
    (&head[1..4] == b"PNG").then(|| {
        (
            u32::from_be_bytes([head[16], head[17], head[18], head[19]]),
            u32::from_be_bytes([head[20], head[21], head[22], head[23]]),
        )
    })
}
