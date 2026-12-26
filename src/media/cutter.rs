use crate::media::frame_time::{file_start_time, input_seek, seek_to_shown_frame, shown_frame_time};
use crate::state::{EncoderInfo, VideoMetadata};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[allow(dead_code)]
pub struct CutSegmentReq {
    pub start: f64,
    pub end: f64,
    pub output_path: String,
}

pub fn get_ffmpeg_path() -> PathBuf {
    super::bin_resolver::resolve_binary("ffmpeg")
}

pub fn to_base64(bytes: &[u8]) -> String {
    const CHARSET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(CHARSET[((triple >> 18) & 0x3F) as usize] as char);
        out.push(CHARSET[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(CHARSET[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(CHARSET[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn detect_available_encoders() -> Vec<EncoderInfo> {
    let ffmpeg_bin = get_ffmpeg_path();
    let mut cmd = Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let output_str = cmd
        .arg("-hide_banner")
        .arg("-encoders")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();

    let known_encoders = [
        ("h264_nvenc", "h264", "H.264 (NVIDIA NVENC)", "nvenc"),
        ("hevc_nvenc", "hevc", "H.265/HEVC (NVIDIA NVENC)", "nvenc"),
        ("av1_nvenc", "av1", "AV1 (NVIDIA NVENC)", "nvenc"),
        ("h264_qsv", "h264", "H.264 (Intel QuickSync)", "qsv"),
        ("hevc_qsv", "hevc", "H.265/HEVC (Intel QuickSync)", "qsv"),
        ("av1_qsv", "av1", "AV1 (Intel QuickSync)", "qsv"),
        ("h264_amf", "h264", "H.264 (AMD AMF)", "amf"),
        ("hevc_amf", "hevc", "H.265/HEVC (AMD AMF)", "amf"),
        ("av1_amf", "av1", "AV1 (AMD AMF)", "amf"),
        ("libx264", "h264", "H.264 (x264 - CPU High Quality)", "software"),
        ("libx265", "hevc", "H.265/HEVC (x265 - CPU High Quality)", "software"),
        ("libsvtav1", "av1", "AV1 (SVT-AV1 - CPU)", "software"),
        ("libvpx-vp9", "vp9", "VP9 (libvpx - CPU)", "software"),
    ];

    let mut detected = Vec::new();
    for (name, codec, label, hw) in known_encoders {
        if output_str.contains(name) {
            detected.push(EncoderInfo {
                name: name.to_string(),
                codec: codec.to_string(),
                label: label.to_string(),
                hardware: hw.to_string(),
                is_available: true,
            });
        }
    }

    if detected.is_empty() {
        detected.push(EncoderInfo {
            name: "libx264".to_string(),
            codec: "h264".to_string(),
            label: "H.264 (libx264 - CPU)".to_string(),
            hardware: "software".to_string(),
            is_available: true,
        });
        detected.push(EncoderInfo {
            name: "libx265".to_string(),
            codec: "hevc".to_string(),
            label: "H.265 (libx265 - CPU)".to_string(),
            hardware: "software".to_string(),
            is_available: true,
        });
    }

    detected
}

pub fn capture_thumbnail_frame(video_path: &str, timestamp: f64) -> Result<(String, u32, u32, String), String> {
    let ffmpeg_bin = get_ffmpeg_path();
    let temp_dir = std::env::temp_dir();
    let out_file = temp_dir.join(format!(
        "hybridcut_thumb_{}.jpg",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
    ));
    let out_path = out_file.to_string_lossy().to_string();

    let mut cmd = Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let (seek, seek_vf) = seek_to_shown_frame(video_path, timestamp);
    let res = cmd
        .args(["-y", "-hide_banner"])
        .args(&seek)
        .args([
            "-i",
            video_path,
            "-vf",
            &format!("{seek_vf}scale=iw:ih{}", crate::media::video_colors::video_colors(video_path).still_options()),
            "-vframes",
            "1",
            "-q:v",
            "2",
            &out_path,
        ])
        .output()
        .map_err(|e| e.to_string())?;

    if !res.status.success() {
        return Err("Failed to capture thumbnail frame".to_string());
    }

    let bytes = std::fs::read(&out_file).map_err(|e| e.to_string())?;
    let data_url = format!("data:image/jpeg;base64,{}", to_base64(&bytes));
    Ok((out_path, 1920, 1080, data_url))
}

pub fn load_image_preview(image_path: &str) -> Result<(u32, u32, String), String> {
    let bytes = std::fs::read(image_path).map_err(|e| e.to_string())?;
    let ext = std::path::Path::new(image_path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("jpeg")
        .to_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "webp" => "image/webp",
        _ => "image/jpeg",
    };
    let data_url = format!("data:{};base64,{}", mime, to_base64(&bytes));
    Ok((1920, 1080, data_url))
}

pub fn get_frame_at_time(video_path: &str, time_sec: f64) -> Option<String> {
    if video_path.is_empty() || !std::path::Path::new(video_path).exists() {
        return None;
    }
    let ffmpeg_bin = get_ffmpeg_path();
    let (seek, seek_vf) = seek_to_shown_frame(video_path, time_sec);
    let color = crate::media::video_colors::video_colors(video_path).still_options();

    let mut cmd = Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.arg("-hide_banner").arg("-loglevel").arg("error");
    cmd.args(&seek).arg("-i").arg(video_path)
        .arg("-frames:v").arg("1")
        .arg("-vf").arg(format!("{seek_vf}scale=trunc(iw*sar/2)*2:ih{},setsar=1", color))
        .arg("-q:v").arg("2")
        .arg("-f").arg("image2")
        .arg("pipe:1");
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::null());

    if let Ok(output) = cmd.output() {
        if output.status.success() && !output.stdout.is_empty() {
            let b64 = to_base64(&output.stdout);
            return Some(format!("data:image/jpeg;base64,{}", b64));
        }
    }

    let mut cmd2 = Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd2.creation_flags(0x08000000);
    }
    cmd2.arg("-hide_banner").arg("-loglevel").arg("error");
    cmd2.args(&seek).arg("-i").arg(video_path)
        .arg("-frames:v").arg("1")
        .arg("-vf").arg(format!("{seek_vf}scale=iw:ih{}", color))
        .arg("-q:v").arg("2")
        .arg("-f").arg("image2")
        .arg("pipe:1");
    cmd2.stdout(std::process::Stdio::piped());
    cmd2.stderr(std::process::Stdio::null());

    if let Ok(output) = cmd2.output() {
        if output.status.success() && !output.stdout.is_empty() {
            let b64 = to_base64(&output.stdout);
            return Some(format!("data:image/jpeg;base64,{}", b64));
        }
    }

    if let Ok((temp_path, _, _, data_url)) = capture_thumbnail_frame(video_path, time_sec) {
        let _ = std::fs::remove_file(temp_path);
        return Some(data_url);
    }

    None
}

/// Strips unwanted FFmpeg/FFprobe banner headers (version, build config, library list)
/// from raw stderr output so that error messages shown to users are clean and concise.
pub fn clean_ffmpeg_error(raw_err: &str) -> String {
    let mut cleaned_lines = Vec::new();
    let mut skipping_banner = false;

    for line in raw_err.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if skipping_banner {
                continue;
            }
            if !cleaned_lines.is_empty() {
                cleaned_lines.push(line);
            }
            continue;
        }

        if trimmed.starts_with("ffmpeg version")
            || trimmed.starts_with("ffprobe version")
            || trimmed.starts_with("built with")
            || trimmed.starts_with("configuration:")
            || trimmed.starts_with("libavutil")
            || trimmed.starts_with("libavcodec")
            || trimmed.starts_with("libavformat")
            || trimmed.starts_with("libavdevice")
            || trimmed.starts_with("libavfilter")
            || trimmed.starts_with("libswscale")
            || trimmed.starts_with("libswresample")
            || trimmed.starts_with("libpostproc")
        {
            skipping_banner = true;
            continue;
        }

        if skipping_banner && (trimmed.starts_with("--") || trimmed.starts_with("-")) {
            continue;
        }

        skipping_banner = false;
        cleaned_lines.push(line);
    }

    let result = cleaned_lines.join("\n").trim().to_string();
    if result.is_empty() {
        raw_err.trim().to_string()
    } else {
        result
    }
}

#[allow(dead_code)]
pub fn cut_lossless(input_path: &str, start_sec: f64, end_sec: f64, output_path: &str) -> Result<String, String> {
    let ffmpeg_bin = get_ffmpeg_path();
    let start_str = format!("{:.3}", start_sec);
    let end_str = format!("{:.3}", end_sec);

    let mut cmd = Command::new(&ffmpeg_bin);

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }

    if let Some(parent) = ffmpeg_bin.parent() {
        cmd.current_dir(parent);
    }

    let output = cmd
        .args([
            "-y",
            "-hide_banner",
            "-ss",
            &start_str,
            "-to",
            &end_str,
            "-i",
            input_path,
            "-c",
            "copy",
            "-map",
            "0",
            "-avoid_negative_ts",
            "make_zero",
            output_path,
        ])
        .output()
        .map_err(|e| format!("Failed to run ffmpeg: {}", e))?;

    if !output.status.success() {
        return Err(clean_ffmpeg_error(&String::from_utf8_lossy(&output.stderr)));
    }

    Ok(output_path.to_string())
}

/// `dir/name.ext`, or `dir/name (2).ext`, `(3)`... when that file already exists, so an export
/// never overwrites an earlier one.
/// free_output_path for a file saved in the same folder as `src` (e.g. "video_synced.mp4").
pub fn free_output_path_beside(src: &std::path::Path, name: &str, ext: &str) -> PathBuf {
    let dir = src
        .parent()
        .map(|d| d.to_string_lossy().to_string())
        .unwrap_or_else(|| ".".to_string());
    free_output_path(&dir, name, ext)
}

/// A folder name that isn't taken yet: "name", else "name (2)", "name (3)"...
pub fn free_dir_path(parent: &std::path::Path, name: &str) -> PathBuf {
    let first = parent.join(name);
    if !first.exists() {
        return first;
    }
    for n in 2..10000 {
        let p = parent.join(format!("{} ({})", name, n));
        if !p.exists() {
            return p;
        }
    }
    first
}

pub fn free_output_path(dir: &str, name: &str, ext: &str) -> PathBuf {
    let first = std::path::Path::new(dir).join(format!("{}.{}", name, ext));
    if !first.exists() {
        return first;
    }
    for n in 2..10000 {
        let p = std::path::Path::new(dir).join(format!("{} ({}).{}", name, n, ext));
        if !p.exists() {
            return p;
        }
    }
    first
}

/// Rotation, flip and crop as filters. The crop comes last: it is chosen on the turned picture.
pub fn frame_filters(settings: &crate::state::ExportSettings, metadata: &VideoMetadata) -> Vec<String> {
    let mut filters: Vec<String> = Vec::new();
    let has_crop = settings.aspect_ratio_crop != "original"
        && settings.aspect_ratio_crop != "none"
        && !settings.aspect_ratio_crop.is_empty();
    if settings.rotate_deg != 0 {
        match settings.rotate_deg {
            90 => filters.push("transpose=1".to_string()),
            180 => filters.push("transpose=2,transpose=2".to_string()),
            270 => filters.push("transpose=2".to_string()),
            _ => {}
        }
    }
    if settings.flip == "horizontal" || settings.flip == "hflip" {
        filters.push("hflip".to_string());
    } else if settings.flip == "vertical" || settings.flip == "vflip" {
        filters.push("vflip".to_string());
    }
    if has_crop {
        let src_w = if metadata.width > 0 { metadata.width as f64 } else { 1920.0 };
        let src_h = if metadata.height > 0 { metadata.height as f64 } else { 1080.0 };
        let sideways = settings.rotate_deg.rem_euclid(180) == 90;
        let (src_w, src_h) = if sideways { (src_h, src_w) } else { (src_w, src_h) };
        if settings.aspect_ratio_crop == "custom" && settings.custom_crop.is_some() {
            let c = settings.custom_crop.as_ref().unwrap();
            let crop_w = ((src_w * c.width / 2.0).floor() as i64 * 2).clamp(2, src_w as i64);
            let crop_h = ((src_h * c.height / 2.0).floor() as i64 * 2).clamp(2, src_h as i64);
            let crop_x = ((src_w * c.x / 2.0).floor() as i64 * 2).clamp(0, (src_w as i64 - crop_w).max(0));
            let crop_y = ((src_h * c.y / 2.0).floor() as i64 * 2).clamp(0, (src_h as i64 - crop_h).max(0));
            filters.push(format!("crop={}:{}:{}:{}", crop_w, crop_h, crop_x, crop_y));
        } else {
            let pan = settings.crop_position.clamp(0.0, 100.0);
            let target_ratio = if settings.aspect_ratio_crop == "1:1" {
                1.0
            } else if settings.aspect_ratio_crop == "4:5" {
                4.0 / 5.0
            } else {
                9.0 / 16.0
            };
            let src_ratio = src_w / src_h;
            let (crop_w, crop_h, crop_x, crop_y) = if src_ratio > target_ratio {
                let ch = src_h as i64;
                let cw = ((src_h * target_ratio) / 2.0).floor() as i64 * 2;
                let slack_x = (src_w as i64 - cw).max(0);
                let cx = ((slack_x as f64 * (pan / 100.0)) / 2.0).floor() as i64 * 2;
                let cy = 0;
                (cw, ch, cx, cy)
            } else {
                let cw = src_w as i64;
                let ch = ((src_w / target_ratio) / 2.0).floor() as i64 * 2;
                let slack_y = (src_h as i64 - ch).max(0);
                let cx = 0;
                let cy = ((slack_y as f64 / 2.0) / 2.0).floor() as i64 * 2;
                (cw, ch, cx, cy)
            };
            let crop_w = crop_w.clamp(2, src_w as i64);
            let crop_h = crop_h.clamp(2, src_h as i64);
            let crop_x = crop_x.clamp(0, (src_w as i64 - crop_w).max(0));
            let crop_y = crop_y.clamp(0, (src_h as i64 - crop_h).max(0));
            filters.push(format!("crop={}:{}:{}:{}", crop_w, crop_h, crop_x, crop_y));
        }
    }
    filters
}

/// Replaces "remove black borders" by the crop it stands for. True when there are borders.
pub fn find_black_borders(settings: &mut crate::state::ExportSettings, source_file: &str, metadata: &VideoMetadata) -> bool {
    if settings.aspect_ratio_crop != "black-borders" {
        return false;
    }
    settings.custom_crop =
        detect_black_border_crop(source_file, metadata.width, metadata.height, metadata.duration)
            .map(|crop| crop.oriented(settings.rotate_deg, &settings.flip));
    let found = settings.custom_crop.is_some();
    settings.aspect_ratio_crop = if found { "custom" } else { "original" }.to_string();
    found
}

/// Loudness normalization filter. loudnorm outputs 192 kHz audio, so it is resampled back to the
/// source rate (otherwise AAC would come out at 96 kHz).
fn loudnorm_filter(target_lufs: f64, metadata: &VideoMetadata) -> String {
    let rate = metadata
        .streams
        .iter()
        .find(|s| s.codec_type == "audio")
        .and_then(|s| s.sample_rate)
        .filter(|r| *r > 0)
        .unwrap_or(48000);
    format!("loudnorm=I={}:TP=-1.0:LRA=11,aresample={}", target_lufs, rate)
}

/// AVI has no presentation timestamps, so stream-copying it (DivX/Xvid with B-frames) into
/// MKV/MP4 fails with "Can't write packet with unknown timestamp". `+genpts` rebuilds them.
/// DVD VOB/MPG hits the same error after a seek (the first audio packet has no timestamp).
/// Input option: goes before `-i`.
pub fn copy_input_fixes(source_file: &str) -> Vec<String> {
    let is_avi = std::path::Path::new(source_file)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            ["avi", "divx", "vob", "mpg", "mpeg"]
                .iter()
                .any(|x| e.eq_ignore_ascii_case(x))
        })
        .unwrap_or(false);
    if is_avi {
        vec!["-fflags".to_string(), "+genpts".to_string()]
    } else {
        Vec::new()
    }
}

/// DivX/Xvid "packed B-frames" only work in AVI; this undoes them without re-encoding when a
/// copied MPEG-4 video goes into another container. Output option.
fn copy_video_bsf(metadata: &VideoMetadata, out_ext: &str) -> Vec<String> {
    if metadata.video_codec.eq_ignore_ascii_case("mpeg4") && !out_ext.eq_ignore_ascii_case("avi") {
        vec!["-bsf:v".to_string(), "mpeg4_unpack_bframes".to_string()]
    } else {
        Vec::new()
    }
}

/// Video bitstream filter for a Lossless export. On top of `copy_video_bsf`: a copy that starts at an
/// open-GOP keyframe (DVD/TV MPEG-2, some H.264/HEVC) keeps a few frames that come after the
/// keyframe in the file but are shown before it. They need the previous GOP, which was cut away,
/// so players skip them, but they still count as frames. Drop them.
fn lossless_video_bsf(metadata: &VideoMetadata, out_ext: &str, source_file: &str) -> Vec<String> {
    let bsf = copy_video_bsf(metadata, out_ext);
    // VOB/MPG get their timestamps rebuilt (+genpts); dropping by timestamp there removed the
    // wrong frames, so they keep the hidden frames (players skip them anyway).
    if !bsf.is_empty() || !copy_input_fixes(source_file).is_empty() {
        return bsf;
    }
    let codec = metadata.video_codec.to_ascii_lowercase();
    if matches!(codec.as_str(), "mpeg2video" | "mpeg1video" | "h264" | "hevc") {
        vec!["-bsf:v".to_string(), "noise=drop='lt(pts,startpts)'".to_string()]
    } else {
        Vec::new()
    }
}

/// `-ss` and `-t` for a Lossless (stream-copy) cut, so the copy starts exactly at the keyframe
/// at or before the In point and ends without a gap. `start`/`end` keep ffmpeg's meaning
/// (seconds from the file's start time). Falls back to (`start`, `end - start`) when the
/// packets can't be read.
///
/// Start: a plain `-ss start` misses the keyframe in two ways:
/// - When the video has B-frames, ffmpeg seeks somewhat earlier than asked (not in MP4/MOV),
///   so an In point just after a keyframe started one GOP early. Seeking to the middle of the
///   GOP lands on the right keyframe.
/// - TS/VOB/MPG seek by timestamp search, not to a keyframe, so the copy waited for the next
///   keyframe and started after the In point. Seeking just before the keyframe fixes that.
///
/// End: a plain `-t` stops by decode order. With B-frames that kept frames from after the Out
/// point and could drop one before it (…519, 520, 522). The copy now stops after the last frame
/// before Out and only runs on if a frame would otherwise be missing.
/// Returns (seek, duration, real start): the copy begins at the keyframe `real start` (seconds),
/// which is where chapter times must be measured from.
fn fast_copy_range(source_file: &str, start: f64, end: f64, metadata: &VideoMetadata) -> (f64, f64, f64) {
    let fallback = (start, (end - start).max(0.001), start);
    let ffprobe_bin = crate::media::probe::get_ffprobe_path();
    let run_probe = |args: &[String]| -> Option<String> {
        let mut cmd = Command::new(&ffprobe_bin);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let out = cmd.args(args).output().ok()?;
        if !out.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&out.stdout).to_string())
    };
    // Video packets (pts, dts, keyframe) in decode order, inside [from, to] absolute seconds.
    let read_packets = |from: f64, to: f64| -> Option<(i32, Vec<(f64, f64, bool)>)> {
        let interval = format!("{:.6}%{:.6}", from.max(0.0), to);
        let mut args = copy_input_fixes(source_file);
        args.extend(
            [
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-read_intervals",
            &interval,
            "-show_entries",
            "stream=has_b_frames:packet=pts_time,dts_time,flags",
            "-of",
            "compact",
            source_file,
            ]
            .map(String::from),
        );
        let listing = run_probe(&args)?;
        let mut has_b_frames = 0;
        let mut packets = Vec::new();
        for line in listing.lines() {
            let line = line.trim();
            let fields = line.split('|').skip(1).filter_map(|f| f.split_once('='));
            if line.starts_with("stream|") {
                for (k, v) in fields {
                    if k == "has_b_frames" {
                        has_b_frames = v.parse().unwrap_or(0);
                    }
                }
            } else if line.starts_with("packet|") {
                let (mut pts, mut dts, mut key) = (None, None, false);
                for (k, v) in fields {
                    match k {
                        "pts_time" => pts = v.parse::<f64>().ok(),
                        "dts_time" => dts = v.parse::<f64>().ok(),
                        "flags" => key = v.contains('K'),
                        _ => {}
                    }
                }
                if let Some(p) = pts {
                    packets.push((p, dts.unwrap_or(p), key));
                }
            }
        }
        Some((has_b_frames, packets))
    };

    // ffprobe's read window is in absolute timestamps; ffmpeg's -ss is relative to this.
    let file_start = file_start_time(source_file);
    let fps = if metadata.fps > 0.0 { metadata.fps } else { 30.0 };
    let start_abs = start + file_start;
    let end_abs = end + file_start;

    let mut seek = if start > 0.05 { start } else { 0.0 };
    let mut real_start = start;
    if start > 0.05 {
        if let Some((has_b_frames, packets)) = read_packets(start_abs - 30.0, start_abs + 2.0) {
            let mut keyframes: Vec<f64> = packets.iter().filter(|p| p.2).map(|p| p.0).collect();
            keyframes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            keyframes.dedup();
            // `start` is the time of the frame shown at In: a keyframe there still counts.
            if let Some(i) = keyframes.iter().rposition(|&k| k <= start_abs + 0.002) {
                let kf = keyframes[i];
                let ext = std::path::Path::new(source_file)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let timestamp_seek = matches!(
                    ext.as_str(),
                    "ts" | "m2ts" | "mts" | "m2t" | "tp" | "trp" | "vob" | "mpg" | "mpeg"
                );
                let seek_abs = if i == 0 && start_abs < 30.0 {
                    // The first keyframe of the file: no seek. In many AVI files a seek skips it,
                    // and the copy has no picture.
                    file_start
                } else if timestamp_seek {
                    // Land between the previous keyframe and this one: the copy starts here. These
                    // files are searched by decode time, which is a few frames before the display time.
                    let delay = packets.iter().find(|p| p.0 == kf).map(|p| (p.0 - p.1).clamp(0.0, 0.5)).unwrap_or(0.0);
                    let margin = delay + if i > 0 { ((kf - keyframes[i - 1]) / 2.0).min(0.1) } else { 0.1 };
                    let back_off = if has_b_frames > 0 { 3.0 / 23.0 } else { 0.0 };
                    kf - margin + back_off
                } else {
                    let gap = if i + 1 < keyframes.len() { keyframes[i + 1] - kf } else { 1.0 };
                    kf + (gap / 2.0).min(1.0)
                };
                let s = (seek_abs - file_start).max(0.0);
                if s.is_finite() && s < end - 0.05 {
                    seek = s;
                    real_start = (kf - file_start).max(0.0);
                }
            }
        }
    }

    // Keep packets in decode order up to the last frame shown before `end`, then extend while a
    // frame shown before the last kept one is still missing. Usually this ends exactly at
    // Out - 1; with open-GOP video (DVD) it can end a frame or two after Out, without a gap.
    let mut stop_abs = end_abs;
    if let Some((_, packets)) = read_packets(end_abs - 3.0, end_abs + 3.0) {
        if let Some(mut j) = packets.iter().rposition(|p| p.0 < end_abs - 0.002) {
            loop {
                let max_pts = packets[..=j].iter().map(|p| p.0).fold(f64::MIN, f64::max);
                let need = packets.iter().rposition(|p| p.0 <= max_pts).unwrap_or(j);
                if need <= j {
                    break;
                }
                j = need;
            }
            stop_abs = packets[j].1 + 0.5 / fps;
        }
    }
    let duration = stop_abs - file_start - seek;
    if !duration.is_finite() || duration <= 0.0 {
        return fallback;
    }
    (seek, duration, real_start)
}

/// The source's chapters moved to a clip that starts at `clip_start` (seconds in the source) and
/// lasts `clip_len`: shifted, trimmed to the clip, and those outside it dropped. Written as an
/// FFmpeg metadata file for `-map_chapters`. None when no chapter falls inside the clip.
fn write_clip_chapters(chapters: &[crate::state::ChapterMetadata], clip_start: f64, clip_len: f64) -> Option<PathBuf> {
    let esc = |t: &str| {
        let mut o = String::new();
        for c in t.chars() {
            if matches!(c, '=' | ';' | '#' | '\\' | '\n') {
                o.push('\\');
            }
            o.push(c);
        }
        o
    };
    let mut text = String::from(";FFMETADATA1\n");
    let mut count = 0;
    for ch in chapters {
        let a = (ch.start - clip_start).max(0.0);
        let b = (ch.end - clip_start).min(clip_len);
        if b - a < 0.05 {
            continue;
        }
        text.push_str(&format!(
            "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n",
            (a * 1000.0).round() as i64,
            (b * 1000.0).round() as i64,
            esc(&ch.title)
        ));
        count += 1;
    }
    if count == 0 {
        return None;
    }
    let path = std::env::temp_dir().join(format!(
        "hybridcut_chapters_{}_{}.txt",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
    ));
    std::fs::write(&path, text).ok()?;
    crate::media::command_log::note_helper_file(&path, &std::fs::read_to_string(&path).unwrap_or_default());
    Some(path)
}

/// Keyframe interval (`-g`) for full re-encodes: ~1 second, clamped to 24..=60 frames.
/// Without `-g`, x264/x265/NVENC default to 250-frame GOPs (5-10s between keyframes),
/// which makes seeking sluggish in players like MPC-BE and HybridCut on high-res video.
pub(crate) fn reencode_gop_frames(fps: f64) -> u32 {
    let valid_fps = if fps.is_finite() && fps > 0.0 { fps } else { 30.0 };
    valid_fps.round().clamp(24.0, 60.0) as u32
}

