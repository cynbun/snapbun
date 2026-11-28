//! OS bits: console attach, the Windows Print Screen setting, autostart,
//! simple message boxes.

use crate::brand;
use anyhow::Result;

/// Windows release builds have no console. Reattach to the terminal we were
/// started from so CLI output still shows up.
pub fn attach_console() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::*;

    pub fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn read_dword(path: &str, name: &str) -> Option<u32> {
        let (p, n) = (wide(path), wide(name));
        let mut data: u32 = 0;
        let mut len = 4u32;
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                p.as_ptr(),
                n.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                &mut data as *mut u32 as _,
                &mut len,
            )
        };
        (r == ERROR_SUCCESS).then_some(data)
    }

    pub fn write_dword(path: &str, name: &str, value: u32) -> bool {
        let (p, n) = (wide(path), wide(name));
        let r = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                p.as_ptr(),
                n.as_ptr(),
                REG_DWORD,
                &value as *const u32 as _,
                4,
            )
        };
        r == ERROR_SUCCESS
    }

    pub fn write_string(path: &str, name: &str, value: &str) -> bool {
        let (p, n, v) = (wide(path), wide(name), wide(value));
        let r = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                p.as_ptr(),
                n.as_ptr(),
                REG_SZ,
                v.as_ptr() as _,
                (v.len() * 2) as u32,
            )
        };
        r == ERROR_SUCCESS
    }

    pub fn delete_value(path: &str, name: &str) -> bool {
        let (p, n) = (wide(path), wide(name));
        let r = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, p.as_ptr(), n.as_ptr()) };
        r == ERROR_SUCCESS
    }

    pub fn string_exists(path: &str, name: &str) -> bool {
        let (p, n) = (wide(path), wide(name));
        let mut len = 0u32;
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                p.as_ptr(),
                n.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut len,
            )
        };
        r == ERROR_SUCCESS
    }
}

#[cfg(windows)]
const KEYBOARD_KEY: &str = "Control Panel\\Keyboard";
#[cfg(windows)]
const SNIP_VALUE: &str = "PrintScreenKeyForSnippingEnabled";
#[cfg(windows)]
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";

/// On Windows 11 the Print Screen key opens the Snipping Tool by default,
/// which steals it from us. Some(true) means that setting is on.
pub fn printscreen_taken_by_windows() -> Option<bool> {
    #[cfg(windows)]
    {
        // Missing value: on by default on current Windows 11, off on Windows 10.
        match win::read_dword(KEYBOARD_KEY, SNIP_VALUE) {
            Some(v) => Some(v != 0),
            None => Some(is_windows_11()),
        }
    }
    #[cfg(not(windows))]
    None
}

#[cfg(windows)]
fn is_windows_11() -> bool {
    // Build 22000+ is Windows 11. CurrentBuild lives in the registry as a string;
    // reading it via cmd keeps this simple.
    let out = crate::output::hidden_command("cmd")
        .args(["/C", "ver"])
        .output()
        .ok();
    out.map(|o| {
        let s = String::from_utf8_lossy(&o.stdout).to_string();
        s.split('.')
            .nth(2)
            .and_then(|b| b.trim_end_matches(']').trim().parse::<u32>().ok())
            .is_some_and(|b| b >= 22000)
    })
    .unwrap_or(false)
}

/// Turn off "Use the Print screen key to open screen capture".
#[cfg(windows)]
pub fn release_printscreen() -> bool {
    #[cfg(windows)]
    {
        win::write_dword(KEYBOARD_KEY, SNIP_VALUE, 0)
    }
    #[cfg(not(windows))]
    false
}

/// Yes/No message box. Returns true for Yes. On Linux it prints and returns false.
#[cfg(windows)]
pub fn ask(title: &str, text: &str) -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let t = win::wide(title);
        let m = win::wide(text);
        MessageBoxW(
            std::ptr::null_mut(),
            m.as_ptr(),
            t.as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND,
        ) == IDYES
    }
    #[cfg(not(windows))]
    {
        eprintln!("{title}: {text}");
        false
    }
}

