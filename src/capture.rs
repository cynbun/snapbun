//! Grabs the screen as RGBA. Windows uses GDI, X11 uses x11rb, and Wayland
//! shells out to `grim` (wlroots/Hyprland) because there's no portable
//! in-process way to read the screen there.

#[cfg(target_os = "linux")]
use anyhow::Context;
use anyhow::{Result, bail};

/// A capture of the whole virtual desktop (all monitors).
pub struct Shot {
    /// Top-left of the virtual desktop in screen coordinates (can be negative on Windows).
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// Straight (non-premultiplied) RGBA, row-major.
    pub rgba: Vec<u8>,
}

pub fn capture() -> Result<Shot> {
    platform::capture()
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    pub fn capture() -> Result<Shot> {
        let (x, y, w, h) = virtual_screen();
        grab(x, y, w, h)
    }

    /// Position and size of the whole desktop (all monitors).
    pub fn virtual_screen() -> (i32, i32, i32, i32) {
        unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        }
    }

    /// Any rectangle of the screen, in screen pixels (including layered windows).
    pub fn grab(x: i32, y: i32, w: i32, h: i32) -> Result<Shot> {
        grab_with(x, y, w, h, SRCCOPY | CAPTUREBLT)
    }

    /// Same without CAPTUREBLT, for frequent small grabs: CAPTUREBLT makes the
    /// mouse cursor flicker when used many times a second.
    pub fn grab_plain(x: i32, y: i32, w: i32, h: i32) -> Result<Shot> {
        grab_with(x, y, w, h, SRCCOPY)
    }

    fn grab_with(x: i32, y: i32, w: i32, h: i32, rop: ROP_CODE) -> Result<Shot> {
        unsafe {
            if w <= 0 || h <= 0 {
                bail!("no screen to capture");
            }
            let screen = GetDC(std::ptr::null_mut());
            if screen.is_null() {
                bail!("GetDC failed");
            }
            let mem = CreateCompatibleDC(screen);
            let bmp = CreateCompatibleBitmap(screen, w, h);
            let old = SelectObject(mem, bmp as _);
            let ok = BitBlt(mem, 0, 0, w, h, screen, x, y, rop);

            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h; // top-down rows
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let lines = GetDIBits(
                mem,
                bmp,
                0,
                h as u32,
                buf.as_mut_ptr() as _,
                &mut info,
                DIB_RGB_COLORS,
            );

            SelectObject(mem, old);
            DeleteObject(bmp as _);
            DeleteDC(mem);
            ReleaseDC(std::ptr::null_mut(), screen);

            if ok == 0 || lines == 0 {
                bail!("screen copy failed");
            }
            // BGRA -> RGBA, force opaque.
            for px in buf.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
                px[3] = 255;
            }
            Ok(Shot {
                x,
                y,
                width: w as u32,
                height: h as u32,
                rgba: buf,
            })
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;

    pub fn capture() -> Result<Shot> {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            match wayland() {
                Ok(s) => return Ok(s),
                Err(e) => {
                    // XWayland sometimes still lets us read the root window.
                    if std::env::var_os("DISPLAY").is_some()
                        && let Ok(s) = x11()
                        && !is_black(&s)
                    {
                        return Ok(s);
                    }
                    return Err(e);
                }
            }
        }
        x11()
    }

    fn is_black(s: &Shot) -> bool {
        s.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .step_by(997)
            .all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0)
    }

    /// Name of the monitor that has focus, so we capture only that one. The
    /// overlay is fullscreen on a single output, so capturing all of them
    /// would stretch the picture.
    fn focused_output() -> Option<String> {
        use std::process::Command;
        let field = |json: &str, key: &str| -> Option<String> {
            let i = json.find(key)? + key.len();
            let rest = json[i..].trim_start_matches([' ', ':', '"']);
            Some(rest.split('"').next()?.to_string())
        };
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
            && let Ok(out) = Command::new("hyprctl").args(["monitors", "-j"]).output()
        {
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            // Each monitor is one object; find the one with "focused": true.
            for chunk in text.split("\"id\"").skip(1) {
                if chunk.contains("\"focused\": true") || chunk.contains("\"focused\":true") {
                    return field(chunk, "\"name\"");
                }
            }
        }
        if std::env::var_os("SWAYSOCK").is_some()
            && let Ok(out) = Command::new("swaymsg")
                .args(["-t", "get_outputs", "-r"])
                .output()
        {
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            for chunk in text.split("\"name\"").skip(1) {
                if chunk.contains("\"focused\": true") || chunk.contains("\"focused\":true") {
                    return Some(
                        chunk
                            .trim_start_matches([' ', ':', '"'])
                            .split('"')
                            .next()?
                            .to_string(),
                    );
                }
            }
        }
        None
    }

    fn wayland() -> Result<Shot> {
        let mut cmd = std::process::Command::new("grim");
        if let Some(name) = focused_output() {
            cmd.args(["-o", &name]);
        }
        let out = cmd.args(["-t", "png", "-"]).output().context(
            "screen capture on Wayland needs `grim` (install it with your package manager)",
        )?;
        if !out.status.success() {
            bail!(
                "grim failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        let (width, height, rgba) = crate::output::decode_png(&out.stdout)?;
        Ok(Shot {
            x: 0,
            y: 0,
            width,
            height,
            rgba,
        })
    }

    fn x11() -> Result<Shot> {
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{ConnectionExt, ImageFormat};

        let (conn, screen_num) = x11rb::connect(None).context("can't connect to the X server")?;
        let screen = &conn.setup().roots[screen_num];
        let (w, h) = (screen.width_in_pixels, screen.height_in_pixels);
        let reply = conn
            .get_image(ImageFormat::Z_PIXMAP, screen.root, 0, 0, w, h, !0)?
            .reply()
            .context("X11 GetImage failed")?;
        let depth_bits = reply.depth;
        let data = reply.data;
        let n = w as usize * h as usize;
        if data.len() < n * 4 || !(depth_bits == 24 || depth_bits == 32) {
            bail!(
                "this X11 display uses {depth_bits}-bit colour, which isn't supported yet (24 and 32 are)"
            );
        }
        if conn.setup().image_byte_order != x11rb::protocol::xproto::ImageOrder::LSB_FIRST {
            bail!("this X11 display uses big-endian pixels, which isn't supported yet");
        }
        let mut rgba = Vec::with_capacity(n * 4);
        for px in data.as_chunks::<4>().0.iter().take(n) {
            // Little-endian BGRX
            rgba.extend_from_slice(&[px[2], px[1], px[0], 255]);
        }
        Ok(Shot {
            x: 0,
            y: 0,
            width: w as u32,
            height: h as u32,
            rgba,
        })
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use super::*;
    pub fn capture() -> Result<Shot> {
        bail!("screen capture isn't supported on this OS yet")
    }
}

/// Visible top-level windows as (x, y, w, h) in the same screen coordinates as
/// the capture, topmost first. Used for "click to capture a window". Empty
/// where that isn't available (plain X11 for now); clicks then take the monitor.
pub fn window_rects(shot: &Shot) -> Vec<(i32, i32, i32, i32)> {
    windows::list(shot)
}

#[cfg(windows)]
mod windows {
    use super::Shot;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> i32 {
        let out = unsafe { &mut *(data as *mut Vec<(i32, i32, i32, i32)>) };
        unsafe {
            if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return 1;
            }
            let mut cloaked: u32 = 0;
            DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, &mut cloaked as *mut u32 as _, 4);
            if cloaked != 0 {
                return 1;
            }
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if ex & WS_EX_TOOLWINDOW != 0 && ex & WS_EX_APPWINDOW == 0 {
                return 1;
            }
            // The desktop itself isn't a window to capture; clicks there take the monitor.
            let mut class = [0u16; 64];
            let n = GetClassNameW(hwnd, class.as_mut_ptr(), 64) as usize;
            let class = String::from_utf16_lossy(&class[..n]);
            if class == "Progman" || class == "WorkerW" {
                return 1;
            }
            let mut r: RECT = std::mem::zeroed();
            let ok = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                &mut r as *mut RECT as _,
                std::mem::size_of::<RECT>() as u32,
            ) == 0;
            if !ok && GetWindowRect(hwnd, &mut r) == 0 {
                return 1;
            }
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            if w > 20 && h > 20 {
                out.push((r.left, r.top, w, h));
            }
        }
        1
    }

    pub fn list(_shot: &Shot) -> Vec<(i32, i32, i32, i32)> {
        let mut out: Vec<(i32, i32, i32, i32)> = Vec::new();
        unsafe {
            EnumWindows(Some(collect), &mut out as *mut _ as LPARAM);
        }
        out
    }
}

