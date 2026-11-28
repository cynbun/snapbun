//! Windows tray icon and its menu. Linux has no tray here on purpose: the
//! common tray libraries pull in GTK, which costs more than the whole app.

use crate::app::Job;
use crate::brand;
use tray_icon::menu::{
    CheckMenuItem, Icon as MenuIcon, IconMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu,
};
use tray_icon::{TrayIcon, TrayIconBuilder};

pub enum Cmd {
    CheckUpdates,
    HistoryPanel,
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
    /// Picked colours; click one to copy it again.
    colors: Submenu,
}

/// The tray menu itself, also used by `__menu-shot` for the README image.
/// `keys` holds the hotkey each job really got, so the menu never shows a
/// dead shortcut. Returns the menu, its "Start with Windows" item and the
/// colour submenu.
pub fn build_menu(
    keys: &[(Job, String)],
    autostart_on: bool,
) -> anyhow::Result<(Menu, CheckMenuItem, Submenu)> {
    let key = |j: Job| keys.iter().find(|(x, _)| *x == j).map(|(_, k)| k.clone());
    let label = |text: &str, j: Job| match key(j) {
        Some(k) => format!("{text}\t{k}"),
        None => text.to_string(),
    };
    let menu = Menu::new();
    let colors = Submenu::new("Picked colours", true);
    let item = |id: &str, text: String| MenuItem::with_id(id, text, true, None);
    let autostart =
        CheckMenuItem::with_id("autostart", "Start with Windows", true, autostart_on, None);
    menu.append_items(&[
        &item("capture", label("Take a screenshot", Job::Capture)),
        &item("pick", label("Pick a colour", Job::Pick)),
        &item("full", label("Copy the whole screen", Job::FullToClipboard)),
        &PredefinedMenuItem::separator(),
        &item("histwin", "Clipboard history...".into()),
        &colors,
        &PredefinedMenuItem::separator(),
        &item("folder", "Open screenshots folder".into()),
        &PredefinedMenuItem::separator(),
        &item("settings", "Settings...".into()),
        &item("updates", "Check for updates".into()),
        &item("reload", "Reload settings".into()),
        &autostart,
        &PredefinedMenuItem::separator(),
        &item("quit", format!("Quit {}", brand::NAME)),
    ])?;
    Ok((menu, autostart, colors))
}

/// Refills the colour submenu (newest first).
pub fn fill_colors(sub: &Submenu, colors: &[crate::color::Rgb], upper_hex: bool) {
    while sub.remove_at(0).is_some() {}
    if colors.is_empty() {
        let _ = sub.append(&MenuItem::new("Nothing picked yet", false, None));
    }
    for c in colors {
        let hex = c.hex(upper_hex);
        let _ = sub.append(&IconMenuItem::with_id(
            format!("color:{hex}"),
            &hex,
            true,
            swatch(*c),
            None,
        ));
    }
}

impl Tray {
    /// `keys` holds the hotkey each job really got, so the menu never shows a dead shortcut.
    pub fn new(keys: &[(Job, String)], autostart_on: bool) -> anyhow::Result<Tray> {
        let key = |j: Job| keys.iter().find(|(x, _)| *x == j).map(|(_, k)| k.clone());
        let (menu, autostart, colors) = build_menu(keys, autostart_on)?;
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
            "histwin" => Cmd::HistoryPanel,
            "updates" => Cmd::CheckUpdates,
            _ => return None,
        })
    }

    pub fn set_autostart_checked(&self, on: bool) {
        self.autostart.set_checked(on);
    }

    /// Refill the colour submenu (newest first).
    pub fn refresh(&self, colors: &[crate::color::Rgb], upper_hex: bool) {
        fill_colors(&self.colors, colors, upper_hex);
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
