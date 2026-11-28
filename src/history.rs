//! Clipboard history: every screenshot that gets copied is also kept as a PNG
//! in the data folder, trimmed by count and total size.

use crate::config::History;
use anyhow::Result;
use std::path::PathBuf;

pub fn dir() -> PathBuf {
    crate::config::data_dir().join("clipboard-history")
}

pub fn record(cfg: &History, width: u32, height: u32, rgba: &[u8]) -> Result<Option<PathBuf>> {
    if !cfg.enabled {
        return Ok(None);
    }
    let path = crate::output::save_png(&dir(), width, height, rgba)?;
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

pub fn prune(cfg: &History) {
    let limit = cfg.max_mb.saturating_mul(1024 * 1024);
    let mut total = 0u64;
    for (i, (path, size)) in entries().into_iter().enumerate() {
        total += size;
        if i >= cfg.max_items.max(1) || (limit > 0 && total > limit) {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub fn clear() -> usize {
    let list = entries();
    let n = list.len();
    for (p, _) in list {
        let _ = std::fs::remove_file(p);
    }
    n
}