/// Parses an audio bitrate string like `"192k"`, `"128k"`, `"320"`, `"1.5m"` into kbps.
pub fn parse_audio_bitrate_kbps(bitrate: &str) -> f64 {
    let s = bitrate.trim().to_ascii_lowercase();
    if s.is_empty() {
        return 192.0;
    }
    if let Some(m) = s.strip_suffix('m') {
        if let Ok(v) = m.trim().parse::<f64>() {
            if v.is_finite() && v > 0.0 {
                return v * 1000.0;
            }
        }
    }
    let num = s.trim_end_matches("kbps").trim_end_matches('k').trim();
    match num.parse::<f64>() {
        Ok(v) if v.is_finite() && v > 0.0 => v,
        _ => 192.0,
    }
}

/// Computes the target video bitrate (kbps) to fit `duration_secs` within `target_mb` megabytes.
/// Reserves a 6% safety margin for container muxing overhead and VBR variance so the exported
/// file reliably stays at or under strict upload limits (e.g. Discord 10 MB / 25 MB).
pub fn compute_target_video_bitrate_kbps(target_mb: f64, duration_secs: f64, audio_kbps: f64) -> u32 {
    let mb = if target_mb.is_finite() && target_mb > 0.0 { target_mb } else { 25.0 };
    let dur = if duration_secs.is_finite() && duration_secs > 0.5 { duration_secs } else { 0.5 };
    let aud = if audio_kbps.is_finite() && audio_kbps >= 0.0 { audio_kbps } else { 0.0 };
    // 1 MB = 1,000,000 bytes = 8,000,000 bits; 0.94 leaves 6% headroom for container + VBR spikes.
    let total_kbps = (mb * 8_000.0 * 0.94) / dur;
    (total_kbps - aud).clamp(100.0, 200_000.0).round() as u32
}

/// Absolute `-display_rotation` value (degrees counter-clockwise, ffmpeg's convention) for a
/// stream-copy export. `existing_rotation` is the source's display-matrix rotation as ffprobe reports
/// it (also counter-clockwise); `cw_degrees` is the user's extra clockwise rotation from the player.
/// `-display_rotation` replaces the source value, so both must be combined: result = existing - cw.
pub fn get_display_rotation_ccw(cw_degrees: i32, existing_rotation: i32) -> String {
    let ccw = ((existing_rotation - cw_degrees) % 360 + 360) % 360;
    ccw.to_string()
}

/// Chooses a safe `-pix_fmt` for Full Re-encode given the target encoder and source pixel format.
/// - H.264 encoders (`h264_nvenc`, `h264_qsv`, `h264_amf`, `libx264`): always `yuv420p` (8-bit),
///   preventing hardware "10 bit encode not supported" crashes and unplayable High 10 output.
/// - Hardware HEVC/AV1 and SVT-AV1: keep 10-bit (`yuv420p10le`) for 10/12-bit sources (including
///   4:2:2/4:4:4 camera files like ProRes 422 / Sony / Canon) and normalize 8-bit 4:2:2/4:4:4/RGB
///   to `yuv420p`.
/// - Software `libx265` / `libvpx-vp9`: normalize RGB/paletted/gray formats to 4:2:0 while leaving
///   standard YUV formats intact.
pub fn safe_reencode_pix_fmt(encoder: &str, src_pix_fmt: Option<&str>) -> Option<&'static str> {
    let enc = encoder.to_ascii_lowercase();
    let src = src_pix_fmt.unwrap_or("").trim().to_ascii_lowercase();
    let is_high_bit = src.contains("10") || src.contains("12") || src.contains("16") || src.contains("p010") || src.contains("p016");

    if matches!(enc.as_str(), "h264_nvenc" | "h264_qsv" | "h264_amf" | "libx264") {
        return Some("yuv420p");
    }
    if matches!(
        enc.as_str(),
        "hevc_nvenc" | "av1_nvenc" | "hevc_qsv" | "av1_qsv" | "hevc_amf" | "av1_amf" | "libsvtav1"
    ) {
        return Some(if is_high_bit { "yuv420p10le" } else { "yuv420p" });
    }
    if matches!(enc.as_str(), "libx265" | "libvpx-vp9") {
        let is_non_yuv = !src.is_empty()
            && !src.starts_with("yuv")
            && !src.starts_with("nv12")
            && !src.starts_with("nv21")
            && !src.starts_with("p010")
            && !src.starts_with("p016");
        if is_non_yuv {
            return Some(if is_high_bit { "yuv420p10le" } else { "yuv420p" });
        }
        if src == "yuvj420p" {
            return Some("yuv420p");
        }
    }
    None
}

/// Falls back from a hardware video encoder to its matching CPU encoder when dimensions exceed
/// hardware limits (e.g. >4096px for H.264 NVENC/QSV/AMF, >8192px for HEVC/AV1 HW, or tiny
/// clips <160px where hardware encoders refuse to initialize).
pub fn resolve_safe_reencode_encoder(encoder: &str, width: u32, height: u32) -> String {
    if width == 0 || height == 0 {
        return encoder.to_string();
    }
    let enc = encoder.to_ascii_lowercase();
    let max_side = width.max(height);
    let min_side = width.min(height);
    if matches!(enc.as_str(), "h264_nvenc" | "h264_qsv" | "h264_amf") {
        if max_side > 4096 || min_side < 160 {
            return "libx264".to_string();
        }
    } else if matches!(enc.as_str(), "hevc_nvenc" | "hevc_qsv" | "hevc_amf") {
        if max_side > 8192 || min_side < 160 {
            return "libx265".to_string();
        }
    } else if matches!(enc.as_str(), "av1_nvenc" | "av1_qsv" | "av1_amf") {
        if max_side > 8192 || min_side < 160 {
            return "libsvtav1".to_string();
        }
    }
    encoder.to_string()
}

/// Returns true if any selected audio track uses a codec that cannot be stream-copied into
/// `out_ext` (for example PCM, Vorbis, WMA, TrueHD, ADPCM, or DTS into MP4/M4V).
pub fn audio_incompatible_with_container(
    metadata: &VideoMetadata,
    out_ext: &str,
    selected_indices: &[usize],
) -> bool {
    let ext = out_ext.trim().to_ascii_lowercase();
    let audio_codecs: Vec<String> = if !selected_indices.is_empty() && !metadata.streams.is_empty() {
        metadata
            .streams
            .iter()
            .filter(|s| s.codec_type == "audio" && selected_indices.contains(&s.index))
            .map(|s| s.codec_name.to_ascii_lowercase())
            .collect()
    } else if metadata.has_audio && !metadata.audio_codec.is_empty() {
        vec![metadata.audio_codec.to_ascii_lowercase()]
    } else {
        Vec::new()
    };
    if audio_codecs.is_empty() {
        return false;
    }

    for codec in &audio_codecs {
        let ok = match ext.as_str() {
            "mp4" | "m4v" => matches!(
                codec.as_str(),
                "aac" | "mp3" | "mp2" | "ac3" | "eac3" | "alac" | "opus" | "flac"
            ),
            "mov" => {
                codec.starts_with("pcm_")
                    || matches!(
                        codec.as_str(),
                        "aac" | "mp3" | "mp2" | "ac3" | "eac3" | "alac" | "opus" | "flac"
                    )
            }
            "webm" => matches!(codec.as_str(), "opus" | "vorbis"),
            "ts" | "m2ts" | "mts" => matches!(
                codec.as_str(),
                "aac" | "mp3" | "mp2" | "ac3" | "eac3" | "dts" | "dca" | "opus"
            ),
            _ => true,
        };
        if !ok {
            return true;
        }
    }
    false
}

/// Builds an FFmpeg `afade` in+out filter for clip edges (e.g. 25 ms de-click, 500 ms, or 1000 ms).
/// Automatically clamps the fade length to at most 45% of `clip_duration_secs` so fade-in and
/// fade-out never overlap on very short clips. Returns `None` when `fade_ms == 0`.
pub fn audio_edge_fade_filter(fade_ms: u32, clip_duration_secs: f64) -> Option<String> {
    if fade_ms == 0 || !clip_duration_secs.is_finite() || clip_duration_secs <= 0.02 {
        return None;
    }
    let max_fade = (clip_duration_secs * 0.45).max(0.005);
    let fade_sec = ((fade_ms as f64) / 1000.0).min(max_fade);
    let fade_out_start = (clip_duration_secs - fade_sec).max(0.0);
    Some(format!(
        "afade=t=in:st=0:d={:.3},afade=t=out:st={:.3}:d={:.3}",
        fade_sec, fade_out_start, fade_sec
    ))
}

pub fn get_audio_repair_pan_filter(mode: Option<&str>) -> Option<&'static str> {
    match mode {
        Some("left_to_both") => Some("pan=stereo|c0=c0|c1=c0"),
        Some("right_to_both") => Some("pan=stereo|c0=c1|c1=c1"),
        Some("blend_both") | Some("downmix_mono") | Some("auto") => {
            Some("pan=stereo|c0=0.5*c0+0.5*c1|c1=0.5*c0+0.5*c1")
        }
        _ => None,
    }
}

static ACTIVE_CUT_PID: std::sync::Mutex<Option<u32>> = std::sync::Mutex::new(None);
static CUT_CANCELLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static CUT_PAUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(windows)]
fn suspend_process_by_pid(pid: u32) {
    type Handle = *mut std::ffi::c_void;
    type NtStatus = i32;

    extern "system" {
        fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> Handle;
        fn CloseHandle(hObject: Handle) -> i32;
        fn GetModuleHandleA(lpModuleName: *const i8) -> Handle;
        fn GetProcAddress(hModule: Handle, lpProcName: *const i8) -> *mut std::ffi::c_void;
    }

    const PROCESS_SUSPEND_RESUME: u32 = 0x0800;

    unsafe {
        let handle = OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid);
        if !handle.is_null() {
            let ntdll = GetModuleHandleA(b"ntdll.dll\0".as_ptr() as *const i8);
            if !ntdll.is_null() {
                let func = GetProcAddress(ntdll, b"NtSuspendProcess\0".as_ptr() as *const i8);
                if !func.is_null() {
                    let nt_suspend: extern "system" fn(Handle) -> NtStatus = std::mem::transmute(func);
                    let _ = nt_suspend(handle);
                }
            }
            CloseHandle(handle);
        }
    }
}

#[cfg(windows)]
fn resume_process_by_pid(pid: u32) {
    type Handle = *mut std::ffi::c_void;
    type NtStatus = i32;

    extern "system" {
        fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> Handle;
        fn CloseHandle(hObject: Handle) -> i32;
        fn GetModuleHandleA(lpModuleName: *const i8) -> Handle;
        fn GetProcAddress(hModule: Handle, lpProcName: *const i8) -> *mut std::ffi::c_void;
    }

    const PROCESS_SUSPEND_RESUME: u32 = 0x0800;

    unsafe {
        let handle = OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid);
        if !handle.is_null() {
            let ntdll = GetModuleHandleA(b"ntdll.dll\0".as_ptr() as *const i8);
            if !ntdll.is_null() {
                let func = GetProcAddress(ntdll, b"NtResumeProcess\0".as_ptr() as *const i8);
                if !func.is_null() {
                    let nt_resume: extern "system" fn(Handle) -> NtStatus = std::mem::transmute(func);
                    let _ = nt_resume(handle);
                }
            }
            CloseHandle(handle);
        }
    }
}

#[cfg(not(windows))]
fn suspend_process_by_pid(pid: u32) {
    let _ = std::process::Command::new("kill")
        .args(["-STOP", &pid.to_string()])
        .spawn();
}

#[cfg(not(windows))]
fn resume_process_by_pid(pid: u32) {
    let _ = std::process::Command::new("kill")
        .args(["-CONT", &pid.to_string()])
        .spawn();
}

#[allow(dead_code)]
pub fn is_cut_paused() -> bool {
    CUT_PAUSED.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn pause_active_cut() {
    if !CUT_PAUSED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        if let Ok(guard) = ACTIVE_CUT_PID.lock() {
            if let Some(pid) = *guard {
                suspend_process_by_pid(pid);
            }
        }
    }
}

pub fn resume_active_cut() {
    if CUT_PAUSED.swap(false, std::sync::atomic::Ordering::SeqCst) {
        if let Ok(guard) = ACTIVE_CUT_PID.lock() {
            if let Some(pid) = *guard {
                resume_process_by_pid(pid);
            }
        }
    }
}

