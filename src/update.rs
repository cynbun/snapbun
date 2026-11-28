//! Update checks against GitHub releases, and self-update through the setup
//! program on Windows.
//!
//! There's no HTTP crate here on purpose: it would add about a megabyte. We
//! call the system `curl` instead. Windows 10 and 11 ship it in System32, and
//! nearly every Linux install has it.

use std::cmp::Ordering;
use std::path::Path;
use std::process::{Command, Output};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::Value;

use crate::brand;

/// A published release that is newer than this build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Version without a leading "v", e.g. "0.2.0".
    pub version: String,
    /// Release notes as written on GitHub (Markdown).
    pub notes: String,
    /// The release page, for "open in browser".
    pub page: String,
    /// Download link of the Windows setup program, if the release has one.
    pub installer_url: Option<String>,
}

/// Newest release on GitHub if it's newer than this build (CARGO_PKG_VERSION),
/// else Ok(None). A repo without any release also gives Ok(None).
pub fn check() -> Result<Option<Release>> {
    check_url(&format!(
        "https://api.github.com/repos/{}/releases/latest",
        brand::REPO
    ))
}

fn check_url(url: &str) -> Result<Option<Release>> {
    let out = curl()
        .args([
            "-sS",
            "-L",
            "--max-time",
            "15",
            "-H",
            "Accept: application/vnd.github+json",
            "-w",
            "\n%{http_code}",
            url,
        ])
        .output()
        .map_err(curl_missing)?;
    if !out.status.success() {
        return Err(curl_failed(&out));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (body, status) = text.rsplit_once('\n').unwrap_or(("", text.as_ref()));
    match status.trim() {
        "200" => {}
        // No release published yet.
        "404" => return Ok(None),
        "403" | "429" => bail!("GitHub is limiting requests right now. Try again in an hour."),
        other => bail!("GitHub answered with an error (HTTP {other})."),
    }
    let release = parse_release(body)?;
    if is_newer(&release.version, env!("CARGO_PKG_VERSION")) {
        Ok(Some(release))
    } else {
        Ok(None)
    }
}

/// Turns the JSON from `/releases/latest` into a Release. Doesn't look at
/// versions; that's up to the caller.
fn parse_release(json: &str) -> Result<Release> {
    let v: Value =
        serde_json::from_str(json).context("GitHub sent something that isn't a release")?;
    let tag = v["tag_name"]
        .as_str()
        .ok_or_else(|| anyhow!("GitHub sent a release without a version tag"))?;
    let version = tag.trim().trim_start_matches(['v', 'V']).to_string();
    let notes = v["body"].as_str().unwrap_or("").trim().to_string();
    let page = v["html_url"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://github.com/{}/releases", brand::REPO));
    let installer_url = v["assets"].as_array().and_then(|assets| {
        assets.iter().find_map(|a| {
            let name = a["name"].as_str()?.to_ascii_lowercase();
            if name.ends_with("-setup.exe") {
                a["browser_download_url"].as_str().map(str::to_string)
            } else {
                None
            }
        })
    });
    Ok(Release {
        version,
        notes,
        page,
        installer_url,
    })
}

/// True when this copy was installed by the setup program, so it can update
/// itself. On Windows that means `unins000.exe` sits next to the running exe.
pub fn can_self_install() -> bool {
    if !cfg!(windows) {
        return false;
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("unins000.exe").is_file()))
        .unwrap_or(false)
}

/// Downloads the installer to a temp folder and starts it silently. The caller
/// exits right after, so the installer can replace the exe; the installer then
/// starts the new version.
#[cfg(windows)]
pub fn install(r: &Release) -> Result<()> {
    use std::os::windows::process::CommandExt;

    let url = r.installer_url.as_deref().ok_or_else(|| {
        anyhow!(
            "This release has no setup program. Download it from {}",
            r.page
        )
    })?;
    let dir = std::env::temp_dir().join(format!("{}-update", brand::BIN));
    std::fs::create_dir_all(&dir).with_context(|| format!("Couldn't create {}", dir.display()))?;
    let file = dir.join(format!("{}-update-setup.exe", brand::BIN));
    // A half-finished file from an earlier try would fool the checks below.
    let _ = std::fs::remove_file(&file);

    let out = curl()
        .args(["-sS", "-fL", "--max-time", "600", "-o"])
        .arg(&file)
        .arg(url)
        .output()
        .map_err(curl_missing)?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&file);
        return Err(curl_failed(&out).context("Downloading the update failed"));
    }
    if !looks_like_exe(&file) {
        let _ = std::fs::remove_file(&file);
        bail!(
            "The downloaded update isn't a valid setup program. Download it from {}",
            r.page
        );
    }

    let log = dir.join(format!("{}-update.log", brand::BIN));
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    Command::new(&file)
        .args([
            "/VERYSILENT",
            "/SUPPRESSMSGBOXES",
            "/NORESTART",
            "/CLOSEAPPLICATIONS",
        ])
        .arg(format!("/LOG={}", log.display()))
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP)
        .spawn()
        .context("Couldn't start the setup program")?;
    Ok(())
}