pub fn notify(title: &str, text: &str) {
    #[cfg(windows)]
    {
        // On its own thread so a message never blocks startup or the overlay.
        let (t, m) = (win::wide(title), win::wide(text));
        std::thread::spawn(move || unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::*;
            MessageBoxW(
                std::ptr::null_mut(),
                m.as_ptr(),
                t.as_ptr(),
                MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
            );
        });
    }
    #[cfg(not(windows))]
    {
        // notify-send is on nearly every desktop; fall back to stderr.
        if std::process::Command::new("notify-send")
            .args(["-a", brand::NAME, title, text])
            .status()
            .is_err()
        {
            eprintln!("{title}: {text}");
        }
    }
}

pub fn autostart_enabled() -> bool {
    #[cfg(windows)]
    {
        win::string_exists(RUN_KEY, brand::NAME)
    }
    #[cfg(not(windows))]
    {
        autostart_file().is_some_and(|p| p.exists())
    }
}

#[cfg(not(windows))]
fn autostart_file() -> Option<std::path::PathBuf> {
    directories::BaseDirs::new().map(|b| {
        b.config_dir()
            .join("autostart")
            .join(format!("{}.desktop", brand::BIN))
    })
}

pub fn set_autostart(on: bool) -> Result<()> {
    let exe = std::env::current_exe()?;
    #[cfg(windows)]
    {
        let ok = if on {
            win::write_string(RUN_KEY, brand::NAME, &format!("\"{}\"", exe.display()))
        } else {
            win::delete_value(RUN_KEY, brand::NAME) || !autostart_enabled()
        };
        if !ok {
            anyhow::bail!("couldn't change the startup entry in the registry");
        }
    }
    #[cfg(not(windows))]
    {
        let path = autostart_file().ok_or_else(|| anyhow::anyhow!("no config folder"))?;
        if on {
            if let Some(d) = path.parent() {
                std::fs::create_dir_all(d)?;
            }
            std::fs::write(
                &path,
                format!(
                    "[Desktop Entry]\nType=Application\nName={}\nComment={}\nExec=\"{}\"\nIcon={}\nX-GNOME-Autostart-enabled=true\n",
                    brand::NAME,
                    brand::TAGLINE,
                    exe.display(),
                    brand::BIN
                ),
            )?;
        } else if path.exists() {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

/// Open a file in the user's editor/default app.
pub fn open_in_editor(path: &std::path::Path) {
    #[cfg(windows)]
    let _ = std::process::Command::new("notepad").arg(path).spawn();
    #[cfg(not(windows))]
    crate::output::open_path(path);
}

pub fn is_wayland() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// Timing log for debugging, on when SNAPBUN_DEBUG is set. Goes to a file in
/// the data folder because release builds on Windows have no console.
pub fn debug(msg: &str) {
    use std::sync::OnceLock;
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    if std::env::var_os("SNAPBUN_DEBUG").is_none() {
        return;
    }
    let t = START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis();
    let path = crate::config::data_dir().join("debug.log");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write;
        let _ = writeln!(f, "{t:>7} ms  {msg}");
    }
}

/// Screenshot tools that commonly grab Print Screen, if any are running.
pub fn known_conflicts() -> Vec<&'static str> {
    const KNOWN: [(&str, &str); 7] = [
        ("lightshot", "Lightshot"),
        ("sharex", "ShareX"),
        ("greenshot", "Greenshot"),
        ("flameshot", "Flameshot"),
        ("snagit", "Snagit"),
        ("screenpresso", "Screenpresso"),
        ("spectacle", "Spectacle"),
    ];
    #[cfg(windows)]
    let out = crate::output::hidden_command("tasklist")
        .args(["/fo", "csv", "/nh"])
        .output();
    #[cfg(not(windows))]
    let out = std::process::Command::new("ps")
        .args(["-eo", "comm"])
        .output();
    let Ok(out) = out else { return vec![] };
    let text = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
    KNOWN
        .iter()
        .filter(|(needle, _)| text.contains(needle))
        .map(|(_, name)| *name)
        .collect()
}

/// Like `notify`, but waits until the message is closed. For one-shot runs
/// that exit right after, where a background message would vanish.
pub fn alert(title: &str, text: &str) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        let (t, m) = (win::wide(title), win::wide(text));
        MessageBoxW(
            std::ptr::null_mut(),
            m.as_ptr(),
            t.as_ptr(),
            MB_OK | MB_ICONWARNING | MB_SETFOREGROUND,
        );
    }
    #[cfg(not(windows))]
    notify(title, text);
}