pub fn cancel_active_cut() {
    CUT_CANCELLED.store(true, std::sync::atomic::Ordering::SeqCst);
    resume_active_cut();
    if let Ok(guard) = ACTIVE_CUT_PID.lock() {
        if let Some(pid) = *guard {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let mut cmd = std::process::Command::new("taskkill");
                cmd.args(["/pid", &pid.to_string(), "/f", "/t"]);
                cmd.creation_flags(0x08000000);
                let _ = cmd.spawn();
            }
            #[cfg(not(windows))]
            {
                let _ = std::process::Command::new("kill")
                    .args(["-9", &pid.to_string()])
                    .spawn();
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProbedPacket {
    pub pts: i64,
    pub dts: i64,
    pub pts_time: f64,
    pub dts_time: f64,
    pub duration: i64,
    pub is_keyframe: bool,
}

#[derive(Debug, Clone)]
pub struct ProbedStreamInfo {
    pub time_base_num: i64,
    pub time_base_den: i64,
    pub pix_fmt: String,
    pub profile: String,
    pub has_b_frames: i32,
    pub start_time: f64,
    /// ffprobe field_order: "progressive", "tt", "bb", "tb", "bt" or empty when unknown.
    pub field_order: String,
}

impl Default for ProbedStreamInfo {
    fn default() -> Self {
        Self {
            time_base_num: 1,
            time_base_den: 15360,
            pix_fmt: "yuv420p".to_string(),
            profile: String::new(),
            has_b_frames: 2,
            start_time: 0.0,
            field_order: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SmartHeadSegment {
    pub seek_arg: f64,
    pub start_time: f64,
    pub end_pts: Option<i64>,
    pub end_time: f64,
    pub duration: f64,
}

#[derive(Debug, Clone)]
pub struct SmartMidSegment {
    pub seek_arg: f64,
    pub to_time: Option<f64>,
    pub bsf_arg: String,
    pub duration: f64,
}

#[derive(Debug, Clone)]
pub struct SmartTailSegment {
    pub seek_arg: f64,
    pub start_pts: i64,
    pub end_time: f64,
    pub duration: f64,
}

#[derive(Debug, Clone)]
pub struct SmartExportPlan {
    pub stream_info: ProbedStreamInfo,
    pub timescale: i64,
    pub reorder_frames: i32,
    pub head: Option<SmartHeadSegment>,
    pub mid: Option<SmartMidSegment>,
    pub tail: Option<SmartTailSegment>,
    /// Seconds between the requested cut start and the first video frame when the cut starts
    /// before the video stream begins (e.g. MKV video starting at 0.085s while audio starts
    /// at 0.0s). The video necessarily starts at its first frame, so audio must be trimmed by
    /// the same amount to stay in sync. 0.0 for all regular cuts.
    pub video_lead_in: f64,
}

fn probe_packets_window(
    source_file: &str,
    win_start: f64,
    win_end: f64,
) -> (ProbedStreamInfo, Vec<ProbedPacket>) {
    let ffprobe_bin = crate::media::probe::get_ffprobe_path();
    let mut cmd = Command::new(&ffprobe_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let interval = format!("{:.6}%{:.6}", win_start.max(0.0), win_end.max(win_start + 0.1));
    let output = cmd
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-read_intervals",
            &interval,
            "-show_entries",
            "stream=time_base,pix_fmt,profile,has_b_frames,start_time,field_order:packet=pts,dts,pts_time,dts_time,duration,flags",
            "-of",
            "compact",
            source_file,
        ])
        .output();

    let mut info = ProbedStreamInfo::default();
    let mut raw_packets: Vec<(Option<i64>, Option<i64>, Option<f64>, Option<f64>, i64, bool)> = Vec::new();

    if let Ok(out) = output {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout);
            for line in s.lines() {
                let line = line.trim();
                if line.starts_with("stream|") {
                    for field in line.split('|').skip(1) {
                        if let Some((k, v)) = field.split_once('=') {
                            match k {
                                "time_base" => {
                                    if let Some((n, d)) = v.split_once('/') {
                                        info.time_base_num = n.parse().unwrap_or(1);
                                        info.time_base_den = d.parse().unwrap_or(15360).max(1);
                                    }
                                }
                                "pix_fmt" if v != "N/A" && !v.is_empty() => {
                                    info.pix_fmt = v.to_string();
                                }
                                "profile" if v != "N/A" && !v.is_empty() => {
                                    info.profile = v.to_string();
                                }
                                "has_b_frames" => {
                                    info.has_b_frames = v.parse().unwrap_or(2);
                                }
                                "start_time" => {
                                    if let Ok(st) = v.parse::<f64>() {
                                        info.start_time = st;
                                    }
                                }
                                "field_order" if v != "N/A" && !v.is_empty() => {
                                    info.field_order = v.to_string();
                                }
                                _ => {}
                            }
                        }
                    }
                } else if line.starts_with("packet|") {
                    let mut pts: Option<i64> = None;
                    let mut dts: Option<i64> = None;
                    let mut pts_time: Option<f64> = None;
                    let mut dts_time: Option<f64> = None;
                    let mut duration: i64 = 0;
                    let mut is_kf = false;

                    for field in line.split('|').skip(1) {
                        if let Some((k, v)) = field.split_once('=') {
                            match k {
                                "pts" => pts = v.parse().ok(),
                                "dts" => dts = v.parse().ok(),
                                "pts_time" => pts_time = v.parse().ok(),
                                "dts_time" => dts_time = v.parse().ok(),
                                "duration" => duration = v.parse().unwrap_or(0),
                                "flags" => is_kf = v.contains('K'),
                                _ => {}
                            }
                        }
                    }
                    if pts_time.is_some() || pts.is_some() {
                        raw_packets.push((pts, dts, pts_time, dts_time, duration, is_kf));
                    }
                }
            }
        }
    }

    let tb = (info.time_base_num.max(1) as f64) / (info.time_base_den.max(1) as f64);
    let first_valid_dts_idx = raw_packets.iter().position(|p| p.1.is_some());
    let mut packets: Vec<ProbedPacket> = Vec::with_capacity(raw_packets.len());
    for (pts_opt, dts_opt, pt_opt, dt_opt, dur, is_kf) in raw_packets {
        let pts_time = pt_opt.unwrap_or_else(|| pts_opt.unwrap_or(0) as f64 * tb);
        let pts = pts_opt.unwrap_or_else(|| (pts_time / tb).round() as i64);
        let dts_time = dt_opt.unwrap_or(pts_time);
        let dts = dts_opt.unwrap_or(pts);
        packets.push(ProbedPacket {
            pts,
            dts,
            pts_time,
            dts_time,
            duration: dur,
            is_keyframe: is_kf,
        });
    }

    // Back-fill strictly monotonic DTS if a container omitted leading DTS values (e.g. MKV omits
    // the first `has_b_frames` packet DTS values at the start of a stream or interval).
    if let Some(valid_idx) = first_valid_dts_idx {
        if valid_idx > 0 && valid_idx < packets.len() {
            let step = if packets[0].duration > 0 {
                packets[0].duration
            } else if valid_idx + 1 < packets.len() && packets[valid_idx + 1].dts > packets[valid_idx].dts {
                packets[valid_idx + 1].dts - packets[valid_idx].dts
            } else {
                1
            }
            .max(1);
            let base_dts = packets[valid_idx].dts;
            for i in 0..valid_idx {
                let dts = base_dts - ((valid_idx - i) as i64) * step;
                packets[i].dts = dts;
                packets[i].dts_time = dts as f64 * tb;
            }
        }
    } else if packets.len() >= 2 && packets[0].dts >= packets[1].dts {
        let step = if packets[0].duration > 0 {
            packets[0].duration
        } else if packets.len() >= 3 && packets[2].dts > packets[1].dts {
            packets[2].dts - packets[1].dts
        } else {
            1
        };
        packets[0].dts = packets[1].dts - step.max(1);
        packets[0].dts_time = packets[0].dts as f64 * tb;
    }

    (info, packets)
}

pub fn plan_smart_export(
    source_file: &str,
    start: f64,
    end: f64,
    metadata: &VideoMetadata,
) -> SmartExportPlan {
    let fps = if metadata.fps > 0.0 { metadata.fps } else { 30.0 };
    let frame_dur = 1.0 / fps;
    let snap_tol = 0.4 * frame_dur;

    // Cut times count from the file's start time, like ffmpeg's -ss, the player and the audio
    // part of the export. Packet times from ffprobe are absolute, so shift the cut by that start
    // (TV recordings and VOBs often start at 0.5 s, 1.4 s or even minutes, not 0).
    let ts_offset = file_start_time(source_file);
    let eff_start = start + ts_offset;
    let eff_end = end + ts_offset;

    let head_win_start = (eff_start - 30.0).max(0.0);
    let (stream_info, packets) = if (end - start) <= 90.0 {
        probe_packets_window(source_file, head_win_start, eff_end + 2.0)
    } else {
        let (info, mut p1) = probe_packets_window(source_file, head_win_start, eff_start + 30.0);
        let (_, p2) = probe_packets_window(source_file, (eff_end - 30.0).max(0.0), eff_end + 2.0);
        let last_dts = p1.last().map(|p| p.dts).unwrap_or(i64::MIN);
        for pkt in p2 {
            if pkt.dts > last_dts {
                p1.push(pkt);
            }
        }
        (info, p1)
    };

    let timescale = if stream_info.time_base_den <= 1000 {
        // Matroska 1/1000 timebase: promote intermediate MP4 timescale to 90000 Hz or 30000 Hz
        90000
    } else {
        stream_info.time_base_den
    };

    let seek_base = stream_info.start_time.max(0.0);

    // The video starts at the first frame at or after the In point. When the In point sits
    // between frames (before the first frame of the file, or a fraction of a frame before a
    // keyframe in files whose frames are not on the 0-based time grid, like TS/VOB), there are
    // no frames in [eff_start, first_frame). A head recode there would produce an EMPTY file,
    // which breaks the concat step. Start the video at that first frame and report the skipped
    // lead-in so the audio starts at the same moment.
    let first_video_pts_time = packets
        .iter()
        .map(|p| p.pts_time)
        .filter(|&t| t >= eff_start - snap_tol)
        .fold(f64::INFINITY, f64::min);
    let video_lead_in = if first_video_pts_time.is_finite()
        && first_video_pts_time < eff_end
        && first_video_pts_time > eff_start
    {
        first_video_pts_time - eff_start
    } else {
        0.0
    };
    let eff_start = eff_start + video_lead_in;

    let kf_indices: Vec<usize> = packets
        .iter()
        .enumerate()
        .filter_map(|(i, p)| if p.is_keyframe { Some(i) } else { None })
        .collect();

    // Helper: find primed pre-input seek anchor (1 GOP before target's GOP for Open-GOP priming)
    let find_prime_seek = |target_pts: f64| -> f64 {
        if kf_indices.is_empty() {
            return (target_pts - seek_base - 2.0).max(0.0);
        }
        let mut gop_kf_pos = 0usize;
        for (pos, &pkt_idx) in kf_indices.iter().enumerate() {
            if packets[pkt_idx].pts_time <= target_pts + snap_tol {
                gop_kf_pos = pos;
            } else {
                break;
            }
        }
        // Back up 1 extra keyframe to prime Open-GOP references
        let prime_pos = gop_kf_pos.saturating_sub(1);
        let prime_pts = packets[kf_indices[prime_pos]].pts_time;
        if prime_pos == 0 && prime_pts <= seek_base + 0.5 {
            0.0
        } else {
            (prime_pts - seek_base - 0.05).max(0.0)
        }
    };

    let first_kf_idx = kf_indices
        .iter()
        .copied()
        .find(|&idx| packets[idx].pts_time >= eff_start - snap_tol && packets[idx].pts_time < eff_end - snap_tol);

    let max_probed_pts = packets.iter().map(|p| p.pts_time).fold(0.0_f64, f64::max);
    let at_eof = (metadata.duration > 0.0 && (metadata.duration + ts_offset - eff_end) <= snap_tol)
        || (max_probed_pts > 0.0 && eff_end >= max_probed_pts - snap_tol);

    let last_kf_idx = kf_indices
        .iter()
        .copied()
        .rev()
        .find(|&idx| packets[idx].pts_time <= eff_end + snap_tol);

    let can_stream_copy_mid = match (first_kf_idx, last_kf_idx) {
        (Some(fkf), Some(lkf)) if lkf > fkf && (packets[lkf].pts_time - packets[fkf].pts_time) >= 0.2 => true,
        (Some(fkf), _) if at_eof && (eff_end - packets[fkf].pts_time) >= 0.2 => true,
        _ => false,
    };

    if !can_stream_copy_mid {
        let seek_arg = find_prime_seek(eff_start);
        return SmartExportPlan {
            reorder_frames: stream_info.has_b_frames.clamp(0, 2),
            stream_info,
            timescale,
            head: Some(SmartHeadSegment {
                seek_arg,
                start_time: eff_start,
                end_pts: None,
                end_time: eff_end,
                duration: (eff_end - eff_start).max(0.001),
            }),
            mid: None,
            tail: None,
            video_lead_in,
        };
    }

    let fkf_idx = first_kf_idx.unwrap();
    let first_kf = &packets[fkf_idx];
    let lkf_idx_opt = if at_eof {
        None
    } else {
        last_kf_idx.filter(|&lkf| lkf > fkf_idx)
    };

    // Analyze surviving packets of first_kf's GOP to normalize DTS and determine reorder_frames
    let scan_end = lkf_idx_opt.unwrap_or(packets.len()).min(fkf_idx + 120).min(packets.len());
    let surviving: Vec<&ProbedPacket> = packets[fkf_idx..scan_end]
        .iter()
        .filter(|p| p.pts >= first_kf.pts && p.dts >= first_kf.dts)
        .collect();

    let min_cts_ticks = if surviving.len() > 1 {
        surviving[1..]
            .iter()
            .map(|p| p.pts - p.dts)
            .min()
            .unwrap_or(0)
            .max(0)
    } else {
        (first_kf.pts - first_kf.dts).max(0)
    };

    let avg_dur = if first_kf.duration > 0 {
        first_kf.duration
    } else if surviving.len() > 1 && surviving[1].dts > first_kf.dts {
        surviving[1].dts - first_kf.dts
    } else {
        ((stream_info.time_base_den as f64) / fps).round().max(1.0) as i64
    };

    let dts_target_0 = if surviving.len() > 1 {
        ((surviving[1].dts - first_kf.pts) - avg_dur + min_cts_ticks).min(0)
    } else {
        ((first_kf.dts - first_kf.pts) + min_cts_ticks).min(0)
    };

    let reorder_frames = ((-dts_target_0 as f64) / (avg_dur.max(1) as f64))
        .round()
        .clamp(0.0, 2.0) as i32;

    // 1. Head segment: [eff_start, first_kf.pts)
    let head = if (first_kf.pts_time - eff_start) > snap_tol {
        Some(SmartHeadSegment {
            seek_arg: find_prime_seek(eff_start),
            start_time: eff_start,
            end_pts: Some(first_kf.pts),
            end_time: first_kf.pts_time,
            duration: (first_kf.pts_time - eff_start).max(0.001),
        })
    } else {
        None
    };

    // 2. Mid segment: [idx_first_kf, idx_last_kf) with leading RASL packets (pts < first_kf.pts) dropped
    let mid_seek = if fkf_idx == 0 && first_kf.pts_time <= seek_base + 0.5 {
        0.0
    } else {
        (first_kf.pts_time - seek_base - 0.05).max(0.0)
    };

    // MKV has no decode time for its first packets, and ffprobe and ffmpeg fill it in with a
    // rounding difference of a millisecond or so. An exact comparison then dropped the first
    // keyframe, and with it every frame up to the next one. Half a frame of room is safe: the
    // packet before the keyframe is a whole frame earlier.
    let first_dts_limit = first_kf.dts - avg_dur / 2;

    let (mid_bsf, mid_to, mid_dur) = if let Some(lkf_idx) = lkf_idx_opt {
        let last_kf = &packets[lkf_idx];
        let bsf = format!(
            "noise=drop='lt(dts,{})+lt(pts,{})+gte(dts,{})',setts=pts='PTS-{}':dts='if(eq(N,0),{},DTS-{}+{})'",
            first_dts_limit,
            first_kf.pts,
            last_kf.dts,
            first_kf.pts,
            dts_target_0,
            first_kf.pts,
            min_cts_ticks
        );
        (
            bsf,
            // Output -to with -copyts compares absolute timestamps.
            Some(last_kf.pts_time + 0.5),
            (last_kf.pts_time - first_kf.pts_time).max(0.001),
        )
    } else {
        let bsf = format!(
            "noise=drop='lt(dts,{})+lt(pts,{})',setts=pts='PTS-{}':dts='if(eq(N,0),{},DTS-{}+{})'",
            first_dts_limit,
            first_kf.pts,
            first_kf.pts,
            dts_target_0,
            first_kf.pts,
            min_cts_ticks
        );
        (
            bsf,
            None,
            (eff_end - first_kf.pts_time).max(0.001),
        )
    };

    let mid = Some(SmartMidSegment {
        seek_arg: mid_seek,
        to_time: mid_to,
        bsf_arg: mid_bsf,
        duration: mid_dur,
    });

    // 3. Tail segment: [tail_min_pkt.pts, eff_end)
    let tail = if let Some(lkf_idx) = lkf_idx_opt {
        let tail_min_pkt = packets[lkf_idx..]
            .iter()
            .min_by_key(|p| p.pts)
            .unwrap_or(&packets[lkf_idx]);
        if (eff_end - tail_min_pkt.pts_time) > snap_tol {
            Some(SmartTailSegment {
                seek_arg: find_prime_seek(tail_min_pkt.pts_time),
                start_pts: tail_min_pkt.pts,
                end_time: eff_end,
                duration: (eff_end - tail_min_pkt.pts_time).max(0.001),
            })
        } else {
            None
        }
    } else {
        None
    };

    SmartExportPlan {
        stream_info,
        timescale,
        reorder_frames,
        head,
        mid,
        tail,
        video_lead_in,
    }
}

pub fn get_smart_decode_anchor(
    source_file: &str,
    start: f64,
    metadata: &VideoMetadata,
) -> f64 {
    let epsilon = 0.001;
    if !metadata.keyframes.is_empty() {
        let mut anchor = 0.0;
        for &kf in &metadata.keyframes {
            if kf > start + epsilon {
                break;
            }
            anchor = kf;
        }
        if anchor > 0.0 || start < 5.0 {
            return anchor;
        }
    }

    if start <= 0.5 {
        return 0.0;
    }

    // Packet times are absolute, `start` counts from the file's start.
    let file_start = file_start_time(source_file);
    let window_start = (start + file_start - 30.0).max(0.0);
    let window_end = start + file_start + 2.0;
    let (_, packets) = probe_packets_window(source_file, window_start, window_end);
    let mut best_anchor = 0.0;
    for pkt in packets {
        let time = pkt.pts_time - file_start;
        if pkt.is_keyframe && time <= start + epsilon && time > best_anchor {
            best_anchor = time;
        }
    }
    best_anchor
}

#[allow(dead_code)]
pub fn find_interior_keyframes(
    source_file: &str,
    start: f64,
    end: f64,
    metadata: &VideoMetadata,
) -> Vec<f64> {
    let fps = if metadata.fps > 0.0 { metadata.fps } else { 30.0 };
    let snap_tol = 0.4 / fps;

    if !metadata.keyframes.is_empty() {
        let in_range: Vec<f64> = metadata
            .keyframes
            .iter()
            .copied()
            .filter(|&kf| kf >= start - snap_tol && kf <= end + snap_tol)
            .collect();
        if !in_range.is_empty() {
            return in_range;
        }
    }

    if end - start <= 0.2 {
        return Vec::new();
    }

    let (_, packets) = probe_packets_window(source_file, (start - 1.0).max(0.0), end + 1.0);
    let mut result = Vec::new();
    for pkt in packets {
        if pkt.is_keyframe && pkt.pts_time >= start - snap_tol && pkt.pts_time <= end + snap_tol {
            if !result.iter().any(|&existing: &f64| (existing - pkt.pts_time).abs() < 0.01) {
                result.push(pkt.pts_time);
            }
        }
    }
    result.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    result
}

#[allow(dead_code)]
pub fn are_smart_boundaries_safe(
    source_file: &str,
    start: f64,
    end: f64,
    metadata: &VideoMetadata,
) -> bool {
    let plan = plan_smart_export(source_file, start, end, metadata);
    plan.head.is_none() && plan.tail.is_none() && plan.mid.is_some()
}

/// Video codecs Smart mode can handle: the cut edges are re-encoded with an encoder of the same
/// codec, and everything between them is copied. MPEG-1/2 (DVD, TV recordings) and MPEG-4 Part 2
/// (DivX/Xvid) are supported except in AVI, whose packets carry no presentation timestamps.
pub fn smart_export_supported(metadata: &VideoMetadata) -> bool {
    let codec = metadata.video_codec.to_lowercase();
    // The FFmpeg that comes with the ARM build can't encode VP9.
    if codec == "vp9" && cfg!(target_arch = "aarch64") {
        return false;
    }
    if matches!(codec.as_str(), "h264" | "hevc" | "vp9" | "av1") {
        return true;
    }
    if matches!(codec.as_str(), "mpeg2video" | "mpeg1video" | "mpeg4") {
        let ext = std::path::Path::new(&metadata.file_path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        return ext != "avi";
    }
    false
}

/// Encoders without a CRF mode: quality is set with a fixed quantizer (`-q:v`, lower = better).
fn is_qscale_encoder(encoder: &str) -> bool {
    matches!(encoder, "mpeg2video" | "mpeg1video" | "mpeg4")
}

pub fn get_smart_encoder_and_crf(
    settings: &crate::state::ExportSettings,
    metadata: &VideoMetadata,
) -> (String, String) {
    let codec = metadata.video_codec.to_lowercase();
    let requested = settings.video_encoder.to_lowercase();
    let src_pix_fmt = metadata
        .streams
        .iter()
        .find(|s| s.codec_type == "video")
        .and_then(|s| s.pix_fmt.as_deref())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_8bit_420 = src_pix_fmt.is_empty()
        || matches!(src_pix_fmt.as_str(), "yuv420p" | "yuvj420p" | "nv12");
    let is_8_or_10bit_420 = is_8bit_420
        || matches!(src_pix_fmt.as_str(), "yuv420p10le" | "yuv420p10be" | "p010le" | "p010be");
    let dims_ok_h264_hw = metadata.width == 0
        || metadata.height == 0
        || (metadata.width.max(metadata.height) <= 4096 && metadata.width.min(metadata.height) >= 160);
    let dims_ok_hevc_hw = metadata.width == 0
        || metadata.height == 0
        || (metadata.width.max(metadata.height) <= 8192 && metadata.width.min(metadata.height) >= 160);

    let encoder = if codec.contains("hevc") || codec.contains("h265") {
        // Smart edges must match the source's pixel format: fall back to libx265 when the source
        // uses 4:2:2/4:4:4/12-bit/RGB or dimensions outside hardware encoder limits.
        if !is_8_or_10bit_420 || !dims_ok_hevc_hw {
            "libx265".to_string()
        } else if requested.contains("nvenc") {
            "hevc_nvenc".to_string()
        } else if requested.contains("qsv") {
            "hevc_qsv".to_string()
        } else if requested.contains("amf") {
            "hevc_amf".to_string()
        } else {
            "libx265".to_string()
        }
    } else if codec.contains("vp9") {
        "libvpx-vp9".to_string()
    } else if codec.contains("av1") {
        "libsvtav1".to_string()
    } else if codec == "mpeg2video" || codec == "mpeg1video" || codec == "mpeg4" {
        // Same codec as the source, so the re-encoded edges can be joined to the copied middle.
        codec.clone()
    } else {
        // Hardware H.264 encoders only accept 8-bit 4:2:0 within 160..=4096px; fall back to
        // libx264 for 10-bit H.264 (High 10), 4:2:2/4:4:4, or >4K/tiny clips.
        if !is_8bit_420 || !dims_ok_h264_hw {
            "libx264".to_string()
        } else if requested.contains("nvenc") {
            "h264_nvenc".to_string()
        } else if requested.contains("qsv") {
            "h264_qsv".to_string()
        } else if requested.contains("amf") {
            "h264_amf".to_string()
        } else {
            "libx264".to_string()
        }
    };

    if is_qscale_encoder(&encoder) {
        let q = match settings.smart_quality.as_str() {
            "low" => "5",
            "normal" => "3",
            _ => "2",
        };
        return (encoder, q.to_string());
    }

    let crf = match settings.smart_quality.as_str() {
        "low" => "23",
        "normal" => "18",
        "high" => "14",
        "highest" => "8",
        "ultra" => "3",
        "lossless" => "0",
        _ => "18",
    };

    (encoder, crf.to_string())
}

/// Translates a generic x264-style preset name (`ultrafast` … `veryslow`) into the
/// speed/preset arguments that the given encoder actually understands.
///
/// FFmpeg encoders do not share a common `-preset` vocabulary:
/// - `libx264` / `libx265` / `*_qsv`: x264-style names (QSV lacks `ultrafast`/`superfast`)
/// - `*_nvenc`: `p1` … `p7`
/// - `libsvtav1`: an integer `-2` … `13` (passing `fast` makes FFmpeg fail with
///   "Unable to parse option value \"fast\"")
/// - `libvpx-vp9`: no `-preset`; speed is controlled with `-deadline` + `-cpu-used`
/// - `*_amf`: `speed` / `balanced` / `quality`
pub fn encoder_preset_args(encoder: &str, preset: &str) -> Vec<String> {
    let enc = encoder.to_lowercase();
    let p = preset.trim().to_lowercase();
    let p = if p.is_empty() { "medium".to_string() } else { p };

    // Normalize NVENC-style p1..p7 into an x264-like speed rank (0 = fastest .. 8 = slowest)
    let rank: usize = match p.as_str() {
        "ultrafast" | "p1" => 0,
        "superfast" => 1,
        "veryfast" | "p2" => 2,
        "faster" | "p3" => 3,
        "fast" => 4,
        "medium" | "p4" => 5,
        "slow" | "p5" => 6,
        "slower" | "p6" => 7,
        "veryslow" | "p7" => 8,
        _ => 5,
    };
    let s = |v: &str| v.to_string();

    if enc.contains("nvenc") {
        let nv = ["p1", "p1", "p2", "p3", "p3", "p4", "p5", "p6", "p7"][rank];
        vec![s("-preset"), s(nv)]
    } else if enc.contains("qsv") {
        let q = ["veryfast", "veryfast", "veryfast", "faster", "fast", "medium", "slow", "slower", "veryslow"][rank];
        vec![s("-preset"), s(q)]
    } else if enc.contains("amf") {
        let a = if rank <= 3 { "speed" } else if rank <= 5 { "balanced" } else { "quality" };
        vec![s("-quality"), s(a)]
    } else if enc == "libsvtav1" {
        // SVT-AV1 v3+ maps presets above 10 down to 10, so cap there.
        let svt = ["10", "10", "10", "9", "8", "6", "5", "4", "2"][rank];
        vec![s("-preset"), s(svt)]
    } else if enc.starts_with("libvpx") {
        let cpu = ["8", "7", "6", "5", "4", "3", "2", "1", "0"][rank];
        // `-b:v 0` is required for libvpx to treat `-crf` as true constant-quality mode.
        vec![
            s("-deadline"), s("good"),
            s("-cpu-used"), s(cpu),
            s("-row-mt"), s("1"),
            s("-b:v"), s("0"),
        ]
    } else if enc == "libx264" || enc == "libx265" {
        let x = ["ultrafast", "superfast", "veryfast", "faster", "fast", "medium", "slow", "slower", "veryslow"][rank];
        vec![s("-preset"), s(x)]
    } else {
        // Unknown encoder: don't risk passing an option it may reject.
        Vec::new()
    }
}

#[allow(clippy::too_many_arguments)]
/// MP4/MOV outputs get `-movflags +faststart`: the index (moov) goes to the start of the file, so
/// players can begin playing immediately instead of reading to the end first (a black screen on
/// big files). Inserted right before the output path, which must be the last argument.
/// Options every final output gets (the output path is the last argument):
/// - `-ignore_unknown`: tracks of an unknown type (camera telemetry, odd TS streams) are skipped
///   instead of making the export fail.
/// - `-max_muxing_queue_size`: files with subtitles, attachments or long gaps between packets don't
///   fail with "Too many packets buffered for output stream".
/// - `-tag:v hvc1` for HEVC in MP4/MOV: FFmpeg writes `hev1` by default, which Apple players
///   (QuickTime, iPhone, Photos, Final Cut, Safari) refuse. Not when the command sets its own tag.
/// - `-map_metadata 0`: keeps the original's metadata, recording date included.
/// - `+faststart` for MP4/MOV: playback can start before the whole file is read.
pub(crate) fn prepare_output_args(args: &mut Vec<String>, output_path: &str) {
    if args.last().map(|a| a != output_path).unwrap_or(true) {
        return;
    }
    if !args.iter().any(|a| a == "-ignore_unknown") {
        let at = if args.first().map(|a| a == "-y").unwrap_or(false) { 1 } else { 0 };
        args.insert(at, "-ignore_unknown".to_string());
    }
    if !args.iter().any(|a| a == "-max_muxing_queue_size") {
        let at = args.len() - 1;
        args.insert(at, "4096".to_string());
        args.insert(at, "-max_muxing_queue_size".to_string());
    }
    // FFmpeg's automatic metadata copy leaves out creation_time (the recording date); asking for
    // the first input's metadata explicitly keeps it.
    if !args.iter().any(|a| a.starts_with("-map_metadata")) {
        let at = args.len() - 1;
        args.insert(at, "0".to_string());
        args.insert(at, "-map_metadata".to_string());
    }
    let ext = std::path::Path::new(output_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    // Merge parts are temporary and get joined (and faststarted) afterwards.
    let is_temp_part = std::path::Path::new(output_path)
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.starts_with("hybridcut_part_"))
        .unwrap_or(false);
    if is_temp_part || !matches!(ext.as_str(), "mp4" | "m4v" | "mov") {
        return;
    }
    let has_tag = args.iter().any(|a| a.starts_with("-tag:v") || a == "-vtag");
    if !has_tag && output_is_hevc(args) {
        let at = args.len() - 1;
        args.insert(at, "hvc1".to_string());
        args.insert(at, "-tag:v".to_string());
    }
    if !args.iter().any(|a| a == "-movflags") {
        let at = args.len() - 1;
        args.insert(at, "+faststart".to_string());
        args.insert(at, "-movflags".to_string());
    }
}

/// HDR10 brightness information of a source (mastering display and content light level), as
/// x265 options, so re-encoded HDR10 video keeps it. None when the source has none.
pub fn hdr10_x265_params(source_file: &str) -> Option<String> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Option<String>>>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Some(hit) = cache.lock().ok().and_then(|c| c.get(source_file).cloned()) {
        return hit;
    }
    let mut cmd = Command::new(crate::media::probe::get_ffprobe_path());
    cmd.args([
        "-v", "error", "-select_streams", "v:0", "-read_intervals", "%+#1", "-show_frames",
        "-show_entries", "frame=side_data_list", "-of", "json",
    ])
    .arg(source_file);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let result = cmd.output().ok().and_then(|out| {
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
        let side = json["frames"][0]["side_data_list"].as_array()?.clone();
        // "34000/50000" -> 0.68
        let num = |v: &serde_json::Value| -> Option<f64> {
            let t = v.as_str()?;
            let (a, b) = t.split_once('/').unwrap_or((t, "1"));
            let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
            if b == 0.0 { None } else { Some(a / b) }
        };
        let md = side.iter().find(|d| d["side_data_type"] == "Mastering display metadata")?;
        // x265 units: chromaticity in 0.00002, luminance in 0.0001 cd/m².
        let c = |k: &str| num(&md[k]).map(|v| (v * 50000.0).round() as u64);
        let l = |k: &str| num(&md[k]).map(|v| (v * 10000.0).round() as u64);
        let mut params = format!(
            "hdr10=1:master-display=G({},{})B({},{})R({},{})WP({},{})L({},{})",
            c("green_x")?, c("green_y")?, c("blue_x")?, c("blue_y")?, c("red_x")?, c("red_y")?,
            c("white_point_x")?, c("white_point_y")?, l("max_luminance")?, l("min_luminance")?
        );
        if let Some(cll) = side.iter().find(|d| d["side_data_type"] == "Content light level metadata") {
            if let (Some(mc), Some(ma)) = (cll["max_content"].as_u64(), cll["max_average"].as_u64()) {
                params.push_str(&format!(":max-cll={},{}", mc, ma));
            }
        }
        Some(params)
    });
    if let Ok(mut c) = cache.lock() {
        c.insert(source_file.to_string(), result.clone());
    }
    result
}

/// True when the command writes HEVC video: encodes with an HEVC encoder, or copies the video of
/// an HEVC input.
fn output_is_hevc(args: &[String]) -> bool {
    if args.iter().any(|a| a == "-vn") {
        return false;
    }
    let last_value = |keys: &[&str]| {
        args.windows(2)
            .filter(|w| keys.contains(&w[0].as_str()))
            .map(|w| w[1].to_ascii_lowercase())
            .last()
    };
    let codec = last_value(&["-c:v", "-c:v:0", "-vcodec", "-codec:v"]).or_else(|| last_value(&["-c", "-codec"]));
    match codec.as_deref() {
        Some(c) if c.contains("265") || c.contains("hevc") => true,
        Some("copy") => first_input_video_codec(args).as_deref() == Some("hevc"),
        _ => false,
    }
}

/// Video codec of the command's first input (for a concat list: its first file).
fn first_input_video_codec(args: &[String]) -> Option<String> {
    let input = args.windows(2).find(|w| w[0] == "-i").map(|w| w[1].clone())?;
    let path = if input.to_ascii_lowercase().ends_with(".txt") {
        let list = std::fs::read_to_string(&input).ok()?;
        let line = list.lines().find(|l| l.trim_start().starts_with("file "))?;
        let quoted = line.trim_start().trim_start_matches("file ").trim();
        quoted.trim_matches('\'').replace("'\\''", "'")
    } else {
        input
    };
    let mut cmd = Command::new(crate::media::probe::get_ffprobe_path());
    cmd.args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=codec_name", "-of", "csv=p=0"])
        .arg(&path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let out = cmd.output().ok()?;
    let codec = String::from_utf8_lossy(&out.stdout).trim().to_ascii_lowercase();
    if codec.is_empty() { None } else { Some(codec) }
}

/// A clip looped with "Loop clip" in the cut list plays its own content, [start, loop_end),
/// over and over until its end. Returns (loop_end, clip length) for such a clip, None otherwise.
fn clip_loop(seg: &crate::state::Segment, fps: f64) -> Option<(f64, f64)> {
    let loop_end = seg.loop_end?;
    let frame = 1.0 / fps.max(1.0);
    if loop_end > seg.start + frame && seg.end > loop_end + frame / 2.0 {
        Some((loop_end, seg.end - seg.start))
    } else {
        None
    }
}

/// Plays `base_path` over and over until it lasts `total` seconds (stream copy, no quality loss).
#[allow(clippy::too_many_arguments)]
fn loop_file_to<F>(
    ffmpeg_bin: &std::path::Path,
    base_path: &str,
    base_length: f64,
    total: f64,
    fps: f64,
    target_path: &str,
    cur_offset: f64,
    total_cut_duration: f64,
    progress_cb: &F,
) -> Result<(), String>
where
    F: Fn(f64) + Send + Sync,
{
    // Half a frame short, so the first frame of a further repeat isn't included.
    let length = (total - 0.5 / fps.max(1.0)).max(0.001);
    // A whole number of repeats needs no cut at the end. A cut there can leave a wrong frame or two.
    let repeats = (total / base_length.max(0.001)).round().max(1.0);
    let whole = (total - repeats * base_length).abs() < 0.5 / fps.max(1.0);
    let mut args: Vec<String> = vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-stream_loop".to_string(),
        if whole { format!("{}", repeats as u64 - 1) } else { "-1".to_string() },
        "-i".to_string(),
        base_path.to_string(),
    ];
    if !whole {
        args.extend(["-t".to_string(), format!("{:.3}", length)]);
    }
    args.extend([
        "-map".to_string(),
        "0".to_string(),
        "-c".to_string(),
        "copy".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        target_path.to_string(),
    ]);
    prepare_output_args(&mut args, target_path);
    run_ffmpeg_command(
        ffmpeg_bin,
        "Loop Clip",
        &args,
        Some(target_path),
        cur_offset,
        length,
        total_cut_duration,
        progress_cb,
    )
}

/// Runs one command. When it fails or is cancelled, the unfinished file it made is deleted.
fn run_ffmpeg_command<F>(
    ffmpeg_bin: &std::path::Path,
    title: &str,
    args: &[String],
    target_path: Option<&str>,
    cur_offset: f64,
    seg_duration: f64,
    total_cut_duration: f64,
    progress_cb: &F,
) -> Result<(), String>
where
    F: Fn(f64) + Send + Sync,
{
    // Only a file this command makes itself: never one that was already there.
    let unfinished = target_path.filter(|p| !std::path::Path::new(p).exists());
    let result = run_ffmpeg_command_inner(
        ffmpeg_bin, title, args, target_path, cur_offset, seg_duration, total_cut_duration, progress_cb,
    );
    if let (Err(_), Some(path)) = (&result, unfinished) {
        let _ = std::fs::remove_file(path);
    }
    result
}

fn run_ffmpeg_command_inner<F>(
    ffmpeg_bin: &std::path::Path,
    title: &str,
    args: &[String],
    target_path: Option<&str>,
    cur_offset: f64,
    seg_duration: f64,
    total_cut_duration: f64,
    progress_cb: &F,
) -> Result<(), String>
where
    F: Fn(f64) + Send + Sync,
{
    if CUT_CANCELLED.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("Job was cancelled".to_string());
    }

    while CUT_PAUSED.load(std::sync::atomic::Ordering::SeqCst) {
        if CUT_CANCELLED.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("Job was cancelled".to_string());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    // Ensure -hide_banner is always present in FFmpeg command arguments
    let effective_args: Vec<String> = if !args.iter().any(|a| a == "-hide_banner") {
        let mut v = Vec::with_capacity(args.len() + 1);
        if let Some(first) = args.first() {
            if first == "-y" {
                v.push("-y".to_string());
                v.push("-hide_banner".to_string());
                v.extend(args[1..].iter().cloned());
            } else {
                v.push("-hide_banner".to_string());
                v.extend(args.iter().cloned());
            }
        } else {
            v.push("-hide_banner".to_string());
        }
        v
    } else {
        args.to_vec()
    };
    let mut effective_args = effective_args;
    if let Some(tp) = target_path {
        prepare_output_args(&mut effective_args, tp);
    }

    let tracked_id = crate::media::command_log::start_command(
        title,
        &ffmpeg_bin.to_string_lossy(),
        &effective_args,
        target_path.map(|s| s.to_string()),
    );

    let mut cmd = Command::new(ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.args(&effective_args);
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let err_msg = format!("FFmpeg execution failed: {}", e);
            crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
            return Err(err_msg);
        }
    };

    if let Ok(mut guard) = ACTIVE_CUT_PID.lock() {
        *guard = Some(child.id());
        if CUT_PAUSED.load(std::sync::atomic::Ordering::SeqCst) {
            suspend_process_by_pid(child.id());
        }
    }

    let stderr_handle = child.stderr.take().map(|stderr| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = std::io::Read::read_to_end(&mut std::io::BufReader::new(stderr), &mut buf);
            buf
        })
    });

    if let Some(stdout) = child.stdout.take() {
        use std::io::BufRead;
        let reader = std::io::BufReader::new(stdout);
        for line_res in reader.lines() {
            if CUT_CANCELLED.load(std::sync::atomic::Ordering::SeqCst) {
                if let Ok(mut guard) = ACTIVE_CUT_PID.lock() {
                    *guard = None;
                }
                // Really ended, so its file is no longer in use.
                let _ = child.kill();
                let _ = child.wait();
                crate::media::command_log::fail_command(&tracked_id, "Job was cancelled", None);
                return Err("Job was cancelled".to_string());
            }
            if let Ok(l) = line_res {
                let trimmed = l.trim();
                if let Some(val_str) = trimmed.strip_prefix("out_time_us=") {
                    if let Ok(us) = val_str.parse::<i64>() {
                        if us > 0 && us < 100_000_000_000_000 {
                            let sec = us as f64 / 1_000_000.0;
                            let processed = (cur_offset + sec.min(seg_duration)).min(total_cut_duration);
                            let pct = ((processed / total_cut_duration) * 100.0).clamp(0.0, 99.5);
                            progress_cb(pct);
                        }
                    }
                } else if let Some(val_str) = trimmed.strip_prefix("out_time=") {
                    if !val_str.starts_with('-') {
                        let parts: Vec<&str> = val_str.split(':').collect();
                        if parts.len() == 3 {
                            let h: f64 = parts[0].parse().unwrap_or(0.0);
                            let m: f64 = parts[1].parse().unwrap_or(0.0);
                            let s: f64 = parts[2].parse().unwrap_or(0.0);
                            let sec = h * 3600.0 + m * 60.0 + s;
                            if sec > 0.0 {
                                let processed = (cur_offset + sec.min(seg_duration)).min(total_cut_duration);
                                let pct = ((processed / total_cut_duration) * 100.0).clamp(0.0, 99.5);
                                progress_cb(pct);
                            }
                        }
                    }
                }
            }
        }
    }

    let status = match child.wait() {
        Ok(s) => s,
        Err(e) => {
            if let Ok(mut guard) = ACTIVE_CUT_PID.lock() {
                *guard = None;
            }
            let err_msg = format!("FFmpeg wait error: {}", e);
            crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
            return Err(err_msg);
        }
    };

    if let Ok(mut guard) = ACTIVE_CUT_PID.lock() {
        *guard = None;
    }

    if CUT_CANCELLED.load(std::sync::atomic::Ordering::SeqCst) {
        crate::media::command_log::fail_command(&tracked_id, "Job was cancelled", None);
        return Err("Job was cancelled".to_string());
    }

    let stderr_bytes = stderr_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    if !status.success() {
        let raw_err = String::from_utf8_lossy(&stderr_bytes);
        let err_msg = clean_ffmpeg_error(&raw_err);
        crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
        return Err(err_msg);
    }

    crate::media::command_log::complete_command(
        &tracked_id,
        Some(format!("Completed: {}", title)),
    );

    Ok(())
}

