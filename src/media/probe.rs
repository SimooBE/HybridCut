use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamInfo {
    pub index: usize,
    pub codec_name: String,
    pub codec_type: String,
    pub pix_fmt: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub channels: Option<u32>,
    pub sample_rate: Option<u32>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
    pub is_attached_pic: bool,
}

fn parse_rate_str(r: &str) -> Option<f64> {
    let parts: Vec<&str> = r.split('/').collect();
    let val = if parts.len() == 2 {
        let num = parts[0].parse::<f64>().ok()?;
        let den = parts[1].parse::<f64>().ok()?;
        if den > 0.0 {
            num / den
        } else {
            return None;
        }
    } else {
        r.parse::<f64>().ok()?
    };
    if val.is_finite() && val > 0.0 {
        Some(val)
    } else {
        None
    }
}

fn extract_sane_fps(s: &serde_json::Value) -> Option<f64> {
    let r_fps = s.get("r_frame_rate").and_then(|v| v.as_str()).and_then(parse_rate_str);
    let avg_fps = s.get("avg_frame_rate").and_then(|v| v.as_str()).and_then(parse_rate_str);

    match (r_fps, avg_fps) {
        (Some(r), Some(avg)) => {
            if r > 240.0 && avg >= 1.0 && avg <= 240.0 {
                Some(avg)
            } else if r >= 1.0 && r <= 240.0 {
                if avg >= 1.0 && avg <= 240.0 && (r - avg).abs() > 15.0 {
                    Some(avg)
                } else {
                    Some(r)
                }
            } else if avg >= 1.0 && avg <= 240.0 {
                Some(avg)
            } else {
                Some(30.0)
            }
        }
        (Some(r), None) => {
            if r >= 1.0 && r <= 240.0 {
                Some(r)
            } else {
                Some(30.0)
            }
        }
        (None, Some(avg)) => {
            if avg >= 1.0 && avg <= 240.0 {
                Some(avg)
            } else {
                Some(30.0)
            }
        }
        (None, None) => None,
    }
}