/// Linux has no setup program; the UI opens the release page instead.
#[cfg(not(windows))]
pub fn install(r: &Release) -> Result<()> {
    bail!(
        "Updating in place only works on Windows. Download the new version from {}",
        r.page
    )
}

/// A real Windows exe is more than a few bytes and starts with "MZ". This
/// catches HTML error pages and cut-off downloads.
#[cfg_attr(not(windows), allow(dead_code))]
fn looks_like_exe(path: &Path) -> bool {
    use std::io::Read;
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if meta.len() < 100 * 1024 {
        return false;
    }
    let mut head = [0u8; 2];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut head))
        .is_ok()
        && &head == b"MZ"
}

/// `curl` with our user agent and, on Windows, no console window.
fn curl() -> Command {
    let mut cmd = Command::new("curl");
    cmd.args(["-A", &format!("{}-updater", brand::BIN)]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn curl_missing(e: std::io::Error) -> anyhow::Error {
    if e.kind() == std::io::ErrorKind::NotFound {
        anyhow!("curl isn't installed, so updates can't be checked. Install curl and try again.")
    } else {
        anyhow!("Couldn't run curl: {e}")
    }
}

fn curl_failed(out: &Output) -> anyhow::Error {
    match out.status.code() {
        // Couldn't resolve host, couldn't connect, timed out, TLS trouble.
        Some(5 | 6 | 7 | 28 | 35 | 52 | 56 | 60) => {
            anyhow!("Couldn't reach GitHub. Check your internet connection.")
        }
        Some(22) => anyhow!("GitHub didn't have the file (it may have been removed)."),
        Some(23) => anyhow!("Couldn't save the download. Is the temp folder full?"),
        _ => {
            let msg = String::from_utf8_lossy(&out.stderr);
            let msg = msg.trim().trim_start_matches("curl: ");
            if msg.is_empty() {
                anyhow!("curl failed ({})", out.status)
            } else {
                anyhow!("curl failed: {msg}")
            }
        }
    }
}

/// True when `candidate` is a later version than `current`. A leading "v" is
/// ignored and so is build metadata after "+". Missing parts count as 0, so
/// "1.2" equals "1.2.0". A pre-release ("1.0.0-beta.2") sorts before its
/// release, and pre-release tags compare part by part like semver. If
/// `candidate` can't be read as a version, it isn't newer.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (Version::parse(candidate), Version::parse(current)) {
        (Some(a), Some(b)) => a.cmp(&b) == Ordering::Greater,
        (Some(_), None) => true,
        _ => false,
    }
}

struct Version<'a> {
    core: Vec<u64>,
    pre: Option<&'a str>,
}

impl<'a> Version<'a> {
    fn parse(s: &'a str) -> Option<Self> {
        let s = s.trim().trim_start_matches(['v', 'V']);
        let s = s.split_once('+').map_or(s, |(a, _)| a);
        let (core, pre) = match s.split_once('-') {
            Some((c, p)) => (c, Some(p).filter(|p| !p.is_empty())),
            None => (s, None),
        };
        let core = core
            .split('.')
            .map(|p| p.parse().ok())
            .collect::<Option<Vec<u64>>>()?;
        Some(Version { core, pre })
    }

    fn cmp(&self, other: &Self) -> Ordering {
        let len = self.core.len().max(other.core.len());
        for i in 0..len {
            let a = self.core.get(i).copied().unwrap_or(0);
            let b = other.core.get(i).copied().unwrap_or(0);
            match a.cmp(&b) {
                Ordering::Equal => {}
                o => return o,
            }
        }
        match (self.pre, other.pre) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => cmp_pre(a, b),
        }
    }
}