/// After an overlay closes, give the freed screenshot memory back to the OS
/// right away so Task Manager shows the real (small) idle footprint.
pub fn trim_memory() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::ProcessStatus::K32EmptyWorkingSet;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        K32EmptyWorkingSet(GetCurrentProcess());
    }
}

/// X11 window managers ignore focus requests for override-redirect windows,
/// so the overlay grabs the keyboard itself. The grab lasts as long as the
/// returned connection is kept alive.
#[cfg(target_os = "linux")]
pub fn x11_grab_keyboard(window: &winit::window::Window) -> Option<Box<dyn std::any::Any>> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, GrabMode, GrabStatus, InputFocus};
    if is_wayland() {
        return None;
    }
    let xid: u32 = match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => h.window as u32,
        RawWindowHandle::Xcb(h) => h.window.get(),
        _ => return None,
    };
    let (conn, _) = x11rb::connect(None).ok()?;
    // The window may not be mapped yet; retry briefly.
    for _ in 0..30 {
        let _ = conn.set_input_focus(InputFocus::PARENT, xid, x11rb::CURRENT_TIME);
        let grabbed = conn
            .grab_keyboard(
                true,
                xid,
                x11rb::CURRENT_TIME,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
            )
            .ok()
            .and_then(|c| c.reply().ok())
            .is_some_and(|r| r.status == GrabStatus::SUCCESS);
        if grabbed {
            let _ = conn.flush();
            return Some(Box::new(conn));
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    None
}

/// One overlay at a time, across processes too (two quick compositor binds
/// would otherwise stack two overlays). The lock is released when the
/// returned file is dropped or the process exits.
pub fn overlay_lock() -> Option<std::fs::File> {
    let dir = crate::config::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("overlay.lock"))
        .ok()?;
    match f.try_lock() {
        Ok(()) => Some(f),
        Err(std::fs::TryLockError::WouldBlock) => None,
        // Locking unsupported on this filesystem: don't block the user over it.
        Err(_) => Some(f),
    }
}

/// Windows zooms and fades every new window in and out. For a screenshot
/// overlay that reads as a "thump"; turn it off for this window.
pub fn no_window_transitions(window: &winit::window::Window) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Graphics::Dwm::{
            DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute,
        };
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(h) = window.window_handle()
            && let RawWindowHandle::Win32(w) = h.as_raw()
        {
            let on: i32 = 1;
            unsafe {
                DwmSetWindowAttribute(
                    w.hwnd.get() as _,
                    DWMWA_TRANSITIONS_FORCEDISABLED as u32,
                    &on as *const i32 as _,
                    std::mem::size_of::<i32>() as u32,
                );
            }
        }
    }
    #[cfg(not(windows))]
    let _ = window;
}

/// Whether the system uses a dark theme for apps.
pub fn prefers_dark() -> bool {
    #[cfg(windows)]
    {
        win::read_dword(
            r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "AppsUseLightTheme",
        )
        .map(|v| v == 0)
        .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        // GNOME/GTK setting; most Hyprland setups are dark, so that's the fallback.
        std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "color-scheme"])
            .output()
            .ok()
            .map(|o| {
                let s = String::from_utf8_lossy(&o.stdout).to_string();
                !s.contains("light") && !s.contains("default")
            })
            .unwrap_or(true)
    }
}

/// Dark title bar on Windows when the window's content is dark.
pub fn dark_title_bar(window: &winit::window::Window, dark: bool) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Graphics::Dwm::{
            DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
        };
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(h) = window.window_handle()
            && let RawWindowHandle::Win32(w) = h.as_raw()
        {
            let v: i32 = i32::from(dark);
            unsafe {
                DwmSetWindowAttribute(
                    w.hwnd.get() as _,
                    DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                    &v as *const i32 as _,
                    4,
                );
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (window, dark);
}

/// Keep a window out of screenshots and recordings (Windows 10 2004+). Used
/// for the recording pill so it never shows up in the video.
pub fn exclude_from_capture(window: &winit::window::Window) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowDisplayAffinity;
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;
        if let Ok(h) = window.window_handle()
            && let RawWindowHandle::Win32(w) = h.as_raw()
        {
            unsafe {
                SetWindowDisplayAffinity(w.hwnd.get() as _, WDA_EXCLUDEFROMCAPTURE);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = window;
}
