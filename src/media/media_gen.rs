use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThumbnailItem {
    pub time: f64,
    pub data_url: String,
}

/// Extracts a single thumbnail at `time` (seconds) from `file_path`.
/// Returns `Option<ThumbnailItem>` containing the time and base64 data URL.
pub fn extract_single_thumbnail(file_path: &str, time: f64) -> Option<ThumbnailItem> {
    if file_path.is_empty() || !std::path::Path::new(file_path).exists() {
        return None;
    }
    let ffmpeg_bin = super::bin_resolver::resolve_binary("ffmpeg");
    let safe_time = time.max(0.0);
    let thumb_vf = format!("scale=140:-1{}", super::video_colors::video_colors(file_path).still_options());

    // Primary strategy: Fast seek + output directly to memory stdout pipe
    let mut cmd = std::process::Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd.arg("-hide_banner").arg("-v").arg("error");
    if safe_time >= 0.1 {
        cmd.arg("-ss").arg(format!("{:.3}", safe_time));
    }
    cmd.arg("-i").arg(file_path)
        .arg("-vf").arg(&thumb_vf)
        .arg("-vframes").arg("1")
        .arg("-q:v").arg("4")
        .arg("-f").arg("image2")
        .arg("pipe:1");
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::null());

    if let Ok(output) = cmd.output() {
        if output.status.success() && !output.stdout.is_empty() {
            let b64 = super::cutter::to_base64(&output.stdout);
            return Some(ThumbnailItem {
                time: safe_time,
                data_url: format!("data:image/jpeg;base64,{}", b64),
            });
        }
    }

    // Fallback strategy: Capture to temporary file if piping fails
    let temp_file = std::env::temp_dir().join(format!(
        "hybridcut_thumb_{}_{}_{}.jpg",
        std::process::id(),
        (safe_time * 1000.0) as u64,
        fastrand::u32(..)
    ));
    let temp_str = temp_file.to_string_lossy().to_string();

    let mut cmd2 = std::process::Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd2.creation_flags(0x08000000);
    }
    cmd2.arg("-hide_banner").arg("-v").arg("error");
    if safe_time >= 0.1 {
        cmd2.arg("-ss").arg(format!("{:.3}", safe_time));
    }
    cmd2.arg("-i").arg(file_path)
        .arg("-vf").arg(&thumb_vf)
        .arg("-vframes").arg("1")
        .arg("-q:v").arg("4")
        .arg("-y")
        .arg(&temp_str);
    cmd2.stdout(std::process::Stdio::null());
    cmd2.stderr(std::process::Stdio::null());

    if let Ok(status) = cmd2.status() {
        if status.success() && temp_file.exists() {
            if let Ok(bytes) = std::fs::read(&temp_file) {
                let _ = std::fs::remove_file(&temp_file);
                let b64 = super::cutter::to_base64(&bytes);
                return Some(ThumbnailItem {
                    time: safe_time,
                    data_url: format!("data:image/jpeg;base64,{}", b64),
                });
            }
            let _ = std::fs::remove_file(&temp_file);
        }
    }

    None
}

/// Generates `count` evenly-spaced thumbnails across `duration` for the timeline filmstrip.
/// Thumbnails are extracted concurrently in batches of 5.
pub async fn generate_thumbnails(file_path: &str, duration: f64, count: usize) -> Vec<ThumbnailItem> {
    if duration <= 0.0 || count == 0 || file_path.is_empty() {
        return Vec::new();
    }

    let step = duration / (count as f64);
    let mut target_times = Vec::with_capacity(count);
    for i in 0..count {
        let t = (duration - 0.05).min(i as f64 * step + step / 2.0).max(0.0);
        target_times.push(t);
    }

    let mut thumbnails = Vec::with_capacity(count);
    let batch_size = 5;

    for chunk in target_times.chunks(batch_size) {
        let times: Vec<f64> = chunk.to_vec();
        let path = file_path.to_string();

        let mut handles = Vec::new();
        for t in times {
            let p = path.clone();
            handles.push(tokio::task::spawn_blocking(move || {
                extract_single_thumbnail(&p, t)
            }));
        }

        for h in handles {
            if let Ok(Some(item)) = h.await {
                thumbnails.push(item);
            }
        }
    }

    thumbnails.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
    thumbnails
}

