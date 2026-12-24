//! Update check and install.
//!
//! HybridCut reads the latest release of `UPDATE_REPO` on GitHub. If its version is newer than this
//! build, the release zip (`UPDATE_ASSET`, the file package.bat makes) is downloaded and unpacked
//! into %LOCALAPPDATA%\HybridCut\update\<version>\files. Installing waits for HybridCut to close,
//! copies those files over the program folder and starts the new version.
//!
//! Testing without GitHub: put a file named update_feed.json next to hybridcut.exe (or set the
//! environment variable HYBRIDCUT_UPDATE_FEED to a JSON file or http:// URL), shaped like GitHub's answer:
//!   { "tag_name": "v0.1.1", "body": "What's new", "html_url": "",
//!     "assets": [ { "name": "HybridCut-windows-x64.zip", "browser_download_url": "C:\\test\\HybridCut-windows-x64.zip" } ] }
//! The download URL may be a local file path too.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// GitHub repository the releases come from ("owner/name"). Set this before the first release.
pub const UPDATE_REPO: &str = "SimooBE/HybridCut";
/// Release file to download (made by package.bat), for the same kind of PC as this build.
#[cfg(not(target_arch = "aarch64"))]
pub const UPDATE_ASSET: &str = "HybridCut-windows-x64.zip";
#[cfg(target_arch = "aarch64")]
pub const UPDATE_ASSET: &str = "HybridCut-windows-arm64.zip";
/// Windows builds install updates themselves. On Linux HybridCut is installed as a package (or
/// unpacked by the user), so the update dialog opens the download page instead.
pub const CAN_INSTALL: bool = cfg!(windows);
/// This build's version (Cargo.toml).
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq)]
pub struct UpdateInfo {
    /// e.g. "0.1.1"
    pub version: String,
    /// Release notes, as written on the release.
    pub notes: String,
    pub download_url: String,
}

/// "v1.2.3" / "1.2.3-beta" -> (1, 2, 3). Missing parts count as 0.
fn parse_version(v: &str) -> (u64, u64, u64) {
    let core = v.trim().trim_start_matches(['v', 'V']);
    let core = core.split(['-', '+', ' ']).next().unwrap_or("");
    let mut parts = core.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub fn is_newer(candidate: &str, current: &str) -> bool {
    parse_version(candidate) > parse_version(current)
}

fn feed_source() -> Option<String> {
    if let Ok(v) = std::env::var("HYBRIDCUT_UPDATE_FEED") {
        if !v.trim().is_empty() {
            return Some(v.trim().to_string());
        }
    }
    // Test feed next to the exe.
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.to_path_buf())) {
        let test_feed = dir.join("update_feed.json");
        if test_feed.exists() {
            return Some(test_feed.to_string_lossy().to_string());
        }
    }
    if UPDATE_REPO.starts_with("OWNER/") {
        // Not set up yet: no update checks.
        return None;
    }
    Some(format!("https://api.github.com/repos/{}/releases/latest", UPDATE_REPO))
}

fn is_web(src: &str) -> bool {
    src.starts_with("http://") || src.starts_with("https://")
}

fn local_path(src: &str) -> PathBuf {
    PathBuf::from(src.trim_start_matches("file:///").trim_start_matches("file://"))
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(10))
        .timeout_read(std::time::Duration::from_secs(30))
        .build()
}

fn read_text(src: &str) -> Result<String, String> {
    if is_web(src) {
        let resp = agent()
            .get(src)
            .set("User-Agent", &format!("HybridCut/{}", CURRENT_VERSION))
            .set("Accept", "application/vnd.github+json")
            .call()
            .map_err(|e| match e {
                ureq::Error::Status(404, _) => "No release has been published yet.".to_string(),
                ureq::Error::Status(code, _) => format!("The update server answered {}.", code),
                ureq::Error::Transport(_) => "Couldn't reach the update server. Check your internet connection.".to_string(),
            })?;
        resp.into_string().map_err(|e| e.to_string())
    } else {
        std::fs::read_to_string(local_path(src)).map_err(|e| format!("Couldn't read {}: {}", src, e))
    }
}

