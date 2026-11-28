//! PNG encode/decode, saving and the clipboard.

use crate::brand;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut w = enc.write_header()?;
        w.write_image_data(rgba)?;
    }
    Ok(out)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn decode_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>)> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info()?;
    let mut buf = vec![0; reader.output_buffer_size().context("png too large")?];
    let info = reader.next_frame(&mut buf)?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => bail!("indexed png not expanded"),
    };
    Ok((info.width, info.height, rgba))
}

pub fn timestamped_name() -> String {
    let now = chrono::Local::now();
    format!(
        "{}_{}.png",
        brand::FILE_PREFIX,
        now.format("%Y-%m-%d_%H-%M-%S")
    )
}

pub fn save_png(folder: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<PathBuf> {
    std::fs::create_dir_all(folder)
        .with_context(|| format!("can't create {}", folder.display()))?;
    let mut path = folder.join(timestamped_name());
    // Two shots in the same second get a suffix instead of overwriting.
    let mut n = 2;
    while path.exists() {
        let stem = timestamped_name().trim_end_matches(".png").to_string();
        path = folder.join(format!("{stem}_{n}.png"));
        n += 1;
    }
    write_png(&path, width, height, rgba)?;
    Ok(path)
}

pub fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    let bytes = encode_png(width, height, rgba)?;
    std::fs::write(path, bytes).with_context(|| format!("can't write {}", path.display()))
}

/// Ask where to save. Windows uses the native dialog; Linux tries zenity, then
/// kdialog. Returns None if the user cancels or no dialog tool exists.
/// Ask where to save. Ok(None) means the user cancelled; Err means there is
/// no dialog to show (Linux without zenity or kdialog).
pub fn ask_save_path(default_dir: &Path) -> Result<Option<PathBuf>> {
    let default = default_dir.join(timestamped_name());
    platform_dialog(&default)
}

#[cfg(windows)]
fn platform_dialog(default: &Path) -> Result<Option<PathBuf>> {
    // PowerShell's SaveFileDialog avoids pulling a GUI toolkit in just for this.
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         $d = New-Object System.Windows.Forms.SaveFileDialog; \
         $d.Filter = 'PNG image (*.png)|*.png'; \
         $d.InitialDirectory = '{}'; $d.FileName = '{}'; \
         if ($d.ShowDialog() -eq 'OK') {{ $d.FileName }}",
        default
            .parent()
            .unwrap_or(Path::new("."))
            .display()
            .to_string()
            .replace('\'', "''"),
        default
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .replace('\'', "''"),
    );
    let out = hidden_command("powershell")
        .args(["-NoProfile", "-STA", "-Command", &script])
        .output()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((!s.is_empty()).then(|| PathBuf::from(s)))
}

#[cfg(windows)]
pub fn hidden_command(program: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new(program);
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c
}

#[cfg(not(windows))]
fn platform_dialog(default: &Path) -> Result<Option<PathBuf>> {
    let d = default.display().to_string();
    let tries: [(&str, Vec<&str>); 2] = [
        (
            "zenity",
            vec![
                "--file-selection",
                "--save",
                "--confirm-overwrite",
                "--filename",
                &d,
            ],
        ),
        ("kdialog", vec!["--getsavefilename", &d, "*.png"]),
    ];
    for (prog, args) in tries {
        if let Ok(out) = std::process::Command::new(prog).args(&args).output() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if out.status.success() && !s.is_empty() {
                let mut p = PathBuf::from(s);
                if p.extension().is_none() {
                    p.set_extension("png");
                }
                return Ok(Some(p));
            }
            return Ok(None); // tool exists but the user cancelled
        }
    }
    Err(anyhow::anyhow!(
        "no save dialog found; install zenity or kdialog"
    ))
}

/// Opens a folder or file with the system handler.
pub fn open_path(path: &Path) {
    // ShellExecute is what Explorer itself uses for "open"; starting explorer.exe
    // with a path can fail with "location is not available" on some setups.
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide = |s: &str| {
            s.encode_utf16()
                .chain(std::iter::once(0))
                .collect::<Vec<u16>>()
        };
        let (verb, file) = (wide("open"), wide(&path.display().to_string()));
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
}

/// Clipboard wrapper. Kept alive for the whole run, because on Linux the
/// clipboard content disappears when its owner goes away.
pub struct Clip {
    inner: Option<arboard::Clipboard>,
}

impl Clip {
    pub fn new() -> Clip {
        Clip {
            inner: arboard::Clipboard::new().ok(),
        }
    }

    pub fn available(&self) -> bool {
        self.inner.is_some()
    }
    pub fn set_text(&mut self, text: &str) -> Result<()> {
        if let Some(c) = self.inner.as_mut()
            && c.set_text(text.to_string()).is_ok()
        {
            return Ok(());
        }
        fallback_text(text)
    }

    pub fn set_image(&mut self, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
        if let Some(c) = self.inner.as_mut() {
            let img = arboard::ImageData {
                width: width as usize,
                height: height as usize,
                bytes: std::borrow::Cow::Borrowed(rgba),
            };
            if c.set_image(img).is_ok() {
                return Ok(());
            }
        }
        fallback_image(&encode_png(width, height, rgba)?)
    }