static HEVC_SYSTEM_DECODER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Setting "Play HEVC with the system decoder". Off: HEVC plays through FFmpeg (see is_media_non_native).
pub fn set_hevc_system_decoder(on: bool) {
    HEVC_SYSTEM_DECODER.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn is_media_non_native(
    ext: &str,
    format_name: &str,
    vid_codec: &str,
    vid_pix_fmt: &str,
    aud_codec: &str,
    has_audio: bool,
) -> bool {
    let non_native_exts = [
        "mkv", "mk3d", "mks", "asf", "avi", "flv", "mts", "m2ts", "m2t", "mpg", "mpeg", "mpe", "mpv", "m2v",
        "ts", "vob", "wmv", "wtv", "dvr-ms", "rm", "rmvb", "3gp", "3g2", "divx", "f4v", "mxf", "ogv",
    ];
    let fmt_lower = format_name.to_lowercase();
    if non_native_exts.contains(&ext)
        || fmt_lower.contains("matroska")
        || fmt_lower.contains("avi")
        || fmt_lower.contains("mpegts")
        || fmt_lower.contains("asf")
        || fmt_lower.contains("flv")
        || fmt_lower.contains("mpegvideo")
        || fmt_lower.contains("rm")
        || fmt_lower.contains("mxf")
    {
        return true;
    }

    let vc = vid_codec.to_lowercase();
    if vc != "none" && !vc.is_empty() {
        let native_video_codecs = ["h264", "hevc", "vp8", "vp9", "av1", "theora"];
        if !native_video_codecs.contains(&vc.as_str()) {
            return true;
        }
        // System HEVC decoding turned off in Settings: play it through FFmpeg instead.
        if vc == "hevc" && !HEVC_SYSTEM_DECODER.load(std::sync::atomic::Ordering::Relaxed) {
            return true;
        }
        // Chromium's H.264 decoder only supports 8-bit 4:2:0 pixel formats
        let pf = vid_pix_fmt.to_lowercase();
        if vc == "h264"
            && !pf.is_empty()
            && pf != "yuv420p"
            && pf != "yuvj420p"
            && pf != "nv12"
        {
            return true;
        }
    }

    if has_audio {
        let ac = aud_codec.to_lowercase();
        if ac != "none" && !ac.is_empty() {
            let native_audio_codecs = [
                "aac", "mp3", "opus", "vorbis", "flac", "pcm_s16le", "pcm_s16be",
                "pcm_u8", "pcm_f32le", "pcm_alaw", "pcm_mulaw",
            ];
            if !native_audio_codecs.contains(&ac.as_str()) {
                return true;
            }
        }
    }

    false
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChapterInfo {
    pub id: i64,
    pub start: f64,
    pub end: f64,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeResult {
    pub file_path: String,
    pub file_name: String,
    pub file_size: u64,
    pub format_name: String,
    pub duration: f64,
    pub bitrate: u64,
    pub streams: Vec<StreamInfo>,
    pub chapters: Vec<ChapterInfo>,
    pub rotation: i32,
    pub is_vfr: bool,
    pub vfr_reason: Option<String>,
    pub declared_fps: f64,
    pub avg_fps: f64,
}

pub fn get_ffprobe_path() -> PathBuf {
    super::bin_resolver::resolve_binary("ffprobe")
}

pub fn probe_video(file_path: &str) -> Result<ProbeResult, String> {
    let probe_bin = get_ffprobe_path();
    let mut cmd = Command::new(&probe_bin);

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }

    if let Some(parent) = probe_bin.parent() {
        cmd.current_dir(parent);
    }

    let args = vec![
        "-hide_banner".to_string(),
        "-v".to_string(),
        "quiet".to_string(),
        "-print_format".to_string(),
        "json".to_string(),
        "-show_format".to_string(),
        "-show_streams".to_string(),
        "-show_chapters".to_string(),
        file_path.to_string(),
    ];

    let tracked_id = crate::media::command_log::start_command(
        "FFprobe Video Metadata",
        &probe_bin.to_string_lossy(),
        &args,
        None,
    );

    let output = match cmd.args(&args).output() {
        Ok(out) => out,
        Err(e) => {
            let err_msg = format!("Failed to execute ffprobe: {}", e);
            crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
            return Err(err_msg);
        }
    };

    if !output.status.success() {
        let err_msg = String::from_utf8_lossy(&output.stderr).to_string();
        crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
        return Err(err_msg);
    }

    crate::media::command_log::complete_command(
        &tracked_id,
        Some(format!("Probed {}", file_path)),
    );

    let json_val: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("Failed to parse ffprobe json: {}", e))?;

    let format_obj = json_val.get("format").ok_or("Missing format in probe")?;
    let mut duration = format_obj
        .get("duration")
        .and_then(|d| d.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .unwrap_or(0.0);

    if duration <= 0.0 {
        if let Some(stream_arr) = json_val.get("streams").and_then(|s| s.as_array()) {
            for s in stream_arr {
                if let Some(d) = s.get("duration").and_then(|d| d.as_str()).and_then(|s| s.parse::<f64>().ok()) {
                    if d > duration {
                        duration = d;
                    }
                }
            }
        }
    }

    let bitrate = format_obj
        .get("bit_rate")
        .and_then(|b| b.as_str())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);

    let format_name = format_obj
        .get("format_name")
        .and_then(|n| n.as_str())
        .unwrap_or("unknown")
        .to_string();

    let file_size = format_obj
        .get("size")
        .and_then(|s| s.as_str())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);

    let file_name = PathBuf::from(file_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(file_path)
        .to_string();

    let mut streams = Vec::new();
    let mut rotation = 0i32;
    let mut is_vfr = false;
    let mut vfr_reason = None;
    let mut declared_fps = 30.0;
    let mut avg_fps = 30.0;
    if let Some(stream_arr) = json_val.get("streams").and_then(|s| s.as_array()) {
        for s in stream_arr {
            let index = s.get("index").and_then(|i| i.as_u64()).unwrap_or(0) as usize;
            let codec_type = s
                .get("codec_type")
                .and_then(|c| c.as_str())
                .unwrap_or("unknown")
                .to_string();
            let codec_name = s
                .get("codec_name")
                .and_then(|c| c.as_str())
                .unwrap_or("unknown")
                .to_string();
            let pix_fmt = s
                .get("pix_fmt")
                .and_then(|c| c.as_str())
                .map(|c| c.to_string());

            let disposition = s.get("disposition");
            let is_default = disposition
                .and_then(|d| d.get("default"))
                .and_then(|v| v.as_i64())
                .map(|v| v == 1)
                .unwrap_or(false);
            let is_forced = disposition
                .and_then(|d| d.get("forced"))
                .and_then(|v| v.as_i64())
                .map(|v| v == 1)
                .unwrap_or(false);
            let is_attached_pic = disposition
                .and_then(|d| d.get("attached_pic"))
                .and_then(|v| v.as_i64())
                .map(|v| v == 1)
                .unwrap_or(false);

            let tags = s.get("tags");
            if codec_type == "video" && !is_attached_pic && rotation == 0 {
                if let Some(r_str) = tags.and_then(|t| t.get("rotate")).and_then(|v| v.as_str()) {
                    // Legacy "rotate" tag is clockwise; store counter-clockwise like the display
                    // matrix side data below so the exporter can combine it correctly.
                    rotation = -r_str.parse::<i32>().unwrap_or(0);
                } else if let Some(side_arr) = s.get("side_data_list").and_then(|v| v.as_array()) {
                    for sd in side_arr {
                        if let Some(r_val) = sd.get("rotation").and_then(|v| v.as_i64()) {
                            rotation = r_val as i32;
                            break;
                        }
                    }
                }
            }

            let width = s.get("width").and_then(|w| w.as_u64()).map(|w| w as u32);
            let height = s.get("height").and_then(|h| h.as_u64()).map(|h| h as u32);
            let fps = extract_sane_fps(s);

            if codec_type == "video" && !is_attached_pic {
                let r_fps = s.get("r_frame_rate").and_then(|v| v.as_str()).and_then(parse_rate_str);
                let a_fps = s.get("avg_frame_rate").and_then(|v| v.as_str()).and_then(parse_rate_str);
                declared_fps = r_fps.or(fps).unwrap_or(30.0);
                avg_fps = a_fps.unwrap_or(declared_fps);

                if declared_fps > 144.0 || declared_fps < 1.0 {
                    is_vfr = true;
                    vfr_reason = Some(format!(
                        "Declared container framerate is abnormal ({:.2} fps). Real PTS timing differs significantly from container header.",
                        declared_fps
                    ));
                } else if (declared_fps - avg_fps).abs() > 1.5 && avg_fps > 0.0 {
                    is_vfr = true;
                    vfr_reason = Some(format!(
                        "Mismatch between container stream rate ({:.2} fps) and average frame rate ({:.2} fps).",
                        declared_fps, avg_fps
                    ));
                }
            }

            let channels = s
                .get("channels")
                .and_then(|c| c.as_u64())
                .map(|c| c as u32);
            let sample_rate = s
                .get("sample_rate")
                .and_then(|r| r.as_str())
                .and_then(|r| r.parse::<u32>().ok());

            let language = tags
                .and_then(|t| t.get("language").or_else(|| t.get("LANGUAGE")))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let title = tags
                .and_then(|t| t.get("title").or_else(|| t.get("TITLE")))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .filter(|s| {
                    let l = s.to_lowercase();
                    !l.contains("videohandler") && !l.contains("soundhandler") && !l.contains("subhandler")
                });

            streams.push(StreamInfo {
                index,
                codec_name,
                codec_type,
                pix_fmt,
                width,
                height,
                fps,
                channels,
                sample_rate,
                language,
                title,
                is_default,
                is_forced,
                is_attached_pic,
            });
        }
    }

    let mut chapters = Vec::new();
    if let Some(chap_arr) = json_val.get("chapters").and_then(|c| c.as_array()) {
        for (i, ch) in chap_arr.iter().enumerate() {
            let id = ch.get("id").and_then(|id_val| id_val.as_i64()).unwrap_or(i as i64 + 1);
            let start = ch.get("start_time")
                .and_then(|t| t.as_str())
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.0);
            let end = ch.get("end_time")
                .and_then(|t| t.as_str())
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(0.0);
            let title = ch.get("tags")
                .and_then(|t| t.get("title").or_else(|| t.get("TITLE")))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            chapters.push(ChapterInfo { id, start, end, title });
        }
    }

    Ok(ProbeResult {
        file_path: file_path.to_string(),
        file_name,
        file_size,
        format_name,
        duration,
        bitrate,
        streams,
        chapters,
        rotation,
        is_vfr,
        vfr_reason,
        declared_fps,
        avg_fps,
    })
}

