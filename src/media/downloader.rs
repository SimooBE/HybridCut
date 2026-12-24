use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::AsyncReadExt;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DownloadProgress {
    pub progress: f64,
    pub current_time: f64,
    pub total_duration: f64,
    pub speed: String,
    pub file_size: u64,
    pub status_text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DownloadResult {
    pub output_path: String,
    pub file_size: u64,
    pub duration: f64,
}

static ACTIVE_CHILD_PID: std::sync::Mutex<Option<u32>> = std::sync::Mutex::new(None);
static WAS_CANCELLED: AtomicBool = AtomicBool::new(false);

/// Cancels any currently executing stream download by forcefully terminating the FFmpeg process.
pub fn cancel_current_download() {
    WAS_CANCELLED.store(true, Ordering::SeqCst);
    if let Ok(mut lock) = ACTIVE_CHILD_PID.lock() {
        if let Some(pid) = lock.take() {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let mut cmd = std::process::Command::new("taskkill");
                cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
                let _ = cmd.args(["/F", "/T", "/PID", &pid.to_string()]).output();
            }
            #[cfg(not(windows))]
            {
                let _ = std::process::Command::new("kill")
                    .args(["-9", &pid.to_string()])
                    .output();
            }
        }
    }
}

/// Cleans raw stream/manifest URL into a user-friendly video title.
pub fn clean_stream_title(raw_url: &str) -> String {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return "Video".to_string();
    }

    let path_str = if let Some(idx) = trimmed.find("://") {
        let after_scheme = &trimmed[idx + 3..];
        if let Some(slash_idx) = after_scheme.find('/') {
            &after_scheme[slash_idx..]
        } else {
            ""
        }
    } else {
        trimmed
    };

    let clean_path = path_str.split('?').next().unwrap_or(path_str);
    let clean_path = clean_path.split('#').next().unwrap_or(clean_path);

    let segments: Vec<&str> = clean_path
        .split('/')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();

    let generic_names = [
        "master", "index", "playlist", "manifest", "video", "stream",
        "chunklist", "urlset", "prog_index", "live", "hls", "dash",
    ];

    let mut candidate = String::new();
    for seg in segments.iter().rev() {
        let mut s = seg.to_string();
        for ext in &[".m3u8", ".mp4", ".mkv", ".mov", ".webm", ".ts", ".m4v", ".urlset", ".ism"] {
            if s.to_lowercase().ends_with(ext) {
                s.truncate(s.len() - ext.len());
            }
        }
        if let Some(dash_idx) = s.find("-,") {
            s.truncate(dash_idx);
        }
        let lower = s.to_lowercase();
        if !lower.is_empty() && !generic_names.contains(&lower.as_str()) && lower != "." {
            candidate = s;
            break;
        }
    }

    let host = if let Some(idx) = trimmed.find("://") {
        let after_scheme = &trimmed[idx + 3..];
        let end_host = after_scheme
            .find(|c: char| c == '/' || c == ':' || c == '?' || c == '#')
            .unwrap_or(after_scheme.len());
        &after_scheme[..end_host]
    } else {
        ""
    };

    if candidate.is_empty() || generic_names.contains(&candidate.to_lowercase().as_str()) {
        if !host.is_empty() {
            candidate = host.to_string();
        } else if !segments.is_empty() {
            candidate = segments[0].to_string();
            for ext in &[".m3u8", ".mp4", ".mkv", ".mov", ".webm", ".ts", ".m4v"] {
                if candidate.to_lowercase().ends_with(ext) {
                    candidate.truncate(candidate.len() - ext.len());
                }
            }
        }
    }

    let mut sanitized: String = candidate
        .chars()
        .map(|c| if "<>:\"/\\|?*,;".contains(c) { ' ' } else { c })
        .collect();

    while sanitized.contains("  ") {
        sanitized = sanitized.replace("  ", " ");
    }
    let sanitized = sanitized.trim();

    if sanitized.is_empty() || sanitized.eq_ignore_ascii_case("urlset") {
        "Video".to_string()
    } else {
        sanitized.to_string()
    }
}

