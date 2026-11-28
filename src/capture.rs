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
        unsafe {
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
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
            let ok = BitBlt(mem, 0, 0, w, h, screen, x, y, SRCCOPY | CAPTUREBLT);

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