/// Last `crop=w:h:x:y` reported by ffmpeg's cropdetect, in pixels.
fn cropdetect_pixels(stderr: &str) -> Option<(u32, u32, u32, u32)> {
    let mut latest_crop = None;
    for line in stderr.lines() {
        if let Some(idx) = line.find("crop=") {
            let rest = &line[idx + 5..];
            let token = rest
                .split(|c: char| !(c.is_ascii_digit() || c == ':'))
                .next()
                .unwrap_or("");
            let parts: Vec<&str> = token.split(':').collect();
            if parts.len() == 4 {
                if let (Ok(w), Ok(h), Ok(x), Ok(y)) = (
                    parts[0].parse::<u32>(),
                    parts[1].parse::<u32>(),
                    parts[2].parse::<u32>(),
                    parts[3].parse::<u32>(),
                ) {
                    if w > 0 && h > 0 {
                        latest_crop = Some((w, h, x, y));
                    }
                }
            }
        }
    }
    latest_crop
}

/// Video size from ffmpeg's "Stream #... Video: ... 1920x1080" line (when the caller doesn't know it).
fn stream_size_from_stderr(stderr: &str) -> Option<(u32, u32)> {
    for line in stderr.lines() {
        if line.contains("Stream #") && line.contains("Video:") {
            for token in line.split(|c: char| c == ' ' || c == ',' || c == '[') {
                if let Some((w_str, h_str)) = token.split_once('x') {
                    if let (Ok(w), Ok(h)) = (w_str.parse::<u32>(), h_str.parse::<u32>()) {
                        if w > 100 && h > 100 {
                            return Some((w, h));
                        }
                    }
                }
            }
        }
    }
    None
}

/// Pixel crop -> normalized crop, or None when there's nothing worth removing.
fn normalize_crop(
    (crop_w, crop_h, crop_x, crop_y): (u32, u32, u32, u32),
    src_w: u32,
    src_h: u32,
) -> Option<crate::state::CropRect> {
    if src_w == 0 || src_h == 0 {
        return None;
    }
    // No removable black borders if crop covers original dimensions or border is negligible (<= 16px)
    if (crop_w >= src_w && crop_h >= src_h)
        || ((src_w - crop_w.min(src_w)) <= 16 && (src_h - crop_h.min(src_h)) <= 16)
    {
        return None;
    }
    // Guard against all-black frames or dark scene artifacts where crop shrinks to a tiny sliver (< 25% of frame)
    if crop_w < src_w / 4 || crop_h < src_h / 4 {
        return None;
    }
    let norm_x = (crop_x as f64 / src_w as f64).clamp(0.0, 1.0);
    let norm_y = (crop_y as f64 / src_h as f64).clamp(0.0, 1.0);
    let norm_w = (crop_w as f64 / src_w as f64).clamp(0.01, 1.0);
    let norm_h = (crop_h as f64 / src_h as f64).clamp(0.01, 1.0);
    if norm_w >= 0.985 && norm_h >= 0.985 {
        return None;
    }
    Some(crate::state::CropRect {
        x: norm_x,
        y: norm_y,
        width: norm_w,
        height: norm_h,
    })
}

#[cfg(test)]
pub fn parse_cropdetect_output(
    stderr: &str,
    orig_width: u32,
    orig_height: u32,
) -> Option<crate::state::CropRect> {
    let crop = cropdetect_pixels(stderr)?;
    let (src_w, src_h) = if orig_width == 0 || orig_height == 0 {
        stream_size_from_stderr(stderr)?
    } else {
        (orig_width, orig_height)
    };
    normalize_crop(crop, src_w, src_h)
}

/// cropdetect on a short stretch starting at `seek_time`: the area with picture there, in pixels,
/// plus the video size ffmpeg reported.
fn run_cropdetect_sample(
    ffmpeg_bin: &std::path::Path,
    source_file: &str,
    seek_time: &str,
) -> Option<((u32, u32, u32, u32), Option<(u32, u32)>)> {
    let args = [
        "-hide_banner",
        "-ss",
        seek_time,
        "-i",
        source_file,
        "-an",
        "-sn",
        "-threads",
        "2",
        "-vf",
        "cropdetect=24:2:0",
        "-frames:v",
        "25",
        "-f",
        "null",
        "-",
    ];

    let mut cmd = Command::new(ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }

    let output = cmd.args(&args).output().ok()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    Some((cropdetect_pixels(&stderr)?, stream_size_from_stderr(&stderr)))
}

/// Black borders that are black in the WHOLE video. A single spot isn't enough: scenes can be dark
/// at the edges, and some videos change shape partway (letterboxed intro, full-frame rest).
/// cropdetect runs at 10 spots spread over the video and only what is black at all of them is
/// cropped (the union of the picture areas). Completely dark spots are ignored.
pub fn detect_black_border_crop(
    source_file: &str,
    width: u32,
    height: u32,
    duration: f64,
) -> Option<crate::state::CropRect> {
    let ffmpeg_bin = get_ffmpeg_path();
    if !std::path::Path::new(source_file).exists() {
        return None;
    }

    let seeks: Vec<String> = if duration > 20.0 {
        (0..10)
            .map(|i| format!("{:.3}", duration * (0.05 + 0.10 * i as f64)))
            .collect()
    } else {
        vec!["0".to_string()]
    };

    let tracked_id = crate::media::command_log::start_command(
        "Detect Black Borders",
        &ffmpeg_bin.to_string_lossy(),
        &[
            "-vf".to_string(),
            "cropdetect=24:2:0".to_string(),
            format!("({} spots: {})", seeks.len(), seeks.join(", ")),
        ],
        None,
    );

    // Run the spots in parallel; each ffmpeg only decodes 25 frames.
    let samples: Vec<((u32, u32, u32, u32), Option<(u32, u32)>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = seeks
            .iter()
            .map(|t| {
                let bin = ffmpeg_bin.clone();
                let file = source_file.to_string();
                let t = t.clone();
                scope.spawn(move || run_cropdetect_sample(&bin, &file, &t))
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
    });

    let (src_w, src_h) = if width > 0 && height > 0 {
        (width, height)
    } else {
        match samples.iter().find_map(|(_, size)| *size) {
            Some(sz) => sz,
            None => {
                crate::media::command_log::complete_command(&tracked_id, Some("Could not read the video size.".to_string()));
                return None;
            }
        }
    };

    // Union of the picture areas, skipping spots that were (almost) entirely dark.
    let mut union: Option<(u32, u32, u32, u32)> = None; // x0, y0, x1, y1
    for ((w, h, x, y), _) in &samples {
        if *w < src_w / 4 || *h < src_h / 4 {
            continue;
        }
        let (x0, y0, x1, y1) = (*x, *y, (*x + *w).min(src_w), (*y + *h).min(src_h));
        union = Some(match union {
            None => (x0, y0, x1, y1),
            Some((ux0, uy0, ux1, uy1)) => (ux0.min(x0), uy0.min(y0), ux1.max(x1), uy1.max(y1)),
        });
    }

    let detected = union.and_then(|(x0, y0, x1, y1)| {
        normalize_crop((x1.saturating_sub(x0), y1.saturating_sub(y0), x0, y0), src_w, src_h)
    });

    if let Some(crop) = detected {
        crate::media::command_log::complete_command(
            &tracked_id,
            Some(format!(
                "Black borders detected (normalized: x={:.3}, y={:.3}, w={:.3}, h={:.3})",
                crop.x, crop.y, crop.width, crop.height
            )),
        );
        Some(crop)
    } else {
        crate::media::command_log::complete_command(
            &tracked_id,
            Some("No removable black borders detected; keeping original frame.".to_string()),
        );
        None
    }
}

/// HybridCut's own folder for joined (appended) videos. The user never sees these files: they are
/// deleted when the video is closed or another one is opened, and leftovers at the next start.
pub fn append_work_dir() -> std::path::PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("HybridCut")
        .join("Append")
}

/// True when `path` is a joined video in HybridCut's own folder.
pub fn is_append_work_file(path: &str) -> bool {
    std::path::Path::new(path).starts_with(append_work_dir())
}

/// Original folder of each joined working file (where the user's first video is).
static APPEND_ORIGINS: std::sync::Mutex<Option<std::collections::HashMap<String, std::path::PathBuf>>> =
    std::sync::Mutex::new(None);

/// The folder the user thinks of as "next to the video": for a joined working file that's the
/// original video's folder, otherwise the file's own folder. Used for exports and snapshots.
pub fn user_dir_for(path: &str) -> std::path::PathBuf {
    if let Ok(g) = APPEND_ORIGINS.lock() {
        if let Some(dir) = g.as_ref().and_then(|m| m.get(path)) {
            return dir.clone();
        }
    }
    std::path::Path::new(path).parent().map(|p| p.to_path_buf()).unwrap_or_default()
}

/// The real files each joined working file was made from, in order.
static APPEND_SOURCES: std::sync::Mutex<Option<std::collections::HashMap<String, Vec<String>>>> =
    std::sync::Mutex::new(None);

/// Source files of a joined working file (None for an ordinary video).
pub fn append_sources_for(path: &str) -> Option<Vec<String>> {
    APPEND_SOURCES
        .lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(path).cloned()))
}

/// Deletes a joined working file (and its folder). Ignores anything outside HybridCut's folder.
pub fn remove_append_work_file(path: &str) {
    if !is_append_work_file(path) {
        return;
    }
    let p = std::path::Path::new(path);
    if let Some(dir) = p.parent() {
        if dir != append_work_dir().as_path() && dir.starts_with(append_work_dir()) {
            let _ = std::fs::remove_dir_all(dir);
        } else {
            let _ = std::fs::remove_file(p);
        }
    }
    if let Ok(mut g) = APPEND_ORIGINS.lock() {
        if let Some(m) = g.as_mut() {
            m.remove(path);
        }
    }
    if let Ok(mut g) = APPEND_SOURCES.lock() {
        if let Some(m) = g.as_mut() {
            m.remove(path);
        }
    }
}

/// Removes joined working files left from an earlier session.
pub fn clear_append_work_dir() {
    let _ = std::fs::remove_dir_all(append_work_dir());
}

fn file_label(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_string()
}

fn main_video_stream(p: &crate::media::probe::ProbeResult) -> Option<&crate::media::probe::StreamInfo> {
    p.streams.iter().find(|s| s.codec_type == "video" && !s.is_attached_pic)
}

/// Why `other` can't be joined to `base` without re-encoding, or None when it can.
fn append_mismatch(base: &crate::media::probe::ProbeResult, other: &crate::media::probe::ProbeResult) -> Option<String> {
    let (bv, ov) = match (main_video_stream(base), main_video_stream(other)) {
        (Some(b), Some(o)) => (b, o),
        (Some(_), None) => return Some("it has no video".to_string()),
        _ => return Some("the open file has no video".to_string()),
    };
    if !bv.codec_name.eq_ignore_ascii_case(&ov.codec_name) {
        return Some(format!("video codec differs ({} vs {})", bv.codec_name, ov.codec_name));
    }
    if bv.width != ov.width || bv.height != ov.height {
        return Some(format!(
            "frame size differs ({}×{} vs {}×{})",
            bv.width.unwrap_or(0), bv.height.unwrap_or(0), ov.width.unwrap_or(0), ov.height.unwrap_or(0)
        ));
    }
    if bv.pix_fmt != ov.pix_fmt {
        return Some(format!(
            "pixel format differs ({} vs {})",
            bv.pix_fmt.as_deref().unwrap_or("?"), ov.pix_fmt.as_deref().unwrap_or("?")
        ));
    }
    if let (Some(bf), Some(of)) = (bv.fps, ov.fps) {
        if (bf - of).abs() > 0.01 {
            return Some(format!("frame rate differs ({:.3} vs {:.3} fps)", bf, of));
        }
    }
    if base.rotation != other.rotation {
        return Some("rotation differs".to_string());
    }
    let ba: Vec<_> = base.streams.iter().filter(|s| s.codec_type == "audio").collect();
    let oa: Vec<_> = other.streams.iter().filter(|s| s.codec_type == "audio").collect();
    if ba.len() != oa.len() {
        return Some(format!("number of audio tracks differs ({} vs {})", ba.len(), oa.len()));
    }
    for (b, o) in ba.iter().zip(oa.iter()) {
        if !b.codec_name.eq_ignore_ascii_case(&o.codec_name) {
            return Some(format!("audio codec differs ({} vs {})", b.codec_name, o.codec_name));
        }
        if b.sample_rate != o.sample_rate || b.channels != o.channels {
            return Some("audio sample rate or channels differ".to_string());
        }
    }
    let bs = base.streams.iter().filter(|s| s.codec_type == "subtitle").count();
    let os = other.streams.iter().filter(|s| s.codec_type == "subtitle").count();
    if bs != os {
        return Some(format!("number of subtitle tracks differs ({} vs {})", bs, os));
    }
    None
}

/// Checks the files before appending. Ok(None): they can be joined losslessly. Ok(Some(reason)):
/// they differ, so the joined video must be re-encoded. Err: a file couldn't be read.
pub fn check_append(base_path: &str, others: &[String]) -> Result<Option<String>, String> {
    let base = crate::media::probe::probe_video(base_path)
        .map_err(|e| format!("Could not read {}: {}", file_label(base_path), e))?;
    if main_video_stream(&base).is_none() {
        return Err("The open file has no video track.".to_string());
    }
    for path in others {
        let other = crate::media::probe::probe_video(path)
            .map_err(|e| format!("Could not read {}: {}", file_label(path), e))?;
        if let Some(why) = append_mismatch(&base, &other) {
            return Ok(Some(format!("{}: {}", file_label(path), why)));
        }
    }
    Ok(None)
}

pub struct AppendResult {
    pub output_path: String,
    /// Durations of the open video and each appended file, in timeline order.
    pub part_durations: Vec<f64>,
}

/// Joins `others` onto the end of `base_path` into a new file next to it (`name_appended.ext`).
/// `reencode` false: lossless concat (stream copy). true: everything is re-encoded with the export
/// panel's encoder and quality; appended videos are scaled/padded to the open video's frame size
/// and frame rate, audio is converted to match, and files without audio get silence.
pub fn append_videos<F>(
    base_path: &str,
    others: &[String],
    reencode: bool,
    settings: &crate::state::ExportSettings,
    progress_cb: F,
) -> Result<AppendResult, String>
where
    F: Fn(f64) + Send + Sync,
{
    use std::path::Path;
    CUT_CANCELLED.store(false, std::sync::atomic::Ordering::SeqCst);
    CUT_PAUSED.store(false, std::sync::atomic::Ordering::SeqCst);

    let mut all: Vec<String> = vec![base_path.to_string()];
    all.extend(others.iter().cloned());
    let mut probes = Vec::new();
    for path in &all {
        probes.push(
            crate::media::probe::probe_video(path)
                .map_err(|e| format!("Could not read {}: {}", file_label(path), e))?,
        );
    }
    let durations: Vec<f64> = probes.iter().map(|p| p.duration.max(0.0)).collect();
    let total: f64 = durations.iter().sum::<f64>().max(0.001);
    let base = &probes[0];
    let bv = main_video_stream(base).ok_or_else(|| "The open file has no video track.".to_string())?;

    // Output next to the open video: name_appended.ext (name_appended_2.ext ... if taken).
    let base_p = Path::new(base_path);
    let origin_dir = user_dir_for(base_path);
    let stem = base_p.file_stem().and_then(|s| s.to_str()).unwrap_or("video").to_string();
    let base_ext = base_p.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_ascii_lowercase();
    let ext = if reencode && !matches!(base_ext.as_str(), "mp4" | "m4v" | "mov" | "mkv") {
        "mkv".to_string()
    } else {
        base_ext.clone()
    };
    // Hidden working file, keeping the original name (so exports are named after it):
    // <HybridCut folder>/Append/<unique>/<name>.<ext>
    let work_sub = append_work_dir().join(format!(
        "{}_{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
    ));
    std::fs::create_dir_all(&work_sub).map_err(|e| format!("Could not create HybridCut's working folder: {}", e))?;
    let out = work_sub.join(format!("{}.{}", stem, ext));
    let out_str = out.to_string_lossy().to_string();
    let ffmpeg_bin = get_ffmpeg_path();

    if !reencode {
        // Files can store time in different units (e.g. audio 1/441000 vs 1/44100). The concat
        // demuxer copies timestamps without converting them, which stretched one part's audio 10x.
        // So every part is first re-saved losslessly into the same container with the same units,
        // then those copies are joined.
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp_dir = std::env::temp_dir();
        let is_mkv = matches!(ext.as_str(), "mkv" | "mka");
        let part_ext = if is_mkv { "mkv" } else { "mp4" };
        let mut parts: Vec<std::path::PathBuf> = Vec::new();
        let cleanup = |parts: &[std::path::PathBuf]| {
            for p in parts {
                let _ = std::fs::remove_file(p);
            }
        };
        let mut offset = 0.0;
        for (i, path) in all.iter().enumerate() {
            let part = tmp_dir.join(format!("hybridcut_append_{}_{}_{}.{}", std::process::id(), stamp, i, part_ext));
            let part_str = part.to_string_lossy().to_string();
            let mut args: Vec<String> = vec![
                "-y".into(), "-hide_banner".into(),
                "-i".into(), path.clone(),
                "-map".into(), "0:V".into(),
                "-map".into(), "0:a?".into(),
                "-map".into(), "0:s?".into(),
            ];
            if is_mkv {
                args.extend(["-map".into(), "0:t?".into()]);
            }
            args.extend(["-c".into(), "copy".into()]);
            if !is_mkv {
                args.extend(["-video_track_timescale".into(), "90000".into()]);
            }
            args.extend(["-progress".into(), "pipe:1".into(), part_str.clone()]);
            parts.push(part.clone());
            // First half of the progress bar: preparing the parts.
            if let Err(e) = run_ffmpeg_command(&ffmpeg_bin, "Append Videos (Prepare Part)", &args, None, offset, durations[i], total * 2.0, &progress_cb) {
                cleanup(&parts);
                return Err(e);
            }
            offset += durations[i];
        }

        let list_file = tmp_dir.join(format!("hybridcut_append_{}_{}.txt", std::process::id(), stamp));
        let mut list = String::new();
        for part in &parts {
            let clean = part.to_string_lossy().replace('\\', "/").replace('\'', "'\\''");
            list.push_str(&format!("file '{}'\n", clean));
        }
        if let Err(e) = std::fs::write(&list_file, &list) {
            cleanup(&parts);
            return Err(format!("Could not write the file list: {}", e));
        }
        crate::media::command_log::note_helper_file(&list_file, &list);
        let mut args: Vec<String> = vec![
            "-y".into(), "-hide_banner".into(),
            "-f".into(), "concat".into(), "-safe".into(), "0".into(),
            "-i".into(), list_file.to_string_lossy().to_string(),
            "-map".into(), "0:V".into(),
            "-map".into(), "0:a?".into(),
            "-map".into(), "0:s?".into(),
        ];
        if is_mkv {
            args.extend(["-map".into(), "0:t?".into()]);
        }
        args.extend([
            "-c".into(), "copy".into(),
            "-progress".into(), "pipe:1".into(),
            out_str.clone(),
        ]);
        let res = run_ffmpeg_command(&ffmpeg_bin, "Append Videos (Lossless)", &args, Some(out_str.as_str()), total, total, total * 2.0, &progress_cb);
        let _ = std::fs::remove_file(&list_file);
        cleanup(&parts);
        if let Err(e) = res {
            let _ = std::fs::remove_dir_all(&work_sub);
            return Err(e);
        }
    } else {
        // Target: the open video's displayed size (rotation applied) and frame rate.
        let (mut w, mut h) = (bv.width.unwrap_or(1920), bv.height.unwrap_or(1080));
        if base.rotation.rem_euclid(180) == 90 {
            std::mem::swap(&mut w, &mut h);
        }
        let (w, h) = ((w / 2) * 2, (h / 2) * 2);
        let fps = bv.fps.filter(|f| *f > 1.0 && *f < 300.0).unwrap_or(30.0);
        let sample_rate = base
            .streams
            .iter()
            .find(|s| s.codec_type == "audio")
            .and_then(|s| s.sample_rate)
            .unwrap_or(48000);
        let has_audio: Vec<bool> = probes.iter().map(|p| p.streams.iter().any(|s| s.codec_type == "audio")).collect();
        let out_audio = has_audio.iter().any(|a| *a);

        let mut args: Vec<String> = vec!["-y".into(), "-hide_banner".into()];
        for path in &all {
            args.extend(["-i".into(), path.clone()]);
        }
        // Every part gets the open video's colors, otherwise e.g. an SD clip joined to an HD video
        // would be shown with the wrong ones.
        let colors: Vec<_> = all.iter().map(|p| crate::media::video_colors::video_colors(p)).collect();
        // HDR joined with other kinds of video: everything becomes normal video.
        let mixed_hdr = colors.iter().any(|c| c.hdr != colors[0].hdr);
        let (target, color_tags) = if mixed_hdr && colors[0].hdr.is_some() {
            ("bt709", ",setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709".to_string())
        } else {
            (colors[0].matrix, colors[0].tag_filter().map(|t| format!(",{t}")).unwrap_or_default())
        };
        let mut graph = String::new();
        let mut concat_inputs = String::new();
        for (i, dur) in durations.iter().enumerate() {
            graph.push_str(&format!(
                "[{i}:V:0]scale={w}:{h}:force_original_aspect_ratio=decrease{}:out_range=tv,format=yuv420p,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps={fps:.6}{color_tags}[v{i}];",
                if mixed_hdr { colors[i].sdr_options(target) } else { colors[i].scale_options(target) }
            ));
            concat_inputs.push_str(&format!("[v{i}]"));
            if out_audio {
                if has_audio[i] {
                    graph.push_str(&format!(
                        "[{i}:a:0]aresample={sample_rate},aformat=sample_fmts=fltp:channel_layouts=stereo[a{i}];"
                    ));
                } else {
                    graph.push_str(&format!(
                        "anullsrc=r={sample_rate}:cl=stereo,atrim=duration={dur:.3}[a{i}];"
                    ));
                }
                concat_inputs.push_str(&format!("[a{i}]"));
            }
        }
        graph.push_str(&format!(
            "{}concat=n={}:v=1:a={}[vout]{}",
            concat_inputs,
            all.len(),
            if out_audio { 1 } else { 0 },
            if out_audio { "[aout]" } else { "" }
        ));
        args.extend(["-filter_complex".into(), graph, "-map".into(), "[vout]".into()]);
        if out_audio {
            args.extend(["-map".into(), "[aout]".into()]);
        }
        args.extend(["-c:v".into(), settings.video_encoder.clone()]);
        args.extend(encoder_preset_args(&settings.video_encoder, &settings.preset));
        if settings.video_encoder.to_lowercase().contains("nvenc") {
            args.extend(["-cq".into(), settings.crf.to_string()]);
        } else {
            args.extend(["-crf".into(), settings.crf.to_string()]);
        }
        if out_audio {
            args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "192k".into()]);
        }
        args.extend(["-progress".into(), "pipe:1".into(), out_str.clone()]);
        if let Err(e) = run_ffmpeg_command(&ffmpeg_bin, "Append Videos (Re-encode)", &args, Some(out_str.as_str()), 0.0, total, total, &progress_cb) {
            let _ = std::fs::remove_dir_all(&work_sub);
            return Err(e);
        }
    }

    if let Ok(mut g) = APPEND_ORIGINS.lock() {
        g.get_or_insert_with(std::collections::HashMap::new).insert(out_str.clone(), origin_dir);
    }
    // Real source files: appending onto a joined file continues its list.
    let mut sources = append_sources_for(base_path).unwrap_or_else(|| vec![base_path.to_string()]);
    sources.extend(others.iter().cloned());
    if let Ok(mut g) = APPEND_SOURCES.lock() {
        g.get_or_insert_with(std::collections::HashMap::new).insert(out_str.clone(), sources);
    }
    progress_cb(100.0);
    Ok(AppendResult {
        output_path: out_str,
        part_durations: durations,
    })
}