/// Semver pre-release order: split on dots, numbers compare as numbers and
/// sort before words, and a longer tag wins when the shared parts are equal.
fn cmp_pre(a: &str, b: &str) -> Ordering {
    let mut x = a.split('.');
    let mut y = b.split('.');
    loop {
        match (x.next(), y.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) => {
                let o = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(m), Ok(n)) => m.cmp(&n),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => p.to_ascii_lowercase().cmp(&q.to_ascii_lowercase()),
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_versions() {
        assert!(is_newer("v0.2.0", "0.1.9"));
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(is_newer("V1.2.1", "v1.2.0"));
        assert!(is_newer("1.2.0.1", "1.2"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("1.2", "1.2.0"));
        assert!(!is_newer("0.1.8", "0.1.9"));
        assert!(!is_newer("1.0.0+build.5", "1.0.0"));
    }

    #[test]
    fn pre_releases() {
        assert!(is_newer("1.0.0", "1.0.0-beta.2"));
        assert!(!is_newer("1.0.0-beta.2", "1.0.0"));
        assert!(is_newer("1.0.0-beta.2", "0.9.0"));
        assert!(is_newer("1.0.0-beta.10", "1.0.0-beta.2"));
        assert!(is_newer("1.0.0-rc.1", "1.0.0-beta.9"));
        assert!(is_newer("1.0.0-alpha.1", "1.0.0-alpha"));
        assert!(is_newer("1.0.0-alpha", "1.0.0-1"));
        assert!(!is_newer("1.0.0-beta", "1.0.0-beta"));
    }

    #[test]
    fn junk_versions() {
        assert!(!is_newer("latest", "0.1.0"));
        assert!(!is_newer("", "0.1.0"));
        assert!(!is_newer("1..0", "0.1.0"));
        // An unreadable current version shouldn't block real updates.
        assert!(is_newer("0.2.0", "dev"));
    }

    const SAMPLE: &str = r#"{
        "url": "https://api.github.com/repos/cynbun/snapbun/releases/1",
        "html_url": "https://github.com/cynbun/snapbun/releases/tag/v0.2.0",
        "tag_name": "v0.2.0",
        "name": "Snapbun 0.2.0",
        "draft": false,
        "prerelease": false,
        "body": "Fixed the colour picker.\r\n\r\nAdded update checks.\n",
        "assets": [
            {
                "name": "snapbun-0.2.0-linux-x86_64.tar.gz",
                "browser_download_url": "https://github.com/cynbun/snapbun/releases/download/v0.2.0/snapbun-0.2.0-linux-x86_64.tar.gz"
            },
            {
                "name": "snapbun-0.2.0-setup.exe",
                "browser_download_url": "https://github.com/cynbun/snapbun/releases/download/v0.2.0/snapbun-0.2.0-setup.exe"
            }
        ]
    }"#;

    #[test]
    fn parses_release() {
        let r = parse_release(SAMPLE).unwrap();
        assert_eq!(r.version, "0.2.0");
        assert_eq!(
            r.notes,
            "Fixed the colour picker.\r\n\r\nAdded update checks."
        );
        assert_eq!(
            r.page,
            "https://github.com/cynbun/snapbun/releases/tag/v0.2.0"
        );
        assert_eq!(
            r.installer_url.as_deref(),
            Some(
                "https://github.com/cynbun/snapbun/releases/download/v0.2.0/snapbun-0.2.0-setup.exe"
            )
        );
    }

    #[test]
    fn parses_release_without_installer() {
        let r = parse_release(
            r#"{"tag_name":"0.3.0","body":null,"html_url":null,"assets":[{"name":"notes.txt","browser_download_url":"x"}]}"#,
        )
        .unwrap();
        assert_eq!(r.version, "0.3.0");
        assert_eq!(r.notes, "");
        assert!(r.page.ends_with("/releases"));
        assert_eq!(r.installer_url, None);
    }

    #[test]
    fn rejects_bad_json() {
        assert!(parse_release("<html>rate limited</html>").is_err());
        assert!(parse_release(r#"{"message":"Not Found"}"#).is_err());
    }

    #[test]
    fn exe_check() {
        let dir = std::env::temp_dir().join(format!("{}-update-test", brand::BIN));
        std::fs::create_dir_all(&dir).unwrap();
        let small = dir.join("small.exe");
        std::fs::write(&small, b"MZ tiny").unwrap();
        assert!(!looks_like_exe(&small));
        let html = dir.join("html.exe");
        std::fs::write(&html, vec![b'<'; 200 * 1024]).unwrap();
        assert!(!looks_like_exe(&html));
        let good = dir.join("good.exe");
        let mut data = vec![0u8; 200 * 1024];
        data[..2].copy_from_slice(b"MZ");
        std::fs::write(&good, data).unwrap();
        assert!(looks_like_exe(&good));
        assert!(!looks_like_exe(&dir.join("missing.exe")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // These talk to the network. Run with `cargo test -- --ignored`.

    #[test]
    #[ignore]
    fn live_check() {
        // The repo has no release yet, so this should be Ok(None).
        let r = check();
        println!("check() = {r:?}");
        assert!(r.is_ok());
    }

    #[test]
    #[ignore]
    fn live_unreachable() {
        let e = check_url("https://snapbun-no-such-host.invalid/releases/latest").unwrap_err();
        println!("error = {e}");
        assert!(e.to_string().starts_with("Couldn't reach GitHub"));
    }

    #[test]
    #[ignore]
    fn live_missing_repo() {
        let r = check_url("https://api.github.com/repos/cynbun/no-such-repo-xyz/releases/latest");
        assert_eq!(r.unwrap(), None);
    }
}
