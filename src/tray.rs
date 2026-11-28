//! Windows tray icon and its menu. Linux has no tray here on purpose: the
//! common tray libraries pull in GTK, which costs more than the whole app.

use crate::app::Job;
use crate::brand;
use tray_icon::menu::{
    CheckMenuItem, Icon as MenuIcon, IconMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{TrayIcon, TrayIconBuilder};

pub enum Cmd {
    Capture,
    Pick,
    Full,
    OpenFolder,
    OpenHistory,
    Settings,
    Reload,
    Autostart,
    Quit,
}

pub struct Tray {
    _icon: TrayIcon,
    autostart: CheckMenuItem,
    /// Recent screenshots and picked colours; click one to copy it again.
    shots: Submenu,
    colors: Submenu,
}

impl Tray {
    /// `keys` holds the hotkey each job really got, so the menu never shows a dead shortcut.
    pub fn new(keys: &[(Job, String)], autostart_on: bool) -> anyhow::Result<Tray> {
        let key = |j: Job| keys.iter().find(|(x, _)| *x == j).map(|(_, k)| k.clone());
        let label = |text: &str, j: Job| match key(j) {
            Some(k) => format!("{text}\t{k}"),
            None => text.to_string(),
        };
        let menu = Menu::new();
        let shots = Submenu::new("Clipboard history", true);
        let colors = Submenu::new("Picked colours", true);
        let item = |id: &str, text: String| MenuItem::with_id(id, text, true, None);
        let autostart =
            CheckMenuItem::with_id("autostart", "Start with Windows", true, autostart_on, None);
        menu.append_items(&[
            &item("capture", label("Take a screenshot", Job::Capture)),
            &item("pick", label("Pick a colour", Job::Pick)),
            &item("full", label("Copy the whole screen", Job::FullToClipboard)),
            &PredefinedMenuItem::separator(),
            &shots,
            &colors,
            &PredefinedMenuItem::separator(),
            &item("folder", "Open screenshots folder".into()),
            &PredefinedMenuItem::separator(),
            &item("settings", "Settings...".into()),
            &item("reload", "Reload settings".into()),
            &autostart,
            &PredefinedMenuItem::separator(),
            &item("quit", format!("Quit {}", brand::NAME)),
        ])?;
        let (w, h, rgba) = crate::logo::rgba(32);
        let icon = tray_icon::Icon::from_rgba(rgba, w, h)?;
        let tip = match key(Job::Capture) {
            Some(k) => format!("{}: {k} for a screenshot, click for one now", brand::NAME),
            None => format!("{}: click for a screenshot", brand::NAME),
        };
        let tray = TrayIconBuilder::new()
            .with_tooltip(tip)
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()?;
        Ok(Tray {
            _icon: tray,
            autostart,
            shots,
            colors,
        })
    }

    pub fn command(id: &str) -> Option<Cmd> {
        Some(match id {
            "capture" => Cmd::Capture,
            "pick" => Cmd::Pick,
            "full" => Cmd::Full,
            "folder" => Cmd::OpenFolder,
            "history" => Cmd::OpenHistory,
            "settings" => Cmd::Settings,
            "reload" => Cmd::Reload,
            "autostart" => Cmd::Autostart,
            "quit" => Cmd::Quit,
            _ => return None,
        })
    }

    pub fn set_autostart_checked(&self, on: bool) {
        self.autostart.set_checked(on);
    }
}

/// A small colour square with a thin border, for the colour menu.
fn swatch(c: crate::color::Rgb) -> Option<MenuIcon> {
    let n = 16u32;
    let mut px = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let edge = x == 0 || y == 0 || x == n - 1 || y == n - 1;
            px.extend_from_slice(&if edge {
                [90, 90, 90, 255]
            } else {
                [c.0, c.1, c.2, 255]
            });
        }
    }
    MenuIcon::from_rgba(px, n, n).ok()
}

impl Tray {
    /// Refill the history and colour submenus (newest first).
    pub fn refresh(
        &self,
        shots: &[crate::history::Recent],
        colors: &[crate::color::Rgb],
        upper_hex: bool,
    ) {
        while self.shots.remove_at(0).is_some() {}
        while self.colors.remove_at(0).is_some() {}
        if shots.is_empty() {
            let _ = self
                .shots
                .append(&MenuItem::new("Nothing copied yet", false, None));
        }
        for s in shots {
            let icon = s.thumb.clone().and_then(|t| {
                MenuIcon::from_rgba(t, crate::history::THUMB_W, crate::history::THUMB_H).ok()
            });
            let id = format!("hist:{}", s.path.display());
            let _ = self
                .shots
                .append(&IconMenuItem::with_id(id, &s.label, true, icon, None));
        }
        let _ = self.shots.append(&PredefinedMenuItem::separator());
        let _ = self
            .shots
            .append(&MenuItem::with_id("history", "Open the folder", true, None));
        if colors.is_empty() {
            let _ = self
                .colors
                .append(&MenuItem::new("Nothing picked yet", false, None));
        }
        for c in colors {
            let hex = c.hex(upper_hex);
            let _ = self.colors.append(&IconMenuItem::with_id(
                format!("color:{hex}"),
                &hex,
                true,
                swatch(*c),
                None,
            ));
        }
    }
}
