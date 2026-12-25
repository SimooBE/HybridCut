use std::path::{Path, PathBuf};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrameSnapshotOptions {
    pub video_path: String,
    pub time_sec: f64,
    pub format: Option<String>,
    pub output_path: Option<String>,
    pub copy_to_clipboard: Option<bool>,
    /// JPEG quality in percent (50-100). Ignored for PNG.
    #[serde(default)]
    pub jpeg_quality: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FrameSnapshotResult {
    pub output_path: String,
    pub file_name: String,
    pub file_size: u64,
    pub width: u32,
    pub height: u32,
    pub copied_to_clipboard: bool,
    pub preview_data_url: Option<String>,
}

/// Captures a single high-resolution/lossless frame at specified timestamp and saves it beside the video file.
pub fn capture_frame(options: FrameSnapshotOptions) -> Result<FrameSnapshotResult, String> {
    if options.video_path.is_empty() || !Path::new(&options.video_path).exists() {
        return Err(format!("Video file does not exist: {}", options.video_path));
    }

    let p = Path::new(&options.video_path);
    let user_dir = crate::media::cutter::user_dir_for(&options.video_path);
    let video_dir = user_dir.as_path();
    let video_base = p.file_stem().and_then(|s| s.to_str()).unwrap_or("snapshot");
    let ext = match options.format.as_deref().unwrap_or("png") {
        "jpg" | "jpeg" => ".jpg",
        "webp" => ".webp",
        _ => ".png",
    };

    let output_path = match options.output_path {
        Some(custom) => PathBuf::from(custom),
        None => {
            let base_name = format!("{}_frame_{:.3}", video_base, options.time_sec).replace('.', "_");
            let mut target = video_dir.join(format!("{}{}", base_name, ext));
            let mut counter = 1;
            while target.exists() {
                target = video_dir.join(format!("{}_({}){}", base_name, counter, ext));
                counter += 1;
            }
            target
        }
    };

    let colors = crate::media::video_colors::video_colors(&options.video_path);
    let mut frame_vf = format!(
        "scale='if(gt(sar,0),if(gt(abs(sar-1),0.001),max(2,round(iw*sar/2)*2),iw),iw)':ih{},setsar=1",
        colors.still_options()
    );
    // PNG stores the video's brightness curve too. Players show video like any other picture on
    // screen (sRGB), so label it that way or some viewers shift the colors.
    frame_vf.push_str(",setparams=color_trc=iec61966-2-1");
    if colors.hdr.is_some() {
        frame_vf.push_str(":color_primaries=bt709");
    }

    let ffmpeg_bin = crate::media::bin_resolver::resolve_binary("ffmpeg");
    let mut args = vec!["-y".to_string(), "-hide_banner".to_string()];
    // The frame on screen, not the next one.
    let (seek, seek_vf) = crate::media::frame_time::seek_to_shown_frame(&options.video_path, options.time_sec);
    frame_vf.insert_str(0, &seek_vf);
    args.extend(seek);
    args.extend(vec![
        "-i".to_string(),
        options.video_path.clone(),
        "-vf".to_string(),
        frame_vf,
        "-vframes".to_string(),
        "1".to_string(),
        "-q:v".to_string(),
        // ffmpeg's JPEG scale: 2 = best, 31 = worst. 100% -> 2, 95% -> 3, 50% -> 16.
        {
            let pct = options.jpeg_quality.unwrap_or(95).clamp(50, 100);
            (2 + ((100 - pct) * 29 + 50) / 100).to_string()
        },
        output_path.to_string_lossy().to_string(),
    ]);

    let tool_name = format!("Frame Snapshot ({:.2}s)", options.time_sec);
    let out_str = output_path.to_string_lossy().to_string();
    let tracked_id = crate::media::command_log::start_command(
        &tool_name,
        &ffmpeg_bin.to_string_lossy(),
        &args,
        Some(out_str.clone()),
    );

    let mut cmd = std::process::Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }

    let output = match cmd.args(&args).output() {
        Ok(out) => out,
        Err(e) => {
            let err_text = format!("Failed to run FFmpeg snapshot: {}", e);
            crate::media::command_log::fail_command(&tracked_id, &err_text, None);
            return Err(err_text);
        }
    };

    if !output.status.success() || !output_path.exists() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let cleaned = crate::media::cutter::clean_ffmpeg_error(&stderr);
        let err_text = format!(
            "Frame capture failed with exit code {:?}:\n{}",
            output.status.code(),
            if cleaned.len() > 600 {
                &cleaned[cleaned.len() - 600..]
            } else {
                &cleaned
            }
        );
        crate::media::command_log::fail_command(&tracked_id, &err_text, None);
        return Err(err_text);
    }

    crate::media::command_log::complete_command(
        &tracked_id,
        Some(format!("Captured frame to {}", out_str)),
    );

    let file_size = std::fs::metadata(&output_path).map(|m| m.len()).unwrap_or(0);
    let file_name = output_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("snapshot.png")
        .to_string();

    let mut preview_data_url = None;
    if let Ok(bytes) = std::fs::read(&output_path) {
        let b64 = crate::media::cutter::to_base64(&bytes);
        let mime = if ext == ".jpg" {
            "image/jpeg"
        } else if ext == ".webp" {
            "image/webp"
        } else {
            "image/png"
        };
        preview_data_url = Some(format!("data:{};base64,{}", mime, b64));
    }

    let mut copied_to_clipboard = false;
    if options.copy_to_clipboard.unwrap_or(true) {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(&out_str);
            copied_to_clipboard = true;
        }
    }

    Ok(FrameSnapshotResult {
        output_path: out_str,
        file_name,
        file_size,
        width: 0,
        height: 0,
        copied_to_clipboard,
        preview_data_url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_capture_frame_nonexistent_file() {
        let opts = FrameSnapshotOptions {
            video_path: "nonexistent_video_path_xyz123.mp4".to_string(),
            time_sec: 2.5,
            format: Some("png".to_string()),
            output_path: None,
            copy_to_clipboard: Some(false),
            jpeg_quality: None,
        };
        let res = capture_frame(opts);
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("Video file does not exist"));
    }

    #[test]
    fn test_frame_snapshot_result_serialization() {
        let result = FrameSnapshotResult {
            output_path: "C:/test/video_frame_1_250.png".to_string(),
            file_name: "video_frame_1_250.png".to_string(),
            file_size: 10240,
            width: 1920,
            height: 1080,
            copied_to_clipboard: true,
            preview_data_url: Some("data:image/png;base64,AAAA".to_string()),
        };
        let json = serde_json::to_string(&result).unwrap();
        let deserialized: FrameSnapshotResult = serde_json::from_str(&json).unwrap();
        assert_eq!(result.output_path, deserialized.output_path);
        assert_eq!(result.file_name, deserialized.file_name);
        assert_eq!(result.file_size, deserialized.file_size);
        assert_eq!(result.copied_to_clipboard, deserialized.copied_to_clipboard);
        assert_eq!(result.preview_data_url, deserialized.preview_data_url);
    }
}