/// Runs the export, then (if enabled in the export panel) embeds the custom thumbnail into every
/// file that was produced. A thumbnail failure never discards a successful export.
pub fn execute_cut_job<F>(
    settings: &crate::state::ExportSettings,
    source_file: &str,
    segments: &[crate::state::Segment],
    metadata: &VideoMetadata,
    progress_cb: F,
) -> Result<Vec<String>, String>
where
    F: Fn(f64) + Send + Sync,
{
    // All commands of this export are shown together in the command history.
    let source_name = std::path::Path::new(source_file)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| source_file.to_string());
    let mode_name = match settings.mode.as_str() {
        "fast" => "Lossless",
        "smart" => "Smart",
        _ => "Full re-encode",
    };
    let _group = crate::media::command_log::GroupGuard::begin(format!("{} export: {}", mode_name, source_name));
    let files = execute_cut_job_inner(settings, source_file, segments, metadata, progress_cb)?;
    if settings.embed_thumbnail {
        if let Some(thumb) = settings.thumbnail_image_path.as_deref().filter(|p| !p.is_empty()) {
            for f in &files {
                if let Err(e) = embed_thumbnail_into(f, thumb) {
                    eprintln!("[HybridCut] Thumbnail not embedded into {}: {}", f, e);
                }
            }
        }
    }
    // Setting: exported files get the source file's modified date.
    if crate::state::load_settings().keep_source_file_date {
        if let Ok(src_time) = std::fs::metadata(source_file).and_then(|m| m.modified()) {
            for f in &files {
                if let Ok(fh) = std::fs::OpenOptions::new().write(true).open(f) {
                    let _ = fh.set_modified(src_time);
                }
            }
        }
    }
    Ok(files)
}

/// Adds `thumb_path` as cover art to an exported file with stream copy (no re-encode).
/// MP4/M4V: attached_pic stream (MJPEG). MKV: cover image attachment. Other containers
/// (MOV, TS, WebM...) cannot carry a cover through ffmpeg and are left unchanged.
pub fn embed_thumbnail_into(output_path: &str, thumb_path: &str) -> Result<(), String> {
    use std::path::Path;
    let out = Path::new(output_path);
    let ext = out
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if !matches!(ext.as_str(), "mp4" | "m4v" | "mkv") {
        return Ok(());
    }
    if !Path::new(thumb_path).exists() {
        return Err(format!("Thumbnail image not found: {}", thumb_path));
    }
    let ffmpeg_bin = get_ffmpeg_path();

    // The cover becomes the next stream after everything already in the exported file.
    let mut probe = Command::new(crate::media::probe::get_ffprobe_path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        probe.creation_flags(0x08000000);
    }
    // Existing cover images are dropped (the new thumbnail replaces them), so the new cover's
    // stream number is the count of everything that is kept: video, audio, subtitles, attachments.
    let probe_out = probe
        .args([
            "-v", "error",
            "-show_entries", "stream=codec_type:stream_disposition=attached_pic",
            "-of", "json",
            output_path,
        ])
        .output()
        .map_err(|e| format!("Failed to run ffprobe: {}", e))?;
    let probe_json: serde_json::Value =
        serde_json::from_slice(&probe_out.stdout).unwrap_or(serde_json::Value::Null);
    let n = probe_json
        .get("streams")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter(|st| {
                    let t = st.get("codec_type").and_then(|v| v.as_str()).unwrap_or("");
                    let pic = st
                        .get("disposition")
                        .and_then(|d| d.get("attached_pic"))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0)
                        == 1;
                    matches!(t, "video" | "audio" | "subtitle" | "attachment") && !pic
                })
                .count()
        })
        .unwrap_or(0);
    let keep_maps: Vec<String> = vec![
        "-map".into(), "0:V?".into(),
        "-map".into(), "0:a?".into(),
        "-map".into(), "0:s?".into(),
        "-map".into(), "0:t?".into(),
    ];

    let tmp = out.with_extension(format!("thumbtmp.{}", ext));
    let tmp_str = tmp.to_string_lossy().to_string();
    let mut converted: Option<PathBuf> = None;
    let mut args: Vec<String> = vec![
        "-y".into(), "-hide_banner".into(), "-loglevel".into(), "error".into(),
        "-i".into(), output_path.to_string(),
    ];

    if ext == "mkv" {
        // Matroska stores cover art as an attached image file (JPEG or PNG).
        let t_ext = Path::new(thumb_path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        let (attach_path, mime, fname) = if t_ext == "png" {
            (thumb_path.to_string(), "image/png", "cover.png")
        } else if t_ext == "jpg" || t_ext == "jpeg" {
            (thumb_path.to_string(), "image/jpeg", "cover.jpg")
        } else {
            // e.g. WebP: convert to JPEG first.
            let jpg = out.with_extension("thumbtmp.jpg");
            let mut conv = Command::new(&ffmpeg_bin);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                conv.creation_flags(0x08000000);
            }
            let ok = conv
                .args(["-y", "-hide_banner", "-loglevel", "error", "-i", thumb_path, "-frames:v", "1"])
                .arg(&jpg)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok {
                let _ = std::fs::remove_file(&jpg);
                return Err("Could not convert the thumbnail image to JPEG".to_string());
            }
            let p = jpg.to_string_lossy().to_string();
            converted = Some(jpg);
            (p, "image/jpeg", "cover.jpg")
        };
        args.extend(keep_maps);
        args.extend([
            "-c".into(), "copy".into(),
            "-attach".into(), attach_path,
            format!("-metadata:s:{}", n), format!("mimetype={}", mime),
            format!("-metadata:s:{}", n), format!("filename={}", fname),
        ]);
    } else {
        // MP4 / M4V: add the image as an attached picture (cover art) stream.
        args.extend([
            "-i".into(), thumb_path.to_string(),
        ]);
        args.extend(keep_maps);
        args.extend([
            "-map".into(), "1".into(),
            "-c".into(), "copy".into(),
            format!("-c:{}", n), "mjpeg".into(),
            format!("-disposition:{}", n), "attached_pic".into(),
        ]);
    }
    args.push(tmp_str.clone());
    prepare_output_args(&mut args, &tmp_str);

    let tracked_id = crate::media::command_log::start_command(
        "Embed thumbnail",
        &ffmpeg_bin.to_string_lossy(),
        &args,
        Some(output_path.to_string()),
    );
    let mut cmd = Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let res = cmd.args(&args).output();
    if let Some(c) = converted {
        let _ = std::fs::remove_file(c);
    }
    let res = match res {
        Ok(r) => r,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            let msg = format!("Failed to run ffmpeg: {}", e);
            crate::media::command_log::fail_command(&tracked_id, &msg, None);
            return Err(msg);
        }
    };
    if !res.status.success() {
        let _ = std::fs::remove_file(&tmp);
        let msg = clean_ffmpeg_error(&String::from_utf8_lossy(&res.stderr));
        crate::media::command_log::fail_command(&tracked_id, &msg, None);
        return Err(msg);
    }
    if let Err(e) = std::fs::rename(&tmp, out) {
        let _ = std::fs::remove_file(&tmp);
        let msg = format!("Could not replace the exported file: {}", e);
        crate::media::command_log::fail_command(&tracked_id, &msg, None);
        return Err(msg);
    }
    crate::media::command_log::complete_command(
        &tracked_id,
        Some(format!("Thumbnail embedded into {}", output_path)),
    );
    Ok(())
}

/// Audio tracks to export, in source order: the ones ticked in the export panel's Tracks area,
/// or every audio track when nothing was changed there. Empty when audio is muted.
fn export_audio_indices(settings: &crate::state::ExportSettings, metadata: &VideoMetadata) -> Vec<usize> {
    if settings.audio_action == "mute" || !metadata.has_audio {
        return Vec::new();
    }
    let all: Vec<usize> = metadata
        .streams
        .iter()
        .filter(|s| s.codec_type == "audio")
        .map(|s| s.index)
        .collect();
    match &settings.selected_audio_track_indices {
        Some(sel) => all.into_iter().filter(|i| sel.contains(i)).collect(),
        None => all,
    }
}

/// Subtitle tracks to export with the codec each needs in the output container. Tracks the
/// container can't hold at all (image subtitles in MP4/WebM, text in TS) are left out.
fn export_subtitle_tracks(
    settings: &crate::state::ExportSettings,
    metadata: &VideoMetadata,
    out_ext: &str,
) -> Vec<(usize, &'static str)> {
    if !settings.copy_subtitles {
        return Vec::new();
    }
    let ext = out_ext.to_ascii_lowercase();
    let mut out = Vec::new();
    for st in metadata.streams.iter().filter(|s| s.codec_type == "subtitle") {
        if let Some(sel) = &settings.selected_subtitle_track_indices {
            if !sel.contains(&st.index) {
                continue;
            }
        }
        let c = st.codec_name.to_ascii_lowercase();
        let is_text = matches!(c.as_str(), "subrip" | "srt" | "ass" | "ssa" | "mov_text" | "webvtt" | "text");
        let codec: Option<&'static str> = match ext.as_str() {
            "mkv" | "mka" => Some(if c == "mov_text" { "srt" } else { "copy" }),
            "mp4" | "m4v" | "mov" => {
                if c == "mov_text" { Some("copy") } else if is_text { Some("mov_text") } else { None }
            }
            "webm" => {
                if c == "webvtt" { Some("copy") } else if is_text { Some("webvtt") } else { None }
            }
            "ts" => {
                if c == "dvb_subtitle" || c == "dvb_teletext" { Some("copy") } else { None }
            }
            _ => None,
        };
        if let Some(codec) = codec {
            out.push((st.index, codec));
        }
    }
    out
}

/// `-map` / codec / default-track arguments for the audio and subtitle tracks chosen in the
/// export panel, read from ffmpeg inputs `audio_input` and `sub_input`.
fn track_map_args(
    settings: &crate::state::ExportSettings,
    metadata: &VideoMetadata,
    out_ext: &str,
    audio_input: Option<usize>,
    sub_input: Option<usize>,
) -> Vec<String> {
    let mut args = Vec::new();

    if let Some(inp) = audio_input {
        let audio = export_audio_indices(settings, metadata);
        let default_audio = settings.default_audio_track_index.or_else(|| {
            metadata
                .streams
                .iter()
                .find(|s| s.codec_type == "audio" && s.is_default && audio.contains(&s.index))
                .map(|s| s.index)
        });
        for (n, idx) in audio.iter().enumerate() {
            args.push("-map".to_string());
            args.push(format!("{}:{}", inp, idx));
            let is_default = match default_audio {
                Some(d) if audio.contains(&d) => d == *idx,
                _ => n == 0,
            };
            args.push(format!("-disposition:a:{}", n));
            args.push(if is_default { "default".to_string() } else { "0".to_string() });
        }
    }

    if let Some(inp) = sub_input {
        let subs = export_subtitle_tracks(settings, metadata, out_ext);
        for (n, (idx, codec)) in subs.iter().enumerate() {
            args.push("-map".to_string());
            args.push(format!("{}:{}", inp, idx));
            args.push(format!("-c:s:{}", n));
            args.push(codec.to_string());
            let src = metadata.streams.iter().find(|s| s.index == *idx);
            let is_default = settings
                .default_subtitle_track_index
                .map(|d| d == *idx)
                .unwrap_or_else(|| src.map(|s| s.is_default).unwrap_or(false));
            let is_forced = src.map(|s| s.is_forced).unwrap_or(false);
            let disp = match (is_default, is_forced) {
                (true, true) => "default+forced",
                (true, false) => "default",
                (false, true) => "forced",
                (false, false) => "0",
            };
            args.push(format!("-disposition:s:{}", n));
            args.push(disp.to_string());
        }
        // Fonts used by ASS subtitles live in MKV attachments.
        if !subs.is_empty() && matches!(out_ext.to_ascii_lowercase().as_str(), "mkv" | "mka") {
            args.push("-map".to_string());
            args.push(format!("{}:t?", inp));
        }
    }
    args
}

