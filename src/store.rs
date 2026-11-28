//! Things worth remembering between runs: picked colours, saved swatches,
//! recently used drawing colours, and the last tool/size. Stored as JSON in
//! the OS data folder and written atomically.

use crate::color::Rgb;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    /// Colours picked with the picker, newest first.
    pub picked: Vec<Rgb>,
    /// Swatches the user pinned in the colour panel.
    pub saved: Vec<Rgb>,
    /// Drawing colours used recently, newest first.
    pub recent: Vec<Rgb>,
    pub current: Rgb,
    pub tool: String,
    pub width: f32,
    pub filled: bool,
    /// When updates were last checked (Unix seconds), for the daily check.
    pub last_update_check: i64,
}

impl Default for Store {
    fn default() -> Self {
        Store {
            picked: vec![],
            saved: vec![],
            recent: vec![],
            current: Rgb(229, 57, 53),
            tool: String::new(),
            width: 4.0,
            filled: false,
            last_update_check: 0,
        }
    }
}

pub const RECENT_MAX: usize = 8;
pub const SAVED_MAX: usize = 16;

fn push_front(list: &mut Vec<Rgb>, c: Rgb, max: usize) {
    list.retain(|x| *x != c);
    list.insert(0, c);
    list.truncate(max);
}

impl Store {
    pub fn path() -> PathBuf {
        crate::config::data_dir().join("colors.json")
    }

    pub fn load() -> Store {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    pub fn add_picked(&mut self, c: Rgb, max: usize) {
        push_front(&mut self.picked, c, max.max(1));
    }

    pub fn use_color(&mut self, c: Rgb) {
        self.current = c;
        push_front(&mut self.recent, c, RECENT_MAX);
    }

    /// Pins a colour, or unpins it if it's already saved. Returns true if now saved.
    pub fn toggle_saved(&mut self, c: Rgb) -> bool {
        if let Some(i) = self.saved.iter().position(|x| *x == c) {
            self.saved.remove(i);
            false
        } else {
            self.saved.push(c);
            if self.saved.len() > SAVED_MAX {
                self.saved.remove(0);
            }
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_dedupes_and_caps() {
        let mut s = Store::default();
        for i in 0..10 {
            s.add_picked(Rgb(i, 0, 0), 5);
        }
        s.add_picked(Rgb(7, 0, 0), 5);
        assert_eq!(s.picked.len(), 5);
        assert_eq!(s.picked[0], Rgb(7, 0, 0));
        assert_eq!(s.picked.iter().filter(|c| **c == Rgb(7, 0, 0)).count(), 1);
    }

    #[test]
    fn toggle_saved() {
        let mut s = Store::default();
        assert!(s.toggle_saved(Rgb(1, 2, 3)));
        assert!(!s.toggle_saved(Rgb(1, 2, 3)));
        assert!(s.saved.is_empty());
    }

    #[test]
    fn json_round_trip() {
        let mut s = Store::default();
        s.add_picked(Rgb(255, 111, 145), 10);
        let t = serde_json::to_string(&s).unwrap();
        assert!(t.contains("#ff6f91"));
        let back: Store = serde_json::from_str(&t).unwrap();
        assert_eq!(back.picked, s.picked);
    }
}