/// Looks for a newer release. Ok(None): up to date (or updates not set up yet).
pub fn check_for_update() -> Result<Option<UpdateInfo>, String> {
    let Some(src) = feed_source() else {
        return Err("Update checks aren't set up in this build yet (no GitHub repository set).".to_string());
    };
    let text = read_text(&src)?;
    let json: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "The update information couldn't be read.".to_string())?;
    let tag = json["tag_name"].as_str().unwrap_or("").to_string();
    if tag.is_empty() || !is_newer(&tag, CURRENT_VERSION) {
        return Ok(None);
    }
    let notes = json["body"].as_str().unwrap_or("").trim().to_string();
    let version = tag.trim_start_matches(['v', 'V']).to_string();
    if !CAN_INSTALL {
        let page = json["html_url"].as_str().filter(|u| u.starts_with("https://")).map(str::to_string);
        return Ok(Some(UpdateInfo {
            version,
            notes,
            download_url: page.unwrap_or_else(|| format!("https://github.com/{}/releases/latest", UPDATE_REPO)),
        }));
    }
    let assets = json["assets"].as_array().cloned().unwrap_or_default();
    let pick = assets
        .iter()
        .find(|a| a["name"].as_str() == Some(UPDATE_ASSET))
        .or_else(|| {
            assets
                .iter()
                .find(|a| a["name"].as_str().map(|n| n.to_ascii_lowercase().ends_with(".zip")).unwrap_or(false))
        });
    let Some(asset) = pick else {
        return Err(format!("Version {} has no {} to download.", version, UPDATE_ASSET));
    };
    Ok(Some(UpdateInfo {
        version,
        notes,
        download_url: asset["browser_download_url"].as_str().unwrap_or("").to_string(),
    }))
}

/// %LOCALAPPDATA%\HybridCut\update
fn update_root() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("HybridCut").join("update")
}

fn find_exe_dir(dir: &Path) -> Option<PathBuf> {
    if dir.join("hybridcut.exe").exists() {
        return Some(dir.to_path_buf());
    }
    // The zip may hold one top folder.
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.is_dir() && p.join("hybridcut.exe").exists() {
            return Some(p);
        }
    }
    None
}

/// Unpacks the zip; `progress` gets 0.0 to 1.0 by unpacked bytes.
fn unzip(zip_path: &Path, dest: &Path, progress: &dyn Fn(f64)) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|_| "The downloaded update is damaged.".to_string())?;
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index_raw(i) {
            total += entry.size();
        }
    }
    let mut done: u64 = 0;
    let mut buf = vec![0u8; 256 * 1024];
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        // enclosed_name refuses paths that would leave `dest` ("../").
        let Some(rel) = entry.enclosed_name() else { continue };
        let out = dest.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut f = std::fs::File::create(&out).map_err(|e| e.to_string())?;
            loop {
                let n = entry.read(&mut buf).map_err(|_| "The downloaded update is damaged.".to_string())?;
                if n == 0 {
                    break;
                }
                f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                done += n as u64;
                if total > 0 {
                    progress((done as f64 / total as f64).min(1.0));
                }
            }
        }
    }
    Ok(())
}