#[cfg(target_os = "linux")]
mod windows {
    use super::Shot;

    /// Hyprland: clients on the focused monitor's workspace, most recently
    /// focused first, in the monitor's pixel coordinates (that's what grim -o
    /// captured).
    pub fn list(shot: &Shot) -> Vec<(i32, i32, i32, i32)> {
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
            return vec![];
        }
        let json = |args: &[&str]| -> Option<serde_json::Value> {
            let out = std::process::Command::new("hyprctl")
                .args(args)
                .output()
                .ok()?;
            serde_json::from_slice(&out.stdout).ok()
        };
        let Some(mons) = json(&["monitors", "-j"]) else {
            return vec![];
        };
        let Some(mon) = mons
            .as_array()
            .and_then(|m| m.iter().find(|m| m["focused"].as_bool() == Some(true)))
        else {
            return vec![];
        };
        let (mx, my) = (
            mon["x"].as_f64().unwrap_or(0.0),
            mon["y"].as_f64().unwrap_or(0.0),
        );
        let ws = mon["activeWorkspace"]["id"].as_i64();
        let lw =
            mon["width"].as_f64().unwrap_or(1.0) / mon["scale"].as_f64().unwrap_or(1.0).max(0.1);
        // Layout coordinates are logical; the capture is in physical pixels.
        let scale = shot.width as f64 / lw.max(1.0);
        let Some(clients) = json(&["clients", "-j"]) else {
            return vec![];
        };
        let mut v: Vec<(i64, (i32, i32, i32, i32))> = clients
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["mapped"].as_bool() != Some(false) && c["hidden"].as_bool() != Some(true))
            .filter(|c| c["workspace"]["id"].as_i64() == ws)
            .filter_map(|c| {
                let at = c["at"].as_array()?;
                let size = c["size"].as_array()?;
                let x = (at[0].as_f64()? - mx) * scale;
                let y = (at[1].as_f64()? - my) * scale;
                let w = size[0].as_f64()? * scale;
                let h = size[1].as_f64()? * scale;
                let order = c["focusHistoryID"].as_i64().unwrap_or(i64::MAX);
                Some((order, (x as i32, y as i32, w as i32, h as i32)))
            })
            .collect();
        v.sort_by_key(|(o, _)| *o);
        v.into_iter().map(|(_, r)| r).collect()
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod windows {
    pub fn list(_shot: &super::Shot) -> Vec<(i32, i32, i32, i32)> {
        vec![]
    }
}