/// Returns the output directory for separate clip exports, optionally creating a `<video>_clips` subfolder.
pub fn separate_clips_output_dir(base_out_dir: &str, source_file_name: &str, use_subfolder: bool) -> String {
    if !use_subfolder {
        return base_out_dir.to_string();
    }
    let stem = std::path::Path::new(source_file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("video");
    let folder_name = format!(
        "{}_clips",
        crate::components::export_panel::sanitize_filename(stem)
    );
    std::path::Path::new(base_out_dir)
        .join(folder_name)
        .to_string_lossy()
        .to_string()
}

fn execute_cut_job_inner<F>(
    settings: &crate::state::ExportSettings,
    source_file: &str,
    segments: &[crate::state::Segment],
    metadata: &VideoMetadata,
    progress_cb: F,
) -> Result<Vec<String>, String>
where
    F: Fn(f64) + Send + Sync,
{
    CUT_CANCELLED.store(false, std::sync::atomic::Ordering::SeqCst);
    CUT_PAUSED.store(false, std::sync::atomic::Ordering::SeqCst);
    use crate::components::export_panel::resolve_filename_pattern;
    use std::path::Path;

    // The frames the player showed at In and Out are the first and last frame of the clip.
    // Each clip, and the part that repeats in a looped one.
    let times: Vec<(f64, f64)> = segments
        .iter()
        .flat_map(|s| [(s.start, s.end), (s.start, s.loop_end.unwrap_or(s.end))])
        .collect();
    let ranges = crate::media::frame_time::clip_ranges(source_file, &times, metadata.fps, metadata.duration);
    let segments: Vec<crate::state::Segment> = segments
        .iter()
        .zip(ranges.chunks(2))
        .map(|(s, range)| {
            let mut s = s.clone();
            let length = s.end - s.start;
            (s.start, s.end) = range[0];
            if s.loop_end.is_some() {
                // A looped clip can last longer than the video: keep its length.
                s.end = s.start + length;
                s.loop_end = Some(range[1].1);
            }
            s
        })
        .collect();
    let segments = segments.as_slice();

    let mut settings = settings.clone();
    if find_black_borders(&mut settings, source_file, metadata) {
        settings.mode = "accurate".to_string();
    }

    let ffmpeg_bin = get_ffmpeg_path();
    let source_dir = {
        let d = user_dir_for(source_file).to_string_lossy().to_string();
        if d.is_empty() { ".".to_string() } else { d }
    };
    let out_dir = if settings.save_in_source_dir || settings.output_dir.is_empty() {
        source_dir
    } else {
        settings.output_dir.clone()
    };
    let _ = std::fs::create_dir_all(&out_dir);

    let ext = if settings.output_container == "original" {
        Path::new(source_file)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("mp4")
    } else {
        &settings.output_container
    };

    let mut created_files = Vec::new();

    // Mode chapters: no cutting, embed chapter metadata
    if settings.multi_cut_mode == "chapters" {
        progress_cb(10.0);
        let out_name = resolve_filename_pattern(
            &settings.output_filename_pattern,
            &metadata.file_name,
            0,
            1,
        );
        let out_path = free_output_path(&out_dir, &out_name, ext);
        let out_str = out_path.to_string_lossy().to_string();

        let mut meta_txt = String::from(";FFMETADATA1\n");
        for seg in segments {
            let start_ms = (seg.start * 1000.0) as u64;
            let end_ms = (seg.end * 1000.0) as u64;
            meta_txt.push_str(&format!(
                "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n\n",
                start_ms, end_ms, seg.name
            ));
        }

        let meta_file = std::env::temp_dir().join(format!(
            "hybridcut_meta_{}.txt",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
        ));
        let _ = std::fs::write(&meta_file, &meta_txt);
        crate::media::command_log::note_helper_file(&meta_file, &meta_txt);

        let mut cmd = Command::new(&ffmpeg_bin);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut chap_args = vec!["-y".to_string(), "-hide_banner".to_string()];
        let has_rotate = settings.rotate_deg != 0 && (settings.flip == "none" || settings.flip.is_empty());
        if settings.mode != "accurate" && has_rotate {
            chap_args.push("-display_rotation".to_string());
            chap_args.push(get_display_rotation_ccw(settings.rotate_deg, metadata.rotation));
        }
        chap_args.extend(copy_input_fixes(source_file));
        chap_args.extend(vec![
            "-i".to_string(),
            source_file.to_string(),
            "-i".to_string(),
            meta_file.to_string_lossy().to_string(),
            "-map_metadata".to_string(),
            "1".to_string(),
            "-c".to_string(),
            "copy".to_string(),
            "-map".to_string(),
            "0:V?".to_string(),
        ]);
        chap_args.extend(track_map_args(&settings, metadata, ext, Some(0), Some(0)));
        chap_args.extend(copy_video_bsf(metadata, ext));
        chap_args.push(out_str.clone());
        prepare_output_args(&mut chap_args, &out_str);
        let tracked_id = crate::media::command_log::start_command(
            "Embed Chapters",
            &ffmpeg_bin.to_string_lossy(),
            &chap_args,
            Some(out_str.clone()),
        );
        let res = match cmd.args(&chap_args).output() {
            Ok(output) => output,
            Err(e) => {
                let _ = std::fs::remove_file(meta_file);
                let err_msg = format!("FFmpeg error: {}", e);
                crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
                return Err(err_msg);
            }
        };

        let _ = std::fs::remove_file(meta_file);
        if !res.status.success() {
            let _ = std::fs::remove_file(&out_str);
            let err_msg = clean_ffmpeg_error(&String::from_utf8_lossy(&res.stderr));
            crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
            return Err(err_msg);
        }
        crate::media::command_log::complete_command(
            &tracked_id,
            Some(format!("Embedded chapters into {}", out_str)),
        );
        progress_cb(100.0);
        created_files.push(out_str);
        return Ok(created_files);
    }

    let total_cut_duration: f64 = segments
        .iter()
        .map(|s| (s.end - s.start).max(0.0))
        .sum::<f64>()
        .max(0.001);

    // A clip marked "Mute Audio for this cut" gets silent audio. When clips are merged, every
    // clip's audio is then encoded the same way so the merged file has one matching audio format.
    let merge_mode = settings.multi_cut_mode == "merge" || settings.multi_cut_mode == "separate_merge";
    let reencode_all_audio = merge_mode && segments.iter().any(|s| s.audio_muted);

    // Helper closure to build args for a single segment and stream progress
    let run_cut_segment = |start: f64,
                           end: f64,
                           cur_offset: f64,
                           target_path: &str,
                           seg_muted: bool|
     -> Result<(), String> {
        let seg_duration = (end - start).max(0.001);
        let has_rotate = settings.rotate_deg != 0 && (settings.flip == "none" || settings.flip.is_empty());
        let has_flip = settings.flip == "horizontal"
            || settings.flip == "hflip"
            || settings.flip == "vertical"
            || settings.flip == "vflip";

        let has_crop = settings.aspect_ratio_crop != "original"
            && settings.aspect_ratio_crop != "none"
            && !settings.aspect_ratio_crop.is_empty();
        let has_color_grade = settings.color_grade.is_active();

        let repair_pan = get_audio_repair_pan_filter(settings.audio_channel_repair.as_deref());
        let has_sync = settings.audio_sync_offset_ms.abs() > 0.5;
        let audio_kept = metadata.has_audio && settings.audio_action != "mute";
        let mute_clip = seg_muted && audio_kept;
        let has_audio_fade = settings.audio_fade_ms > 0 && audio_kept && !mute_clip;
        let chosen_audio_for_compat = export_audio_indices(&settings, metadata);
        let audio_needs_container_transcode = audio_kept
            && (settings.audio_action == "copy" || settings.audio_action.is_empty())
            && audio_incompatible_with_container(metadata, ext, &chosen_audio_for_compat);
        let fallback_audio_codec = if ext.eq_ignore_ascii_case("webm") { "libopus" } else { "aac" };
        let force_audio_encode = audio_kept && (seg_muted || reencode_all_audio || audio_needs_container_transcode);
        let has_audio_filter = repair_pan.is_some() || settings.normalize_audio || has_sync || force_audio_encode || has_audio_fade;
        // MKV/WebM/TS players often ignore the stream-copy rotation note: turn the pixels instead.
        let rotate_needs_reencode = has_rotate && matches!(ext.to_ascii_lowercase().as_str(), "mkv" | "webm" | "ts");

        // Flip, crop and color change the pixels: never a stream copy (they go to the re-encode below).
        if settings.mode == "fast" && !has_flip && !has_crop && !has_color_grade && !rotate_needs_reencode {
            let mut args = vec!["-y".to_string(), "-hide_banner".to_string()];
            if has_rotate {
                args.push("-display_rotation".to_string());
                args.push(get_display_rotation_ccw(settings.rotate_deg, metadata.rotation));
            }
            args.extend(copy_input_fixes(source_file));
            // The copy starts at the keyframe at or before `start` and ends without a gap.
            let (copy_seek, copy_duration, copy_start) = fast_copy_range(source_file, start, end, metadata);
            // Chapters measured from where the copy really starts (FFmpeg would shift them by the
            // seek point, which lies a little after or before that keyframe).
            let chapter_file = write_clip_chapters(&metadata.chapters, copy_start, copy_duration);
            if copy_seek > 0.0 {
                args.extend(["-ss".to_string(), format!("{:.3}", copy_seek)]);
            }
            args.extend(vec![
                "-i".to_string(),
                source_file.to_string(),
            ]);
            if let Some(cf) = chapter_file.as_ref() {
                // Input 1 (before -t, which belongs to the output).
                args.extend(vec![
                    "-f".to_string(),
                    "ffmetadata".to_string(),
                    "-i".to_string(),
                    cf.to_string_lossy().to_string(),
                ]);
            }
            args.extend(vec![
                "-t".to_string(),
                format!("{:.3}", copy_duration),
            ]);

            if has_audio_filter {
                let mut af_list: Vec<String> = Vec::new();
                if let Some(pan) = repair_pan {
                    af_list.push(pan.to_string());
                }
                if settings.audio_sync_offset_ms > 0.5 {
                    af_list.push(format!("adelay={:.0}:all=1", settings.audio_sync_offset_ms));
                } else if settings.audio_sync_offset_ms < -0.5 {
                    af_list.push(format!("atrim=start={:.3},asetpts=PTS-STARTPTS", -settings.audio_sync_offset_ms / 1000.0));
                }
                if settings.normalize_audio {
                    af_list.push(loudnorm_filter(settings.target_lufs, metadata));
                }
                if has_audio_fade {
                    if let Some(fade_f) = audio_edge_fade_filter(settings.audio_fade_ms, copy_duration) {
                        af_list.push(fade_f);
                    }
                }
                if mute_clip {
                    af_list.push("volume=0".to_string());
                }

                args.extend(vec![
                    "-c:v".to_string(),
                    "copy".to_string(),
                    "-c:a".to_string(),
                    if settings.audio_action != "copy" && !settings.audio_action.is_empty() {
                        settings.audio_action.clone()
                    } else {
                        fallback_audio_codec.to_string()
                    },
                    "-b:a".to_string(),
                    if settings.audio_bitrate.is_empty() {
                        "192k".to_string()
                    } else {
                        settings.audio_bitrate.clone()
                    },
                ]);
                if !af_list.is_empty() {
                    args.push("-af".to_string());
                    args.push(af_list.join(","));
                }
            } else if settings.audio_action == "mute" {
                args.extend(vec![
                    "-c:v".to_string(),
                    "copy".to_string(),
                ]);
            } else if settings.audio_action != "copy" {
                args.extend(vec![
                    "-c:v".to_string(),
                    "copy".to_string(),
                    "-c:a".to_string(),
                    settings.audio_action.clone(),
                    "-b:a".to_string(),
                    if settings.audio_bitrate.is_empty() {
                        "192k".to_string()
                    } else {
                        settings.audio_bitrate.clone()
                    },
                ]);
            } else {
                args.extend(vec![
                    "-c".to_string(),
                    "copy".to_string(),
                ]);
            }

            args.extend(lossless_video_bsf(metadata, ext, source_file));

            // Tracks from the export panel (all audio and subtitles unless changed there).
            // Capital V: video tracks only, never cover images (they'd become an extra video
            // track in MKV and break WebM/TS exports).
            args.push("-map".to_string());
            args.push("0:V?".to_string());
            args.extend(track_map_args(&settings, metadata, ext, Some(0), Some(0)));

            args.extend(vec![
                "-map_chapters".to_string(),
                if chapter_file.is_some() { "1".to_string() } else { "-1".to_string() },
                "-avoid_negative_ts".to_string(),
                "make_zero".to_string(),
                "-progress".to_string(),
                "pipe:1".to_string(),
                target_path.to_string(),
            ]);
            let result = run_ffmpeg_command(
                &ffmpeg_bin,
                if repair_pan.is_some() {
                    "Export Cut (Fast Video Copy + Audio Repair)"
                } else {
                    "Export Cut (Fast Stream-Copy)"
                },
                &args,
                Some(target_path),
                cur_offset,
                seg_duration,
                total_cut_duration,
                &progress_cb,
            );
            if let Some(cf) = chapter_file {
                let _ = std::fs::remove_file(cf);
            }
            return result;
        }

        // Smart on a codec it can't handle (e.g. DivX in AVI, VC-1) exports as Full re-encode.
        let smart_unsupported = settings.mode == "smart" && !smart_export_supported(metadata);
        if settings.mode == "accurate" || has_flip || has_crop || has_color_grade || rotate_needs_reencode || smart_unsupported {
            // `start` is the time of a frame. A little room, or rounding can lose that frame.
            let start = if start > 0.0001 { start - 0.0001 } else { start };
            let raw_anchor = get_smart_decode_anchor(source_file, start, metadata);
            // TS/VOB/MPG do not seek to a keyframe: start a little earlier there.
            let timestamp_seek = crate::media::server::seek_pre_roll(source_file, 1.0) > 0.0;
            let room = if timestamp_seek { 1.0 } else { 0.05 };
            let anchor = ((raw_anchor - room) * 1000.0).floor() / 1000.0;
            let anchor = if anchor < 1.0 { 0.0 } else { anchor };
            let fine_offset = (start - anchor).max(0.0);

            // Re-encode: the user's rotation is baked in by the transpose filter below, and ffmpeg's
            // autorotate already applies the source's own rotation. Adding -display_rotation here as
            // well rotated the picture twice (270 came out as 180, upside down).
            let src_pix_fmt = metadata
                .streams
                .iter()
                .find(|st| st.codec_type == "video")
                .and_then(|st| st.pix_fmt.as_deref());
            // WebM holds only VP8, VP9 and AV1. Smart keeps the source's container, so the encoder
            // has to fit it.
            let wanted = settings.video_encoder.to_lowercase();
            let video_encoder = if smart_unsupported
                && ext.eq_ignore_ascii_case("webm")
                && !wanted.contains("vp9")
                && !wanted.contains("av1")
            {
                if cfg!(target_arch = "aarch64") { "libsvtav1" } else { "libvpx-vp9" }
            } else {
                settings.video_encoder.as_str()
            };
            let effective_encoder = resolve_safe_reencode_encoder(
                video_encoder,
                metadata.width,
                metadata.height,
            );
            let target_pix_fmt = safe_reencode_pix_fmt(&effective_encoder, src_pix_fmt);

            let mut args = vec!["-y".to_string(), "-hide_banner".to_string()];
            args.extend(input_seek(anchor));
            args.extend(vec![
                "-i".to_string(),
                source_file.to_string(),
            ]);
            let sound_tracks = metadata.streams.iter().filter(|st| st.codec_type == "audio").count();
            if timestamp_seek && export_audio_indices(&settings, metadata).len() < sound_tracks {
                // TS/VOB/MPG: ffmpeg counts time from the first stream it uses. Read the unused sound
                // too (and throw it away), or a muted export starts at another frame.
                args.extend(
                    ["-map", "0:a", "-c", "copy", "-t", &format!("{:.3}", fine_offset + seg_duration), "-f", "null", "-"]
                        .map(String::from),
                );
            }
            args.extend(vec![
                "-ss".to_string(),
                format!("{:.6}", fine_offset),
                "-t".to_string(),
                // ffmpeg counts from the first frame it keeps, so the frame at the end stays out.
                format!("{:.6}", (seg_duration - 0.0005).max(0.0005)),
                "-c:v".to_string(),
                effective_encoder.clone(),
            ]);
            args.extend(encoder_preset_args(&effective_encoder, &settings.preset));
            args.push("-g".to_string());
            args.push(reencode_gop_frames(metadata.fps).to_string());
            if let Some(pf) = target_pix_fmt {
                args.push("-pix_fmt".to_string());
                args.push(pf.to_string());
            }
            // HDR10: keep the brightness information (x265 only).
            if effective_encoder == "libx265" {
                if let Some(hdr) = hdr10_x265_params(source_file) {
                    args.push("-x265-params".to_string());
                    args.push(format!("log-level=error:{}", hdr));
                }
            }

            if settings.target_size_enabled && settings.target_size_mb > 0.0 {
                let effective_dur = if merge_mode { total_cut_duration } else { seg_duration };
                let eff_audio_kbps = if settings.audio_action == "mute" || !metadata.has_audio {
                    0.0
                } else {
                    parse_audio_bitrate_kbps(&settings.audio_bitrate)
                };
                let video_kbps = compute_target_video_bitrate_kbps(
                    settings.target_size_mb,
                    effective_dur,
                    eff_audio_kbps,
                );
                let maxrate_kbps = ((video_kbps as f64) * 1.25).round().max(video_kbps as f64) as u32;
                let bufsize_kbps = video_kbps.saturating_mul(2);
                if effective_encoder.to_lowercase().contains("nvenc") {
                    args.push("-rc".to_string());
                    args.push("vbr".to_string());
                }
                args.push("-b:v".to_string());
                args.push(format!("{}k", video_kbps));
                args.push("-maxrate".to_string());
                args.push(format!("{}k", maxrate_kbps));
                args.push("-bufsize".to_string());
                args.push(format!("{}k", bufsize_kbps));
            } else if effective_encoder.to_lowercase().contains("nvenc") {
                args.push("-cq".to_string());
                args.push(settings.crf.to_string());
            } else {
                args.push("-crf".to_string());
                args.push(settings.crf.to_string());
            }

            let mut vf_filters: Vec<String> = Vec::new();
            let mut temp_lut_cleanup: Option<PathBuf> = None;
            // The sound starts well before the picture (some TV recordings): ffmpeg counts the length
            // from the first frame, so stop the picture at the end of the clip.
            if start < 10.0 && shown_frame_time(source_file, start).is_some_and(|first| first > start + 0.001) {
                vf_filters.push(format!("settb=AVTB,trim=end={:.6}", fine_offset + seg_duration - 0.0005));
            }
            vf_filters.extend(frame_filters(&settings, metadata));
            // 4:2:0 encoders fail on odd width/height (e.g. 1365x768 screen captures); pad by 1px
            // only when the source has odd dimensions and crop hasn't already enforced even sizing.
            if !has_crop
                && ((metadata.width > 0 && metadata.width % 2 != 0)
                    || (metadata.height > 0 && metadata.height % 2 != 0))
            {
                vf_filters.push("pad=ceil(iw/2)*2:ceil(ih/2)*2".to_string());
            }
            let colors = crate::media::video_colors::video_colors(source_file);
            if has_color_grade {
                // Convert straight to the encoder's output pixel format (e.g. yuv420p for h264_nvenc)
                // instead of converting gbrp16le -> yuv420p10le -> yuv420p in two passes.
                let grade_pix_fmt = target_pix_fmt.or(src_pix_fmt);
                let (color_vf, lut_file) = crate::media::color_science::build_ffmpeg_color_filters(
                    &settings.color_grade,
                    colors.matrix,
                    grade_pix_fmt,
                )?;
                vf_filters.extend(color_vf);
                vf_filters.extend(colors.matrix_tag_filter());
                temp_lut_cleanup = lut_file;
            } else if colors.rgb {
                // RGB video (some screen recordings): ffmpeg would convert it with SD colors.
                vf_filters.push(format!("scale=iw:ih{}", colors.scale_options(colors.matrix)));
            }
            // The size may have changed: say which colors the video uses, or players guess wrong.
            if !vf_filters.is_empty() || metadata.rotation.rem_euclid(180) == 90 {
                vf_filters.extend(colors.tag_filter());
            }
            if !vf_filters.is_empty() {
                args.push("-vf".to_string());
                args.push(vf_filters.join(","));
            }

            // Tracks from the export panel (all audio and subtitles unless changed there).
            args.push("-map".to_string());
            args.push("0:V:0".to_string());
            args.extend(track_map_args(&settings, metadata, ext, Some(0), Some(0)));

            if settings.audio_action == "mute" || !metadata.has_audio {
                args.push("-an".to_string());
            } else if settings.audio_action == "copy" && repair_pan.is_none() && !settings.normalize_audio && settings.audio_sync_offset_ms.abs() <= 0.5 && !force_audio_encode && !has_audio_fade {
                args.push("-c:a".to_string());
                args.push("copy".to_string());
            } else {
                args.push("-c:a".to_string());
                args.push(if settings.audio_action != "copy" && !settings.audio_action.is_empty() {
                    settings.audio_action.clone()
                } else {
                    fallback_audio_codec.to_string()
                });
                args.push("-b:a".to_string());
                args.push(if settings.audio_bitrate.is_empty() {
                    "192k".to_string()
                } else {
                    settings.audio_bitrate.clone()
                });
                let mut af_filters: Vec<String> = Vec::new();
                if let Some(pan) = repair_pan {
                    af_filters.push(pan.to_string());
                }
                if settings.audio_sync_offset_ms > 0.5 {
                    af_filters.push(format!("adelay={:.0}:all=1", settings.audio_sync_offset_ms));
                } else if settings.audio_sync_offset_ms < -0.5 {
                    af_filters.push(format!("atrim=start={:.3},asetpts=PTS-STARTPTS", -settings.audio_sync_offset_ms / 1000.0));
                }
                if settings.normalize_audio {
                    af_filters.push(loudnorm_filter(settings.target_lufs, metadata));
                }
                if has_audio_fade {
                    if let Some(fade_f) = audio_edge_fade_filter(settings.audio_fade_ms, seg_duration) {
                        af_filters.push(fade_f);
                    }
                }
                if mute_clip {
                    af_filters.push("volume=0".to_string());
                }
                if !af_filters.is_empty() {
                    args.push("-af".to_string());
                    args.push(af_filters.join(","));
                }
            }

            args.push("-progress".to_string());
            args.push("pipe:1".to_string());
            args.push(target_path.to_string());

            let title = format!("Export Cut (Accurate {})", video_encoder);
            let res = run_ffmpeg_command(
                &ffmpeg_bin,
                &title,
                &args,
                Some(target_path),
                cur_offset,
                seg_duration,
                total_cut_duration,
                &progress_cb,
            );
            if let Some(p) = temp_lut_cleanup {
                let _ = std::fs::remove_file(p);
            }
            return res;
        }

        let (smart_encoder, smart_crf) = get_smart_encoder_and_crf(&settings, metadata);
        let crf_flag = if smart_encoder.contains("nvenc") {
            "-cq"
        } else if is_qscale_encoder(&smart_encoder) {
            "-q:v"
        } else {
            "-crf"
        };
        let plan = plan_smart_export(source_file, start, end, metadata);

        let codec_lc = metadata.video_codec.to_lowercase();
        let is_hevc = codec_lc.contains("hevc") || codec_lc.contains("h265");
        // MPEG-1/2/4 Part 2 parts are joined through MKV (MP4 is not a safe home for them).
        let use_mp4_temp = !codec_lc.contains("vp8")
            && !codec_lc.contains("vp9")
            && !codec_lc.contains("theora")
            && !is_qscale_encoder(&smart_encoder);
        let temp_v_ext = if use_mp4_temp { "mp4" } else { "mkv" };
        let timescale_str = plan.timescale.to_string();

        let target_ext_lc = Path::new(target_path)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        let target_is_mp4_family = matches!(target_ext_lc.as_str(), "mp4" | "m4v" | "mov");

        let append_smart_encoder_args = |args: &mut Vec<String>| {
            args.push("-c:v".to_string());
            args.push(smart_encoder.clone());
            args.push(crf_flag.to_string());
            args.push(smart_crf.clone());
            args.extend(encoder_preset_args(&smart_encoder, "fast"));

            let pix_fmt = match plan.stream_info.pix_fmt.as_str() {
                "" | "N/A" | "yuvj420p" => "yuv420p",
                "yuvj422p" => "yuv422p",
                "yuvj444p" => "yuv444p",
                other => other,
            };
            args.push("-pix_fmt".to_string());
            args.push(pix_fmt.to_string());

            if plan.reorder_frames == 0 {
                args.push("-bf".to_string());
                args.push("0".to_string());
                if smart_encoder == "libx264"
                    && plan.stream_info.profile.to_lowercase().contains("baseline")
                {
                    args.push("-profile:v".to_string());
                    args.push("baseline".to_string());
                }
            } else if plan.reorder_frames == 1 {
                if smart_encoder == "libx264" {
                    args.push("-bf".to_string());
                    args.push("2".to_string());
                    args.push("-b-pyramid".to_string());
                    args.push("none".to_string());
                } else if smart_encoder == "libx265" {
                    args.push("-bf".to_string());
                    args.push("2".to_string());
                } else {
                    args.push("-bf".to_string());
                    args.push("1".to_string());
                }
            }

            // Interlaced MPEG-2/MPEG-4 sources (DVD, TV): encode the edges interlaced with the same
            // field order, so they match the copied middle.
            if is_qscale_encoder(&smart_encoder) && smart_encoder != "mpeg1video" {
                match plan.stream_info.field_order.as_str() {
                    "tt" | "tb" => {
                        args.extend(["-flags".to_string(), "+ildct+ilme".to_string(), "-top".to_string(), "1".to_string()]);
                    }
                    "bb" | "bt" => {
                        args.extend(["-flags".to_string(), "+ildct+ilme".to_string(), "-top".to_string(), "0".to_string()]);
                    }
                    _ => {}
                }
            }

            if smart_encoder == "libx264" {
                args.push("-x264-params".to_string());
                args.push("sps-id=3".to_string());
            } else if smart_encoder == "libx265" {
                let mut x265_params = if plan.reorder_frames == 1 {
                    "repeat-headers=1:info=0:log-level=error:b-pyramid=0".to_string()
                } else {
                    "repeat-headers=1:info=0:log-level=error".to_string()
                };
                // HDR10: the re-encoded edges carry the same brightness information as the rest.
                if let Some(hdr) = hdr10_x265_params(source_file) {
                    x265_params.push(':');
                    x265_params.push_str(&hdr);
                }
                args.push("-x265-params".to_string());
                args.push(x265_params);
            }

            if use_mp4_temp {
                if is_hevc {
                    args.push("-tag:v".to_string());
                    args.push("hev1".to_string());
                }
                args.push("-video_track_timescale".to_string());
                args.push(timescale_str.clone());
            }
        };

        static SMART_EXPORT_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let temp_dir = std::env::temp_dir();
        let timestamp_ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let seq = SMART_EXPORT_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let prefix = format!("hybridcut_smart_{}_{}_{}", std::process::id(), timestamp_ns, seq);

        let temp_head = temp_dir.join(format!("{}_head.{}", prefix, temp_v_ext));
        let temp_mid_ts = temp_dir.join(format!("{}_mid.ts", prefix));
        let temp_mid = temp_dir.join(format!("{}_mid.{}", prefix, temp_v_ext));
        let temp_tail = temp_dir.join(format!("{}_tail.{}", prefix, temp_v_ext));
        let temp_list = temp_dir.join(format!("{}_list.txt", prefix));
        let temp_joined = temp_dir.join(format!("{}_joined.{}", prefix, temp_v_ext));
        let temp_audio = temp_dir.join(format!("{}_audio.mka", prefix));

        let mut video_parts = Vec::new();
        let cleanup_files = vec![
            temp_head.clone(),
            temp_mid_ts.clone(),
            temp_mid.clone(),
            temp_tail.clone(),
            temp_list.clone(),
            temp_joined.clone(),
            temp_audio.clone(),
        ];

        let mut run_smart_pipeline = || -> Result<(), String> {
            let mut part_offset = cur_offset;

            // 1. Head Edge (or Single-GOP Recode if mid is None)
            if let Some(head) = &plan.head {
                let trim_filter = if let Some(end_pts) = head.end_pts {
                    format!(
                        "trim=start={:.6}:end_pts={},setpts=PTS-STARTPTS",
                        head.start_time, end_pts
                    )
                } else {
                    format!(
                        "trim=start={:.6}:end={:.6},setpts=PTS-STARTPTS",
                        head.start_time, head.end_time
                    )
                };

                let mut head_args = vec![
                    "-y".to_string(),
                    "-hide_banner".to_string(),
                ];
                if metadata.rotation != 0 {
                    // Keep coded pixel orientation matching the stream-copied middle segment;
                    // the source display matrix is re-applied in the final mux.
                    head_args.push("-noautorotate".to_string());
                }
                head_args.extend(input_seek(head.seek_arg));
                head_args.extend([
                    "-copyts".to_string(),
                    "-i".to_string(),
                    source_file.to_string(),
                    "-vf".to_string(),
                    trim_filter,
                    "-an".to_string(),
                    "-sn".to_string(),
                ]);
                append_smart_encoder_args(&mut head_args);
                head_args.push(temp_head.to_string_lossy().to_string());

                let title = if plan.mid.is_none() {
                    format!("Export Cut (Smart Single Recode {})", smart_encoder)
                } else {
                    "Smart Export (Head Edge Recode)".to_string()
                };
                run_ffmpeg_command(
                    &ffmpeg_bin,
                    &title,
                    &head_args,
                    None,
                    part_offset,
                    head.duration,
                    total_cut_duration,
                    &progress_cb,
                )?;
                video_parts.push(temp_head.clone());
                part_offset += head.duration;
            }

            // 2. Middle Body (Stream copy interior GOPs with exact integer packet bounds)
            if let Some(mid) = &plan.mid {
                if is_hevc && use_mp4_temp {
                    // Unlike H.264, FFmpeg's concat demuxer does NOT auto-insert `hevc_mp4toannexb`
                    // on `.mp4` inputs. If the source HEVC MP4 (`hvc1`) stores VPS/SPS/PPS only
                    // out-of-band in `hvcC`, concat drops `Mid`'s `hvcC` and decodes `Mid` with
                    // `Head`'s SPS/PPS. Extracting `Mid` through `hevc_mp4toannexb` into MPEG-TS
                    // and remuxing to `hev1` MP4 injects the source VPS/SPS/PPS inline into
                    // `Mid`'s keyframe packets while preserving exact normalized timestamps.
                    let mut mid_ts_args = vec![
                        "-y".to_string(),
                        "-hide_banner".to_string(),
                    ];
                    mid_ts_args.extend(input_seek(mid.seek_arg));
                    mid_ts_args.extend([
                        "-copyts".to_string(),
                        "-i".to_string(),
                        source_file.to_string(),
                    ]);
                    if let Some(to_time) = mid.to_time {
                        mid_ts_args.push("-to".to_string());
                        mid_ts_args.push(format!("{:.6}", to_time));
                    }
                    mid_ts_args.extend([
                        "-an".to_string(),
                        "-sn".to_string(),
                        "-c:v".to_string(),
                        "copy".to_string(),
                        "-bsf:v".to_string(),
                        format!("{},hevc_mp4toannexb", mid.bsf_arg),
                        "-f".to_string(),
                        "mpegts".to_string(),
                        temp_mid_ts.to_string_lossy().to_string(),
                    ]);
                    run_ffmpeg_command(
                        &ffmpeg_bin,
                        "Smart Export (Stream Copy Interior HEVC GOPs)",
                        &mid_ts_args,
                        None,
                        part_offset,
                        mid.duration,
                        total_cut_duration,
                        &progress_cb,
                    )?;

                    let mid_remux_args = vec![
                        "-y".to_string(),
                        "-hide_banner".to_string(),
                        "-i".to_string(),
                        temp_mid_ts.to_string_lossy().to_string(),
                        "-c:v".to_string(),
                        "copy".to_string(),
                        "-tag:v".to_string(),
                        "hev1".to_string(),
                        "-video_track_timescale".to_string(),
                        timescale_str.clone(),
                        temp_mid.to_string_lossy().to_string(),
                    ];
                    run_ffmpeg_command(
                        &ffmpeg_bin,
                        "Smart Export (Remux Interior HEVC GOPs)",
                        &mid_remux_args,
                        None,
                        part_offset,
                        mid.duration,
                        total_cut_duration,
                        &progress_cb,
                    )?;
                } else {
                    let mut mid_args = vec![
                        "-y".to_string(),
                        "-hide_banner".to_string(),
                    ];
                    // VOB/MPG leave some frames without a timestamp; the copied middle lost them.
                    mid_args.extend(copy_input_fixes(source_file));
                    mid_args.extend(input_seek(mid.seek_arg));
                    mid_args.extend([
                        "-copyts".to_string(),
                        "-i".to_string(),
                        source_file.to_string(),
                    ]);
                    if let Some(to_time) = mid.to_time {
                        mid_args.push("-to".to_string());
                        mid_args.push(format!("{:.6}", to_time));
                    }
                    mid_args.extend([
                        "-an".to_string(),
                        "-sn".to_string(),
                        "-c:v".to_string(),
                        "copy".to_string(),
                        "-bsf:v".to_string(),
                        mid.bsf_arg.clone(),
                    ]);
                    if use_mp4_temp {
                        mid_args.push("-video_track_timescale".to_string());
                        mid_args.push(timescale_str.clone());
                    }
                    mid_args.push(temp_mid.to_string_lossy().to_string());

                    run_ffmpeg_command(
                        &ffmpeg_bin,
                        "Smart Export (Stream Copy Interior GOPs)",
                        &mid_args,
                        None,
                        part_offset,
                        mid.duration,
                        total_cut_duration,
                        &progress_cb,
                    )?;
                }
                video_parts.push(temp_mid.clone());
                part_offset += mid.duration;
            }

            // 3. Tail Edge
            if let Some(tail) = &plan.tail {
                let trim_filter = format!(
                    "trim=start_pts={}:end={:.6},setpts=PTS-STARTPTS",
                    tail.start_pts, tail.end_time
                );
                let mut tail_args = vec![
                    "-y".to_string(),
                    "-hide_banner".to_string(),
                ];
                if metadata.rotation != 0 {
                    // Keep coded pixel orientation matching the stream-copied middle segment;
                    // the source display matrix is re-applied in the final mux.
                    tail_args.push("-noautorotate".to_string());
                }
                tail_args.extend(input_seek(tail.seek_arg));
                tail_args.extend([
                    "-copyts".to_string(),
                    "-i".to_string(),
                    source_file.to_string(),
                    "-vf".to_string(),
                    trim_filter,
                    "-an".to_string(),
                    "-sn".to_string(),
                ]);
                append_smart_encoder_args(&mut tail_args);
                tail_args.push(temp_tail.to_string_lossy().to_string());

                run_ffmpeg_command(
                    &ffmpeg_bin,
                    "Smart Export (Tail Edge Recode)",
                    &tail_args,
                    None,
                    part_offset,
                    tail.duration,
                    total_cut_duration,
                    &progress_cb,
                )?;
                video_parts.push(temp_tail.clone());
            }

            if video_parts.is_empty() {
                return Err("Smart Export produced no video segments".to_string());
            }

            // 4. Concatenate video parts (skip concat if only 1 video part)
            let joined_video = if video_parts.len() == 1 {
                video_parts[0].clone()
            } else {
                let mut list_content = String::new();
                for part in &video_parts {
                    let clean = part.to_string_lossy().replace('\\', "/");
                    list_content.push_str(&format!("file '{}'\n", clean));
                }
                std::fs::write(&temp_list, &list_content).map_err(|e| e.to_string())?;
                crate::media::command_log::note_helper_file(&temp_list, &list_content);

                let mut join_args = vec![
                    "-y".to_string(),
                    "-hide_banner".to_string(),
                    "-f".to_string(),
                    "concat".to_string(),
                    "-safe".to_string(),
                    "0".to_string(),
                    "-i".to_string(),
                    temp_list.to_string_lossy().to_string(),
                    "-c:v".to_string(),
                    "copy".to_string(),
                ];
                if use_mp4_temp {
                    if is_hevc {
                        join_args.push("-tag:v".to_string());
                        join_args.push("hev1".to_string());
                    }
                    join_args.push("-video_track_timescale".to_string());
                    join_args.push(timescale_str.clone());
                }
                join_args.push(temp_joined.to_string_lossy().to_string());

                run_ffmpeg_command(
                    &ffmpeg_bin,
                    "Smart Export (Concat Video Parts)",
                    &join_args,
                    None,
                    cur_offset,
                    seg_duration,
                    total_cut_duration,
                    &progress_cb,
                )?;
                temp_joined.clone()
            };

            // 5. Audio handling & Final Mux
            if !export_audio_indices(&settings, metadata).is_empty() {
                // Start audio exactly where the video starts. `video_lead_in` is non-zero only
                // when the cut begins before the first video frame (see plan_smart_export).
                let audio_start = start + plan.video_lead_in;
                // Sound comes in pieces of 20 to 40 ms: a one-frame clip needs at least one of them.
                let audio_duration = (seg_duration - plan.video_lead_in).max(0.045);
                let audio_anchor = ((audio_start - 0.5).max(0.0) * 1000.0).floor() / 1000.0;
                let audio_fine_offset = (audio_start - audio_anchor).max(0.0);

                let mut audio_args = vec![
                    "-y".to_string(),
                    "-hide_banner".to_string(),
                    "-ss".to_string(),
                    format!("{:.6}", audio_anchor),
                    "-i".to_string(),
                    source_file.to_string(),
                    "-ss".to_string(),
                    format!("{:.6}", audio_fine_offset),
                    "-t".to_string(),
                    format!("{:.6}", audio_duration),
                    "-vn".to_string(),
                ];
                for idx in export_audio_indices(&settings, metadata) {
                    audio_args.push("-map".to_string());
                    audio_args.push(format!("0:{}", idx));
                }

                if settings.normalize_audio || repair_pan.is_some() || settings.audio_sync_offset_ms.abs() > 0.5 || (settings.audio_action != "copy" && !settings.audio_action.is_empty()) || force_audio_encode || has_audio_fade {
                    let codec = if settings.audio_action != "copy" && !settings.audio_action.is_empty() {
                        settings.audio_action.as_str()
                    } else {
                        fallback_audio_codec
                    };
                    audio_args.push("-c:a".to_string());
                    audio_args.push(codec.to_string());
                    audio_args.push("-b:a".to_string());
                    audio_args.push(if settings.audio_bitrate.is_empty() {
                        "192k".to_string()
                    } else {
                        settings.audio_bitrate.clone()
                    });
                    let mut af_filters: Vec<String> = Vec::new();
                    if let Some(pan) = repair_pan {
                        af_filters.push(pan.to_string());
                    }
                    if settings.audio_sync_offset_ms > 0.5 {
                        af_filters.push(format!("adelay={:.0}:all=1", settings.audio_sync_offset_ms));
                    } else if settings.audio_sync_offset_ms < -0.5 {
                        af_filters.push(format!("atrim=start={:.3},asetpts=PTS-STARTPTS", -settings.audio_sync_offset_ms / 1000.0));
                    }
                    if settings.normalize_audio {
                        af_filters.push(loudnorm_filter(settings.target_lufs, metadata));
                    }
                    if has_audio_fade {
                        if let Some(fade_f) = audio_edge_fade_filter(settings.audio_fade_ms, audio_duration) {
                            af_filters.push(fade_f);
                        }
                    }
                    if mute_clip {
                        af_filters.push("volume=0".to_string());
                    }
                    if !af_filters.is_empty() {
                        audio_args.push("-af".to_string());
                        audio_args.push(af_filters.join(","));
                    }
                } else {
                    audio_args.push("-c:a".to_string());
                    audio_args.push("copy".to_string());
                }
                audio_args.push(temp_audio.to_string_lossy().to_string());

                run_ffmpeg_command(
                    &ffmpeg_bin,
                    "Smart Export (Extract Audio Track)",
                    &audio_args,
                    None,
                    cur_offset,
                    seg_duration,
                    total_cut_duration,
                    &progress_cb,
                )?;

                // 6. Mux Joined Video + Audio into target_path
                let smart_subs = !export_subtitle_tracks(&settings, metadata, &target_ext_lc).is_empty();
                let mut mux_args = vec!["-y".to_string(), "-hide_banner".to_string()];
                // Rotation note: an input option, so it goes before the video it belongs to.
                // Re-apply the source's own display matrix when metadata.rotation != 0 too,
                // since concat / temp remuxes drop stream display-matrix side data.
                if has_rotate || metadata.rotation != 0 {
                    mux_args.push("-display_rotation".to_string());
                    mux_args.push(get_display_rotation_ccw(settings.rotate_deg, metadata.rotation));
                }
                mux_args.extend(vec![
                    "-i".to_string(),
                    joined_video.to_string_lossy().to_string(),
                    "-i".to_string(),
                    temp_audio.to_string_lossy().to_string(),
                    // The source (same range) as input 2: subtitles, and the original's metadata
                    // and chapters (the joined parts have neither).
                    "-ss".to_string(),
                    format!("{:.6}", start),
                    "-t".to_string(),
                    format!("{:.6}", seg_duration),
                    "-i".to_string(),
                    source_file.to_string(),
                ]);
                mux_args.extend(vec![
                    "-map".to_string(),
                    "0:v".to_string(),
                    "-map".to_string(),
                    "1:a?".to_string(),
                    "-map_metadata".to_string(),
                    "2".to_string(),
                    "-map_chapters".to_string(),
                    "2".to_string(),
                    "-c:v".to_string(),
                    "copy".to_string(),
                    "-c:a".to_string(),
                    "copy".to_string(),
                ]);
                // temp_audio holds only the chosen tracks, in order: mark the default one.
                let chosen_audio = export_audio_indices(&settings, metadata);
                let default_audio = settings.default_audio_track_index.or_else(|| {
                    metadata
                        .streams
                        .iter()
                        .find(|s| s.codec_type == "audio" && s.is_default && chosen_audio.contains(&s.index))
                        .map(|s| s.index)
                });
                for (n, idx) in chosen_audio.iter().enumerate() {
                    let is_default = match default_audio {
                        Some(d) if chosen_audio.contains(&d) => d == *idx,
                        _ => n == 0,
                    };
                    mux_args.push(format!("-disposition:a:{}", n));
                    mux_args.push(if is_default { "default".to_string() } else { "0".to_string() });
                }
                if smart_subs {
                    mux_args.extend(track_map_args(&settings, metadata, &target_ext_lc, None, Some(2)));
                }
                if target_is_mp4_family {
                    if is_hevc {
                        mux_args.push("-tag:v".to_string());
                        mux_args.push("hev1".to_string());
                    }
                    mux_args.push("-video_track_timescale".to_string());
                    mux_args.push(timescale_str.clone());
                }
                mux_args.push("-progress".to_string());
                mux_args.push("pipe:1".to_string());
                mux_args.push(target_path.to_string());

                run_ffmpeg_command(
                    &ffmpeg_bin,
                    "Smart Export (Final A/V Mux)",
                    &mux_args,
                    Some(target_path),
                    cur_offset,
                    seg_duration,
                    total_cut_duration,
                    &progress_cb,
                )?;
            } else {
                // Video-only mux into target_path
                let smart_subs = !export_subtitle_tracks(&settings, metadata, &target_ext_lc).is_empty();
                let mut mux_args = vec!["-y".to_string(), "-hide_banner".to_string()];
                // Rotation note: an input option, so it goes before the video it belongs to.
                // Re-apply the source's own display matrix when metadata.rotation != 0 too,
                // since concat / temp remuxes drop stream display-matrix side data.
                if has_rotate || metadata.rotation != 0 {
                    mux_args.push("-display_rotation".to_string());
                    mux_args.push(get_display_rotation_ccw(settings.rotate_deg, metadata.rotation));
                }
                mux_args.extend(vec![
                    "-i".to_string(),
                    joined_video.to_string_lossy().to_string(),
                    // The source (same range) as input 1: subtitles, and the original's metadata
                    // and chapters (the joined parts have neither).
                    "-ss".to_string(),
                    format!("{:.6}", start),
                    "-t".to_string(),
                    format!("{:.6}", seg_duration),
                    "-i".to_string(),
                    source_file.to_string(),
                    "-map".to_string(),
                    "0:v".to_string(),
                    "-map_metadata".to_string(),
                    "1".to_string(),
                    "-map_chapters".to_string(),
                    "1".to_string(),
                ]);
                if smart_subs {
                    mux_args.extend(track_map_args(&settings, metadata, &target_ext_lc, None, Some(1)));
                }
                mux_args.extend(vec![
                    "-c:v".to_string(),
                    "copy".to_string(),
                ]);
                if target_is_mp4_family {
                    if is_hevc {
                        mux_args.push("-tag:v".to_string());
                        mux_args.push("hev1".to_string());
                    }
                    mux_args.push("-video_track_timescale".to_string());
                    mux_args.push(timescale_str.clone());
                }
                mux_args.push("-progress".to_string());
                mux_args.push("pipe:1".to_string());
                mux_args.push(target_path.to_string());

                run_ffmpeg_command(
                    &ffmpeg_bin,
                    "Smart Export (Final Video Mux)",
                    &mux_args,
                    Some(target_path),
                    cur_offset,
                    seg_duration,
                    total_cut_duration,
                    &progress_cb,
                )?;
            }

            Ok(())
        };

        let result = run_smart_pipeline();

        // Always clean up intermediate temporary files
        for f in &cleanup_files {
            let _ = std::fs::remove_file(f);
        }

        result
    };

    let is_merge = settings.multi_cut_mode == "merge" || settings.multi_cut_mode == "separate_merge";
    let is_separate = settings.multi_cut_mode == "separate" || settings.multi_cut_mode == "separate_merge";

    let mut temp_files = Vec::new();
    let temp_dir = std::env::temp_dir();
    let mut base_offset: f64 = 0.0;

    // Cuts one clip to `target`. A looped clip is cut once ([start, loop_end)) and then repeated
    // until its end.
    let loop_fps = if metadata.fps > 0.0 { metadata.fps } else { 30.0 };
    let cut_clip = |seg: &crate::state::Segment, offset: f64, target: &str| -> Result<(), String> {
        match clip_loop(seg, loop_fps) {
            None => run_cut_segment(seg.start, seg.end, offset, target, seg.audio_muted),
            Some((loop_end, total)) => {
                let base_path = temp_dir.join(format!(
                    "hybridcut_loopbase_{}_{}.{}",
                    std::process::id(),
                    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos(),
                    ext
                ));
                let base_str = base_path.to_string_lossy().to_string();
                let result = run_cut_segment(seg.start, loop_end, offset, &base_str, seg.audio_muted).and_then(|_| {
                    loop_file_to(
                        &ffmpeg_bin,
                        &base_str,
                        loop_end - seg.start,
                        total,
                        loop_fps,
                        target,
                        offset + (loop_end - seg.start),
                        total_cut_duration,
                        &progress_cb,
                    )
                });
                let _ = std::fs::remove_file(&base_path);
                result
            }
        }
    };

    if is_separate {
        let separate_dir = separate_clips_output_dir(
            &out_dir,
            &metadata.file_name,
            settings.separate_in_subfolder,
        );
        if settings.separate_in_subfolder {
            std::fs::create_dir_all(&separate_dir)
                .map_err(|e| format!("Couldn't create the folder {}: {}", separate_dir, e))?;
        }
        for (idx, seg) in segments.iter().enumerate() {
            let seg_dur = (seg.end - seg.start).max(0.001);
            let out_name = crate::components::export_panel::resolve_clip_output_name(
                &settings.output_filename_pattern,
                &metadata.file_name,
                idx,
                segments.len(),
                Some((seg.start, seg.end)),
                Some(seg.name.as_str()),
                settings.use_clip_names,
            );
            let out_path = free_output_path(&separate_dir, &out_name, ext);
            let out_str = out_path.to_string_lossy().to_string();
            cut_clip(seg, base_offset, &out_str)?;
            base_offset += seg_dur;
            created_files.push(out_str.clone());
            if is_merge {
                temp_files.push(out_str);
            }
        }
    }

    if is_merge {
        if temp_files.is_empty() {
            for (idx, seg) in segments.iter().enumerate() {
                let seg_dur = (seg.end - seg.start).max(0.001);
                let temp_path = temp_dir.join(format!(
                    "hybridcut_part_{}_{}_{}.{}",
                    std::process::id(),
                    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos(),
                    idx,
                    ext
                ));
                let temp_str = temp_path.to_string_lossy().to_string();
                cut_clip(seg, base_offset, &temp_str)?;
                base_offset += seg_dur;
                temp_files.push(temp_str);
            }
        }

        progress_cb(99.0);

        let concat_list_file = temp_dir.join(format!(
            "hybridcut_concat_{}_{}.txt",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
        ));
        let mut list_content = String::new();
        for f in &temp_files {
            let clean = f.replace('\\', "/").replace('\'', "'\\''");
            list_content.push_str(&format!("file '{}'\n", clean));
        }
        let _ = std::fs::write(&concat_list_file, &list_content);
        crate::media::command_log::note_helper_file(std::path::Path::new(&concat_list_file), &list_content);

        let merged_name = resolve_filename_pattern(
            &settings.output_filename_pattern,
            &metadata.file_name,
            0,
            1,
        );
        let final_merged_path = free_output_path(&out_dir, &format!("{}_merged", merged_name), ext);
        let final_str = final_merged_path.to_string_lossy().to_string();

        let mut cmd = Command::new(&ffmpeg_bin);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut merge_args: Vec<String> = vec![
            "-y".to_string(),
            "-hide_banner".to_string(),
            "-f".to_string(),
            "concat".to_string(),
            "-safe".to_string(),
            "0".to_string(),
            "-i".to_string(),
            concat_list_file.to_string_lossy().to_string(),
            "-map".to_string(),
            "0".to_string(),
            "-c".to_string(),
            "copy".to_string(),
            final_str.clone(),
        ];
        prepare_output_args(&mut merge_args, &final_str);
        let tracked_id = crate::media::command_log::start_command(
            &format!("Merge Segments ({} clips)", segments.len()),
            &ffmpeg_bin.to_string_lossy(),
            &merge_args,
            Some(final_str.clone()),
        );
        let res = match cmd.args(&merge_args).output() {
            Ok(o) => o,
            Err(e) => {
                let _ = std::fs::remove_file(concat_list_file);
                let err_msg = format!("Merge failed: {}", e);
                crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
                return Err(err_msg);
            }
        };

        let _ = std::fs::remove_file(concat_list_file);
        if settings.multi_cut_mode == "merge" {
            for f in temp_files {
                let _ = std::fs::remove_file(f);
            }
        }

        if !res.status.success() {
            let _ = std::fs::remove_file(&final_str);
            let err_msg = clean_ffmpeg_error(&String::from_utf8_lossy(&res.stderr));
            crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
            return Err(err_msg);
        }
        crate::media::command_log::complete_command(
            &tracked_id,
            Some(format!("Merged into {}", final_str)),
        );
        created_files.push(final_str);
    }

    progress_cb(100.0);
    Ok(created_files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{ExportSettings, Segment, VideoMetadata};
    use std::path::PathBuf;

    fn get_or_create_test_video() -> PathBuf {
        static TEST_VIDEO_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = TEST_VIDEO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp_dir = std::env::temp_dir();
        let test_path = temp_dir.join("hybridcut_unit_test.mp4");
        if test_path.exists() {
            return test_path;
        }

        let ffmpeg_bin = get_ffmpeg_path();
        let mut cmd = Command::new(&ffmpeg_bin);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let status = cmd
            .args([
                "-y",
                "-f", "lavfi", "-i", "testsrc=duration=10:size=640x360:rate=30",
                "-f", "lavfi", "-i", "sine=frequency=1000:duration=10",
                "-g", "60",
                "-c:v", "libx264",
                "-c:a", "aac",
                &test_path.to_string_lossy(),
            ])
            .status()
            .expect("Failed to create test video");

        assert!(status.success(), "Failed to create test video with ffmpeg");
        test_path
    }

    #[test]
    fn test_smart_decode_anchor_and_interior_keyframes() {
        let test_video = get_or_create_test_video();
        let test_video_str = test_video.to_string_lossy();
        let meta = VideoMetadata {
            file_path: test_video_str.to_string(),
            duration: 10.0,
            fps: 30.0,
            video_codec: "h264".to_string(),
            audio_codec: "aac".to_string(),
            has_audio: true,
            keyframes: Vec::new(),
            ..Default::default()
        };

        let anchor_1_5 = get_smart_decode_anchor(&test_video_str, 1.5, &meta);
        assert!((anchor_1_5 - 0.0).abs() < 0.05, "Anchor for 1.5s should be 0.0s, got {}", anchor_1_5);

        let anchor_3_5 = get_smart_decode_anchor(&test_video_str, 3.5, &meta);
        assert!((anchor_3_5 - 2.0).abs() < 0.05, "Anchor for 3.5s should be 2.0s, got {}", anchor_3_5);

        let interior = find_interior_keyframes(&test_video_str, 1.5, 7.2, &meta);
        assert!(!interior.is_empty(), "Should find interior keyframes between 1.5 and 7.2");
        assert!(interior.iter().any(|&k| (k - 2.0).abs() < 0.05), "Should contain 2.0s keyframe");
        assert!(interior.iter().any(|&k| (k - 4.0).abs() < 0.05), "Should contain 4.0s keyframe");
        assert!(interior.iter().any(|&k| (k - 6.0).abs() < 0.05), "Should contain 6.0s keyframe");
        assert!(!are_smart_boundaries_safe(&test_video_str, 1.5, 7.2, &meta));
        assert!(are_smart_boundaries_safe(&test_video_str, 2.0, 6.0, &meta));
    }

    /// MKV files used to lose everything up to the second keyframe when a Smart cut started at
    /// the beginning of the video.
    #[test]
    fn test_smart_keeps_the_start_of_mkv() {
        let source = std::env::temp_dir().join(format!("hybridcut_mkv_start_{}.mkv", std::process::id()));
        let made = Command::new(get_ffmpeg_path())
            .args(["-y", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=30000/1001:d=6"])
            .args(["-c:v", "libx264", "-preset", "fast", "-g", "48", "-sc_threshold", "0", "-pix_fmt", "yuv420p"])
            .arg(&source)
            .status();
        if !made.map(|s| s.success()).unwrap_or(false) {
            return; // ffmpeg is not available
        }
        let fps = 30000.0 / 1001.0;
        let mut meta = VideoMetadata::default();
        meta.fps = fps;
        meta.duration = 6.0;
        meta.video_codec = "h264".to_string();
        let plan = plan_smart_export(&source.to_string_lossy(), 0.0, 101.0 / fps, &meta);
        let mid = plan.mid.expect("the start is copied");
        let copied = source.with_extension("copied.mkv");
        let _ = Command::new(get_ffmpeg_path())
            .args(["-y", "-v", "error", "-copyts", "-i"])
            .arg(&source)
            .args(["-an", "-c:v", "copy", "-bsf:v", &mid.bsf_arg])
            .arg(&copied)
            .status();
        let counted = Command::new(crate::media::probe::get_ffprobe_path())
            .args(["-v", "error", "-count_frames", "-select_streams", "v:0"])
            .args(["-show_entries", "stream=nb_read_frames", "-of", "csv=p=0"])
            .arg(&copied)
            .output()
            .unwrap();
        let _ = std::fs::remove_file(&source);
        let _ = std::fs::remove_file(&copied);
        let frames: u32 = String::from_utf8_lossy(&counted.stdout).trim().parse().unwrap_or(0);
        assert!(frames >= 90, "only {} frames were copied", frames);
    }

    #[test]
    fn test_smart_export_audio_video_sync() {
        let test_video = get_or_create_test_video();
        let test_video_str = test_video.to_string_lossy();
        let meta = VideoMetadata {
            file_path: test_video_str.to_string(),
            file_name: "hybridcut_unit_test.mp4".to_string(),
            duration: 10.0,
            fps: 30.0,
            video_codec: "h264".to_string(),
            audio_codec: "aac".to_string(),
            has_audio: true,
            keyframes: Vec::new(),
            ..Default::default()
        };

        let out_dir = std::env::temp_dir().to_string_lossy().to_string();
        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.output_dir = out_dir;
        settings.output_filename_pattern = "test_smart_out_{index}".to_string();
        settings.output_container = "mp4".to_string();

        let segments = vec![Segment::new("seg-1", "Clip 1", 1.5, 7.2, "#14b8a6")];

        let created = execute_cut_job(&settings, &test_video_str, &segments, &meta, |_| {})
            .expect("Smart export failed");

        assert_eq!(created.len(), 1);
        let out_file = &created[0];
        assert!(std::path::Path::new(out_file).exists());

        // Probe packets of out_file with ffprobe to verify pts alignment
        let ffprobe_bin = crate::media::probe::get_ffprobe_path();

        // 1. Check video start pts
        let v_out = Command::new(&ffprobe_bin)
            .args([
                "-v", "error",
                "-select_streams", "v:0",
                "-show_entries", "packet=pts_time",
                "-read_intervals", "%+0.1",
                "-of", "csv=p=0",
                out_file,
            ])
            .output()
            .expect("ffprobe video check failed");
        let v_pts_str = String::from_utf8_lossy(&v_out.stdout);
        let first_v_pts: f64 = v_pts_str.lines().next().and_then(|l| l.trim().parse().ok()).unwrap_or(-999.0);
        assert!((first_v_pts - 0.0).abs() < 0.05, "First video packet PTS should be 0.000s, got {}", first_v_pts);

        // 2. Check audio start pts
        let a_out = Command::new(&ffprobe_bin)
            .args([
                "-v", "error",
                "-select_streams", "a:0",
                "-show_entries", "packet=pts_time",
                "-read_intervals", "%+0.1",
                "-of", "csv=p=0",
                out_file,
            ])
            .output()
            .expect("ffprobe audio check failed");
        let a_pts_str = String::from_utf8_lossy(&a_out.stdout);
        let first_a_pts: f64 = a_pts_str.lines().next().and_then(|l| l.trim().parse().ok()).unwrap_or(-999.0);
        assert!((first_a_pts - 0.0).abs() < 0.05, "First audio packet PTS should be 0.000s, got {}", first_a_pts);

        let _ = std::fs::remove_file(out_file);
    }

    #[test]
    fn test_smart_export_single_gop_sync() {
        let test_video = get_or_create_test_video();
        let test_video_str = test_video.to_string_lossy();
        let meta = VideoMetadata {
            file_path: test_video_str.to_string(),
            file_name: "hybridcut_unit_test.mp4".to_string(),
            duration: 10.0,
            fps: 30.0,
            video_codec: "h264".to_string(),
            audio_codec: "aac".to_string(),
            has_audio: true,
            keyframes: Vec::new(),
            ..Default::default()
        };

        let out_dir = std::env::temp_dir().to_string_lossy().to_string();
        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.output_dir = out_dir;
        settings.output_filename_pattern = "test_single_gop_{index}".to_string();
        settings.output_container = "mp4".to_string();

        // 1.2 to 1.8 is strictly inside GOP 0 (which is 0.0 to 2.0). There are no interior keyframes.
        let segments = vec![Segment::new("seg-short", "Short Clip", 1.2, 1.8, "#14b8a6")];

        let created = execute_cut_job(&settings, &test_video_str, &segments, &meta, |_| {})
            .expect("Single GOP smart export failed");

        assert_eq!(created.len(), 1);
        let out_file = &created[0];
        assert!(std::path::Path::new(out_file).exists());

        let ffprobe_bin = crate::media::probe::get_ffprobe_path();

        // 1. Check video start pts
        let v_out = Command::new(&ffprobe_bin)
            .args([
                "-v", "error",
                "-select_streams", "v:0",
                "-show_entries", "packet=pts_time",
                "-read_intervals", "%+0.1",
                "-of", "csv=p=0",
                out_file,
            ])
            .output()
            .expect("ffprobe video check failed");
        let v_pts_str = String::from_utf8_lossy(&v_out.stdout);
        let first_v_pts: f64 = v_pts_str.lines().next().and_then(|l| l.trim().parse().ok()).unwrap_or(-999.0);
        assert!((first_v_pts - 0.0).abs() < 0.05, "First video packet PTS should be 0.000s, got {}", first_v_pts);

        // 2. Check audio start pts
        let a_out = Command::new(&ffprobe_bin)
            .args([
                "-v", "error",
                "-select_streams", "a:0",
                "-show_entries", "packet=pts_time",
                "-read_intervals", "%+0.1",
                "-of", "csv=p=0",
                out_file,
            ])
            .output()
            .expect("ffprobe audio check failed");
        let a_pts_str = String::from_utf8_lossy(&a_out.stdout);
        let first_a_pts: f64 = a_pts_str.lines().next().and_then(|l| l.trim().parse().ok()).unwrap_or(-999.0);
        assert!((first_a_pts - 0.0).abs() < 0.05, "First audio packet PTS should be 0.000s, got {}", first_a_pts);

        let _ = std::fs::remove_file(out_file);
    }

    #[test]
    fn test_smart_export_open_gop_hevc_exact_frames() {
        let temp_dir = std::env::temp_dir();
        let hevc_src = temp_dir.join("hybridcut_unit_test_hevc.mp4");
        let ffmpeg_bin = get_ffmpeg_path();

        let status = Command::new(&ffmpeg_bin)
            .args([
                "-y",
                "-f", "lavfi", "-i", "testsrc2=duration=8:size=320x240:rate=30",
                "-c:v", "libx265",
                "-preset", "ultrafast",
                "-x265-params", "keyint=60:min-keyint=60:bframes=4:log-level=error",
                &hevc_src.to_string_lossy(),
            ])
            .status()
            .expect("Failed to create HEVC test video");
        assert!(status.success());

        let hevc_src_str = hevc_src.to_string_lossy().to_string();
        let meta = VideoMetadata {
            file_path: hevc_src_str.clone(),
            file_name: "hybridcut_unit_test_hevc.mp4".to_string(),
            duration: 8.0,
            fps: 30.0,
            video_codec: "hevc".to_string(),
            has_audio: false,
            keyframes: Vec::new(),
            ..Default::default()
        };

        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.audio_action = "mute".to_string();
        settings.output_dir = temp_dir.to_string_lossy().to_string();
        settings.output_filename_pattern = "test_hevc_smart_out_{index}".to_string();
        settings.output_container = "mp4".to_string();

        // 2.1s to 7.0s at 30fps = exactly 147 frames spanning Open-GOP CRA keyframes at 4.0s and 6.0s
        let segments = vec![Segment::new("seg-hevc", "HEVC Clip", 2.1, 7.0, "#14b8a6")];
        let created = execute_cut_job(&settings, &hevc_src_str, &segments, &meta, |_| {})
            .expect("HEVC Open-GOP smart export failed");
        let out_file = &created[0];

        let decode_out = Command::new(&ffmpeg_bin)
            .args(["-v", "warning", "-i", out_file, "-f", "framecrc", "-"])
            .output()
            .expect("Failed to decode HEVC smart export output");
        let stderr_str = String::from_utf8_lossy(&decode_out.stderr);
        assert!(
            stderr_str.trim().is_empty(),
            "Expected zero decoder warnings on Open-GOP HEVC smart export, got: {}",
            stderr_str
        );
        let frame_count = String::from_utf8_lossy(&decode_out.stdout)
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .count();
        assert_eq!(frame_count, 147, "Expected exactly 147 frames for 2.1s..7.0s @ 30fps, got {}", frame_count);

        let _ = std::fs::remove_file(out_file);
        let _ = std::fs::remove_file(hevc_src);
    }

    #[test]
    fn test_smart_export_non_round_keyframe_first_frame_accuracy() {
        let temp_dir = std::env::temp_dir();
        let g50_src = temp_dir.join("hybridcut_unit_test_g50.mp4");
        let ffmpeg_bin = get_ffmpeg_path();

        // Keyframes every 50 frames at 30fps -> 0.0s, 1.666667s, 3.333333s, 5.000000s
        let status = Command::new(&ffmpeg_bin)
            .args([
                "-y",
                "-f", "lavfi", "-i", "testsrc2=duration=7:size=320x240:rate=30",
                "-c:v", "libx264",
                "-preset", "ultrafast",
                "-g", "50",
                "-sc_threshold", "0",
                &g50_src.to_string_lossy(),
            ])
            .status()
            .expect("Failed to create g50 test video");
        assert!(status.success());

        let g50_src_str = g50_src.to_string_lossy().to_string();
        let meta = VideoMetadata {
            file_path: g50_src_str.clone(),
            file_name: "hybridcut_unit_test_g50.mp4".to_string(),
            duration: 7.0,
            fps: 30.0,
            video_codec: "h264".to_string(),
            has_audio: false,
            keyframes: Vec::new(),
            ..Default::default()
        };

        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.audio_action = "mute".to_string();
        settings.output_dir = temp_dir.to_string_lossy().to_string();
        settings.output_filename_pattern = "test_g50_smart_out_{index}".to_string();
        settings.output_container = "mp4".to_string();

        // Cut from 2.000000s (frame 60, anchored at 1.666667s) to 5.500000s (frame 165) = 105 frames
        let segments = vec![Segment::new("seg-g50", "G50 Clip", 2.0, 5.5, "#14b8a6")];
        let created = execute_cut_job(&settings, &g50_src_str, &segments, &meta, |_| {})
            .expect("G50 smart export failed");
        let out_file = &created[0];

        let decode_out = Command::new(&ffmpeg_bin)
            .args(["-v", "warning", "-i", out_file, "-f", "framecrc", "-"])
            .output()
            .expect("Failed to decode G50 smart export output");
        let frame_count = String::from_utf8_lossy(&decode_out.stdout)
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .count();
        assert_eq!(frame_count, 105, "Expected 105 frames (no dropped first frame at 2.0s), got {}", frame_count);

        let _ = std::fs::remove_file(out_file);
        let _ = std::fs::remove_file(g50_src);
    }

    #[test]
    fn test_parse_cropdetect_output_black_borders() {
        let sample_output = r#"
[Parsed_cropdetect_0 @ 000001f3c3a9d080] x1:0 x2:1919 y1:130 y2:949 w:1920 h:820 x:0 y:130 pts:1200 t:0.040000 crop=1920:820:0:130
[Parsed_cropdetect_0 @ 000001f3c3a9d080] x1:0 x2:1919 y1:140 y2:939 w:1920 h:800 x:0 y:140 pts:2400 t:0.080000 crop=1920:800:0:140
"#;
        let crop = parse_cropdetect_output(sample_output, 1920, 1080).expect("Should detect black borders");
        assert!((crop.x - 0.0).abs() < 1e-4);
        assert!((crop.y - (140.0 / 1080.0)).abs() < 1e-4);
        assert!((crop.width - 1.0).abs() < 1e-4);
        assert!((crop.height - (800.0 / 1080.0)).abs() < 1e-4);
    }

    #[test]
    fn test_parse_cropdetect_output_no_crop() {
        let sample_output = r#"
[Parsed_cropdetect_0 @ 000001f3c3a9d080] x1:0 x2:1919 y1:0 y2:1079 w:1920 h:1080 x:0 y:0 pts:1200 t:0.040000 crop=1920:1080:0:0
"#;
        let crop = parse_cropdetect_output(sample_output, 1920, 1080);
        assert!(crop.is_none(), "When crop matches dimensions, no black borders are present");
    }

    #[test]
    fn test_parse_cropdetect_output_negligible_border_rejected() {
        // 8px rounding noise (1072 vs 1080) should be rejected
        let sample_output = r#"
[Parsed_cropdetect_0 @ 000001f3c3a9d080] crop=1920:1072:0:4
"#;
        let crop = parse_cropdetect_output(sample_output, 1920, 1080);
        assert!(crop.is_none(), "Negligible border <= 16px should be rejected as original frame");
    }

    #[test]
    fn test_parse_cropdetect_output_dark_frame_rejected() {
        // Tiny 112x80 sliver in 1080p frame from black scene should be rejected
        let sample_output = r#"
[Parsed_cropdetect_0 @ 000001f3c3a9d080] crop=112:80:904:500
"#;
        let crop = parse_cropdetect_output(sample_output, 1920, 1080);
        assert!(crop.is_none(), "Tiny slivers from dark scenes should be rejected");
    }

    #[test]
    fn test_parse_cropdetect_output_pure_black_rejected() {
        let sample_output = r#"
[Parsed_cropdetect_0 @ 000001f3c3a9d080] crop=-1904:-1072:1914:1078
"#;
        let crop = parse_cropdetect_output(sample_output, 1920, 1080);
        assert!(crop.is_none(), "Negative dimensions from black frames should be rejected");
    }

    #[test]
    fn test_smart_export_mkv_delayed_video_start_and_bframe_dts() {
        let temp_dir = std::env::temp_dir();
        let mkv_src = temp_dir.join("hybridcut_unit_test_delayed_v.mkv");
        let ffmpeg_bin = get_ffmpeg_path();

        // Reproduce an MKV where audio starts at 0.000s, video starts at 0.085s, and H.264 uses
        // 2 B-frames (so Matroska omits DTS on the first 2 video packets).
        let status = Command::new(&ffmpeg_bin)
            .args([
                "-y",
                "-f", "lavfi", "-i", "testsrc2=duration=6:size=320x240:rate=25",
                "-f", "lavfi", "-i", "sine=frequency=1000:duration=6",
                "-vf", "setpts=PTS+0.085/TB",
                "-c:v", "libx264",
                "-preset", "ultrafast",
                "-g", "50",
                "-bf", "2",
                "-sc_threshold", "0",
                "-c:a", "aac",
                &mkv_src.to_string_lossy(),
            ])
            .status()
            .expect("Failed to create delayed-video MKV test file");
        assert!(status.success());

        let mkv_src_str = mkv_src.to_string_lossy().to_string();
        let meta = VideoMetadata {
            file_path: mkv_src_str.clone(),
            file_name: "hybridcut_unit_test_delayed_v.mkv".to_string(),
            duration: 6.085,
            fps: 25.0,
            video_codec: "h264".to_string(),
            audio_codec: "aac".to_string(),
            has_audio: true,
            keyframes: Vec::new(),
            ..Default::default()
        };

        let plan = plan_smart_export(&mkv_src_str, 0.0, 4.5, &meta);
        assert!(
            plan.head.is_none(),
            "Cutting from 0.0s before a 0.085s first video packet must not schedule an empty head recode"
        );
        assert!(
            (plan.video_lead_in - (0.085 - file_start_time(&mkv_src_str))).abs() < 0.01,
            "Expected the picture ~0.085s after the start of the file, got {}",
            plan.video_lead_in
        );

        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.video_encoder = "libx264".to_string();
        settings.audio_action = "copy".to_string();
        settings.output_dir = temp_dir.to_string_lossy().to_string();
        settings.output_filename_pattern = "test_mkv_delayed_v_out_{index}".to_string();
        settings.output_container = "original".to_string();

        let segments = vec![Segment::new("seg-mkv", "MKV Clip", 0.0, 4.5, "#14b8a6")];
        let created = execute_cut_job(&settings, &mkv_src_str, &segments, &meta, |_| {})
            .expect("Smart export on MKV with delayed video start failed");
        let out_file = &created[0];

        // Verify the first GOP (50 frames = 2.0s) was not dropped by the mid-segment noise BSF:
        // [0.085s .. 4.500s] at 25fps = ~110 frames. If GOP 0 were dropped, only ~60 frames would survive.
        let decode_out = Command::new(&ffmpeg_bin)
            .args(["-v", "error", "-i", out_file, "-map", "0:v:0", "-f", "framecrc", "-"])
            .output()
            .expect("Failed to decode MKV smart export output");
        let frame_count = String::from_utf8_lossy(&decode_out.stdout)
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .count();
        assert!(
            frame_count >= 108,
            "Expected >= 108 video frames (first GOP intact), got {}",
            frame_count
        );

        let _ = std::fs::remove_file(out_file);
        let _ = std::fs::remove_file(mkv_src);
    }

    #[test]
    fn test_clean_ffmpeg_error_banner_stripped() {
        let raw = r#"ffmpeg version n8.0-23-gd1f31a829d-20251022 Copyright (c) 2000-2025 the FFmpeg developers
  built with gcc 15.2.0 (crosstool-NG 1.28.0.1_403899e)
  configuration: --prefix=/ffbuild/prefix --pkg-config-flags=--static
  --enable-gpl --enable-version3
  libavutil      60.  8.100 / 60.  8.100
  libavcodec     62. 11.100 / 62. 11.100
  libavformat    62.  3.100 / 62.  3.100
  libavdevice    62.  1.100 / 62.  1.100
  libavfilter    11.  4.100 / 11.  4.100
  libswscale      9.  1.100 /  9.  1.100
  libswresample   6.  1.100 /  6.  1.100

[mp4 @ 00000253ff466980] Could not find tag for codec pcm_s16le in stream #1
Could not write header for output file #0: Invalid argument"#;

        let cleaned = clean_ffmpeg_error(raw);
        assert!(!cleaned.contains("ffmpeg version"));
        assert!(!cleaned.contains("built with"));
        assert!(!cleaned.contains("configuration:"));
        assert!(!cleaned.contains("libavcodec"));
        assert!(cleaned.contains("Could not find tag for codec pcm_s16le in stream #1"));
        assert!(cleaned.contains("Could not write header for output file #0: Invalid argument"));
    }

    #[test]
    fn test_encoder_preset_args_are_encoder_specific() {
        // Regression: libsvtav1 rejects x264-style names like "fast".
        assert_eq!(encoder_preset_args("libsvtav1", "fast"), vec!["-preset", "8"]);
        assert_eq!(encoder_preset_args("libx264", "fast"), vec!["-preset", "fast"]);
        assert_eq!(encoder_preset_args("libx265", "medium"), vec!["-preset", "medium"]);
        assert_eq!(encoder_preset_args("h264_nvenc", "fast"), vec!["-preset", "p3"]);
        assert_eq!(encoder_preset_args("hevc_nvenc", "p6"), vec!["-preset", "p6"]);
        assert_eq!(encoder_preset_args("h264_qsv", "ultrafast"), vec!["-preset", "veryfast"]);
        assert_eq!(encoder_preset_args("h264_amf", "fast"), vec!["-quality", "balanced"]);
        let vp9 = encoder_preset_args("libvpx-vp9", "fast");
        assert!(!vp9.iter().any(|a| a == "-preset"));
        assert!(vp9.windows(2).any(|w| w[0] == "-cpu-used" && w[1] == "4"));
    }

    #[test]
    fn test_clean_ffmpeg_error_preserves_plain_error() {
        let raw = "Error: Output directory does not exist";
        let cleaned = clean_ffmpeg_error(raw);
        assert_eq!(cleaned, "Error: Output directory does not exist");
    }

    #[test]
    fn test_smart_export_preserves_source_rotation_without_autorotating_edges() {
        let temp_dir = std::env::temp_dir();
        let mov_raw = temp_dir.join("hybridcut_unit_test_rotated_raw.mov");
        let mov_src = temp_dir.join("hybridcut_unit_test_rotated_portrait.mov");
        let ffmpeg_bin = get_ffmpeg_path();
        let ffprobe_bin = crate::media::probe::get_ffprobe_path();

        // Create a landscape-coded (320x180) MOV with a -90 deg (270 CCW) display matrix,
        // matching portrait iPhone recordings, with 1-second GOPs at 30fps (6 seconds total).
        let status = Command::new(&ffmpeg_bin)
            .args([
                "-y",
                "-f", "lavfi", "-i", "testsrc2=duration=6:size=320x180:rate=30",
                "-f", "lavfi", "-i", "sine=frequency=880:duration=6",
                "-c:v", "libx264",
                "-preset", "ultrafast",
                "-g", "30",
                "-keyint_min", "30",
                "-sc_threshold", "0",
                "-c:a", "aac",
                &mov_raw.to_string_lossy(),
            ])
            .status()
            .expect("Failed to create raw MOV test file");
        assert!(status.success());

        let status = Command::new(&ffmpeg_bin)
            .args([
                "-y",
                "-display_rotation", "270",
                "-i", &mov_raw.to_string_lossy(),
                "-c", "copy",
                &mov_src.to_string_lossy(),
            ])
            .status()
            .expect("Failed to tag MOV test file with display matrix");
        assert!(status.success());
        let _ = std::fs::remove_file(&mov_raw);

        let mov_src_str = mov_src.to_string_lossy().to_string();
        let probe = crate::media::probe::probe_video(&mov_src_str)
            .expect("Failed to probe rotated MOV test file");
        assert_eq!(probe.rotation, -90, "Test fixture should report -90 deg display matrix");

        let meta = VideoMetadata {
            file_path: mov_src_str.clone(),
            file_name: probe.file_name.clone(),
            duration: probe.duration,
            fps: 30.0,
            video_codec: "h264".to_string(),
            audio_codec: "aac".to_string(),
            has_audio: true,
            rotation: probe.rotation,
            keyframes: Vec::new(),
            ..Default::default()
        };

        // Cut mid-GOP on both ends (1.5s .. 4.5s) so Head, Mid, and Tail are all generated.
        let plan = plan_smart_export(&mov_src_str, 1.5, 4.5, &meta);
        assert!(plan.head.is_some(), "Expected Smart Head edge recode");
        assert!(plan.mid.is_some(), "Expected Smart Mid stream copy");
        assert!(plan.tail.is_some(), "Expected Smart Tail edge recode");

        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.video_encoder = "libx264".to_string();
        settings.audio_action = "copy".to_string();
        settings.output_dir = temp_dir.to_string_lossy().to_string();
        settings.output_filename_pattern = "test_rotated_smart_out_{index}".to_string();
        settings.output_container = "original".to_string();

        let segments = vec![Segment::new("seg-rot", "Rotated Clip", 1.5, 4.5, "#14b8a6")];
        let created = execute_cut_job(&settings, &mov_src_str, &segments, &meta, |_| {})
            .expect("Smart export on rotated MOV failed");
        let out_file = &created[0];

        // 1. Output metadata must preserve the -90 deg display matrix.
        let out_meta = crate::media::probe::probe_video(out_file)
            .expect("Failed to probe Smart export output");
        assert_eq!(
            out_meta.rotation, -90,
            "Smart export must preserve source -90 deg display matrix"
        );

        // 2. Every single decoded frame (head, mid, tail) must share the same coded 320x180 size
        // (i.e. head/tail were NOT autorotated to 180x320).
        let frame_out = Command::new(&ffprobe_bin)
            .args([
                "-v", "error",
                "-select_streams", "v:0",
                "-show_entries", "frame=width,height",
                "-of", "csv=p=0",
                out_file,
            ])
            .output()
            .expect("Failed to probe frame dimensions");
        let dims: Vec<String> = String::from_utf8_lossy(&frame_out.stdout)
            .lines()
            .map(|l| l.trim().trim_end_matches(',').to_string())
            .filter(|l| !l.is_empty())
            .collect();
        assert!(dims.len() >= 85, "Expected ~90 frames, got {}", dims.len());
        assert!(
            dims.iter().all(|d| d == "320,180"),
            "All frames must keep 320x180 coded dimensions; found mismatches: {:?}",
            dims.iter().filter(|d| d.as_str() != "320,180").take(5).collect::<Vec<_>>()
        );

        let _ = std::fs::remove_file(out_file);
        let _ = std::fs::remove_file(mov_src);
    }

    #[test]
    fn test_reencode_gop_frames_targets_one_second_clamped() {
        assert_eq!(reencode_gop_frames(0.0), 30);
        assert_eq!(reencode_gop_frames(f64::NAN), 30);
        assert_eq!(reencode_gop_frames(15.0), 24);
        assert_eq!(reencode_gop_frames(23.976), 24);
        assert_eq!(reencode_gop_frames(25.0), 25);
        assert_eq!(reencode_gop_frames(29.97), 30);
        assert_eq!(reencode_gop_frames(50.0), 50);
        assert_eq!(reencode_gop_frames(59.94), 60);
        assert_eq!(reencode_gop_frames(120.0), 60);
    }

    #[test]
    fn test_compute_target_video_bitrate_kbps() {
        assert_eq!(parse_audio_bitrate_kbps("128k"), 128.0);
        assert_eq!(parse_audio_bitrate_kbps("192kbps"), 192.0);
        assert_eq!(parse_audio_bitrate_kbps("1.5m"), 1500.0);
        assert_eq!(parse_audio_bitrate_kbps(""), 192.0);

        // 10 MB over 30s with 128 kbps audio -> (10 * 8000 * 0.94 / 30) - 128 = 2378.67 -> 2379 kbps
        assert_eq!(compute_target_video_bitrate_kbps(10.0, 30.0, 128.0), 2379);
        // Tiny target size clamps safely to 100 kbps floor (never 0 or negative)
        assert_eq!(compute_target_video_bitrate_kbps(1.0, 600.0, 192.0), 100);
        // Muted audio gives full budget to video
        assert_eq!(compute_target_video_bitrate_kbps(25.0, 60.0, 0.0), 3133);
    }

    #[test]
    fn test_audio_edge_fade_filter_builds_and_clamps() {
        assert_eq!(audio_edge_fade_filter(0, 10.0), None);
        assert_eq!(audio_edge_fade_filter(25, 0.01), None);
        assert_eq!(
            audio_edge_fade_filter(25, 10.0).as_deref(),
            Some("afade=t=in:st=0:d=0.025,afade=t=out:st=9.975:d=0.025")
        );
        assert_eq!(
            audio_edge_fade_filter(500, 10.0).as_deref(),
            Some("afade=t=in:st=0:d=0.500,afade=t=out:st=9.500:d=0.500")
        );
        // Short 1.0s clip with 1000ms requested: clamped to 0.450s so fades never overlap
        assert_eq!(
            audio_edge_fade_filter(1000, 1.0).as_deref(),
            Some("afade=t=in:st=0:d=0.450,afade=t=out:st=0.550:d=0.450")
        );
    }

    #[test]
    fn test_video_and_audio_compatibility_guards() {
        // 1. Pixel format normalization
        assert_eq!(safe_reencode_pix_fmt("h264_nvenc", Some("yuv420p10le")), Some("yuv420p"));
        assert_eq!(safe_reencode_pix_fmt("h264_qsv", Some("yuv422p10le")), Some("yuv420p"));
        assert_eq!(safe_reencode_pix_fmt("libx264", Some("yuv420p10le")), Some("yuv420p"));
        assert_eq!(safe_reencode_pix_fmt("hevc_nvenc", Some("yuv422p10le")), Some("yuv420p10le"));
        assert_eq!(safe_reencode_pix_fmt("hevc_nvenc", Some("yuv444p")), Some("yuv420p"));
        assert_eq!(safe_reencode_pix_fmt("av1_nvenc", Some("rgb24")), Some("yuv420p"));
        assert_eq!(safe_reencode_pix_fmt("libsvtav1", Some("yuv420p10le")), Some("yuv420p10le"));
        assert_eq!(safe_reencode_pix_fmt("libx265", Some("yuv420p10le")), None);
        assert_eq!(safe_reencode_pix_fmt("libx265", Some("gbrp")), Some("yuv420p"));

        // 2. Hardware encoder resolution guard
        assert_eq!(resolve_safe_reencode_encoder("h264_nvenc", 3840, 2160), "h264_nvenc");
        assert_eq!(resolve_safe_reencode_encoder("h264_nvenc", 5120, 2880), "libx264");
        assert_eq!(resolve_safe_reencode_encoder("h264_nvenc", 120, 120), "libx264");
        assert_eq!(resolve_safe_reencode_encoder("hevc_nvenc", 7680, 4320), "hevc_nvenc");
        assert_eq!(resolve_safe_reencode_encoder("hevc_nvenc", 9000, 4320), "libx265");
        assert_eq!(resolve_safe_reencode_encoder("av1_nvenc", 100, 100), "libsvtav1");

        // 3. Smart Mode HW fallback on 10-bit H.264 / 4:2:2 HEVC / >4K H.264
        let mut settings = ExportSettings::default();
        settings.video_encoder = "h264_nvenc".to_string();
        let mut meta_h264_10 = VideoMetadata {
            video_codec: "h264".to_string(),
            width: 1920,
            height: 1080,
            streams: vec![crate::state::StreamMetadata {
                index: 0,
                codec_name: "h264".to_string(),
                codec_type: "video".to_string(),
                pix_fmt: Some("yuv420p10le".to_string()),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(get_smart_encoder_and_crf(&settings, &meta_h264_10).0, "libx264");
        meta_h264_10.streams[0].pix_fmt = Some("yuv420p".to_string());
        assert_eq!(get_smart_encoder_and_crf(&settings, &meta_h264_10).0, "h264_nvenc");
        meta_h264_10.width = 5120;
        assert_eq!(get_smart_encoder_and_crf(&settings, &meta_h264_10).0, "libx264");

        let meta_hevc_422 = VideoMetadata {
            video_codec: "hevc".to_string(),
            width: 3840,
            height: 2160,
            streams: vec![crate::state::StreamMetadata {
                index: 0,
                codec_name: "hevc".to_string(),
                codec_type: "video".to_string(),
                pix_fmt: Some("yuv422p10le".to_string()),
                ..Default::default()
            }],
            ..Default::default()
        };
        settings.video_encoder = "hevc_nvenc".to_string();
        assert_eq!(get_smart_encoder_and_crf(&settings, &meta_hevc_422).0, "libx265");

        // 4. Audio container compatibility
        let meta_pcm = VideoMetadata {
            has_audio: true,
            audio_codec: "pcm_s16le".to_string(),
            streams: vec![crate::state::StreamMetadata {
                index: 1,
                codec_name: "pcm_s16le".to_string(),
                codec_type: "audio".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(audio_incompatible_with_container(&meta_pcm, "mp4", &[1]));
        assert!(!audio_incompatible_with_container(&meta_pcm, "mov", &[1]));
        assert!(!audio_incompatible_with_container(&meta_pcm, "mkv", &[1]));
        assert!(audio_incompatible_with_container(&meta_pcm, "webm", &[1]));

        let meta_aac = VideoMetadata {
            has_audio: true,
            audio_codec: "aac".to_string(),
            streams: vec![crate::state::StreamMetadata {
                index: 1,
                codec_name: "aac".to_string(),
                codec_type: "audio".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(!audio_incompatible_with_container(&meta_aac, "mp4", &[1]));
        assert!(audio_incompatible_with_container(&meta_aac, "webm", &[1]));
    }

    #[test]
    fn test_multi_cut_naming_and_subfolder() {
        use crate::components::export_panel::{resolve_clip_output_name, DEFAULT_OUTPUT_NAME};

        // Use clip names with default pattern: exactly the name in the cut list.
        assert_eq!(
            resolve_clip_output_name(DEFAULT_OUTPUT_NAME, "Holiday.mp4", 0, 3, Some((10.0, 20.0)), Some("Intro"), true),
            "Intro"
        );
        assert_eq!(
            resolve_clip_output_name(DEFAULT_OUTPUT_NAME, "Holiday.mp4", 1, 3, Some((25.0, 40.0)), Some("Goal 1: Replay?"), true),
            "Goal 1_ Replay"
        );
        assert_eq!(
            resolve_clip_output_name(DEFAULT_OUTPUT_NAME, "Holiday.mp4", 0, 1, Some((10.0, 20.0)), Some("Intro"), true),
            "Intro"
        );

        // Custom filename prefix + clip names
        assert_eq!(
            resolve_clip_output_name("Highlights", "Holiday.mp4", 0, 2, Some((10.0, 20.0)), Some("Boss Fight"), true),
            "Highlights - Boss Fight"
        );

        // Disabled flag preserves default timestamp naming
        assert_eq!(
            resolve_clip_output_name(DEFAULT_OUTPUT_NAME, "Holiday.mp4", 0, 2, Some((10.0, 20.0)), Some("Intro"), false),
            "Holiday 00-00-10 - 00-00-20"
        );

        // Empty clip name falls back gracefully
        assert_eq!(
            resolve_clip_output_name(DEFAULT_OUTPUT_NAME, "Holiday.mp4", 0, 2, Some((10.0, 20.0)), Some("   "), true),
            "Holiday 00-00-10 - 00-00-20"
        );

        // Subfolder resolution
        assert_eq!(
            separate_clips_output_dir("C:\\Exports", "Holiday.mp4", false),
            "C:\\Exports"
        );
        let sub = separate_clips_output_dir("C:\\Exports", "Holiday: Trip.mp4", true);
        assert!(sub.ends_with("Holiday_ Trip_clips"), "unexpected subfolder: {}", sub);
    }
}