/// Extracts an audio waveform PNG from `file_path` for `audio_track` (0-based audio stream index)
/// as a base64 data URL.
pub fn extract_waveform_blocking(file_path: &str, audio_track: usize) -> Option<String> {
    if file_path.is_empty() || !std::path::Path::new(file_path).exists() {
        return None;
    }
    let ffmpeg_bin = super::bin_resolver::resolve_binary("ffmpeg");
    let filter_graph = format!(
        "[0:a:{}]aresample=8000,aformat=channel_layouts=mono,showwavespic=s=1200x160:colors=#3448d8|#27d9d2:scale=lin:draw=full:filter=peak",
        audio_track
    );

    // Primary strategy: generate waveform and pipe PNG bytes directly to stdout
    let mut cmd = std::process::Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd.arg("-hide_banner").arg("-v").arg("error")
        .arg("-i").arg(file_path)
        .arg("-filter_complex")
        .arg(&filter_graph)
        .arg("-frames:v").arg("1")
        .arg("-c:v").arg("png")
        .arg("-f").arg("image2")
        .arg("pipe:1");
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::null());

    if let Ok(output) = cmd.output() {
        if output.status.success() && !output.stdout.is_empty() {
            let b64 = super::cutter::to_base64(&output.stdout);
            return Some(format!("data:image/png;base64,{}", b64));
        }
    }

    // Fallback strategy: write to temporary PNG file if stdout piping fails
    let temp_file = std::env::temp_dir().join(format!(
        "hybridcut_wave_{}_{}.png",
        std::process::id(),
        fastrand::u32(..)
    ));
    let temp_str = temp_file.to_string_lossy().to_string();

    let mut cmd2 = std::process::Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd2.creation_flags(0x08000000);
    }
    cmd2.arg("-hide_banner").arg("-v").arg("error")
        .arg("-i").arg(file_path)
        .arg("-filter_complex")
        .arg(&filter_graph)
        .arg("-frames:v").arg("1")
        .arg("-y")
        .arg(&temp_str);
    cmd2.stdout(std::process::Stdio::null());
    cmd2.stderr(std::process::Stdio::null());

    if let Ok(status) = cmd2.status() {
        if status.success() && temp_file.exists() {
            if let Ok(bytes) = std::fs::read(&temp_file) {
                let _ = std::fs::remove_file(&temp_file);
                let b64 = super::cutter::to_base64(&bytes);
                return Some(format!("data:image/png;base64,{}", b64));
            }
            let _ = std::fs::remove_file(&temp_file);
        }
    }

    None
}

/// Asynchronously generates an audio waveform PNG for the given file and 0-based audio track.
pub async fn generate_waveform(file_path: &str, audio_track: usize) -> Option<String> {
    if file_path.is_empty() || !std::path::Path::new(file_path).exists() {
        return None;
    }
    let p = file_path.to_string();
    tokio::task::spawn_blocking(move || extract_waveform_blocking(&p, audio_track))
        .await
        .unwrap_or(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_generate_waveform_empty_or_invalid() {
        let empty = generate_waveform("", 0).await;
        assert!(empty.is_none());

        let invalid = generate_waveform("non_existent_file_xyz.mp4", 0).await;
        assert!(invalid.is_none());
    }

    #[tokio::test]
    async fn test_generate_thumbnails_empty_or_invalid() {
        let empty = generate_thumbnails("", 0.0, 20).await;
        assert!(empty.is_empty());

        let invalid = generate_thumbnails("non_existent_file_xyz.mp4", 10.0, 20).await;
        assert!(invalid.is_empty());
    }

    #[test]
    fn test_target_times_spacing() {
        let duration = 100.0;
        let count = 20;
        let step = duration / (count as f64);
        let mut times = Vec::new();
        for i in 0..count {
            times.push((duration - 0.05).min(i as f64 * step + step / 2.0).max(0.0));
        }

        assert_eq!(times.len(), 20);
        assert!(times[0] >= 0.0 && times[0] < 5.0);
        assert!(times[19] <= 100.0);
        for i in 0..19 {
            assert!(times[i] < times[i + 1]);
        }
    }
}