/// Turns an area in capture pixels (already offset to the screen origin) into
/// what the recorder wants. Windows and X11: the same screen pixels. Hyprland:
/// the capture covers one monitor in physical pixels, while the recorder wants
/// compositor layout coordinates.
pub fn to_record_area(x: i32, y: i32, w: u32, h: u32) -> crate::record::Area {
    #[cfg(target_os = "linux")]
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
        && let Ok(out) = std::process::Command::new("hyprctl")
            .args(["monitors", "-j"])
            .output()
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout)
        && let Some(m) = v
            .as_array()
            .and_then(|a| a.iter().find(|m| m["focused"].as_bool() == Some(true)))
    {
        let s = m["scale"].as_f64().unwrap_or(1.0).max(0.1);
        let (mx, my) = (
            m["x"].as_f64().unwrap_or(0.0),
            m["y"].as_f64().unwrap_or(0.0),
        );
        return crate::record::Area {
            x: (mx + x as f64 / s).round() as i32,
            y: (my + y as f64 / s).round() as i32,
            w: (w as f64 / s).round().max(2.0) as u32,
            h: (h as f64 / s).round().max(2.0) as u32,
        };
    }
    crate::record::Area { x, y, w, h }
}

#[cfg(windows)]
pub fn virtual_screen() -> (i32, i32, i32, i32) {
    platform::virtual_screen()
}

/// Small, frequent grabs (live colour picker) without cursor flicker.
#[cfg(windows)]
pub fn grab_plain(x: i32, y: i32, w: i32, h: i32) -> Result<Shot> {
    platform::grab_plain(x, y, w, h)
}
