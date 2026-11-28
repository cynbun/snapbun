//! Windows tray icon and its menu. Linux has no tray here on purpose: the
//! common tray libraries pull in GTK, which costs more than the whole app.

use crate::app::Job;
use crate::brand;
use tray_icon::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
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
        let item = |id: &str, text: String| MenuItem::with_id(id, text, true, None);
        let autostart =
            CheckMenuItem::with_id("autostart", "Start with Windows", true, autostart_on, None);
        menu.append_items(&[
            &item("capture", label("Take a screenshot", Job::Capture)),
            &item("pick", label("Pick a colour", Job::Pick)),
            &item("full", label("Copy the whole screen", Job::FullToClipboard)),
            &PredefinedMenuItem::separator(),
            &item("folder", "Open screenshots folder".into()),
            &item("history", "Open clipboard history".into()),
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