/// Analyzes video packet timestamps to detect variable frame rate (VFR) stability.
pub fn analyze_framerate_stability(
    file_path: &str,
    declared_fps: f64,
    avg_fps: f64,
) -> (bool, Option<String>) {
    if declared_fps > 144.0 || declared_fps < 1.0 {
        return (
            true,
            Some(format!(
                "Declared container framerate is abnormal ({:.2} fps). Real PTS timing differs significantly from container header.",
                declared_fps
            )),
        );
    }
    if (declared_fps - avg_fps).abs() > 1.5 && avg_fps > 0.0 {
        return (
            true,
            Some(format!(
                "Mismatch between container stream rate ({:.2} fps) and average frame rate ({:.2} fps).",
                declared_fps, avg_fps
            )),
        );
    }

    let ffprobe_bin = get_ffprobe_path();
    let mut cmd = Command::new(&ffprobe_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let args = [
        "-hide_banner",
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-read_intervals",
        "%+6",
        "-show_entries",
        "packet=pts_time,duration_time",
        "-of",
        "json",
        file_path,
    ];

    let output = match cmd.args(&args).output() {
        Ok(o) => o,
        Err(_) => return (false, None),
    };
    if !output.status.success() {
        return (false, None);
    }

    let json_val: serde_json::Value = match serde_json::from_slice(&output.stdout) {
        Ok(j) => j,
        Err(_) => return (false, None),
    };

    let packets = match json_val.get("packets").and_then(|p| p.as_array()) {
        Some(p) => p,
        None => return (false, None),
    };

    let mut pts_list: Vec<f64> = packets
        .iter()
        .filter_map(|p| {
            p.get("pts_time")
                .and_then(|t| t.as_str())
                .and_then(|s| s.parse::<f64>().ok())
        })
        .collect();
    pts_list.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    if pts_list.len() >= 10 {
        let mut deltas: Vec<f64> = Vec::new();
        for i in 1..pts_list.len() {
            let delta = pts_list[i] - pts_list[i - 1];
            if delta > 0.0001 && delta < 0.5 {
                deltas.push(delta);
            }
        }

        if deltas.len() >= 8 {
            let mean = deltas.iter().sum::<f64>() / deltas.len() as f64;
            let min = deltas.iter().copied().fold(f64::INFINITY, f64::min);
            let max = deltas.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let variance = deltas
                .iter()
                .map(|d| (d - mean).powi(2))
                .sum::<f64>()
                / deltas.len() as f64;
            let std_dev = variance.sqrt();
            let expected_delta = 1.0 / declared_fps.max(1.0);

            if (max - min) > expected_delta * 0.35 || std_dev > 0.006 {
                return (
                    true,
                    Some(format!(
                        "Variable Frame Rate (VFR) detected. Frame timestamp spacing fluctuates between {:.1}ms and {:.1}ms (std dev: {:.1}ms). Fast Mode will drift out of sync; Accurate Mode is strongly recommended.",
                        min * 1000.0,
                        max * 1000.0,
                        std_dev * 1000.0
                    )),
                );
            }
        }
    }

    (false, None)
}

struct AstatsSample {
    status: String, // "silent" | "left_only" | "right_only" | "stereo"
    left_peak: f64,
    left_rms: f64,
    right_peak: f64,
    right_rms: f64,
}

fn parse_astats_level(text: &str, channel_num: u32, metric: &str) -> f64 {
    let ch_marker = format!("Channel: {}", channel_num);
    let start_idx = match text.find(&ch_marker) {
        Some(idx) => idx + ch_marker.len(),
        None => return -999.0,
    };
    let remaining = &text[start_idx..];
    let end_idx = remaining
        .find("Channel:")
        .or_else(|| remaining.find("Overall"))
        .unwrap_or(remaining.len());
    let block = &remaining[..end_idx];

    if let Some(m_idx) = block.find(metric) {
        let after_metric = &block[m_idx + metric.len()..];
        let first_word = after_metric
            .lines()
            .next()
            .unwrap_or("")
            .split_whitespace()
            .next()
            .unwrap_or("");
        if first_word.eq_ignore_ascii_case("-inf") {
            return -999.0;
        }
        if let Ok(val) = first_word.parse::<f64>() {
            return val;
        }
    }
    -999.0
}

/// Analyzes audio channel balance across multiple points of the media timeline.
/// Detects left-only, right-only, alternating, mono, silent, and stereo audio tracks.
pub fn detect_audio_channels(
    video_path: &str,
    known_duration: Option<f64>,
) -> Option<crate::state::AudioChannelAnalysis> {
    if !std::path::Path::new(video_path).exists() {
        return None;
    }

    let total_dur = match known_duration {
        Some(d) if d > 0.0 => d,
        _ => {
            if let Ok(p) = probe_video(video_path) {
                p.duration
            } else {
                0.0
            }
        }
    };

    let sample_windows: Vec<(f64, f64)> = if total_dur <= 60.0 {
        vec![(0.0, if total_dur > 0.0 { total_dur } else { 60.0 })]
    } else {
        vec![
            (5.0f64.min(total_dur * 0.05), 15.0),
            (total_dur * 0.30, 15.0),
            (total_dur * 0.60, 15.0),
            (0.0f64.max(total_dur * 0.85), 15.0),
        ]
    };

    let ffmpeg_bin = super::bin_resolver::resolve_binary("ffmpeg");
    const SILENCE_PEAK_THRESHOLD: f64 = -50.0;
    const SILENCE_RMS_THRESHOLD: f64 = -58.0;
    const AUDIBLE_PEAK_THRESHOLD: f64 = -45.0;
    const AUDIBLE_RMS_THRESHOLD: f64 = -52.0;

    let mut samples: Vec<AstatsSample> = Vec::new();
    let mut detected_channel_count = 2u32;
    let mut any_audio = false;

    for (start, dur) in sample_windows {
        let mut args = vec!["-hide_banner".to_string(), "-v".to_string(), "info".to_string()];
        if start > 0.0 {
            args.push("-ss".to_string());
            args.push(format!("{:.3}", start));
        }
        if dur > 0.0 {
            args.push("-t".to_string());
            args.push(format!("{:.3}", dur));
        }
        args.extend(vec![
            "-i".to_string(),
            video_path.to_string(),
            "-vn".to_string(),
            "-af".to_string(),
            "astats=metadata=0:reset=0".to_string(),
            "-f".to_string(),
            "null".to_string(),
            "-".to_string(),
        ]);

        let mut cmd = Command::new(&ffmpeg_bin);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }

        let output = match cmd.args(&args).output() {
            Ok(o) => o,
            Err(_) => continue,
        };

        let stderr = String::from_utf8_lossy(&output.stderr);
        if !stderr.contains("Audio:") && !stderr.contains("Parsed_astats") {
            continue;
        }

        let has_ch1 = stderr.contains("Channel: 1");
        let has_ch2 = stderr.contains("Channel: 2");

        if !has_ch1 && !has_ch2 {
            continue;
        }

        any_audio = true;

        if has_ch1 && !has_ch2 {
            let left_peak = parse_astats_level(&stderr, 1, "Peak level dB:");
            let left_rms = parse_astats_level(&stderr, 1, "RMS level dB:");
            return Some(crate::state::AudioChannelAnalysis {
                has_audio: true,
                channel_count: 1,
                status: "mono".to_string(),
                active_channel: Some("both".to_string()),
                silent_channel: Some("none".to_string()),
                left_peak_db: if left_peak > -900.0 { Some(left_peak) } else { None },
                left_rms_db: if left_rms > -900.0 { Some(left_rms) } else { None },
                right_peak_db: None,
                right_rms_db: None,
                difference_db: None,
                message: "Mono audio track (single channel automatically plays through both headphones).".to_string(),
                recommended_fix: Some("none".to_string()),
            });
        }

        detected_channel_count = 2;
        let left_peak = parse_astats_level(&stderr, 1, "Peak level dB:");
        let left_rms = parse_astats_level(&stderr, 1, "RMS level dB:");
        let right_peak = parse_astats_level(&stderr, 2, "Peak level dB:");
        let right_rms = parse_astats_level(&stderr, 2, "RMS level dB:");

        let is_left_silent = left_peak <= SILENCE_PEAK_THRESHOLD || left_rms <= SILENCE_RMS_THRESHOLD;
        let is_right_silent = right_peak <= SILENCE_PEAK_THRESHOLD || right_rms <= SILENCE_RMS_THRESHOLD;
        let is_left_audible = left_peak > AUDIBLE_PEAK_THRESHOLD || left_rms > AUDIBLE_RMS_THRESHOLD;
        let is_right_audible = right_peak > AUDIBLE_PEAK_THRESHOLD || right_rms > AUDIBLE_RMS_THRESHOLD;
        let diff_rms = if left_rms > -900.0 && right_rms > -900.0 {
            (left_rms - right_rms).abs()
        } else {
            999.0
        };

        let status = if is_left_silent && is_right_silent {
            "silent".to_string()
        } else if (is_left_audible && is_right_silent) || (diff_rms >= 20.0 && is_right_silent) {
            "left_only".to_string()
        } else if (is_right_audible && is_left_silent) || (diff_rms >= 20.0 && is_left_silent) {
            "right_only".to_string()
        } else {
            "stereo".to_string()
        };

        samples.push(AstatsSample {
            status,
            left_peak,
            left_rms,
            right_peak,
            right_rms,
        });
    }

    if !any_audio || samples.is_empty() {
        return Some(crate::state::AudioChannelAnalysis {
            has_audio: false,
            channel_count: 0,
            status: "no_audio".to_string(),
            active_channel: Some("none".to_string()),
            silent_channel: Some("none".to_string()),
            left_peak_db: None,
            left_rms_db: None,
            right_peak_db: None,
            right_rms_db: None,
            difference_db: None,
            message: "No audio track detected in this media file.".to_string(),
            recommended_fix: Some("none".to_string()),
        });
    }

    let valid_left_peaks: Vec<f64> = samples.iter().map(|s| s.left_peak).filter(|&v| v > -900.0).collect();
    let valid_right_peaks: Vec<f64> = samples.iter().map(|s| s.right_peak).filter(|&v| v > -900.0).collect();
    let valid_left_rms: Vec<f64> = samples.iter().map(|s| s.left_rms).filter(|&v| v > -900.0).collect();
    let valid_right_rms: Vec<f64> = samples.iter().map(|s| s.right_rms).filter(|&v| v > -900.0).collect();

    let max_left_peak = if !valid_left_peaks.is_empty() {
        Some(valid_left_peaks.iter().copied().fold(f64::NEG_INFINITY, f64::max))
    } else {
        None
    };
    let max_right_peak = if !valid_right_peaks.is_empty() {
        Some(valid_right_peaks.iter().copied().fold(f64::NEG_INFINITY, f64::max))
    } else {
        None
    };
    let avg_left_rms = if !valid_left_rms.is_empty() {
        Some(valid_left_rms.iter().sum::<f64>() / valid_left_rms.len() as f64)
    } else {
        None
    };
    let avg_right_rms = if !valid_right_rms.is_empty() {
        Some(valid_right_rms.iter().sum::<f64>() / valid_right_rms.len() as f64)
    } else {
        None
    };

    let diff_rms = match (avg_left_rms, avg_right_rms) {
        (Some(l), Some(r)) => Some(((l - r).abs() * 10.0).round() / 10.0),
        _ => None,
    };

    let format_db = |v: Option<f64>| match v {
        Some(d) if d > -900.0 => format!("{:.1} dB", d),
        _ => "-∞ dB".to_string(),
    };

    let has_left_only = samples.iter().any(|s| s.status == "left_only");
    let has_right_only = samples.iter().any(|s| s.status == "right_only");
    let has_stereo = samples.iter().any(|s| s.status == "stereo");
    let all_silent = samples.iter().all(|s| s.status == "silent");

    if all_silent {
        return Some(crate::state::AudioChannelAnalysis {
            has_audio: true,
            channel_count: detected_channel_count,
            status: "silent".to_string(),
            active_channel: Some("none".to_string()),
            silent_channel: Some("none".to_string()),
            left_peak_db: max_left_peak,
            left_rms_db: avg_left_rms,
            right_peak_db: max_right_peak,
            right_rms_db: avg_right_rms,
            difference_db: diff_rms,
            message: "Both audio channels are silent or muted.".to_string(),
            recommended_fix: Some("none".to_string()),
        });
    }

    if (has_left_only && has_right_only) || ((has_left_only || has_right_only) && has_stereo) {
        return Some(crate::state::AudioChannelAnalysis {
            has_audio: true,
            channel_count: detected_channel_count,
            status: "alternating".to_string(),
            active_channel: Some("both".to_string()),
            silent_channel: Some("none".to_string()),
            left_peak_db: max_left_peak,
            left_rms_db: avg_left_rms,
            right_peak_db: max_right_peak,
            right_rms_db: avg_right_rms,
            difference_db: diff_rms,
            message: "Audio switches sides or is unbalanced at different times in the video. Blending both channels makes all audio audible in both ears.".to_string(),
            recommended_fix: Some("blend_both".to_string()),
        });
    }

    if has_left_only && !has_right_only {
        return Some(crate::state::AudioChannelAnalysis {
            has_audio: true,
            channel_count: detected_channel_count,
            status: "left_only".to_string(),
            active_channel: Some("left".to_string()),
            silent_channel: Some("right".to_string()),
            left_peak_db: max_left_peak,
            left_rms_db: avg_left_rms,
            right_peak_db: max_right_peak,
            right_rms_db: avg_right_rms,
            difference_db: diff_rms,
            message: format!("Audio plays only in the Left channel (Right channel is silent, {} peak).", format_db(max_right_peak)),
            recommended_fix: Some("left_to_both".to_string()),
        });
    }

    if has_right_only && !has_left_only {
        return Some(crate::state::AudioChannelAnalysis {
            has_audio: true,
            channel_count: detected_channel_count,
            status: "right_only".to_string(),
            active_channel: Some("right".to_string()),
            silent_channel: Some("left".to_string()),
            left_peak_db: max_left_peak,
            left_rms_db: avg_left_rms,
            right_peak_db: max_right_peak,
            right_rms_db: avg_right_rms,
            difference_db: diff_rms,
            message: format!("Audio plays only in the Right channel (Left channel is silent, {} peak).", format_db(max_left_peak)),
            recommended_fix: Some("right_to_both".to_string()),
        });
    }

    Some(crate::state::AudioChannelAnalysis {
        has_audio: true,
        channel_count: detected_channel_count,
        status: "stereo".to_string(),
        active_channel: Some("both".to_string()),
        silent_channel: Some("none".to_string()),
        left_peak_db: max_left_peak,
        left_rms_db: avg_left_rms,
        right_peak_db: max_right_peak,
        right_rms_db: avg_right_rms,
        difference_db: diff_rms,
        message: format!("Normal stereo audio detected (Left: {}, Right: {}).", format_db(avg_left_rms), format_db(avg_right_rms)),
        recommended_fix: Some("none".to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_analyze_framerate_stability_abnormal_declared_fps() {
        let (is_vfr, reason) = analyze_framerate_stability("some_path.mp4", 150.0, 30.0);
        assert!(is_vfr);
        assert!(reason.unwrap().contains("abnormal"));

        let (is_vfr_low, reason_low) = analyze_framerate_stability("some_path.mp4", 0.5, 30.0);
        assert!(is_vfr_low);
        assert!(reason_low.unwrap().contains("abnormal"));
    }

    #[test]
    fn test_analyze_framerate_stability_fps_mismatch() {
        let (is_vfr, reason) = analyze_framerate_stability("some_path.mp4", 60.0, 48.0);
        assert!(is_vfr);
        assert!(reason.unwrap().contains("Mismatch between container stream rate"));
    }

    #[test]
    fn test_parse_astats_level() {
        let sample_output = r#"
[Parsed_astats_1 @ 000002ae5de55980] Channel: 1
[Parsed_astats_1 @ 000002ae5de55980] Peak level dB: -18.063656
[Parsed_astats_1 @ 000002ae5de55980] RMS level dB: -21.073714
[Parsed_astats_1 @ 000002ae5de55980] Channel: 2
[Parsed_astats_1 @ 000002ae5de55980] Peak level dB: -inf
[Parsed_astats_1 @ 000002ae5de55980] RMS level dB: -inf
[Parsed_astats_1 @ 000002ae5de55980] Overall
[Parsed_astats_1 @ 000002ae5de55980] Peak level dB: -18.063656
"#;
        let l_peak = parse_astats_level(sample_output, 1, "Peak level dB:");
        let l_rms = parse_astats_level(sample_output, 1, "RMS level dB:");
        let r_peak = parse_astats_level(sample_output, 2, "Peak level dB:");
        let r_rms = parse_astats_level(sample_output, 2, "RMS level dB:");

        assert!((l_peak - -18.063656).abs() < 1e-4);
        assert!((l_rms - -21.073714).abs() < 1e-4);
        assert_eq!(r_peak, -999.0);
        assert_eq!(r_rms, -999.0);
    }

    #[test]
    fn test_detect_audio_channels_left_only() {
        let ffmpeg = super::super::bin_resolver::resolve_binary("ffmpeg");
        let temp_dir = std::env::temp_dir();
        let test_video = temp_dir.join("hybridcut_test_left_only.mp4");
        let _ = std::fs::remove_file(&test_video);

        let mut cmd = Command::new(&ffmpeg);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let status = cmd
            .args([
                "-y",
                "-f", "lavfi", "-i", "testsrc=duration=1:size=160x120:rate=10",
                "-f", "lavfi", "-i", "sine=frequency=1000:duration=1",
                "-filter_complex", "[1:a]pan=stereo|c0=c0|c1=0*c0[aout]",
                "-map", "0:v", "-map", "[aout]",
                "-c:v", "libx264", "-c:a", "aac",
                test_video.to_str().unwrap(),
            ])
            .status();

        if let Ok(st) = status {
            if st.success() {
                let analysis = detect_audio_channels(test_video.to_str().unwrap(), Some(1.0));
                let _ = std::fs::remove_file(&test_video);
                assert!(analysis.is_some());
                let a = analysis.unwrap();
                assert_eq!(a.status, "left_only");
                assert_eq!(a.recommended_fix, Some("left_to_both".to_string()));
                assert_eq!(a.active_channel, Some("left".to_string()));
                assert_eq!(a.silent_channel, Some("right".to_string()));
            }
        }
    }
}
