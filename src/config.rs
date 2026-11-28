//! User settings, stored as TOML in the OS config folder. A commented default
//! file is written on first run so people can see every option.

use crate::brand;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct Config {
    pub hotkeys: Hotkeys,
    pub keys: Keys,
    pub save: Save,
    pub history: History,
    pub record: Record,
    pub updates: Updates,
    pub look: Look,
    pub picker: Picker,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    /// Open the capture overlay.
    pub capture: String,
    /// Open the colour picker.
    pub pick_color: String,
    /// Grab the whole screen straight to the clipboard, no editor.
    pub full_to_clipboard: String,
    /// Select an area, window or monitor and it is copied at once, no toolbar
    /// step. Empty turns it off.
    pub quick_capture: String,
    /// Select an area (click a window, right-click a monitor) and record it as a GIF.
    pub record_gif: String,
    /// The same, as an MP4 video.
    pub record_video: String,
    /// Stops a GIF or video recording. Only taken while something records.
    pub stop_recording: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Hotkeys {
            capture: "PrintScreen".into(),
            pick_color: "Alt+Shift+C".into(),
            full_to_clipboard: "Ctrl+PrintScreen".into(),
            quick_capture: "Shift+PrintScreen".into(),
            record_gif: "Alt+Shift+G".into(),
            record_video: "Alt+Shift+R".into(),
            stop_recording: "Alt+Shift+S".into(),
        }
    }
}

/// Keys inside the overlay. Single letters, or combos like "Ctrl+Z".
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Keys {
    pub pen: String,
    pub line: String,
    pub arrow: String,
    pub rect: String,
    pub ellipse: String,
    pub marker: String,
    pub text: String,
    pub pixelate: String,
    pub counter: String,
    pub eyedropper: String,
    pub colors: String,
    pub toggle_fill: String,
    pub undo: String,
    pub redo: String,
    pub copy: String,
    pub save: String,
    pub save_as: String,
    pub cancel: String,
    pub record_gif: String,
    pub record_video: String,
}

