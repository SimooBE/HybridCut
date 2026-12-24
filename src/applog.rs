//! HybridCut's log file, for troubleshooting: app start, failed FFmpeg commands and crashes.
//! %APPDATA%\HybridCut\logs\hybridcut.log (kept under 1 MB: the previous log moves to
//! hybridcut.old.log). "Report a Problem" (Help menu) shows the end of it.

use std::io::Write;
use std::path::PathBuf;

const MAX_LOG_BYTES: u64 = 1024 * 1024;

pub fn log_dir() -> PathBuf {
    let base = std::env::var("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    base.join("HybridCut").join("logs")
}

pub fn log_path() -> PathBuf {
    log_dir().join("hybridcut.log")
}

/// "2026-12-17 19:55:01 UTC"
fn timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil date from days since 1970-01-01.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Adds one entry to the log. Never fails (logging must not break anything).
pub fn log(message: &str) {
    let path = log_path();
    let _ = std::fs::create_dir_all(log_dir());
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{}] {}", timestamp(), message.trim_end());
    }
}

/// Call once at startup: keeps the log small, records the start and logs crashes.
pub fn init() {
    let path = log_path();
    if std::fs::metadata(&path).map(|m| m.len() > MAX_LOG_BYTES).unwrap_or(false) {
        let _ = std::fs::rename(&path, log_dir().join("hybridcut.old.log"));
    }
    log(&format!(
        "HybridCut {} started ({} {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info
            .location()
            .map(|l| format!(" at {}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown error".to_string());
        log(&format!("CRASH: {}{}", msg, place));
        default_hook(info);
    }));
}

/// The last `lines` lines of the log.
pub fn tail(lines: usize) -> String {
    let text = std::fs::read_to_string(log_path()).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    let start = all.len().saturating_sub(lines);
    all[start..].join("\n")
}

/// The system's name and version, e.g. "Microsoft Windows [Version 10.0.22631.4602]".
pub fn os_version() -> String {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Ok(out) = std::process::Command::new("cmd")
            .args(["/C", "ver"])
            .creation_flags(0x08000000)
            .output()
        {
            let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !v.is_empty() {
                return v;
            }
        }
        "Windows".to_string()
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new("uname")
            .arg("-sr")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| std::env::consts::OS.to_string())
    }
}

/// Everything a bug report needs, ready to paste into a GitHub issue.
pub fn problem_report() -> String {
    let ffmpeg = crate::media::bin_resolver::detect_binaries();
    let failed: Vec<String> = crate::media::command_log::get_all_commands()
        .into_iter()
        .filter(|c| c.status == "failed")
        .take(5)
        .map(|c| {
            let err: String = c.error.unwrap_or_default().chars().take(1500).collect();
            format!(
                "--- {} ({})\n{}\nError:\n{}",
                c.tool_name.unwrap_or(c.tool),
                c.formatted_time,
                c.command,
                err.trim()
            )
        })
        .collect();
    format!(
        "=== HybridCut problem report ===\nHybridCut: {}\nSystem: {} ({})\nFFmpeg: {}{}\n\n== Recent failed commands ==\n{}\n\n== Log (last 60 lines) ==\n{}\n",
        env!("CARGO_PKG_VERSION"),
        os_version(),
        std::env::consts::ARCH,
        if ffmpeg.has_ffmpeg { ffmpeg.version.as_str() } else { "not found" },
        if ffmpeg.has_ffprobe { "" } else { " (ffprobe not found)" },
        if failed.is_empty() { "(none this session)".to_string() } else { failed.join("\n\n") },
        tail(60)
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn timestamp_shape() {
        let t = super::timestamp();
        assert_eq!(t.len(), 23, "{}", t);
        assert!(t.starts_with("20"));
    }
}
