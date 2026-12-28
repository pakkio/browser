//! Self-update from GitHub releases: when a newer release carries `fb.exe`, it is downloaded,
//! checked against the SHA-256 GitHub reports and swapped in for the running program.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

const LATEST: &str = "https://api.github.com/repos/pakkio/browser/releases/latest";
const ASSET: &str = "fb.exe";

#[derive(serde::Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(serde::Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

/// Only the Windows release build replaces itself; `FB_NO_UPDATE` turns it off.
pub fn enabled() -> bool {
    cfg!(windows) && !cfg!(debug_assertions) && std::env::var_os("FB_NO_UPDATE").is_none()
}

/// `v3.4.0` or `3.4.0` as numbers; anything else (pre-releases included) is not a version.
fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let mut parts = s.strip_prefix('v').unwrap_or(s).split('.').map(|p| p.parse().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

fn is_newer(tag: &str, current: &str) -> bool {
    matches!((parse_version(tag), parse_version(current)), (Some(t), Some(c)) if t > c)
}

fn matches_digest(bytes: &[u8], digest: &str) -> bool {
    let Some(expected) = digest.strip_prefix("sha256:") else {
        return false;
    };
    let actual: String = Sha256::digest(bytes).iter().map(|b| format!("{:02x}", b)).collect();
    actual.eq_ignore_ascii_case(expected)
}

fn with_suffix(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Puts `bytes` where `exe` is. Windows lets a running program be renamed, not overwritten,
/// so the old one is moved aside and removed at the next start.
fn replace(exe: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let new = with_suffix(exe, ".new");
    let old = with_suffix(exe, ".old");
    std::fs::write(&new, bytes)?;
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old)?;
    if let Err(e) = std::fs::rename(&new, exe) {
        std::fs::rename(&old, exe)?;
        return Err(e);
    }
    Ok(())
}

/// Removes what an earlier update left behind.
pub fn clean_up() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::fs::remove_file(with_suffix(&exe, ".old"));
        let _ = std::fs::remove_file(with_suffix(&exe, ".new"));
    }
}

/// Installs the latest release if it is newer than this program. Returns its tag, or `None`
/// when already up to date. `exe` is the program's path, read before any rename.
pub async fn update(exe: PathBuf) -> Result<Option<String>, String> {
    let err = |e: reqwest::Error| e.to_string();
    let client = reqwest::Client::builder()
        .user_agent("filebrowser-gui")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(600))
        .build()
        .map_err(err)?;
    let release: Release = client
        .get(LATEST)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(err)?
        .json()
        .await
        .map_err(err)?;
    if !is_newer(&release.tag_name, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    // A release without fb.exe (installer only) is not an update for this program
    let Some(asset) = release.assets.into_iter().find(|a| a.name == ASSET) else {
        return Ok(None);
    };
    let digest = asset.digest.ok_or("release has no SHA-256 for fb.exe")?;
    let bytes = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(err)?
        .bytes()
        .await
        .map_err(err)?;
    if !matches_digest(&bytes, &digest) {
        return Err("downloaded fb.exe does not match its SHA-256".into());
    }
    replace(&exe, &bytes).map_err(|e| format!("cannot replace {}: {}", exe.display(), e))?;
    Ok(Some(release.tag_name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_later_release_is_newer() {
        assert!(is_newer("v3.4.0", "3.3.0"));
        assert!(is_newer("v3.10.0", "3.9.9"));
        assert!(!is_newer("v3.3.0", "3.3.0"));
        assert!(!is_newer("v3.2.1", "3.3.0"));
        assert!(!is_newer("v4.0.0-rc1", "3.3.0"));
        assert!(!is_newer("nightly", "3.3.0"));
    }

    #[test]
    fn checks_the_digest() {
        let abc = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(matches_digest(b"abc", abc));
        assert!(!matches_digest(b"abd", abc));
        assert!(!matches_digest(b"abc", "md5:900150983cd24fb0d6963f7d28e17f72"));
    }

    #[test]
    fn swaps_the_program_and_keeps_the_old_one_aside() {
        let dir = std::env::temp_dir().join(format!("fb-update-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("fb.exe");
        std::fs::write(&exe, b"old").unwrap();
        replace(&exe, b"new").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(with_suffix(&exe, ".old")).unwrap(), b"old");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