    /// Linux only: block until another program takes the clipboard, so a
    /// one-shot run doesn't lose what it copied when it exits.
    #[cfg(target_os = "linux")]
    pub fn hold_image(self, width: u32, height: u32, rgba: Vec<u8>) {
        use arboard::SetExtLinux;
        if let Some(mut c) = self.inner {
            let img = arboard::ImageData {
                width: width as usize,
                height: height as usize,
                bytes: std::borrow::Cow::Owned(rgba),
            };
            let _ = c.set().wait().image(img);
        }
    }

    #[cfg(target_os = "linux")]
    pub fn hold_text(self, text: String) {
        use arboard::SetExtLinux;
        if let Some(mut c) = self.inner {
            let _ = c.set().wait().text(text);
        }
    }
}

#[cfg(target_os = "linux")]
fn pipe_to(prog: &str, args: &[&str], data: &[u8]) -> bool {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let Ok(mut child) = Command::new(prog).args(args).stdin(Stdio::piped()).spawn() else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(data);
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn fallback_text(text: &str) -> Result<()> {
    if pipe_to("wl-copy", &[], text.as_bytes())
        || pipe_to("xclip", &["-selection", "clipboard"], text.as_bytes())
    {
        return Ok(());
    }
    bail!("couldn't reach the clipboard (install wl-clipboard or xclip)")
}

#[cfg(target_os = "linux")]
fn fallback_image(png: &[u8]) -> Result<()> {
    if pipe_to("wl-copy", &["--type", "image/png"], png)
        || pipe_to(
            "xclip",
            &["-selection", "clipboard", "-t", "image/png"],
            png,
        )
    {
        return Ok(());
    }
    bail!("couldn't reach the clipboard (install wl-clipboard or xclip)")
}

#[cfg(not(target_os = "linux"))]
fn fallback_text(_text: &str) -> Result<()> {
    bail!("couldn't reach the clipboard")
}

#[cfg(not(target_os = "linux"))]
fn fallback_image(_png: &[u8]) -> Result<()> {
    bail!("couldn't reach the clipboard")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trip() {
        let rgba: Vec<u8> = (0..4 * 3 * 2).map(|i| (i * 7) as u8).collect();
        let bytes = encode_png(3, 2, &rgba).unwrap();
        let (w, h, back) = decode_png(&bytes).unwrap();
        assert_eq!((w, h), (3, 2));
        assert_eq!(back, rgba);
    }

    #[test]
    fn save_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("{}-test-{}", brand::BIN, std::process::id()));
        let px = [255u8, 0, 0, 255];
        let a = save_png(&dir, 1, 1, &px).unwrap();
        let b = save_png(&dir, 1, 1, &px).unwrap();
        assert_ne!(a, b);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Ask for a folder. Ok(None) = cancelled; Err = no dialog available.
pub fn ask_folder(start: &Path) -> Result<Option<PathBuf>> {
    #[cfg(windows)]
    {
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
             $d.SelectedPath = '{}'; $d.ShowNewFolderButton = $true; \
             if ($d.ShowDialog() -eq 'OK') {{ $d.SelectedPath }}",
            start.display().to_string().replace('\'', "''"),
        );
        let out = hidden_command("powershell")
            .args(["-NoProfile", "-STA", "-Command", &script])
            .output()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok((!s.is_empty()).then(|| PathBuf::from(s)))
    }
    #[cfg(not(windows))]
    {
        let d = start.display().to_string();
        let tries: [(&str, Vec<&str>); 2] = [
            (
                "zenity",
                vec!["--file-selection", "--directory", "--filename", &d],
            ),
            ("kdialog", vec!["--getexistingdirectory", &d]),
        ];
        for (prog, args) in tries {
            if let Ok(out) = std::process::Command::new(prog).args(&args).output() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                return Ok((out.status.success() && !s.is_empty()).then(|| PathBuf::from(s)));
            }
        }
        bail!(
            "no folder dialog found; install zenity or kdialog, or set save.folder in the settings file"
        )
    }
}

/// Show a file in the file manager, selected where possible.
pub fn reveal(path: &Path) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    }
    #[cfg(not(windows))]
    {
        if let Some(dir) = path.parent() {
            open_path(dir);
        }
    }
}

impl Clip {
    /// Put a file on the clipboard (paste it into chat apps, Explorer, ...).
    pub fn set_file(&mut self, path: &Path) -> Result<()> {
        match self.inner.as_mut() {
            Some(c) => c
                .set()
                .file_list(&[path])
                .map_err(|e| anyhow::anyhow!("{e}")),
            None => bail!("no clipboard"),
        }
    }
}

/// Open a web page in the default browser.
pub fn open_url(url: &str) {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide = |s: &str| {
            s.encode_utf16()
                .chain(std::iter::once(0))
                .collect::<Vec<u16>>()
        };
        let (verb, file) = (wide("open"), wide(url));
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}