/// Parses "Duration: HH:MM:SS.ss" from FFmpeg output
pub fn parse_duration_from_text(text: &str) -> Option<f64> {
    let marker = "Duration:";
    let idx = text.find(marker)?;
    let slice = &text[idx + marker.len()..];
    let trimmed = slice.trim_start();
    let parts: Vec<&str> = trimmed.split(|c: char| c.is_whitespace() || c == ',').collect();
    let time_token = parts.first()?;
    parse_hms(time_token)
}

/// Parses "time=HH:MM:SS.ss" from FFmpeg output
pub fn parse_time_from_text(text: &str) -> Option<f64> {
    let marker = "time=";
    let idx = text.rfind(marker)?;
    let slice = &text[idx + marker.len()..];
    let trimmed = slice.trim_start();
    let parts: Vec<&str> = trimmed.split(|c: char| c.is_whitespace() || c == ',').collect();
    let time_token = parts.first()?;
    parse_hms(time_token)
}

/// Parses "speed=XX.Xx" from FFmpeg output
pub fn parse_speed_from_text(text: &str) -> Option<String> {
    let marker = "speed=";
    let idx = text.rfind(marker)?;
    let slice = &text[idx + marker.len()..];
    let trimmed = slice.trim_start();
    let token = trimmed.split_whitespace().next()?;
    Some(token.to_string())
}

/// Parses "size=   1234KiB" or "size= 2048kB" from FFmpeg output into bytes
pub fn parse_size_from_text(text: &str) -> Option<u64> {
    let marker = "size=";
    let idx = text.rfind(marker)?;
    let slice = &text[idx + marker.len()..];
    let trimmed = slice.trim_start();
    let token = trimmed.split_whitespace().next()?.to_lowercase();

    if token == "n/a" {
        return None;
    }

    if let Some(num) = token.strip_suffix("gib").or_else(|| token.strip_suffix("gb")) {
        let val: f64 = num.trim().parse().ok()?;
        Some((val * 1024.0 * 1024.0 * 1024.0) as u64)
    } else if let Some(num) = token.strip_suffix("mib").or_else(|| token.strip_suffix("mb")) {
        let val: f64 = num.trim().parse().ok()?;
        Some((val * 1024.0 * 1024.0) as u64)
    } else if let Some(num) = token.strip_suffix("kib").or_else(|| token.strip_suffix("kb")) {
        let val: f64 = num.trim().parse().ok()?;
        Some((val * 1024.0) as u64)
    } else if let Some(num) = token.strip_suffix('b') {
        let val: f64 = num.trim().parse().ok()?;
        Some(val as u64)
    } else {
        token.trim().parse::<u64>().ok()
    }
}

fn parse_hms(token: &str) -> Option<f64> {
    let segments: Vec<&str> = token.split(':').collect();
    if segments.len() == 3 {
        let h: f64 = segments[0].parse().ok()?;
        let m: f64 = segments[1].parse().ok()?;
        let s: f64 = segments[2].parse().ok()?;
        Some(h * 3600.0 + m * 60.0 + s)
    } else {
        None
    }
}

/// Translates FFmpeg stderr messages into user-friendly error explanations
pub fn categorize_ffmpeg_error(stderr: &str, exit_code: Option<i32>) -> String {
    let lower = stderr.to_lowercase();
    if lower.contains("403 forbidden") || lower.contains("server returned 403") {
        "Access Forbidden (403): The stream server refused access. The stream may be geo-restricted, token-expired, or protected.".to_string()
    } else if lower.contains("404 not found") || lower.contains("server returned 404") {
        "Stream Not Found (404): The playlist or media segments no longer exist on the server.".to_string()
    } else if lower.contains("crypto") || lower.contains("key decryption") || lower.contains("drm") {
        "Encrypted / DRM Stream: This stream uses DRM protection or private encryption keys that cannot be downloaded directly.".to_string()
    } else if lower.contains("connection refused") || lower.contains("timed out") || lower.contains("getaddrinfo failed") {
        "Network Error: Failed to connect to stream server. Please verify your internet connection and stream URL.".to_string()
    } else if lower.contains("invalid data found") || lower.contains("could not find codec parameters") {
        "Invalid Stream Data: The playlist contains unsupported codecs or corrupted video segments.".to_string()
    } else {
        let code_str = exit_code.map(|c| c.to_string()).unwrap_or_else(|| "unknown".to_string());
        let tail = if stderr.len() > 500 { &stderr[stderr.len() - 500..] } else { stderr };
        format!("Download failed (exit code {}):\n{}", code_str, tail.trim())
    }
}