/// Downloads and unpacks the update. `progress` gets 0.0 to 1.0. Returns the folder holding the new
/// hybridcut.exe. Nothing in the program folder changes here.
pub fn download_update(info: &UpdateInfo, progress: &dyn Fn(f64)) -> Result<PathBuf, String> {
    let dir = update_root().join(&info.version);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let zip_path = dir.join("update.zip");

    // Download: 0 to 85%, unpacking: 85 to 100%.
    let (mut reader, total): (Box<dyn Read>, u64) = if is_web(&info.download_url) {
        let resp = agent()
            .get(&info.download_url)
            .set("User-Agent", &format!("HybridCut/{}", CURRENT_VERSION))
            .call()
            .map_err(|_| "The download failed. Check your internet connection.".to_string())?;
        let total: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
        (Box::new(resp.into_reader()), total)
    } else {
        let file = std::fs::File::open(local_path(&info.download_url))
            .map_err(|e| format!("Couldn't read {}: {}", info.download_url, e))?;
        let total = file.metadata().map(|m| m.len()).unwrap_or(0);
        (Box::new(file), total)
    };
    {
        let mut out = std::fs::File::create(&zip_path).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut done: u64 = 0;
        loop {
            let n = reader.read(&mut buf).map_err(|_| "The download was interrupted.".to_string())?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            done += n as u64;
            if total > 0 {
                progress((done as f64 / total as f64).min(1.0) * 0.85);
            }
        }
        if total > 0 && done < total {
            return Err("The download was interrupted.".to_string());
        }
    }

    let files = dir.join("files");
    unzip(&zip_path, &files, &|p| progress(0.85 + p * 0.15))?;
    let _ = std::fs::remove_file(&zip_path);
    let exe_dir = find_exe_dir(&files).ok_or_else(|| "The update doesn't contain hybridcut.exe.".to_string())?;
    // Marks the download as complete (an interrupted one is never installed).
    std::fs::write(dir.join("ready"), exe_dir.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    progress(1.0);
    Ok(exe_dir)
}

/// A downloaded update newer than this build, ready to install: (version, folder).
pub fn pending_update() -> Option<(String, PathBuf)> {
    let mut best: Option<(String, PathBuf)> = None;
    for entry in std::fs::read_dir(update_root()).ok()?.flatten() {
        let version = entry.file_name().to_string_lossy().to_string();
        if !is_newer(&version, CURRENT_VERSION) {
            continue;
        }
        let Ok(dir) = std::fs::read_to_string(entry.path().join("ready")) else { continue };
        let dir = PathBuf::from(dir.trim());
        if !dir.join("hybridcut.exe").exists() {
            continue;
        }
        if best.as_ref().map(|(v, _)| is_newer(&version, v)).unwrap_or(true) {
            best = Some((version, dir));
        }
    }
    best
}

/// Removes downloaded updates that are not newer than this build (already installed ones).
pub fn clean_old_updates() {
    if let Ok(entries) = std::fs::read_dir(update_root()) {
        for entry in entries.flatten() {
            let version = entry.file_name().to_string_lossy().to_string();
            if !is_newer(&version, CURRENT_VERSION) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}

/// Installs the downloaded update `version` (folder `files_dir`) and restarts: a small script waits
/// for this process to end, copies the files over the program folder, removes the download and
/// starts hybridcut.exe. This process exits. If copying fails (e.g. a folder Windows won't let
/// HybridCut write to), the old version starts again and the download is gone, so it never loops.
pub fn install_and_restart(version: &str, files_dir: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let install_dir = exe.parent().ok_or_else(|| "Couldn't find the program folder.".to_string())?;
    let exe_name = exe.file_name().and_then(|n| n.to_str()).unwrap_or("hybridcut.exe");
    let pid = std::process::id();
    // Pass on the files HybridCut was opened with (e.g. a double-clicked project).
    let args: String = std::env::args()
        .skip(1)
        .map(|a| format!(" \"{}\"", a.replace('"', "")))
        .collect();
    let script = std::env::temp_dir().join(format!("hybridcut_update_{}.cmd", pid));
    let body = format!(
        "@echo off\r\n\
         chcp 65001 >nul\r\n\
         :wait\r\n\
         tasklist /FI \"PID eq {pid}\" 2>nul | find \"{pid}\" >nul && (ping -n 2 127.0.0.1 >nul & goto wait)\r\n\
         robocopy \"{src}\" \"{dst}\" /E /R:5 /W:1 /NFL /NDL /NJH /NJS /NP >nul\r\n\
         rmdir /s /q \"{ver_dir}\"\r\n\
         start \"\" \"{dst}\\{exe}\"{args}\r\n\
         del \"%~f0\"\r\n",
        pid = pid,
        src = files_dir.display(),
        dst = install_dir.display(),
        ver_dir = update_root().join(version).display(),
        exe = exe_name,
        args = args.replace('%', "%%"),
    );
    std::fs::write(&script, body).map_err(|e| e.to_string())?;

    let mut cmd = std::process::Command::new("cmd");
    cmd.arg("/C").arg(&script);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP: no window, keeps running after HybridCut exits.
        cmd.creation_flags(0x0800_0000 | 0x0000_0200);
    }
    cmd.spawn().map_err(|e| format!("Couldn't start the installer: {}", e))?;
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare() {
        assert!(is_newer("v0.1.1", "0.1.0"));
        assert!(is_newer("0.2.0", "0.1.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
        assert!(is_newer("v0.1.10", "0.1.9"));
    }
}