impl Default for Keys {
    fn default() -> Self {
        let s = |v: &str| v.to_string();
        Keys {
            pen: s("P"),
            line: s("L"),
            arrow: s("A"),
            rect: s("R"),
            ellipse: s("E"),
            marker: s("M"),
            text: s("T"),
            pixelate: s("B"),
            counter: s("N"),
            eyedropper: s("I"),
            colors: s("C"),
            toggle_fill: s("F"),
            undo: s("Ctrl+Z"),
            redo: s("Ctrl+Y"),
            copy: s("Ctrl+C"),
            save: s("Ctrl+S"),
            save_as: s("Ctrl+Shift+S"),
            cancel: s("Escape"),
            record_gif: s("G"),
            record_video: s("V"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Save {
    /// Folder the save button and Ctrl+S write to. Empty means Pictures/Screenshots.
    pub folder: String,
    /// Also save a file every time you copy to the clipboard.
    pub save_on_copy: bool,
    /// Also copy to the clipboard when saving.
    pub copy_on_save: bool,
    /// What Enter does: "copy" or "save".
    pub enter_action: String,
}

impl Default for Save {
    fn default() -> Self {
        Save {
            folder: String::new(),
            save_on_copy: false,
            copy_on_save: false,
            enter_action: "copy".into(),
        }
    }
}

/// Updates from the GitHub releases page.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Updates {
    /// Look for a new version once a day (only tells you; installs nothing).
    pub auto_check: bool,
    /// Download and install new versions without asking. Off by default.
    pub auto_install: bool,
}

impl Default for Updates {
    fn default() -> Self {
        Updates {
            auto_check: true,
            auto_install: false,
        }
    }
}

/// Screen recording.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    /// Record what your computer plays along with MP4 videos.
    pub audio: bool,
    pub video_fps: u32,
    pub gif_fps: u32,
    /// GIFs stop by themselves after this many seconds (0 = no limit).
    pub gif_max_seconds: u32,
}

impl Default for Record {
    fn default() -> Self {
        Record {
            audio: true,
            video_fps: 30,
            gif_fps: 15,
            gif_max_seconds: 30,
        }
    }
}

/// A private copy of every screenshot that went to the clipboard, so a shot
/// isn't lost when something else gets copied over it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    pub enabled: bool,
    /// Oldest entries are deleted past this many shots.
    pub max_items: usize,
    /// ...or past this many megabytes in total.
    pub max_mb: u64,
}

impl Default for History {
    fn default() -> Self {
        History {
            enabled: true,
            max_items: 200,
            max_mb: 500,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    /// Small fades and slides. Turn off for zero animation.
    pub animations: bool,
    /// How dark the area outside the selection gets, 0.0 to 1.0.
    pub dim: f32,
    /// Blur the area outside the selection, 0 (off) to 40. Also adjustable
    /// with the sliders button in the toolbar.
    pub blur: u32,
    /// Colour laid over the area outside the selection, as #rrggbb. Black by default.
    pub dim_color: String,
    /// Accent colour for the selection outline and UI, as #rrggbb.
    pub accent: String,
    /// Default palette shown in the colour panel.
    pub palette: Vec<String>,
    /// Show the size label next to the selection.
    pub show_size: bool,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            animations: true,
            dim: 0.45,
            blur: 0,
            dim_color: "#000000".into(),
            accent: "#ff6f91".into(),
            palette: [
                "#e53935", "#fb8c00", "#fdd835", "#43a047", "#1e88e5", "#8e24aa", "#ffffff",
                "#212121",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            show_size: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Picker {
    /// Format copied on left click: "hex", "rgb" or "hsl".
    pub click_format: String,
    /// Format copied on right click.
    pub right_click_format: String,
    /// Use uppercase hex (#FFAA00 instead of #ffaa00).
    pub uppercase_hex: bool,
    /// How many picked colours to remember.
    pub history_size: usize,
}

impl Default for Picker {
    fn default() -> Self {
        Picker {
            click_format: "hex".into(),
            right_click_format: "rgb".into(),
            uppercase_hex: false,
            history_size: 60,
        }
    }
}

pub fn dirs() -> Option<directories::ProjectDirs> {
    directories::ProjectDirs::from(brand::QUALIFIER, brand::ORG, brand::BIN)
}

/// Portable mode: when a file named `portable.txt` sits next to the exe, all
/// settings and data live in a `snapbun-data` folder next to it instead of the
/// user profile, so the whole folder can be moved or run from a USB stick.
pub fn portable_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    dir.join("portable.txt")
        .exists()
        .then(|| dir.join(format!("{}-data", brand::BIN)))
}

pub fn config_path() -> PathBuf {
    if let Some(root) = portable_root() {
        return root.join("config.toml");
    }
    match dirs() {
        Some(d) => d.config_dir().join("config.toml"),
        None => PathBuf::from(format!("{}.toml", brand::BIN)),
    }
}

pub fn data_dir() -> PathBuf {
    if let Some(root) = portable_root() {
        return root.join("data");
    }
    match dirs() {
        Some(d) => d.data_dir().to_path_buf(),
        None => PathBuf::from("."),
    }
}

const HEADER: &str = "\
# Settings. Delete a line to get its default back.
#
# Hotkeys and keys use names like PrintScreen, Shift+PrintScreen, Ctrl+Alt+S, F12.
# Global hotkeys don't work on Wayland: bind your compositor's keys to the
# commands instead, see the README.

";

impl Config {
    pub fn load() -> Config {
        let path = config_path();
        match std::fs::read_to_string(&path) {
            // Notepad may save with a byte-order mark; TOML parsers reject it.
            Ok(text) => match toml::from_str::<Config>(text.trim_start_matches('\u{feff}')) {
                Ok(mut c) => {
                    if c.migrate() {
                        let _ = c.save();
                    }
                    c
                }
                Err(e) => {
                    eprintln!(
                        "{}: can't read {}: {e}. Using defaults.",
                        brand::BIN,
                        path.display()
                    );
                    Config::default()
                }
            },
            Err(_) => {
                let c = Config::default();
                let _ = c.write_default(&path);
                c
            }
        }
    }

    fn write_default(&self, path: &PathBuf) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let body = toml::to_string_pretty(self).context("serialize config")?;
        std::fs::write(path, format!("{HEADER}{body}"))?;
        Ok(())
    }

    /// Moves files from older versions to the current defaults. Only touches
    /// values that were still at the old defaults. Returns true if anything changed.
    pub fn migrate(&mut self) -> bool {
        let h = &mut self.hotkeys;
        // 0.1: the picker sat on Shift+PrintScreen; that key is now the quick
        // screenshot, and the picker moved to Alt+Shift+C.
        if h.pick_color == "Shift+PrintScreen"
            && (h.quick_capture.is_empty() || h.quick_capture == "Shift+PrintScreen")
        {
            h.pick_color = "Alt+Shift+C".into();
            h.quick_capture = "Shift+PrintScreen".into();
            return true;
        }
        // GIF frame rates are 10, 15 or 30 now (24 was dropped).
        if ![10, 15, 30].contains(&self.record.gif_fps) {
            self.record.gif_fps = if self.record.gif_fps > 20 { 30 } else { 15 };
            return true;
        }
        false
    }

    /// Writes the settings back, e.g. after the sliders in the overlay were moved.
    pub fn save(&self) -> Result<()> {
        self.write_default(&config_path())
    }

    pub fn save_folder(&self) -> PathBuf {
        if !self.save.folder.trim().is_empty() {
            return PathBuf::from(self.save.folder.trim());
        }
        let pictures = directories::UserDirs::new()
            .and_then(|u| u.picture_dir().map(|p| p.to_path_buf()))
            .or_else(|| directories::BaseDirs::new().map(|b| b.home_dir().join("Pictures")))
            .unwrap_or_else(|| PathBuf::from("."));
        pictures.join("Screenshots")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip() {
        let c = Config::default();
        let text = toml::to_string_pretty(&c).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.hotkeys.capture, "PrintScreen");
        assert_eq!(back.look.palette.len(), 8);
    }

    #[test]
    fn partial_file_fills_defaults() {
        let c: Config = toml::from_str("[hotkeys]\ncapture = \"F12\"\n").unwrap();
        assert_eq!(c.hotkeys.capture, "F12");
        assert_eq!(c.hotkeys.pick_color, "Alt+Shift+C");
        assert_eq!(c.keys.undo, "Ctrl+Z");
    }
}

#[cfg(test)]
mod migrate_tests {
    use super::*;

    #[test]
    fn old_picker_key_moves_to_new_default() {
        let mut c: Config =
            toml::from_str("[hotkeys]\npick_color = \"Shift+PrintScreen\"\nquick_capture = \"\"\n")
                .unwrap();
        assert!(c.migrate());
        assert_eq!(c.hotkeys.pick_color, "Alt+Shift+C");
        assert_eq!(c.hotkeys.quick_capture, "Shift+PrintScreen");
        // A key the user chose themselves stays.
        let mut c: Config = toml::from_str("[hotkeys]\npick_color = \"F9\"\n").unwrap();
        assert!(!c.migrate());
        assert_eq!(c.hotkeys.pick_color, "F9");
    }
}