/// Downloads a video or HLS/DASH stream to `output_path` using FFmpeg with live progress tracking.
pub async fn download_stream<F>(
    target_url: &str,
    output_path: &str,
    mut on_progress: F,
) -> Result<DownloadResult, String>
where
    F: FnMut(DownloadProgress) + Send + 'static,
{
    WAS_CANCELLED.store(false, Ordering::SeqCst);
    let ffmpeg_bin = super::bin_resolver::resolve_binary("ffmpeg");

    let out_dir = Path::new(output_path).parent();
    if let Some(dir) = out_dir {
        let _ = std::fs::create_dir_all(dir);
    }

    let mut cmd = tokio::process::Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }

    let args = [
        "-hide_banner".to_string(),
        "-loglevel".to_string(), "info".to_string(),
        "-stats".to_string(),
        "-stats_period".to_string(), "0.05".to_string(),
        "-y".to_string(),
        "-user_agent".to_string(),
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36".to_string(),
        "-i".to_string(), target_url.to_string(),
        "-map".to_string(), "0:v?".to_string(),
        "-map".to_string(), "0:a?".to_string(),
        "-map".to_string(), "0:s?".to_string(),
        "-dn".to_string(),
        "-c".to_string(), "copy".to_string(),
        "-avoid_negative_ts".to_string(), "make_zero".to_string(),
        "-fflags".to_string(), "+genpts+discardcorrupt".to_string(),
        output_path.to_string(),
    ];

    let tracked_id = super::command_log::start_command(
        "HLS Stream Download (Lossless Copy)",
        &ffmpeg_bin.to_string_lossy(),
        &args,
        Some(output_path.to_string()),
    );

    cmd.args(&args);
    cmd.stdout(std::process::Stdio::null());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| {
        let err = format!("Failed to spawn ffmpeg: {}", e);
        super::command_log::fail_command(&tracked_id, &err, None);
        err
    })?;

    if let Some(id) = child.id() {
        if let Ok(mut lock) = ACTIVE_CHILD_PID.lock() {
            *lock = Some(id);
        }
    }

    on_progress(DownloadProgress {
        progress: 0.0,
        current_time: 0.0,
        total_duration: 0.0,
        speed: String::new(),
        file_size: 0,
        status_text: "Downloading".to_string(),
    });

    let stderr = child.stderr.take().ok_or_else(|| {
        super::command_log::fail_command(&tracked_id, "Failed to capture stderr", None);
        "Failed to capture stderr".to_string()
    })?;

    let mut reader = tokio::io::BufReader::new(stderr);
    let mut accum = String::new();
    let mut stderr_full = String::new();
    let mut detected_duration = 0.0f64;
    let mut last_progress_pct = 0.0f64;

    let mut byte_buf = [0u8; 2048];
    while let Ok(n) = reader.read(&mut byte_buf).await {
        if n == 0 {
            break;
        }
        let chunk = String::from_utf8_lossy(&byte_buf[..n]);
        if stderr_full.len() < 10000 {
            stderr_full.push_str(&chunk);
        }
        accum.push_str(&chunk);

        if detected_duration <= 0.0 {
            if let Some(dur) = parse_duration_from_text(&accum) {
                detected_duration = dur;
            }
        }

        if let Some(cur_time) = parse_time_from_text(&accum) {
            let speed = parse_speed_from_text(&accum).unwrap_or_default();
            let parsed_size = parse_size_from_text(&accum).unwrap_or(0);
            let disk_size = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
            let size_bytes = parsed_size.max(disk_size);

            let pct = if detected_duration > 0.0 {
                ((cur_time / detected_duration) * 100.0).clamp(0.0, 99.5)
            } else {
                (last_progress_pct + 0.5).min(95.0)
            };
            last_progress_pct = pct;

            on_progress(DownloadProgress {
                progress: pct,
                current_time: cur_time,
                total_duration: detected_duration,
                speed,
                file_size: size_bytes,
                status_text: "Downloading".to_string(),
            });
        }

        if accum.len() > 2000 {
            let keep_from = accum.len() - 500;
            accum = accum[keep_from..].to_string();
        }
    }

    let status = child.wait().await;
    if let Ok(mut lock) = ACTIVE_CHILD_PID.lock() {
        *lock = None;
    }

    if WAS_CANCELLED.load(Ordering::SeqCst) {
        let _ = std::fs::remove_file(output_path);
        super::command_log::fail_command(&tracked_id, "Download cancelled by user", None);
        return Err("Download cancelled by user".to_string());
    }

    match status {
        Ok(s) if s.success() => {
            let file_size = std::fs::metadata(output_path).map(|m| m.len()).unwrap_or(0);
            super::command_log::complete_command(
                &tracked_id,
                Some(format!("Downloaded to {}", output_path)),
            );
            on_progress(DownloadProgress {
                progress: 100.0,
                current_time: detected_duration,
                total_duration: detected_duration,
                speed: "1.0x".to_string(),
                file_size,
                status_text: "Completed".to_string(),
            });
            Ok(DownloadResult {
                output_path: output_path.to_string(),
                file_size,
                duration: detected_duration,
            })
        }
        Ok(s) => {
            let err_msg = categorize_ffmpeg_error(&stderr_full, s.code());
            super::command_log::fail_command(&tracked_id, &err_msg, None);
            let _ = std::fs::remove_file(output_path);
            Err(err_msg)
        }
        Err(e) => {
            let err_msg = format!("FFmpeg execution failed: {}", e);
            super::command_log::fail_command(&tracked_id, &err_msg, None);
            let _ = std::fs::remove_file(output_path);
            Err(err_msg)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clean_stream_title() {
        assert_eq!(
            clean_stream_title("https://commondatastorage.googleapis.com/gtv-videos-bucket/sample/BigBuckBunny.mp4"),
            "BigBuckBunny"
        );
        assert_eq!(
            clean_stream_title("https://cdn.site.com/hls/my-cool-video/master.m3u8"),
            "my-cool-video"
        );
        assert_eq!(
            clean_stream_title("https://server.com/content/movie_1080p.urlset/playlist.m3u8"),
            "movie_1080p"
        );
        assert_eq!(
            clean_stream_title("https://example.com/playlist.m3u8"),
            "example.com"
        );
    }

    #[test]
    fn test_parse_stats() {
        let sample = "Duration: 00:02:15.50, start: 0.000000, bitrate: 1200 kb/s\nframe=  120 fps=0.0 q=-1.0 size=    2048kB time=00:00:10.50 bitrate=1595.6kbits/s speed=10.2x";
        let dur = parse_duration_from_text(sample).expect("Duration should be parsed");
        assert!((dur - 135.5).abs() < 0.01);

        let cur = parse_time_from_text(sample).expect("Time should be parsed");
        assert!((cur - 10.5).abs() < 0.01);

        let speed = parse_speed_from_text(sample).expect("Speed should be parsed");
        assert_eq!(speed, "10.2x");

        let size = parse_size_from_text(sample).expect("Size should be parsed");
        assert_eq!(size, 2048 * 1024);

        // Modern FFmpeg KiB output
        let sample_kib = "frame=  150 fps=0.0 q=-1.0 size=     560KiB time=00:00:06.00 bitrate= 765.0kbits/s speed=61.6x";
        assert_eq!(parse_size_from_text(sample_kib), Some(560 * 1024));

        // FFmpeg final Lsize and MiB output
        let sample_lsize = "frame= 3267 fps=0.0 q=-1.0 Lsize=   45.5MiB time=00:02:11.00 bitrate=2831.0kbits/s speed=6.6x";
        assert_eq!(parse_size_from_text(sample_lsize), Some((45.5 * 1024.0 * 1024.0) as u64));

        // N/A output returns None
        let sample_na = "frame=   10 fps=0.0 q=-1.0 size=       N/A time=00:00:01.00 bitrate=N/A speed=1.0x";
        assert_eq!(parse_size_from_text(sample_na), None);
    }

    #[test]
    fn test_categorize_error() {
        assert!(categorize_ffmpeg_error("Server returned 403 Forbidden", Some(1)).contains("403"));
        assert!(categorize_ffmpeg_error("Server returned 404 Not Found", Some(1)).contains("404"));
        assert!(categorize_ffmpeg_error("Connection refused by peer", Some(1)).contains("Network Error"));
    }
}
