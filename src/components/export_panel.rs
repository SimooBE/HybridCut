use crate::state::{
    CutJob, EncoderInfo, ExportSettings, Preset, Segment, VideoMetadata,
};
use dioxus::document::eval;
use dioxus::prelude::*;
use std::path::Path;

pub fn format_display_track_title(raw_title: Option<&str>, fallback: &str) -> String {
    let raw = match raw_title {
        Some(t) if !t.trim().is_empty() => t.trim(),
        _ => return fallback.to_string(),
    };
    let lower = raw.to_lowercase();
    if lower == "soundhandler" || lower == "videohandler" {
        return fallback.to_string();
    }
    let cleaned = if let Some(idx) = raw.find('(') {
        if raw.ends_with(')') && (raw.contains(',') || raw.len() - idx >= 20) {
            raw[..idx].trim()
        } else {
            raw
        }
    } else {
        raw
    };
    let title = if cleaned.is_empty() { raw } else { cleaned };
    if title.chars().count() > 40 {
        format!("{}…", title.chars().take(38).collect::<String>().trim_end())
    } else {
        title.to_string()
    }
}

pub fn get_current_date_string() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let days = now / 86400;
    let z = days as i64 + 719468;
    let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1024 + doe / 1460 - doe / 36524) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02}", y, m, d)
}

pub fn sanitize_filename(filename: &str) -> String {
    let trimmed = filename.trim();
    if trimmed.is_empty() {
        return "unnamed".to_string();
    }

    // 1. Strip control characters and replace Windows illegal characters: \ / : * ? " < > |
    let mut clean = String::with_capacity(trimmed.len());
    for c in trimmed.chars() {
        if c.is_control() || matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            clean.push('_');
        } else {
            clean.push(c);
        }
    }

    // 2. Collapse consecutive underscores: '___' -> '_'
    while clean.contains("__") {
        clean = clean.replace("__", "_");
    }

    // 3. Trim trailing spaces, periods, and underscores
    let clean = clean.trim().trim_end_matches(|c| c == '.' || c == ' ' || c == '_').trim();
    if clean.is_empty() {
        return "unnamed".to_string();
    }

    // 4. Windows reserved device names (CON, PRN, AUX, NUL, COM1-9, LPT1-9)
    let upper = clean.to_uppercase();
    let is_reserved = matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL"
            | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
            | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    );
    if is_reserved {
        format!("{}_file", clean)
    } else {
        clean.to_string()
    }
}

/// Default name for exported files: the source video's name and the cut range, e.g.
/// "Holiday 00-01-10 - 00-02-30". Where there is no single range (merged file, chapters) it is
/// just the source's name. An existing file is never overwritten: the export adds " (2)",
/// " (3)"... (see cutter::free_output_path).
pub const DEFAULT_OUTPUT_NAME: &str = "{name} {from} - {to}";

/// A time for a file name: HH-MM-SS (":" isn't allowed in Windows file names).
fn name_time(sec: f64) -> String {
    let t = sec.max(0.0).floor() as u64;
    format!("{:02}-{:02}-{:02}", t / 3600, (t / 60) % 60, t % 60)
}

/// True for an empty name box and for the older default names.
fn is_default_output_name(pattern: &str) -> bool {
    matches!(pattern.trim(), "" | "_cut" | "{name}_cut" | "untitled" | "{name}" | DEFAULT_OUTPUT_NAME)
}

pub fn resolve_filename_pattern(
    pattern: &str,
    source_file: &str,
    seg_idx: usize,
    total_segs: usize,
) -> String {
    resolve_output_name(pattern, source_file, seg_idx, total_segs, None)
}

/// Like resolve_filename_pattern, with the clip's In/Out (seconds) for the {from} and {to} tokens.
pub fn resolve_output_name(
    pattern: &str,
    source_file: &str,
    seg_idx: usize,
    total_segs: usize,
    range: Option<(f64, f64)>,
) -> String {
    let raw_base = Path::new(source_file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(source_file);
    let raw_base = if raw_base.is_empty() { "video" } else { raw_base };
    let date_str = get_current_date_string();
    let seq_str = format!("{:02}", seg_idx + 1);

    let trimmed = pattern.trim();
    // Default name is the source's name (older saved defaults "untitled", "{name}_cut" and "_cut"
    // map to it too).
    let mut template = if is_default_output_name(trimmed) {
        DEFAULT_OUTPUT_NAME.to_string()
    } else {
        trimmed.to_string()
    };

    // Strip known video extension suffix if user accidentally typed it in pattern (e.g. "mycut.mp4")
    let known_exts = [".mp4", ".mkv", ".mov", ".webm", ".avi", ".ts", ".m4v"];
    for ext in &known_exts {
        if template.to_lowercase().ends_with(ext) {
            template = template[..template.len() - ext.len()].to_string();
            break;
        }
    }

    // Cut range: {from} / {to}. Without a range (merged file, chapters) the range part is dropped.
    let has_range_tokens = template.to_lowercase().contains("{from}") || template.to_lowercase().contains("{to}");
    match range {
        Some((from, to)) => {
            template = template
                .replace("{from}", &name_time(from))
                .replace("{FROM}", &name_time(from))
                .replace("{to}", &name_time(to))
                .replace("{TO}", &name_time(to));
        }
        None => {
            template = template
                .replace(" {from} - {to}", "")
                .replace("{from}", "")
                .replace("{FROM}", "")
                .replace("{to}", "")
                .replace("{TO}", "")
                .trim()
                .to_string();
        }
    }

    // Replace supported tokens: name, date, seq
    template = template
        .replace("{name}", raw_base)
        .replace("{NAME}", raw_base)
        .replace("{date}", &date_str)
        .replace("{DATE}", &date_str)
        .replace("{seq}", &seq_str)
        .replace("{SEQ}", &seq_str);

    // If exporting multiple separate segments and the user's template does NOT contain {seq},
    // automatically append `_01`, `_02` so files don't overwrite each other.
    // (Names with the cut range are already different from each other.)
    if total_segs > 1 && !trimmed.to_lowercase().contains("{seq}") && !(has_range_tokens && range.is_some()) {
        template = format!("{}_{:02}", template, seg_idx + 1);
    }

    sanitize_filename(&template)
}

/// Resolves an output filename for a separate clip, optionally incorporating the clip's Cut List name.
pub fn resolve_clip_output_name(
    pattern: &str,
    source_file: &str,
    seg_idx: usize,
    total_segs: usize,
    range: Option<(f64, f64)>,
    clip_name: Option<&str>,
    use_clip_name: bool,
) -> String {
    let trimmed_clip = clip_name.map(str::trim).filter(|s| !s.is_empty());
    let has_clip_token = pattern.contains("{clip}") || pattern.contains("{CLIP}");

    if has_clip_token {
        let replacement = trimmed_clip.map(sanitize_filename).unwrap_or_default();
        let expanded = pattern
            .replace("{clip}", &replacement)
            .replace("{CLIP}", &replacement);
        return resolve_output_name(&expanded, source_file, seg_idx, 1, range);
    }

    if use_clip_name {
        if let Some(raw_clip) = trimmed_clip {
            let clean_clip = sanitize_filename(raw_clip);
            let trimmed_pat = pattern.trim();
            // The same name as in the cut list.
            if is_default_output_name(trimmed_pat) {
                return clean_clip;
            }
            let prefix = resolve_output_name(trimmed_pat, source_file, seg_idx, 1, range);
            return sanitize_filename(&format!("{} - {}", prefix, clean_clip));
        }
    }

    resolve_output_name(pattern, source_file, seg_idx, total_segs, range)
}

/// Why this export can't be a stream copy (flip, crop, color, VFR, rotation in MKV/WebM/TS).
/// Empty = Lossless and Smart are allowed. Used by the Export window and Quick Export.
pub fn reencode_reasons_for(meta: &VideoMetadata, settings: &ExportSettings, crop_mode: &str) -> Vec<String> {
    let mut reencode_reasons = Vec::new();
    if settings.flip != "none" && !settings.flip.is_empty() {
        let flip_label = if settings.flip == "horizontal" || settings.flip == "hflip" {
            "Horizontal"
        } else {
            "Vertical"
        };
        reencode_reasons.push(format!("Flip ({})", flip_label));
    }
    if crop_mode != "original" && crop_mode != "none" && !crop_mode.is_empty() {
        let crop_label = if crop_mode == "custom" {
            "Custom"
        } else if crop_mode == "black-borders" {
            "Black Borders"
        } else {
            crop_mode
        };
        reencode_reasons.push(format!("Crop ({})", crop_label));
    }
    if settings.color_grade.is_active() {
        reencode_reasons.push(format!(
            "Color Grading ({})",
            settings.color_grade.summary_badge()
        ));
    }
    // Variable frame rate: stream copy (Lossless / Smart) drifts out of sync and its rotation is only a
    // playback hint, so VFR files must always be re-encoded.
    if meta.is_vfr {
        reencode_reasons.push("Variable frame rate (VFR)".to_string());
    }
    // Stream copy only stores rotation as a playback note. MKV/WebM/TS players often ignore it,
    // so rotating into those containers must turn the pixels (re-encode). MP4/MOV keep stream copy.
    let out_container = if settings.output_container == "original" || settings.output_container.is_empty() {
        Path::new(&meta.file_path)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
    } else {
        settings.output_container.to_ascii_lowercase()
    };
    if settings.rotate_deg != 0 && matches!(out_container.as_str(), "mkv" | "webm" | "ts") {
        reencode_reasons.push(format!("Rotation in {}", out_container.to_uppercase()));
    }
    reencode_reasons
}

/// WebM accepts only VP8/VP9/AV1 video and Opus/Vorbis audio; anything else makes ffmpeg fail.
pub fn webm_conflict_for(meta: &VideoMetadata, settings: &ExportSettings) -> bool {
    let out_ext: String = if settings.output_container.is_empty() || settings.output_container == "original" {
        Path::new(&meta.file_path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .unwrap_or_default()
    } else {
        settings.output_container.clone()
    };
    let webm_video_ok = if settings.mode == "accurate" {
        let enc = settings.video_encoder.to_lowercase();
        enc.contains("vp8") || enc.contains("vp9") || enc.contains("av1")
    } else {
        matches!(meta.video_codec.to_lowercase().as_str(), "vp8" | "vp9" | "av1")
    };
    let src_audio_webm_ok = matches!(meta.audio_codec.to_lowercase().as_str(), "opus" | "vorbis");
    let webm_audio_ok = !meta.has_audio
        || settings.audio_action == "mute"
        || settings.audio_action == "opus"
        || (settings.audio_action == "copy" && src_audio_webm_ok);
    out_ext == "webm" && !(webm_video_ok && webm_audio_ok)
}

#[component]
pub fn ExportModal(
    metadata: Option<VideoMetadata>,
    settings: ExportSettings,
    on_change_settings: EventHandler<ExportSettings>,
    encoders: Vec<EncoderInfo>,
    on_start_export: EventHandler<()>,
    on_add_to_queue: EventHandler<()>,
    on_close: EventHandler<()>,
    recent_job: Option<CutJob>,
    segment_count: usize,
    segments: Vec<Segment>,
    #[props(default)]
    selected_segment_ids: Vec<String>,
    #[props(default)]
    export_selected_only: bool,
    #[props(default)]
    on_toggle_selected_only: EventHandler<bool>,
    current_time: f64,
    rotate_deg: i32,
    crop_mode: String,
    is_exporting: bool,
    #[props(default)]
    default_export_dir: String,
    #[props(default)]
    initial_open_presets: bool,
    /// Keyframes found by the automatic background scan (used when no manual scan exists).
    #[props(default)]
    scanned_keyframes: Vec<f64>,
    /// True while the background keyframe scan is still running.
    #[props(default)]
    keyframes_scanning: bool,
) -> Element {
    let mut copied_error = use_signal(|| false);
    let mut is_tracks_expanded = use_signal(|| false);
    let mut is_presets_open = use_signal(|| initial_open_presets);
    let mut presets = use_signal(crate::state::load_presets);
    let mut new_preset_name = use_signal(String::new);

    use_effect(use_reactive(&initial_open_presets, move |open| {
        if open {
            is_presets_open.set(true);
        }
    }));

    let mut is_capturing_thumb = use_signal(|| false);
    let mut thumb_preview = use_signal(|| None::<(u32, u32, String)>);

    let meta = metadata.clone().unwrap_or_default();
    let source_dir = crate::media::cutter::user_dir_for(&meta.file_path)
        .to_string_lossy()
        .to_string();

    // Effective segments for export: either all timeline clips or just the sidebar-selected subset.
    let selected_segments: Vec<Segment> = segments
        .iter()
        .filter(|s| selected_segment_ids.contains(&s.id))
        .cloned()
        .collect();
    let total_clip_count = segments.len();
    let selected_clip_count = selected_segments.len();
    let can_export_selected_only =
        total_clip_count > 1 && selected_clip_count >= 1 && selected_clip_count < total_clip_count;
    let effective_selected_only = export_selected_only && can_export_selected_only;
    let active_segments: &[Segment] = if effective_selected_only {
        &selected_segments
    } else {
        &segments
    };
    let effective_segment_count = if effective_selected_only {
        selected_clip_count
    } else {
        segment_count
    };

    // Check thumbnail preview on path change
    let thumb_path_opt = settings.thumbnail_image_path.clone();
    use_effect(use_reactive(&thumb_path_opt, move |path_opt| {
        if let Some(path) = path_opt {
            if let Ok(res) = crate::media::cutter::load_image_preview(&path) {
                thumb_preview.set(Some(res));
            } else {
                thumb_preview.set(None);
            }
        } else {
            thumb_preview.set(None);
        }
    }));

    // Re-encode triggers (shared with Quick Export).
    let reencode_reasons = reencode_reasons_for(&meta, &settings, &crop_mode);
    let is_reencode_required = !reencode_reasons.is_empty();
    let reencode_verb = if reencode_reasons.len() == 1 {
        "requires"
    } else {
        "require"
    };
    let reencode_reasons_str = reencode_reasons.join(", ");

    // Auto-switch to accurate if tools require re-encode
    let current_mode = settings.mode.clone();
    let on_change = on_change_settings;
    let eff_settings = settings.clone();
    use_effect(use_reactive(
        (&is_reencode_required, &current_mode),
        move |(required, mode)| {
            if required && mode != "accurate" {
                let mut next = eff_settings.clone();
                next.mode = "accurate".to_string();
                if next.audio_action == "copy" {
                    next.audio_action = "aac".to_string();
                }
                on_change.call(next);
            }
        },
    ));

    let fps = if meta.fps > 0.0 { meta.fps } else { 30.0 };
    let keyframe_tolerance = (0.55 / fps).max(0.02);
    // Keyframes from the Keyframes tool, otherwise from the automatic scan.
    let known_keyframes: &[f64] = if !meta.keyframes.is_empty() {
        &meta.keyframes
    } else {
        &scanned_keyframes
    };
    let keyframes_pending = known_keyframes.is_empty() && keyframes_scanning;
    let is_safe_boundary = |t: f64| -> bool {
        t.abs() <= keyframe_tolerance
            || (t - meta.duration).abs() <= keyframe_tolerance
            || known_keyframes
                .iter()
                .any(|&kf| (kf - t).abs() <= keyframe_tolerance)
    };
    let all_cuts_on_keyframes = !active_segments.is_empty()
        && active_segments
            .iter()
            .all(|s| is_safe_boundary(s.start) && is_safe_boundary(s.end));
    let has_user_cuts = active_segments.len() > 1
        || (active_segments.len() == 1
            && (active_segments[0].start > keyframe_tolerance
                || active_segments[0].end < meta.duration - keyframe_tolerance));

    let (rec_mode, rec_text) = if is_reencode_required {
        (
            "accurate",
            format!(
                "{} {} Full re-encode.",
                reencode_reasons.join(", "),
                reencode_verb
            ),
        )
    } else if !has_user_cuts {
        (
            "fast",
            "No cuts. Full-length stream copy."
                .to_string(),
        )
    } else if meta.is_vfr {
        (
            "accurate",
            "Variable frame rate (VFR) source.".to_string(),
        )
    } else if keyframes_pending {
        // No advice until the keyframes are known (the scan runs in the background).
        (
            match settings.mode.as_str() {
                "fast" => "fast",
                "smart" => "smart",
                _ => "accurate",
            },
            "Checking keyframes…".to_string(),
        )
    } else if all_cuts_on_keyframes {
        (
            "fast",
            "All cuts are on keyframes.".to_string(),
        )
    } else {
        let is_smart_compat = crate::media::cutter::smart_export_supported(&meta)
            && [
                "mp4", "mov", "mkv", "webm", "ts", "original", "",
            ]
            .contains(&settings.output_container.as_str());
        if is_smart_compat {
            (
                "smart",
                "Cuts fall between keyframes.".to_string(),
            )
        } else {
            (
                "accurate",
                "Cuts fall between keyframes. This format requires Full re-encode for exact frames.".to_string(),
            )
        }
    };

    let audio_streams: Vec<_> = meta
        .streams
        .iter()
        .filter(|s| s.codec_type == "audio")
        .cloned()
        .collect();
    let sub_streams: Vec<_> = meta
        .streams
        .iter()
        .filter(|s| s.codec_type == "subtitle")
        .cloned()
        .collect();

    let cur_audio_indices = settings
        .selected_audio_track_indices
        .clone()
        .unwrap_or_else(|| audio_streams.iter().map(|s| s.index).collect());
    let default_audio_idx = settings
        .default_audio_track_index
        .unwrap_or_else(|| audio_streams.iter().find(|s| s.is_default).map(|s| s.index).unwrap_or(audio_streams.first().map(|s| s.index).unwrap_or(0)));

    let cur_sub_indices = settings
        .selected_subtitle_track_indices
        .clone()
        .unwrap_or_else(|| sub_streams.iter().map(|s| s.index).collect());
    let default_sub_idx = settings
        .default_subtitle_track_index
        .unwrap_or_else(|| sub_streams.iter().find(|s| s.is_default).map(|s| s.index).unwrap_or(sub_streams.first().map(|s| s.index).unwrap_or(0)));

    let is_mp4_or_mov = settings.output_container == "mp4" || settings.output_container == "mov";
    let has_incompatible_subs = (is_mp4_or_mov || settings.output_container == "ts")
        && sub_streams.iter().any(|s| {
            cur_sub_indices.contains(&s.index)
                && ["ass", "ssa", "hdmv_pgs_subtitle", "dvd_subtitle"]
                    .contains(&s.codec_name.to_lowercase().as_str())
        });
    let is_tracks_customized = settings
        .selected_audio_track_indices
        .as_ref()
        .map(|v| v.len() != audio_streams.len())
        .unwrap_or(false)
        || (!settings.copy_subtitles && !sub_streams.is_empty())
        || (settings.copy_subtitles
            && settings
                .selected_subtitle_track_indices
                .as_ref()
                .map(|v| v.len() != sub_streams.len())
                .unwrap_or(false));

    let _preview_ext = if settings.output_container == "original" {
        Path::new(&meta.file_path)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("mp4")
    } else {
        &settings.output_container
    };
    // Shown name: the first clip's range (or clip name when enabled for separate files).
    let is_separate_mode = matches!(settings.multi_cut_mode.as_str(), "separate" | "separate_merge");
    let first_seg = active_segments.first();
    let first_range = first_seg.map(|s| (s.start, s.end));
    let first_clip_name = first_seg.map(|s| s.name.as_str());
    let use_clip_name_preview = is_separate_mode && settings.use_clip_names;
    let default_output_filename = resolve_clip_output_name(
        DEFAULT_OUTPUT_NAME,
        &meta.file_name,
        0,
        effective_segment_count,
        first_range,
        first_clip_name,
        use_clip_name_preview,
    );
    let display_output_filename = if settings.output_filename_pattern.is_empty() {
        // Let the user clear the box completely; the placeholder shows the default name and the
        // export falls back to it (resolve_filename_pattern) when the field is left empty.
        String::new()
    } else if is_default_output_name(&settings.output_filename_pattern) {
        default_output_filename.clone()
    } else if settings.output_filename_pattern.contains("{name}")
        || settings.output_filename_pattern.contains("{NAME}")
        || settings.output_filename_pattern.contains("{clip}")
        || settings.output_filename_pattern.contains("{CLIP}")
    {
        resolve_clip_output_name(
            &settings.output_filename_pattern,
            &meta.file_name,
            0,
            effective_segment_count,
            first_range,
            first_clip_name,
            use_clip_name_preview,
        )
    } else {
        settings.output_filename_pattern.clone()
    };
    let clips_subfolder_preview = {
        let stem = Path::new(&meta.file_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("video");
        format!("{}_clips/", sanitize_filename(stem))
    };

    let is_nvenc = settings.video_encoder.to_lowercase().contains("nvenc");
    // Which option each dropdown should show. The exporter maps any preset name to the encoder's
    // own vocabulary (medium -> p4 on NVENC, etc.), so here we only translate for display.
    // Empty/unknown falls back to the balanced preset.
    let preset_sel: String = {
        let p = settings.preset.trim().to_lowercase();
        if is_nvenc {
            match p.as_str() {
                "p1" | "p2" | "p3" | "p4" | "p5" | "p6" | "p7" => p.clone(),
                "ultrafast" | "superfast" => "p1".to_string(),
                "veryfast" => "p2".to_string(),
                "faster" | "fast" => "p3".to_string(),
                "slow" => "p5".to_string(),
                "slower" => "p6".to_string(),
                "veryslow" => "p7".to_string(),
                _ => "p4".to_string(),
            }
        } else {
            match p.as_str() {
                "ultrafast" | "superfast" | "veryfast" | "faster" | "fast" | "medium" | "slow" | "slower" | "veryslow" => p.clone(),
                "p1" => "ultrafast".to_string(),
                "p2" => "veryfast".to_string(),
                "p3" => "faster".to_string(),
                "p5" => "slow".to_string(),
                "p6" => "slower".to_string(),
                "p7" => "veryslow".to_string(),
                _ => "medium".to_string(),
            }
        }
    };
    let container_sel: String = if settings.output_container.is_empty() {
        "original".to_string()
    } else {
        settings.output_container.clone()
    };
    // Empty/unknown values (e.g. older saved settings) fall back to "normal", matching the
    // backend CRF mapping, so the dropdown never silently shows the first option ("Low").
    let smart_quality_val: &str = match settings.smart_quality.as_str() {
        v @ ("low" | "normal" | "high" | "highest" | "ultra" | "lossless") => v,
        _ => "normal",
    };
    let current_multi_cut = settings.multi_cut_mode.as_str();

    let rec_title = match rec_mode {
        "fast" => "Lossless",
        "smart" => "Smart",
        _ => "Full re-encode",
    };
    let tracks_toggle_text = if *is_tracks_expanded.read() { "Hide" } else { "Configure Tracks" };
    let tracks_chevron_class = if *is_tracks_expanded.read() {
        "w-3.5 h-3.5 transition-transform duration-200 rotate-180"
    } else {
        "w-3.5 h-3.5 transition-transform duration-200"
    };

    let footer_clip_label = if effective_segment_count == 1 { "clip" } else { "clips" };
    let footer_mode_desc = match settings.mode.as_str() {
        "fast" => "Lossless stream copy",
        "smart" => "Smart frame-accurate export",
        _ => "Frame-accurate export",
    };
    let format_est_bytes = |bytes: u64| -> String {
        const KB: f64 = 1024.0;
        const MB: f64 = 1024.0 * 1024.0;
        const GB: f64 = 1024.0 * 1024.0 * 1024.0;
        let b = bytes as f64;
        if b >= GB {
            format!("{:.2} GB", b / GB)
        } else if b >= MB {
            format!("{:.1} MB", b / MB)
        } else {
            format!("{:.0} KB", (b / KB).max(1.0))
        }
    };
    let footer_est_size: Option<String> = if settings.mode == "accurate"
        && settings.target_size_enabled
        && settings.target_size_mb > 0.0
    {
        if effective_segment_count > 1 && current_multi_cut == "separate" {
            Some(format!("Target ≤ {:.0} MB each", settings.target_size_mb))
        } else {
            Some(format!("Target ≤ {:.0} MB", settings.target_size_mb))
        }
    } else if matches!(settings.mode.as_str(), "fast" | "smart")
        && meta.file_size > 0
        && meta.duration > 0.0
    {
        if current_multi_cut == "chapters" {
            Some(format!("Est. ~{}", format_est_bytes(meta.file_size)))
        } else {
            let total_cut_secs: f64 = if active_segments.is_empty() {
                meta.duration
            } else {
                active_segments.iter().map(|s| (s.end - s.start).max(0.0)).sum::<f64>()
            };
            let est_bytes =
                ((total_cut_secs / meta.duration).clamp(0.0, 1.0) * meta.file_size as f64).round() as u64;
            if effective_segment_count > 1 && current_multi_cut == "separate" {
                Some(format!("Est. ~{} total", format_est_bytes(est_bytes)))
            } else {
                Some(format!("Est. ~{}", format_est_bytes(est_bytes)))
            }
        }
    } else {
        None
    };
    let footer_scope_tag = if effective_selected_only { " selected" } else { "" };
    let footer_summary = match footer_est_size {
        Some(ref est) => format!("{}{} {} · {} · {}", effective_segment_count, footer_scope_tag, footer_clip_label, footer_mode_desc, est),
        None => format!("{}{} {} · {}", effective_segment_count, footer_scope_tag, footer_clip_label, footer_mode_desc),
    };
    let recent_job_failed = recent_job.as_ref().map(|j| j.status == "failed").unwrap_or(false);
    let recent_job_error_msg = recent_job
        .as_ref()
        .and_then(|j| j.error.as_deref())
        .unwrap_or("Unknown FFmpeg error.");
    let recent_job_error_short = readable_export_error(
        recent_job_error_msg,
        recent_job.as_ref().map(|j| j.output_file.as_str()).unwrap_or(""),
    );

    // One colour per cutting mode: Lossless = accent, Smart = violet, Full re-encode = blue.
    let mode_color = |m: &str| -> &'static str {
        match m {
            "fast" => "rgb(var(--accent-400-rgb))",
            "smart" => "#a78bfa",
            _ => "#38bdf8",
        }
    };
    let sel_border = |m: &str| -> String {
        if settings.mode == m { format!("border-color: {};", mode_color(m)) } else { String::new() }
    };
    let sel_title = |m: &str| -> String {
        if settings.mode == m { format!("color: {};", mode_color(m)) } else { String::new() }
    };
    let fast_sel_style = if is_reencode_required { String::new() } else { sel_border("fast") };
    let smart_sel_style = if is_reencode_required { String::new() } else { sel_border("smart") };
    let accurate_sel_style = sel_border("accurate");
    let fast_title_style = if is_reencode_required { String::new() } else { sel_title("fast") };
    let smart_title_style = if is_reencode_required { String::new() } else { sel_title("smart") };
    let accurate_title_style = sel_title("accurate");
    let rec_color_style = format!("color: {};", mode_color(rec_mode));

    // Show the source file's real extension, not ffprobe's demuxer list (e.g. "mov,mp4,m4a,3gp,3g2,mj2").
    let src_ext_label: String = Path::new(&meta.file_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_lowercase()))
        .unwrap_or_else(|| "source format".to_string());

    // WebM accepts only VP8/VP9/AV1 video and Opus/Vorbis audio; anything else makes ffmpeg fail.
    let out_ext: String = if container_sel == "original" {
        src_ext_label.trim_start_matches('.').to_string()
    } else {
        container_sel.clone()
    };
    let webm_conflict = webm_conflict_for(&meta, &settings);

    let fast_btn_class = if is_reencode_required {
        "p-3 rounded-md border flex flex-col items-start gap-1 transition opacity-40 border-zinc-800 text-zinc-400 cursor-not-allowed select-none"
    } else if settings.mode == "fast" {
        "p-3 rounded-md border flex flex-col items-start gap-1 transition bg-zinc-900 border-zinc-600 text-zinc-100 cursor-pointer"
    } else {
        "p-3 rounded-md border flex flex-col items-start gap-1 transition border-zinc-800 text-zinc-300 hover:border-zinc-600 cursor-pointer"
    };

    let smart_btn_class = if is_reencode_required {
        "p-3 rounded-md border flex flex-col items-start gap-1 transition opacity-40 border-zinc-800 text-zinc-400 cursor-not-allowed select-none"
    } else if settings.mode == "smart" {
        "p-3 rounded-md border flex flex-col items-start gap-1 transition bg-zinc-900 border-zinc-600 text-zinc-100 cursor-pointer"
    } else {
        "p-3 rounded-md border flex flex-col items-start gap-1 transition border-zinc-800 text-zinc-300 hover:border-zinc-600 cursor-pointer"
    };

    let accurate_btn_class = if settings.mode == "accurate" {
        "p-3 rounded-md border flex flex-col items-start gap-1 transition bg-zinc-900 border-zinc-600 text-zinc-100 cursor-pointer"
    } else {
        "p-3 rounded-md border flex flex-col items-start gap-1 transition border-zinc-800 text-zinc-300 hover:border-zinc-600 cursor-pointer"
    };

    let effective_default = if !default_export_dir.is_empty() {
        default_export_dir.clone()
    } else if !source_dir.is_empty() {
        source_dir.clone()
    } else {
        String::new()
    };

    let output_folder_val = if settings.save_in_source_dir {
        if !source_dir.is_empty() {
            source_dir.clone()
        } else if !settings.output_dir.is_empty() {
            settings.output_dir.clone()
        } else {
            effective_default.clone()
        }
    } else if !settings.output_dir.is_empty() {
        settings.output_dir.clone()
    } else {
        effective_default.clone()
    };

    let on_copy_error = {
        let rj = recent_job.clone();
        move |_: Event<MouseData>| {
            if let Some(ref job) = rj {
                let report = format!(
                    "=== HybridCut Export Error Report ===\nJob Name: {}\nStatus: {}\nMode: {}\nVideo Encoder: {}\nAudio Action: {}\nCRF: {}\nSource File: {}\nOutput Target: {}\nError Details:\n{}",
                    job.name,
                    job.status,
                    job.settings.mode.to_uppercase(),
                    job.settings.video_encoder,
                    job.settings.audio_action,
                    job.settings.crf,
                    job.source_file,
                    job.output_file,
                    job.error.as_deref().unwrap_or("No error details available")
                );
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    let _ = cb.set_text(report.clone());
                }
                let _ = eval(&format!("try {{ navigator.clipboard.writeText({:?}).catch(function(){{}}); }} catch(e){{}}", report));
                copied_error.set(true);
                spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
                    copied_error.set(false);
                });
            }
        }
    };

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4",
            onclick: move |_| {
                on_close.call(());
            },
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg max-w-6xl w-full shadow-2xl overflow-hidden flex flex-col max-h-[90vh]",
                style: "height: 90vh;",
                onclick: move |e| e.stop_propagation(),
                div { class: "px-6 py-5 border-b border-zinc-800 flex items-center justify-between",
                    div {
                        h2 { class: "text-sm font-semibold text-zinc-100", "Export" }
                    }

                    div { class: "flex items-center gap-2",
                        button {
                            r#type: "button",
                            onclick: move |_| is_presets_open.set(true),
                            class: "flex items-center gap-1.5 px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 hover:text-white rounded-md text-xs font-medium transition cursor-pointer border border-zinc-700/60",
                            title: "Save or apply export presets",
                            span { "Presets" }
                        }
                        button {
                            r#type: "button",
                            onclick: move |_| on_close.call(()),
                            class: "text-zinc-400 hover:text-white p-2 rounded-md hover:bg-zinc-800 transition cursor-pointer",
                            svg { class: "w-5 h-5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                line { x1: "18", y1: "6", x2: "6", y2: "18" }
                                line { x1: "6", y1: "6", x2: "18", y2: "18" }
                            }
                        }
                    }
                }

                div { class: "flex-1 overflow-y-auto p-0 grid grid-cols-1 md:grid-cols-[minmax(0,1.05fr)_minmax(0,0.95fr)] text-xs",
                    div { class: "p-6 space-y-5 bg-[#15161a] border-b md:border-b-0 md:border-r border-zinc-800 min-w-0",
                        div {
                            label { class: "block text-[12px] font-semibold text-zinc-100 mb-2.5", "Cutting Mode" }
                            div { class: "grid grid-cols-1 sm:grid-cols-3 gap-2.5",
                                button {
                                    r#type: "button",
                                    disabled: is_reencode_required,
                                    onclick: {
                                        let mut s = settings.clone();
                                        move |_| {
                                            if is_reencode_required { return; }
                                            s.mode = "fast".to_string();
                                            on_change_settings.call(s.clone());
                                        }
                                    },
                                    class: "{fast_btn_class}",
                                    style: "{fast_sel_style}",
                                    div { class: "flex items-center gap-1.5 font-medium text-[12px]",
                                        span { style: "{fast_title_style}", "Lossless" }
                                        if is_reencode_required {
                                            span { class: "text-[11px] font-normal text-zinc-500", "(disabled)" }
                                        }
                                    }
                                    span { class: "text-[11px] text-zinc-500 leading-snug text-left",
                                        if is_reencode_required {
                                            span { class: "text-amber-400/90", "{reencode_reasons_str} {reencode_verb} Full re-encode." }
                                        } else {
                                            span { "Stream copy, no re-encoding. Cuts snap to keyframes." }
                                            if crop_mode != "original" && crop_mode != "none" && !crop_mode.is_empty() {
                                                span { class: "block text-[11px] text-amber-400 mt-0.5", "(Disables active crop)" }
                                            }
                                            if settings.flip != "none" && !settings.flip.is_empty() {
                                                span { class: "block text-[11px] text-amber-400 mt-0.5", "(Flip requires Full re-encode)" }
                                            }
                                        }
                                    }
                                }

                                button {
                                    r#type: "button",
                                    disabled: is_reencode_required,
                                    onclick: {
                                        let mut s = settings.clone();
                                        move |_| {
                                            if is_reencode_required { return; }
                                            s.mode = "smart".to_string();
                                            on_change_settings.call(s.clone());
                                        }
                                    },
                                    class: "{smart_btn_class}",
                                    style: "{smart_sel_style}",
                                    div { class: "flex items-center gap-1.5 font-medium text-[12px]",
                                        span { style: "{smart_title_style}", "Smart" }
                                        if is_reencode_required {
                                            span { class: "text-[11px] font-normal text-zinc-500", "(disabled)" }
                                        }
                                    }
                                    span { class: "text-[11px] text-zinc-500 leading-snug text-left",
                                        if is_reencode_required {
                                            span { class: "text-amber-400/90", "Not available with the current video changes." }
                                        } else {
                                            span { "Re-encodes only the cut edges, copies the rest." }
                                        }
                                    }
                                }

                                button {
                                    r#type: "button",
                                    onclick: {
                                        let mut s = settings.clone();
                                        move |_| {
                                            s.mode = "accurate".to_string();
                                            if s.audio_action == "copy" { s.audio_action = "aac".to_string(); }
                                            on_change_settings.call(s.clone());
                                        }
                                    },
                                    class: "{accurate_btn_class}",
                                    style: "{accurate_sel_style}",
                                    div { class: "flex items-center gap-1.5 font-medium text-[12px]",
                                        span { style: "{accurate_title_style}", "Full re-encode" }
                                        if is_reencode_required {
                                            span { class: "text-[11px] font-normal text-zinc-500", "(required)" }
                                        }
                                    }
                                    span { class: "text-[11px] text-zinc-500 leading-snug text-left",
                                        "Re-encodes everything. Frame-exact."
                                    }
                                }
                            }
                        }

                        div { class: "px-3 py-2.5 rounded-lg bg-zinc-900 border border-zinc-800 text-[12px] leading-relaxed text-zinc-400",
                            div { class: "flex items-center justify-between gap-3",
                                if keyframes_pending {
                                    span { class: "text-zinc-500", "{rec_text}" }
                                } else {
                                    span {
                                        span { class: "text-zinc-500", "Recommended: " }
                                        span { class: "font-medium", style: "{rec_color_style}", "{rec_title}. " }
                                        "{rec_text}"
                                    }
                                }
                                if settings.mode != rec_mode && !is_reencode_required {
                                    button {
                                        r#type: "button",
                                        onclick: {
                                            let mut s = settings.clone();
                                            let rm = rec_mode.to_string();
                                            move |_| {
                                                s.mode = rm.clone();
                                                if rm == "accurate" && s.audio_action == "copy" { s.audio_action = "aac".to_string(); }
                                                on_change_settings.call(s.clone());
                                            }
                                        },
                                        class: "shrink-0 px-2.5 py-1 rounded-md bg-zinc-800 hover:bg-zinc-700 text-zinc-200 text-[12px] font-medium whitespace-nowrap transition cursor-pointer",
                                        "Use {rec_title}"
                                    }
                                }
                            }
                            if settings.mode == "fast" && !all_cuts_on_keyframes && !meta.is_vfr && has_user_cuts && !keyframes_pending {
                                p { class: "mt-1 text-amber-200", "Lossless clips start at the last keyframe before In." }
                            }
                            if settings.mode == "smart" && meta.is_vfr {
                                p { class: "mt-1 text-amber-200", "VFR source: timestamps at the cut edges are normalized." }
                            }
                            if settings.mode == "smart" && !crate::media::cutter::smart_export_supported(&meta) {
                                p { class: "mt-1 text-amber-200", "Smart isn't available for this video format. It will export as Full re-encode." }
                            }
                        }

                        div { class: "border-t border-zinc-800" }

                        if settings.mode == "fast" || settings.mode == "smart" {
                            div { class: "space-y-3",
                                div {
                                    label { class: "block text-[11px] text-zinc-400 mb-1.5", "Output Container" }
                                    select {
                                        value: "{container_sel}",
                                        onchange: {
                                            let mut s = settings.clone();
                                            move |e: Event<FormData>| {
                                                s.output_container = e.value();
                                                on_change_settings.call(s.clone());
                                            }
                                        },
                                        class: "w-full bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500 cursor-pointer",
                                        option { value: "original", selected: container_sel == "original", "Same as source ({src_ext_label})" }
                                        for (val, lbl) in [("mp4", "MP4 (.mp4)"), ("mkv", "Matroska (.mkv)"), ("mov", "QuickTime (.mov)"), ("webm", "WebM (.webm)"), ("ts", "MPEG-TS (.ts)")] {
                                            option { value: "{val}", selected: container_sel == val, "{lbl}" }
                                        }
                                    }
                                }
                            }
                        }

                        if settings.mode == "smart" {
                            div { class: "space-y-2",
                                p { class: "text-[11px] text-zinc-500",
                                    "Works best with constant frame rate H.264 and HEVC videos in MP4 or MOV."
                                }
                                div {
                                    label { class: "block text-[11px] text-zinc-400 mb-1.5", "Edge quality" }
                                    select {
                                        value: "{smart_quality_val}",
                                        onchange: {
                                            let mut s = settings.clone();
                                            move |e: Event<FormData>| {
                                                s.smart_quality = e.value();
                                                on_change_settings.call(s.clone());
                                            }
                                        },
                                        class: "w-full bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500 cursor-pointer",
                                        for (val, lbl) in [("low", "Low (CRF 23)"), ("normal", "Normal (CRF 18) - Default"), ("high", "High (CRF 14)"), ("highest", "Highest (CRF 8)"), ("ultra", "Ultra (CRF 3)"), ("lossless", "Lossless (CRF 0)")] {
                                            option { value: "{val}", selected: val == smart_quality_val, "{lbl}" }
                                        }
                                    }
                                }
                            }
                        }

                        if settings.mode == "accurate" {
                            div { class: "space-y-3.5",
                                div {
                                    label { class: "block text-[11px] text-zinc-400 mb-1.5",
                                        span { "Video Encoder" }
                                    }
                                    select {
                                        value: "{settings.video_encoder}",
                                        onchange: {
                                            let mut s = settings.clone();
                                            move |e: Event<FormData>| {
                                                s.video_encoder = e.value();
                                                on_change_settings.call(s.clone());
                                            }
                                        },
                                        class: "w-full bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500 cursor-pointer",
                                        for enc in encoders.iter() {
                                            option { key: "{enc.name}", value: "{enc.name}", selected: enc.name == settings.video_encoder, "{enc.label}" }
                                        }
                                        if encoders.is_empty() {
                                            option { value: "libx264", selected: settings.video_encoder == "libx264", "H.264 (libx264 - CPU)" }
                                            option { value: "libx265", selected: settings.video_encoder == "libx265", "H.265 (libx265 - CPU)" }
                                        }
                                    }
                                }

                                div {
                                    label { class: "block text-[11px] text-zinc-400 mb-1.5",
                                        span { "Encoder Speed (Preset)" }
                                    }
                                    select {
                                        value: "{preset_sel}",
                                        onchange: {
                                            let mut s = settings.clone();
                                            move |e: Event<FormData>| {
                                                s.preset = e.value();
                                                on_change_settings.call(s.clone());
                                            }
                                        },
                                        class: "w-full bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500 cursor-pointer",
                                        if is_nvenc {
                                            for (val, lbl) in [("p1", "p1 - Fastest (Lowest Overhead)"), ("p2", "p2 - Faster"), ("p3", "p3 - Fast"), ("p4", "p4 - Medium (Balanced)"), ("p5", "p5 - Slow (Good Quality)"), ("p6", "p6 - Slower (Better Quality)"), ("p7", "p7 - Slowest (Highest Quality)")] {
                                                option { value: "{val}", selected: preset_sel == val, "{lbl}" }
                                            }
                                        } else {
                                            for (val, lbl) in [("ultrafast", "Ultrafast"), ("superfast", "Superfast"), ("veryfast", "Very Fast"), ("faster", "Faster"), ("fast", "Fast"), ("medium", "Medium (Balanced)"), ("slow", "Slow (Good Quality)"), ("slower", "Slower (Better Quality)"), ("veryslow", "Very Slow (Highest Quality)")] {
                                                option { value: "{val}", selected: preset_sel == val, "{lbl}" }
                                            }
                                        }
                                    }
                                }

                                div { class: "space-y-2",
                                    div { class: "flex items-center justify-between gap-2",
                                        span { class: "text-[11px] text-zinc-400", "Rate Control" }
                                        div { class: "inline-flex bg-zinc-900 border border-zinc-700 rounded-lg p-0.5 text-[11px]",
                                            button {
                                                r#type: "button",
                                                class: if !settings.target_size_enabled {
                                                    "px-2.5 py-0.5 rounded-md bg-teal-500/20 text-teal-300 font-semibold transition cursor-pointer"
                                                } else {
                                                    "px-2.5 py-0.5 rounded-md text-zinc-400 hover:text-zinc-200 transition cursor-pointer"
                                                },
                                                onclick: {
                                                    let mut s = settings.clone();
                                                    move |_| {
                                                        s.target_size_enabled = false;
                                                        on_change_settings.call(s.clone());
                                                    }
                                                },
                                                "Quality (CRF)"
                                            }
                                            button {
                                                r#type: "button",
                                                class: if settings.target_size_enabled {
                                                    "px-2.5 py-0.5 rounded-md bg-teal-500/20 text-teal-300 font-semibold transition cursor-pointer"
                                                } else {
                                                    "px-2.5 py-0.5 rounded-md text-zinc-400 hover:text-zinc-200 transition cursor-pointer"
                                                },
                                                onclick: {
                                                    let mut s = settings.clone();
                                                    move |_| {
                                                        s.target_size_enabled = true;
                                                        if s.target_size_mb <= 0.0 {
                                                            s.target_size_mb = 25.0;
                                                        }
                                                        on_change_settings.call(s.clone());
                                                    }
                                                },
                                                "Target Size (MB)"
                                            }
                                        }
                                    }

                                    if !settings.target_size_enabled {
                                        div {
                                            div { class: "flex justify-between items-center mb-1",
                                                span { class: "text-[11px] text-zinc-400", "Quality (CRF / CQ)" }
                                                span { class: "tabular-nums font-semibold text-teal-400 text-[12px]", "{settings.crf}" }
                                            }
                                            input {
                                                r#type: "range",
                                                min: "14",
                                                max: "35",
                                                value: "{settings.crf}",
                                                oninput: {
                                                    let mut s = settings.clone();
                                                    move |e: Event<FormData>| {
                                                        if let Ok(v) = e.value().parse::<u32>() {
                                                            s.crf = v;
                                                            on_change_settings.call(s.clone());
                                                        }
                                                    }
                                                },
                                                class: "w-full accent-teal-500 cursor-pointer",
                                            }
                                            div { class: "flex justify-between text-[11px] text-zinc-500",
                                                span { "14 (Near-Lossless)" }
                                                span { "19-22 (High Quality / Default)" }
                                                span { "35 (Smaller File)" }
                                            }
                                        }
                                    } else {
                                        {
                                            let eff_dur: f64 = if active_segments.is_empty() {
                                                meta.duration.max(0.5)
                                            } else if settings.multi_cut_mode == "merge" || settings.multi_cut_mode == "separate_merge" {
                                                active_segments.iter().map(|seg| (seg.end - seg.start).max(0.0)).sum::<f64>().max(0.5)
                                            } else {
                                                active_segments.iter().map(|seg| (seg.end - seg.start).max(0.0)).fold(0.0f64, f64::max).max(0.5)
                                            };
                                            let eff_audio_kbps = if settings.audio_action == "mute" || !meta.has_audio {
                                                0.0
                                            } else {
                                                crate::media::cutter::parse_audio_bitrate_kbps(&settings.audio_bitrate)
                                            };
                                            let target_v_kbps = crate::media::cutter::compute_target_video_bitrate_kbps(
                                                settings.target_size_mb,
                                                eff_dur,
                                                eff_audio_kbps,
                                            );
                                            let bitrate_label = if target_v_kbps >= 1000 {
                                                format!("{:.2} Mbps", target_v_kbps as f64 / 1000.0)
                                            } else {
                                                format!("{} kbps", target_v_kbps)
                                            };
                                            let is_tight = target_v_kbps <= 250;
                                            let dur_mins = (eff_dur as u64) / 60;
                                            let dur_secs = (eff_dur as u64) % 60;
                                            let dur_label = format!("{:02}:{:02}", dur_mins, dur_secs);
                                            rsx! {
                                                div { class: "space-y-2 bg-zinc-900/60 border border-zinc-800 rounded-lg p-2.5",
                                                    div { class: "flex items-center gap-1.5 flex-wrap",
                                                        for mb in [10.0f64, 25.0, 50.0, 100.0] {
                                                            button {
                                                                key: "mb-{mb}",
                                                                r#type: "button",
                                                                class: if (settings.target_size_mb - mb).abs() < 0.05 {
                                                                    "px-2.5 py-1 rounded-md text-[11px] font-semibold bg-teal-500/20 text-teal-300 border border-teal-500/50 transition cursor-pointer"
                                                                } else {
                                                                    "px-2.5 py-1 rounded-md text-[11px] bg-zinc-950 text-zinc-300 border border-zinc-700 hover:bg-zinc-800 transition cursor-pointer"
                                                                },
                                                                onclick: {
                                                                    let mut s = settings.clone();
                                                                    move |_| {
                                                                        s.target_size_mb = mb;
                                                                        on_change_settings.call(s.clone());
                                                                    }
                                                                },
                                                                "{mb as u32} MB"
                                                            }
                                                        }
                                                        div { class: "flex items-center gap-1 ml-auto",
                                                            input {
                                                                r#type: "number",
                                                                min: "1",
                                                                max: "50000",
                                                                step: "1",
                                                                value: "{settings.target_size_mb}",
                                                                oninput: {
                                                                    let mut s = settings.clone();
                                                                    move |e: Event<FormData>| {
                                                                        if let Ok(v) = e.value().parse::<f64>() {
                                                                            if v.is_finite() && v >= 1.0 {
                                                                                s.target_size_mb = v.min(50000.0);
                                                                                on_change_settings.call(s.clone());
                                                                            }
                                                                        }
                                                                    }
                                                                },
                                                                class: "w-20 bg-zinc-950 border border-zinc-700 rounded-md px-2 py-1 text-xs text-zinc-100 tabular-nums focus:outline-none focus:border-teal-500",
                                                            }
                                                            span { class: "text-[11px] text-zinc-400 font-medium", "MB" }
                                                        }
                                                    }
                                                    div { class: "flex items-center justify-between text-[11px] text-zinc-400",
                                                        span { "Video: ~{bitrate_label}" }
                                                        span {
                                                            if eff_audio_kbps > 0.0 {
                                                                "Audio: {eff_audio_kbps as u32} kbps · {dur_label}"
                                                            } else {
                                                                "No audio · {dur_label}"
                                                            }
                                                        }
                                                    }
                                                    if is_tight {
                                                        p { class: "text-[11px] text-amber-300",
                                                            "Very low video bitrate for this length. Consider a larger target, shorter cut, or lower audio bitrate."
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }

                                div {
                                    label { class: "block text-[11px] text-zinc-400 mb-1.5", "Output Container" }
                                    select {
                                        value: "{container_sel}",
                                        onchange: {
                                            let mut s = settings.clone();
                                            move |e: Event<FormData>| {
                                                let val = e.value();
                                                s.output_container = val.clone();
                                                if val == "webm" && s.audio_action != "opus" && s.audio_action != "mute" {
                                                    s.audio_action = "opus".to_string();
                                                    s.audio_bitrate = "128k".to_string();
                                                } else if val == "mp4" && s.audio_action == "pcm" {
                                                    s.audio_action = "aac".to_string();
                                                }
                                                on_change_settings.call(s.clone());
                                            }
                                        },
                                        class: "w-full bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500 cursor-pointer",
                                        option { value: "original", selected: container_sel == "original", "Same as source ({src_ext_label})" }
                                        for (val, lbl) in [("mp4", "MP4 (.mp4)"), ("mkv", "Matroska (.mkv)"), ("mov", "QuickTime (.mov)"), ("webm", "WebM (.webm)"), ("ts", "MPEG-TS (.ts)")] {
                                            option { value: "{val}", selected: container_sel == val, "{lbl}" }
                                        }
                                    }
                                }

                                div { class: "pt-2 border-t border-zinc-800 space-y-2.5",
                                    div { class: "flex items-center justify-between",
                                        label { class: "text-[12px] font-semibold text-zinc-100 flex items-center gap-1.5",
                                            span { "Audio Track Handling" }
                                        }
                                    }

                                    if !meta.has_audio {
                                        div { class: "text-[11px] text-zinc-500 p-2 bg-zinc-900/50 rounded-md border border-zinc-800",
                                            "No audio streams."
                                        }
                                    } else {
                                        div { class: "grid grid-cols-1 sm:grid-cols-2 gap-2",
                                            div {
                                                label { class: "block text-[11px] text-zinc-400 mb-1.5", "Codec / Mode" }
                                                select {
                                                    value: "{settings.audio_action}",
                                                    onchange: {
                                                        let mut s = settings.clone();
                                                        move |e: Event<FormData>| {
                                                            let act = e.value();
                                                            s.audio_action = act.clone();
                                                            if act == "opus" { s.audio_bitrate = "128k".to_string(); }
                                                            else if act == "ac3" { s.audio_bitrate = "384k".to_string(); }
                                                            else if act == "aac" || act == "mp3" { s.audio_bitrate = "192k".to_string(); }
                                                            on_change_settings.call(s.clone());
                                                        }
                                                    },
                                                    class: "w-full bg-zinc-900 border border-zinc-700 rounded-lg px-2.5 py-1.5 text-zinc-200 text-xs focus:outline-none focus:border-teal-500 cursor-pointer",
                                                    for (val, lbl) in [("aac", "AAC"), ("opus", "Opus"), ("mp3", "MP3"), ("ac3", "AC-3"), ("flac", "FLAC")] {
                                                        option { value: "{val}", "{lbl}" }
                                                    }
                                                    if settings.output_container != "mp4" {
                                                        option { value: "pcm", "PCM 16-bit" }
                                                    }
                                                    option { value: "copy", "Copy (no re-encode)" }
                                                    option { value: "mute", "No audio" }
                                                }
                                            }

                                            if ["aac", "opus", "mp3", "ac3"].contains(&settings.audio_action.as_str()) {
                                                div {
                                                    label { class: "block text-[11px] text-zinc-400 mb-1.5", "Audio Bitrate" }
                                                    select {
                                                        value: "{settings.audio_bitrate}",
                                                        onchange: {
                                                            let mut s = settings.clone();
                                                            move |e: Event<FormData>| {
                                                                s.audio_bitrate = e.value();
                                                                on_change_settings.call(s.clone());
                                                            }
                                                        },
                                                        class: "w-full bg-zinc-900 border border-zinc-700 rounded-lg px-2.5 py-1.5 text-zinc-200 text-xs focus:outline-none focus:border-teal-500 tabular-nums cursor-pointer",
                                                        for (val, lbl) in [("64k", "64 kbps"), ("96k", "96 kbps"), ("128k", "128 kbps"), ("160k", "160 kbps"), ("192k", "192 kbps"), ("224k", "224 kbps"), ("256k", "256 kbps"), ("320k", "320 kbps")] {
                                                            option { value: "{val}", "{lbl}" }
                                                        }
                                                        if settings.audio_action == "ac3" {
                                                            for (val, lbl) in [("384k", "384 kbps"), ("448k", "448 kbps"), ("640k", "640 kbps")] {
                                                                option { value: "{val}", "{lbl}" }
                                                            }
                                                        }
                                                    }
                                                }
                                            } else if settings.audio_action == "copy" {
                                                div {
                                                    label { class: "block text-[11px] text-zinc-400 mb-1.5", "Bitrate" }
                                                    div { class: "text-[12px] text-zinc-400 bg-zinc-900 rounded-md px-2.5 py-1.5 border border-zinc-800",
                                                        "Same as source"
                                                    }
                                                }
                                            } else if settings.audio_action == "flac" || settings.audio_action == "pcm" {
                                                div {
                                                    label { class: "block text-[11px] text-zinc-400 mb-1.5", "Bitrate" }
                                                    div { class: "text-[12px] text-zinc-400 bg-zinc-900 rounded-md px-2.5 py-1.5 border border-zinc-800",
                                                        if settings.audio_action == "flac" { "Lossless" } else { "Uncompressed" }
                                                    }
                                                }
                                            } else {
                                                div {
                                                    label { class: "block text-[11px] text-zinc-400 mb-1.5", "Bitrate" }
                                                    div { class: "text-[12px] text-zinc-400 bg-zinc-900 rounded-md px-2.5 py-1.5 border border-zinc-800",
                                                        "No audio"
                                                    }
                                                }
                                            }
                                        }

                                        if settings.audio_action != "mute" && settings.audio_action != "copy" {
                                            div { class: "grid grid-cols-2 gap-2 mt-2",
                                                div {
                                                    label { class: "block text-[11px] text-zinc-400 mb-1.5", "Sample Rate" }
                                                    select {
                                                        value: "{settings.audio_sample_rate}",
                                                        onchange: {
                                                            let mut s = settings.clone();
                                                            move |e: Event<FormData>| {
                                                                s.audio_sample_rate = e.value();
                                                                on_change_settings.call(s.clone());
                                                            }
                                                        },
                                                        class: "w-full bg-zinc-900 border border-zinc-700 rounded-lg px-2 py-1.5 text-zinc-300 text-[12px] focus:outline-none focus:border-teal-500 cursor-pointer",
                                                        for (val, lbl) in [("auto", "Same as source"), ("44100", "44.1 kHz"), ("48000", "48 kHz"), ("96000", "96 kHz")] {
                                                            option { value: "{val}", "{lbl}" }
                                                        }
                                                    }
                                                }
                                                div {
                                                    label { class: "block text-[11px] text-zinc-400 mb-1.5", "Channels" }
                                                    select {
                                                        value: "{settings.audio_channels}",
                                                        onchange: {
                                                            let mut s = settings.clone();
                                                            move |e: Event<FormData>| {
                                                                s.audio_channels = e.value();
                                                                on_change_settings.call(s.clone());
                                                            }
                                                        },
                                                        class: "w-full bg-zinc-900 border border-zinc-700 rounded-lg px-2 py-1.5 text-zinc-300 text-[12px] focus:outline-none focus:border-teal-500 cursor-pointer",
                                                        for (val, lbl) in [("auto", "Same as source"), ("2", "Stereo"), ("1", "Mono"), ("6", "5.1 Surround")] {
                                                            option { value: "{val}", "{lbl}" }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }

                                }
                            }
                        }

                        // AUDIO EDGE FADE / DE-CLICK (available across Lossless, Smart, and Full)
                        if meta.has_audio && settings.audio_action != "mute" {
                            div { class: "border-t border-zinc-800" }
                            div { class: "space-y-1.5",
                                div { class: "flex items-center justify-between gap-2 flex-wrap",
                                    span { class: "text-[12px] font-semibold text-zinc-100", "Audio Edge Fade" }
                                    div { class: "inline-flex items-center gap-1",
                                        for (ms, lbl) in [(0u32, "Off"), (25, "25 ms"), (500, "0.5 s"), (1000, "1 s")] {
                                            button {
                                                key: "fade-{ms}",
                                                r#type: "button",
                                                class: if settings.audio_fade_ms == ms {
                                                    "px-2.5 py-1 rounded-md text-[11px] font-semibold bg-teal-500/20 text-teal-300 border border-teal-500/50 transition cursor-pointer"
                                                } else {
                                                    "px-2.5 py-1 rounded-md text-[11px] bg-zinc-950 text-zinc-300 border border-zinc-700 hover:bg-zinc-800 transition cursor-pointer"
                                                },
                                                onclick: {
                                                    let mut s = settings.clone();
                                                    move |_| {
                                                        s.audio_fade_ms = ms;
                                                        on_change_settings.call(s.clone());
                                                    }
                                                },
                                                "{lbl}"
                                            }
                                        }
                                    }
                                }
                                p { class: "text-[11px] text-zinc-500",
                                    match settings.audio_fade_ms {
                                        0 => "Audio is left untouched at clip boundaries.",
                                        25 => "25 ms de-click micro-fade at each clip start & end (video stays lossless in Lossless/Smart).",
                                        500 => "0.5 s fade-in and fade-out at each clip start & end (re-encodes audio only in Lossless/Smart).",
                                        _ => "1 s fade-in and fade-out at each clip start & end (re-encodes audio only in Lossless/Smart).",
                                    }
                                }
                            }
                        }

                        if !audio_streams.is_empty() || !sub_streams.is_empty() {
                            div { class: "border-t border-zinc-800" }
                            div { class: "rounded-lg border border-zinc-800 overflow-hidden",
                                button {
                                    r#type: "button",
                                    onclick: move |_| is_tracks_expanded.toggle(),
                                    class: "w-full flex items-center justify-between p-3 text-left hover:bg-zinc-900/60 transition-colors cursor-pointer group",
                                    div { class: "flex items-center gap-2 flex-wrap",
                                        span { class: "text-[12px] font-semibold text-zinc-100", "Audio & Subtitle Tracks" }
                                        span { class: "text-[11px] text-zinc-500",
                                            "{cur_audio_indices.len()}/{audio_streams.len()} Audio"
                                            if !sub_streams.is_empty() {
                                                span { " • {cur_sub_indices.len()}/{sub_streams.len()} Subs" }
                                            }
                                        }
                                        if is_tracks_customized {
                                            span { class: "text-[11px] text-zinc-500", "Filtered" }
                                        }
                                        if has_incompatible_subs {
                                            span { class: "text-[12px] text-amber-400 flex items-center gap-1",
                                                svg { class: "w-3 3 text-amber-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                    path { d: "M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z" }
                                                    line { x1: "12", y1: "9", x2: "12", y2: "13" }
                                                    line { x1: "12", y1: "17", x2: "12.01", y2: "17" }
                                                }
                                                span { "Needs MKV" }
                                            }
                                        }
                                    }
                                    div { class: "flex items-center gap-1.5 text-xs text-zinc-400 group-hover:text-zinc-200 shrink-0 ml-2",
                                        span { "{tracks_toggle_text}" }
                                        svg { class: "{tracks_chevron_class}", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                            polyline { points: "6 9 12 15 18 9" }
                                        }
                                    }
                                }

                                if *is_tracks_expanded.read() {
                                    div { class: "p-3 pt-0 border-t border-zinc-800/80 space-y-3 mt-1",
                                        if !audio_streams.is_empty() {
                                            div { class: "space-y-2 pt-2",
                                                div { class: "flex items-center justify-between",
                                                    span { class: "text-[11px] font-medium text-zinc-400 flex items-center gap-1.5",
                                                        span { "Audio Streams ({cur_audio_indices.len()} of {audio_streams.len()} active)" }
                                                    }
                                                    div { class: "flex items-center gap-2 text-[11px]",
                                                        button {
                                                            r#type: "button",
                                                            onclick: {
                                                                let mut s = settings.clone();
                                                                let all: Vec<_> = audio_streams.iter().map(|s| s.index).collect();
                                                                move |_| {
                                                                    s.selected_audio_track_indices = Some(all.clone());
                                                                    on_change_settings.call(s.clone());
                                                                }
                                                            },
                                                            class: "text-zinc-400 hover:text-zinc-100 transition-colors cursor-pointer",
                                                            "Select All"
                                                        }
                                                        span { class: "text-zinc-600", "•" }
                                                        button {
                                                            r#type: "button",
                                                            onclick: {
                                                                let mut s = settings.clone();
                                                                move |_| {
                                                                    s.selected_audio_track_indices = Some(Vec::new());
                                                                    on_change_settings.call(s.clone());
                                                                }
                                                            },
                                                            class: "text-zinc-500 hover:text-zinc-300 transition-colors cursor-pointer",
                                                            "None"
                                                        }
                                                    }
                                                }

                                                div { class: "space-y-1.5 max-h-48 overflow-y-auto pr-0.5 custom-scrollbar",
                                                    for (order_idx, stream) in audio_streams.iter().enumerate() {
                                                        {
                                                            let is_selected = cur_audio_indices.contains(&stream.index);
                                                            let is_default = stream.index == default_audio_idx;
                                                            let lang = stream.language.as_deref().unwrap_or("und").to_uppercase();
                                                            let channels = match stream.channels.unwrap_or(2) {
                                                                1 => "Mono".to_string(),
                                                                2 => "Stereo".to_string(),
                                                                c => format!("{}ch", c),
                                                            };
                                                            let st_idx = stream.index;
                                                            let mut cur_sel = cur_audio_indices.clone();
                                                            let item_bg = if is_selected {
                                                                "flex items-center justify-between p-2 rounded-md transition-colors border text-xs min-w-0 bg-zinc-900/80 border-zinc-700/80 text-zinc-200"
                                                            } else {
                                                                "flex items-center justify-between p-2 rounded-md transition-colors border text-xs min-w-0 bg-zinc-950/40 border-zinc-800/40 text-zinc-400 opacity-60"
                                                            };
                                                            let default_title_desc = format!("{} Audio", stream.codec_name.to_uppercase());
                                                            let audio_title = format_display_track_title(stream.title.as_deref(), &default_title_desc);
                                                            let sample_rate_str = stream.sample_rate.map(|sr| format!("• {}Hz", sr)).unwrap_or_default();
                                                            let audio_codec_upper = stream.codec_name.to_uppercase();
                                                            let audio_desc = format!("{} • {} {}", audio_codec_upper, channels, sample_rate_str);

                                                            rsx! {
                                                                div {
                                                                    key: "{stream.index}",
                                                                    class: "{item_bg}",
                                                                    label { class: "flex items-center gap-2 cursor-pointer flex-1 min-w-0 pr-2 overflow-hidden",
                                                                        input {
                                                                            r#type: "checkbox",
                                                                            checked: is_selected,
                                                                            onchange: {
                                                                                let mut s = settings.clone();
                                                                                move |_| {
                                                                                    if is_selected {
                                                                                        cur_sel.retain(|&i| i != st_idx);
                                                                                    } else {
                                                                                        cur_sel.push(st_idx);
                                                                                    }
                                                                                    s.selected_audio_track_indices = Some(cur_sel.clone());
                                                                                    on_change_settings.call(s.clone());
                                                                                }
                                                                            },
                                                                            class: "rounded accent-teal-500 w-3.5 h-3.5 cursor-pointer shrink-0",
                                                                        }
                                                                        span { class: "tabular-nums text-[11px] text-zinc-500 shrink-0",
                                                                            "#{order_idx + 1}"
                                                                        }
                                                                        span { class: "tabular-nums text-[11px] text-zinc-500 shrink-0",
                                                                            "{lang}"
                                                                        }
                                                                        span { class: "truncate font-medium text-[12px] flex-1 min-w-0",
                                                                            "{audio_title}"
                                                                        }
                                                                        span { class: "text-[11px] text-zinc-500 shrink-0 whitespace-nowrap",
                                                                            "{audio_desc}"
                                                                        }
                                                                    }
                                                                    div { class: "shrink-0 flex items-center gap-1.5 ml-1",
                                                                        if is_default {
                                                                            span { class: "text-[11px] font-medium text-teal-400",
                                                                                span { "Default" }
                                                                            }
                                                                        } else {
                                                                            button {
                                                                                r#type: "button",
                                                                                onclick: {
                                                                                    let mut s = settings.clone();
                                                                                    move |_| {
                                                                                        s.default_audio_track_index = Some(st_idx);
                                                                                        on_change_settings.call(s.clone());
                                                                                    }
                                                                                },
                                                                                class: "text-[11px] text-zinc-400 hover:text-zinc-200 px-1.5 py-0.5 rounded hover:bg-zinc-800 transition-colors cursor-pointer",
                                                                                "Set Default"
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }

                                        if !sub_streams.is_empty() {
                                            div { class: "space-y-2 pt-2 border-t border-zinc-800/60",
                                                div { class: "flex items-center justify-between",
                                                    label { class: "flex items-center gap-2 cursor-pointer text-zinc-300",
                                                        input {
                                                            r#type: "checkbox",
                                                            checked: settings.copy_subtitles,
                                                            onchange: {
                                                                let mut s = settings.clone();
                                                                move |e: Event<FormData>| {
                                                                    s.copy_subtitles = e.value() == "true";
                                                                    on_change_settings.call(s.clone());
                                                                }
                                                            },
                                                            class: "rounded accent-teal-500 w-3.5 h-3.5 cursor-pointer",
                                                        }
                                                        span { class: "text-[11px] font-medium text-zinc-400 flex items-center gap-1.5",
                                                            span { "Subtitle Streams ({cur_sub_indices.len()} of {sub_streams.len()} active)" }
                                                        }
                                                    }
                                                    if settings.copy_subtitles {
                                                        div { class: "flex items-center gap-2 text-[11px]",
                                                            button {
                                                                r#type: "button",
                                                                onclick: {
                                                                    let mut s = settings.clone();
                                                                    let all: Vec<_> = sub_streams.iter().map(|s| s.index).collect();
                                                                    move |_| {
                                                                        s.selected_subtitle_track_indices = Some(all.clone());
                                                                        s.copy_subtitles = true;
                                                                        on_change_settings.call(s.clone());
                                                                    }
                                                                },
                                                                class: "text-zinc-400 hover:text-zinc-100 transition-colors cursor-pointer",
                                                                "Select All"
                                                            }
                                                            span { class: "text-zinc-600", "•" }
                                                            button {
                                                                r#type: "button",
                                                                onclick: {
                                                                    let mut s = settings.clone();
                                                                    move |_| {
                                                                        s.selected_subtitle_track_indices = Some(Vec::new());
                                                                        on_change_settings.call(s.clone());
                                                                    }
                                                                },
                                                                class: "text-zinc-500 hover:text-zinc-300 transition-colors cursor-pointer",
                                                                "None"
                                                            }
                                                        }
                                                    }
                                                }

                                                if settings.copy_subtitles {
                                                    div { class: "space-y-1.5 max-h-48 overflow-y-auto pr-0.5 custom-scrollbar",
                                                        for (order_idx, sub) in sub_streams.iter().enumerate() {
                                                            {
                                                                let is_selected = cur_sub_indices.contains(&sub.index);
                                                                let is_default = sub.index == default_sub_idx;
                                                                let lang = sub.language.as_deref().unwrap_or("und").to_uppercase();
                                                                let codec_upper = sub.codec_name.to_uppercase();
                                                                let is_ass_pgs = ["ass", "ssa", "hdmv_pgs_subtitle", "dvd_subtitle"].contains(&sub.codec_name.to_lowercase().as_str());
                                                                let is_warn = (is_mp4_or_mov || settings.output_container == "ts") && is_ass_pgs;
                                                                let sub_idx = sub.index;
                                                                let mut cur_sel = cur_sub_indices.clone();
                                                                let sub_bg = if is_selected {
                                                                    if is_warn { "flex items-center justify-between p-2 rounded-md transition-colors border text-xs min-w-0 bg-amber-950/30 border-amber-800/50 text-zinc-200" }
                                                                    else { "flex items-center justify-between p-2 rounded-md transition-colors border text-xs min-w-0 bg-zinc-900/80 border-zinc-700/80 text-zinc-200" }
                                                                } else {
                                                                    "flex items-center justify-between p-2 rounded-md transition-colors border text-xs min-w-0 bg-zinc-950/40 border-zinc-800/40 text-zinc-400 opacity-60"
                                                                };
                                                                let default_sub_desc = format!("{} Subtitles", codec_upper);
                                                                let sub_title = format_display_track_title(sub.title.as_deref(), &default_sub_desc);

                                                                rsx! {
                                                                    div {
                                                                        key: "{sub.index}",
                                                                        class: "{sub_bg}",
                                                                        label { class: "flex items-center gap-2 cursor-pointer flex-1 min-w-0 pr-2 overflow-hidden",
                                                                            input {
                                                                                r#type: "checkbox",
                                                                                checked: is_selected,
                                                                                onchange: {
                                                                                    let mut s = settings.clone();
                                                                                    move |_| {
                                                                                        if is_selected {
                                                                                            cur_sel.retain(|&i| i != sub_idx);
                                                                                        } else {
                                                                                            cur_sel.push(sub_idx);
                                                                                        }
                                                                                        s.selected_subtitle_track_indices = Some(cur_sel.clone());
                                                                                        on_change_settings.call(s.clone());
                                                                                    }
                                                                                },
                                                                                class: "rounded accent-teal-500 w-3.5 h-3.5 cursor-pointer shrink-0",
                                                                            }
                                                                            span { class: "tabular-nums text-[11px] text-zinc-500 shrink-0",
                                                                                "#{order_idx + 1}"
                                                                            }
                                                                            span { class: "tabular-nums text-[11px] text-zinc-500 shrink-0",
                                                                                "{lang}"
                                                                            }
                                                                            span { class: "truncate font-medium text-[12px] flex-1 min-w-0",
                                                                                "{sub_title}"
                                                                            }
                                                                            span { class: "text-[11px] tabular-nums px-1.5 py-0.5 rounded bg-zinc-800 text-zinc-400 shrink-0 whitespace-nowrap",
                                                                                "{codec_upper}"
                                                                            }
                                                                            if sub.is_forced {
                                                                                span { class: "text-[11px] text-zinc-500 shrink-0", "(forced)" }
                                                                            }
                                                                            if is_warn && is_selected {
                                                                                span { class: "text-[11px] text-amber-400 flex items-center gap-1 shrink-0",
                                                                                    svg { class: "w-3 h-3 text-amber-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                                                        path { d: "M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z" }
                                                                                        line { x1: "12", y1: "9", x2: "12", y2: "13" }
                                                                                        line { x1: "12", y1: "17", x2: "12.01", y2: "17" }
                                                                                    }
                                                                                    span { "Needs MKV" }
                                                                                }
                                                                            }
                                                                        }
                                                                        div { class: "shrink-0 flex items-center gap-1.5 ml-1",
                                                                            if is_default {
                                                                                span { class: "text-[11px] text-zinc-400",
                                                                                    span { "Default" }
                                                                                }
                                                                            } else {
                                                                                button {
                                                                                    r#type: "button",
                                                                                    onclick: {
                                                                                        let mut s = settings.clone();
                                                                                        move |_| {
                                                                                            s.default_subtitle_track_index = Some(sub_idx);
                                                                                            on_change_settings.call(s.clone());
                                                                                        }
                                                                                    },
                                                                                    class: "text-[11px] text-zinc-400 hover:text-zinc-200 px-1.5 py-0.5 rounded hover:bg-zinc-800 transition-colors cursor-pointer",
                                                                                    "Set Default"
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }

                                                if has_incompatible_subs {
                                                    div { class: "flex items-start gap-2 p-2 bg-amber-500/10 border border-amber-500/30 rounded-md text-[12px] text-amber-200 mt-2",
                                                        svg { class: "w-4 h-4 text-amber-400 shrink-0 mt-0.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                            path { d: "M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z" }
                                                            line { x1: "12", y1: "9", x2: "12", y2: "13" }
                                                            line { x1: "12", y1: "17", x2: "12.01", y2: "17" }
                                                        }
                                                        div {
                                                            span { "Selected {settings.output_container.to_uppercase()} container cannot store styled/bitmap subtitles (ASS/PGS). Switch container to " }
                                                            button {
                                                                r#type: "button",
                                                                onclick: {
                                                                    let mut s = settings.clone();
                                                                    move |_| {
                                                                        s.output_container = "mkv".to_string();
                                                                        on_change_settings.call(s.clone());
                                                                    }
                                                                },
                                                                class: "font-bold underline text-amber-300 hover:text-white cursor-pointer",
                                                                "MKV"
                                                            }
                                                            span { " or uncheck incompatible tracks to avoid export errors." }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        div { class: "border-t border-zinc-800" }

                        div { class: "space-y-2.5",
                            div { class: "flex items-center justify-between gap-2 flex-wrap",
                                label { class: "text-[12px] font-semibold text-zinc-100 flex items-center gap-1.5",
                                    span { "Multi-Cut Output" }
                                }
                                if can_export_selected_only {
                                    div { class: "inline-flex items-center gap-1",
                                        button {
                                            r#type: "button",
                                            class: if !effective_selected_only {
                                                "px-2.5 py-1 rounded-md text-[11px] font-semibold bg-teal-500/20 text-teal-300 border border-teal-500/50 transition cursor-pointer"
                                            } else {
                                                "px-2.5 py-1 rounded-md text-[11px] bg-zinc-950 text-zinc-300 border border-zinc-700 hover:bg-zinc-800 transition cursor-pointer"
                                            },
                                            onclick: move |_| on_toggle_selected_only.call(false),
                                            "All clips ({total_clip_count})"
                                        }
                                        button {
                                            r#type: "button",
                                            class: if effective_selected_only {
                                                "px-2.5 py-1 rounded-md text-[11px] font-semibold bg-teal-500/20 text-teal-300 border border-teal-500/50 transition cursor-pointer"
                                            } else {
                                                "px-2.5 py-1 rounded-md text-[11px] bg-zinc-950 text-zinc-300 border border-zinc-700 hover:bg-zinc-800 transition cursor-pointer"
                                            },
                                            onclick: move |_| on_toggle_selected_only.call(true),
                                            "Selected only ({selected_clip_count})"
                                        }
                                    }
                                }
                            }

                            select {
                                value: "{settings.multi_cut_mode}",
                                onchange: {
                                    let mut s = settings.clone();
                                    move |e: Event<FormData>| {
                                        s.multi_cut_mode = e.value();
                                        on_change_settings.call(s.clone());
                                    }
                                },
                                class: "w-full bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500 cursor-pointer",
                                for (val, lbl) in [("separate", "Separate files"), ("merge", "Merge into one file"), ("separate_merge", "Separate files + merged file"), ("chapters", "Clips to chapters (no cutting)")] {
                                    option { value: "{val}", selected: current_multi_cut == val, "{lbl}" }
                                }
                            }

                            div {
                                if current_multi_cut == "separate" {
                                    p { class: "text-[11px] text-zinc-500", "One file per clip." }
                                } else if current_multi_cut == "merge" {
                                    p { class: "text-[11px] text-zinc-500", "All clips joined into one file, in order." }
                                } else if current_multi_cut == "separate_merge" {
                                    p { class: "text-[11px] text-zinc-500", "One file per clip, plus one merged file." }
                                } else {
                                    p { class: "text-[11px] text-zinc-500", "The full video is kept; clips become chapters." }
                                }
                            }

                            if is_separate_mode {
                                div { class: "space-y-1.5 pt-1",
                                    label { class: "flex items-center gap-2 cursor-pointer text-zinc-300 select-none",
                                        input {
                                            r#type: "checkbox",
                                            checked: settings.use_clip_names,
                                            onchange: {
                                                let mut s = settings.clone();
                                                move |e: Event<FormData>| {
                                                    s.use_clip_names = e.value() == "true";
                                                    on_change_settings.call(s.clone());
                                                }
                                            },
                                            class: "rounded accent-teal-500 w-3.5 h-3.5 cursor-pointer",
                                        }
                                        span { class: "text-[11px] text-zinc-300", "Use clip names in filenames" }
                                    }

                                    label { class: "flex items-center gap-2 cursor-pointer text-zinc-300 select-none",
                                        input {
                                            r#type: "checkbox",
                                            checked: settings.separate_in_subfolder,
                                            onchange: {
                                                let mut s = settings.clone();
                                                move |e: Event<FormData>| {
                                                    s.separate_in_subfolder = e.value() == "true";
                                                    on_change_settings.call(s.clone());
                                                }
                                            },
                                            class: "rounded accent-teal-500 w-3.5 h-3.5 cursor-pointer",
                                        }
                                        span { class: "text-[11px] text-zinc-300 truncate",
                                            "Save clips in a subfolder"
                                            if settings.separate_in_subfolder {
                                                span { class: "text-zinc-500 font-mono ml-1.5", "({clips_subfolder_preview})" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "p-6 space-y-5 min-w-0",
                        div { class: "space-y-2.5",
                            div { class: "flex items-center justify-between",
                                label { class: "text-[12px] font-semibold text-zinc-100 flex items-center gap-1.5",
                                    span { "Video Thumbnail / Poster" }
                                }
                                if settings.embed_thumbnail && settings.thumbnail_image_path.is_some() {
                                    span { class: "text-[11px] text-zinc-500 tabular-nums",
                                        if let Some((w, h, _)) = thumb_preview.read().as_ref() {
                                            "{w}×{h}"
                                        } else {
                                            "Thumbnail Set"
                                        }
                                    }
                                }
                            }

                            div {
                                div { class: "flex justify-between gap-4 items-center",
                                    div {
                                        p { class: "text-[12px] text-zinc-300", "Embed a custom thumbnail" }
                                        p { class: "text-[11px] text-zinc-500 mt-0.5",
                                            if settings.embed_thumbnail {
                                                "Added without re-encoding."
                                            } else {
                                                "Cover image stored in the file (MP4/MKV)."
                                            }
                                        }
                                    }
                                    label { class: "relative inline-flex items-center cursor-pointer shrink-0",
                                        input {
                                            r#type: "checkbox",
                                            checked: settings.embed_thumbnail,
                                            onchange: {
                                                let mut s = settings.clone();
                                                move |e: Event<FormData>| {
                                                    s.embed_thumbnail = e.value() == "true";
                                                    on_change_settings.call(s.clone());
                                                }
                                            },
                                            class: "sr-only peer",
                                        }
                                        div { class: "w-9 h-5 bg-zinc-700 peer-focus:outline-hidden rounded-full peer peer-checked:after:translate-x-full peer-checked:after:border-white after:content-[''] after:absolute after:top-[2px] after:left-[2px] after:bg-white after:border-zinc-300 after:border after:rounded-full after:h-4 after:w-4 after:transition-all peer-checked:bg-[#a4cb1a]" }
                                    }
                                }
                            }

                            // Source cover image: never copied into exports (it would become an extra
                            // video track in MKV and breaks WebM/TS), so say what happens to it.
                            if meta.has_cover {
                                p { class: "text-[11px] text-amber-300 leading-relaxed",
                                    if settings.embed_thumbnail {
                                        "This video has a cover image. Your thumbnail replaces it in the exported file."
                                    } else {
                                        "This video has a cover image. It won't be in the exported file. Turn on the thumbnail to add one."
                                    }
                                }
                            }

                            if settings.embed_thumbnail {
                                div { class: "space-y-3",
                                    div { class: "grid grid-cols-1 sm:grid-cols-2 gap-2",
                                        button {
                                            r#type: "button",
                                            disabled: *is_capturing_thumb.read() || meta.file_path.is_empty(),
                                            onclick: {
                                                let vpath = meta.file_path.clone();
                                                let s = settings.clone();
                                                move |_| {
                                                    let vpath = vpath.clone();
                                                    let mut s = s.clone();
                                                    is_capturing_thumb.set(true);
                                                    spawn(async move {
                                                        if let Ok((path, w, h, data_url)) = crate::media::cutter::capture_thumbnail_frame(&vpath, current_time) {
                                                            s.embed_thumbnail = true;
                                                            s.thumbnail_image_path = Some(path);
                                                            thumb_preview.set(Some((w, h, data_url)));
                                                            on_change_settings.call(s);
                                                        }
                                                        is_capturing_thumb.set(false);
                                                    });
                                                }
                                            },
                                            class: "flex items-center justify-center gap-1.5 px-3 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 hover:text-zinc-100 rounded-md text-[12px] font-medium transition cursor-pointer border border-zinc-700/60 disabled:opacity-50",
                                            if *is_capturing_thumb.read() {
                                                svg { class: "w-3.5 h-3.5 animate-spin text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                    path { d: "M21 12a9 9 0 1 1-6.219-8.56" }
                                                }
                                                span { "Capturing…" }
                                            } else {
                                                span { "Use Current Frame" }
                                            }
                                        }

                                        button {
                                            r#type: "button",
                                            onclick: {
                                                let s = settings.clone();
                                                move |_| {
                                                    let mut s = s.clone();
                                                    spawn(async move {
                                                        if let Some(file) = rfd::AsyncFileDialog::new()
                                                            .add_filter("Images", &["jpg", "jpeg", "png", "webp"])
                                                            .pick_file()
                                                            .await
                                                        {
                                                            let path = file.path().to_string_lossy().to_string();
                                                            s.embed_thumbnail = true;
                                                            s.thumbnail_image_path = Some(path);
                                                            on_change_settings.call(s);
                                                        }
                                                    });
                                                }
                                            },
                                            class: "flex items-center justify-center gap-1.5 px-3 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 hover:text-zinc-100 rounded-md text-[12px] font-medium transition cursor-pointer border border-zinc-700/60",
                                            span { "Browse Image File…" }
                                        }
                                    }

                                    if let Some(ref path) = settings.thumbnail_image_path {
                                        div { class: "p-2.5 bg-zinc-900/60 rounded-lg border border-zinc-700/70 space-y-2",
                                            div { class: "flex items-center gap-3",
                                                div { class: "relative w-24 h-16 bg-black rounded overflow-hidden border border-zinc-700 shrink-0 flex items-center justify-center",
                                                    if let Some((_, _, ref data_url)) = thumb_preview.read().as_ref() {
                                                        img {
                                                            src: "{data_url}",
                                                            alt: "Thumbnail Preview",
                                                            class: "w-full h-full object-contain",
                                                        }
                                                    } else {
                                                        span { class: "text-[11px] text-zinc-400", "Image" }
                                                    }
                                                }
                                                div { class: "flex-1 min-w-0",
                                                    p { class: "text-xs font-medium text-zinc-200 truncate select-text",
                                                        "{Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or(path)}"
                                                    }
                                                    p { class: "text-[11px] text-zinc-500 mt-0.5 flex items-center gap-2",
                                                        if let Some((w, h, _)) = thumb_preview.read().as_ref() {
                                                            span { class: "tabular-nums text-[11px] text-zinc-500",
                                                                "{w} × {h}"
                                                            }
                                                        }
                                                        span { class: "truncate text-zinc-500 text-[11px]",
                                                            if path.to_lowercase().ends_with(".png") { "PNG format" }
                                                            else if path.to_lowercase().ends_with(".webp") { "WebP format" }
                                                            else { "JPEG format" }
                                                        }
                                                    }
                                                }
                                                button {
                                                    r#type: "button",
                                                    onclick: {
                                                        let mut s = settings.clone();
                                                        move |_| {
                                                            s.thumbnail_image_path = None;
                                                            thumb_preview.set(None);
                                                            on_change_settings.call(s.clone());
                                                        }
                                                    },
                                                    class: "p-1.5 text-rose-400 hover:text-rose-300 hover:bg-rose-500/10 rounded transition cursor-pointer shrink-0",
                                                    svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                        polyline { points: "3 6 5 6 21 6" }
                                                        path { d: "M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" }
                                                    }
                                                }
                                            }
                                        }
                                    } else {
                                        div {
                                            onclick: {
                                                let s = settings.clone();
                                                move |_| {
                                                    let mut s = s.clone();
                                                    spawn(async move {
                                                        if let Some(file) = rfd::AsyncFileDialog::new()
                                                            .add_filter("Images", &["jpg", "jpeg", "png", "webp"])
                                                            .pick_file()
                                                            .await
                                                        {
                                                            let path = file.path().to_string_lossy().to_string();
                                                            s.embed_thumbnail = true;
                                                            s.thumbnail_image_path = Some(path);
                                                            on_change_settings.call(s);
                                                        }
                                                    });
                                                }
                                            },
                                            class: "p-4 border-2 border-dashed rounded-lg text-center cursor-pointer transition border-zinc-700 hover:border-zinc-500 bg-zinc-900/40 text-zinc-400 hover:text-zinc-300",
                                            svg { class: "w-5 h-5 mx-auto mb-1.5 text-zinc-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                path { d: "M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" }
                                                polyline { points: "17 8 12 3 7 8" }
                                                line { x1: "12", y1: "3", x2: "12", y2: "15" }
                                            }
                                            p { class: "text-xs font-medium", "Click to browse or drop an image" }
                                            p { class: "text-[11px] text-zinc-500 mt-0.5", "Supports JPG, PNG, WebP" }
                                        }
                                    }

                                    if !matches!(out_ext.as_str(), "mp4" | "m4v" | "mkv") {
                                        p { class: "text-[11px] text-amber-400/90 flex items-center gap-1",
                                            svg { class: "w-3 h-3 shrink-0", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                circle { cx: "12", cy: "12", r: "10" }
                                                line { x1: "12", y1: "8", x2: "12", y2: "12" }
                                                line { x1: "12", y1: "16", x2: "12.01", y2: "16" }
                                            }
                                            span { ".{out_ext} files cannot store a thumbnail. Use MP4 or MKV." }
                                        }
                                    }

                                }
                            }
                        }

                        div { class: "border-t border-zinc-800" }

                        div {
                            label { class: "block text-[12px] font-semibold text-zinc-100 mb-2", "Output Filename" }
                            input {
                                r#type: "text",
                                value: "{display_output_filename}",
                                oninput: {
                                    let mut s = settings.clone();
                                    move |e: Event<FormData>| {
                                        s.output_filename_pattern = e.value();
                                        on_change_settings.call(s.clone());
                                    }
                                },
                                placeholder: "{default_output_filename}",
                                title: "Choose the name for the exported video.",
                                class: "w-full bg-zinc-900 border border-zinc-800 hover:border-zinc-700 rounded-md px-2.5 py-1.5 text-zinc-200 text-[12px] focus:outline-none focus:border-teal-500 transition-colors",
                            }
                            div { class: "flex items-center justify-between mt-1 text-[11px]",
                                p { class: "text-zinc-500",
                                    if use_clip_name_preview {
                                        "Uses each clip's name from the Cut List."
                                    } else {
                                        "Leave empty to use the default name."
                                    }
                                }
                                if (is_separate_mode && effective_segment_count > 1) || current_multi_cut == "chapters" || (current_multi_cut == "merge" && effective_segment_count > 1) {
                                    if is_separate_mode && effective_segment_count > 1 {
                                        span { class: "text-zinc-500 shrink-0", "+{effective_segment_count - 1} clips" }
                                    } else if current_multi_cut == "chapters" {
                                        span { class: "text-zinc-500 shrink-0", "{effective_segment_count} chapters" }
                                    } else if current_multi_cut == "merge" && effective_segment_count > 1 {
                                        span { class: "text-zinc-500 shrink-0", "merged" }
                                    }
                                }
                            }
                        }

                        div { class: "border-t border-zinc-800" }

                        div { class: "space-y-2.5",
                            label { class: "block text-[12px] font-semibold text-zinc-100", "Output Folder" }

                            div {
                                div { class: "flex justify-between gap-4 items-center",
                                    div {
                                        p { class: "text-[12px] text-zinc-300", "Save next to the original video" }
                                        p { class: "text-[11px] text-zinc-500 mt-0.5",
                                            if settings.save_in_source_dir && !source_dir.is_empty() {
                                                "{source_dir}"
                                            } else {
                                                "Otherwise, the folder below is used."
                                            }
                                        }
                                    }
                                    label { class: "relative inline-flex items-center cursor-pointer shrink-0",
                                        input {
                                            r#type: "checkbox",
                                            checked: settings.save_in_source_dir,
                                            onchange: {
                                                let mut s = settings.clone();
                                                let sdir = source_dir.clone();
                                                let ddir = default_export_dir.clone();
                                                move |e: Event<FormData>| {
                                                    let is_checked = e.value() == "true";
                                                    s.save_in_source_dir = is_checked;
                                                    if is_checked && !sdir.is_empty() {
                                                        s.output_dir = sdir.clone();
                                                    } else if !is_checked && (s.output_dir == sdir || s.output_dir.is_empty()) && !ddir.is_empty() {
                                                        s.output_dir = ddir.clone();
                                                    }
                                                    on_change_settings.call(s.clone());
                                                }
                                            },
                                            class: "sr-only peer",
                                        }
                                        div { class: "w-9 h-5 bg-zinc-700 peer-focus:outline-hidden rounded-full peer peer-checked:after:translate-x-full peer-checked:after:border-white after:content-[''] after:absolute after:top-[2px] after:left-[2px] after:bg-white after:border-zinc-300 after:border after:rounded-full after:h-4 after:w-4 after:transition-all peer-checked:bg-[#a4cb1a]" }
                                    }
                                }
                            }

                            div { class: "flex gap-2",
                                input {
                                    r#type: "text",
                                    value: "{output_folder_val}",
                                    disabled: settings.save_in_source_dir,
                                    oninput: {
                                        let mut s = settings.clone();
                                        move |e: Event<FormData>| {
                                            if !s.save_in_source_dir {
                                                s.output_dir = e.value();
                                                on_change_settings.call(s.clone());
                                            }
                                        }
                                    },
                                    placeholder: if settings.save_in_source_dir {
                                        "Original video location"
                                    } else if !default_export_dir.is_empty() {
                                        "{default_export_dir}"
                                    } else {
                                        "Original video location"
                                    },
                                    class: if settings.save_in_source_dir {
                                        "flex-1 border rounded-md px-2.5 py-1.5 text-[12px] truncate transition-colors bg-zinc-900/50 border-zinc-800 text-zinc-500 cursor-not-allowed select-all"
                                    } else {
                                        "flex-1 border rounded-md px-2.5 py-1.5 text-[12px] truncate transition-colors bg-zinc-900 border-zinc-800 hover:border-zinc-700 text-zinc-200 focus:outline-none focus:border-teal-500"
                                    },
                                }
                                button {
                                    r#type: "button",
                                    onclick: {
                                        let s = settings.clone();
                                        let ddir = if !settings.output_dir.is_empty() {
                                            settings.output_dir.clone()
                                        } else if !default_export_dir.is_empty() {
                                            default_export_dir.clone()
                                        } else {
                                            source_dir.clone()
                                        };
                                        move |_| {
                                            let mut s = s.clone();
                                            let ddir = ddir.clone();
                                            spawn(async move {
                                                let mut dialog = rfd::AsyncFileDialog::new();
                                                if !ddir.is_empty() && std::path::Path::new(&ddir).exists() {
                                                    dialog = dialog.set_directory(&ddir);
                                                }
                                                if let Some(folder) = dialog.pick_folder().await {
                                                    s.save_in_source_dir = false;
                                                    s.output_dir = folder.path().to_string_lossy().to_string();
                                                    on_change_settings.call(s);
                                                }
                                            });
                                        }
                                    },
                                    class: "px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 hover:text-zinc-100 rounded-md text-[12px] font-medium transition cursor-pointer flex items-center gap-1.5 shrink-0",
                                    span { "Browse" }
                                }
                            }
                        }

                        if let Some(ref job) = recent_job {
                            if job.status == "running" {
                                div { class: "p-3.5 bg-zinc-950/80 rounded-lg border border-zinc-800 space-y-2",
                                    div { class: "flex items-center justify-between text-xs",
                                        span { class: "text-zinc-300 font-semibold", "Processing…" }
                                        span { class: "tabular-nums font-bold text-teal-400", "{job.progress as u32}%" }
                                    }
                                    div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                                        div { class: "h-full rounded-full bg-teal-500 transition-all duration-300", style: "width: {job.progress}%;" }
                                    }
                                }
                            }
                        }
                    }
                }

                if webm_conflict {
                    div { class: "px-6 py-2 border-t border-zinc-800 text-[12px] text-amber-400",
                        "WebM supports only VP8/VP9/AV1 video and Opus/Vorbis audio. Change the container, video encoder or audio codec."
                    }
                }

                div { class: "px-6 py-4 border-t border-zinc-800 bg-[#141519] flex items-center justify-between gap-3",
                    if recent_job_failed {
                        div { class: "flex items-center gap-2 min-w-0",
                            span {
                                class: "hc-export-fail text-[12px] text-rose-400 truncate",
                                title: "{recent_job_error_short}",
                                "Export failed: {recent_job_error_short}"
                            }
                            button {
                                r#type: "button",
                                onclick: on_copy_error,
                                class: "shrink-0 px-2 py-1 text-[11px] font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                                if *copied_error.read() { "Copied" } else { "Copy details" }
                            }
                        }
                    } else {
                        span { class: "text-[12px] text-zinc-500", "{footer_summary}" }
                    }
                    div { class: "flex items-center gap-2",
                        button {
                            r#type: "button",
                            onclick: move |_| on_close.call(()),
                            class: "px-4 py-2 text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md text-[12px] font-medium transition cursor-pointer",
                            "Close"
                        }
                        button {
                            r#type: "button",
                            disabled: webm_conflict,
                            onclick: move |_| {
                                if webm_conflict { return; }
                                on_add_to_queue.call(());
                            },
                            class: "flex items-center gap-1.5 px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-[12px] font-medium transition active:scale-95 cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed",
                            span { "Add to queue" }
                        }
                        button {
                            r#type: "button",
                            disabled: is_exporting || webm_conflict,
                            onclick: move |_| {
                                if webm_conflict { return; }
                                on_start_export.call(());
                            },
                            class: "flex items-center gap-2 px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black font-semibold disabled:bg-zinc-800 disabled:text-zinc-600 disabled:border-zinc-700 disabled:opacity-40 disabled:cursor-not-allowed rounded-md text-xs transition active:scale-95 cursor-pointer",
                            if is_exporting {
                                svg { class: "w-4 h-4 animate-spin text-black", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    path { d: "M21 12a9 9 0 1 1-6.219-8.56" }
                                }
                                span { "Starting Export…" }
                            } else {
                                span { "Export" }
                            }
                        }
                    }
                }
            }
        }

        if *is_presets_open.read() {
            div {
                class: "fixed inset-0 z-[60] flex items-center justify-center bg-black/75 p-4 select-none",
                onclick: move |_| is_presets_open.set(false),
                div {
                    class: "bg-[#18191d] border border-zinc-700/80 rounded-lg max-w-md w-full shadow-2xl overflow-hidden flex flex-col max-h-[85vh]",
                    onclick: move |e| e.stop_propagation(),

                    div { class: "px-5 py-4 border-b border-zinc-800 flex items-center justify-between",
                        h2 { class: "text-sm font-semibold text-zinc-100", "Export Presets" }
                        button {
                            r#type: "button",
                            onclick: move |_| is_presets_open.set(false),
                            class: "text-zinc-400 hover:text-white p-1 rounded-lg hover:bg-zinc-800 transition cursor-pointer",
                            svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                line { x1: "18", y1: "6", x2: "6", y2: "18" }
                                line { x1: "6", y1: "6", x2: "18", y2: "18" }
                            }
                        }
                    }

                    div { class: "p-4 border-b border-zinc-800 bg-zinc-950/40",
                        label { class: "block text-xs font-semibold text-zinc-300 mb-1.5",
                            "Save current settings as a preset"
                        }
                        div { class: "flex gap-2",
                            input {
                                r#type: "text",
                                placeholder: "Preset name",
                                value: "{new_preset_name}",
                                oninput: move |e: Event<FormData>| new_preset_name.set(e.value()),
                                onkeydown: {
                                    let current_s = settings.clone();
                                    move |e: KeyboardEvent| {
                                        if e.key() == Key::Enter {
                                            let name = new_preset_name.read().trim().to_string();
                                            if !name.is_empty() {
                                                let mut list = presets.read().clone();
                                                let new_id = format!("preset-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis());
                                                list.push(Preset {
                                                    id: new_id,
                                                    name,
                                                    is_default: false,
                                                    settings: current_s.clone(),
                                                });
                                                crate::state::save_presets(&list);
                                                presets.set(list);
                                                new_preset_name.set(String::new());
                                            }
                                        }
                                    }
                                },
                                class: "flex-1 bg-zinc-950 border border-zinc-700 rounded-lg px-3 py-1.5 text-xs text-zinc-100 focus:outline-none focus:border-teal-500",
                            }
                            button {
                                r#type: "button",
                                disabled: new_preset_name.read().trim().is_empty(),
                                onclick: {
                                    let current_s = settings.clone();
                                    move |_| {
                                        let name = new_preset_name.read().trim().to_string();
                                        if !name.is_empty() {
                                            let mut list = presets.read().clone();
                                            let new_id = format!("preset-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis());
                                            list.push(Preset {
                                                id: new_id,
                                                name,
                                                is_default: false,
                                                settings: current_s.clone(),
                                            });
                                            crate::state::save_presets(&list);
                                            presets.set(list);
                                            new_preset_name.set(String::new());
                                        }
                                    }
                                },
                                class: "flex items-center gap-1 px-3 py-1.5 bg-[#e2ff22] hover:bg-[#a7cb12] text-black disabled:bg-zinc-800 disabled:text-zinc-600 disabled:border-zinc-700 disabled:opacity-40 rounded-lg text-xs font-bold transition cursor-pointer",
                                span { "Save" }
                            }
                        }
                    }

                    div { class: "flex-1 overflow-y-auto p-4 space-y-2",
                        if presets.read().is_empty() {
                            p { class: "text-xs text-zinc-400", "No presets saved." }
                        }
                        for preset in presets.read().iter() {
                            {
                                let p = preset.clone();
                                // Only the format and encoding: the video's own settings (color, crop,
                                // tracks, folder, name) stay as they are.
                                let p_settings = crate::components::quick_export::apply_preset_encoding(&settings, &p.settings);
                                let p_id_star = p.id.clone();
                                let p_id_del = p.id.clone();
                                let is_def = p.is_default;
                                let enc_text = if !p.settings.video_encoder.is_empty() {
                                    format!(" • {}", p.settings.video_encoder)
                                } else {
                                    String::new()
                                };
                                let mode_upper = match p.settings.mode.as_str() {
                                    "fast" => "Lossless",
                                    "smart" => "Smart",
                                    _ => "Full re-encode",
                                };
                                let container = if p.settings.output_container.is_empty() { "original" } else { &p.settings.output_container };

                                rsx! {
                                    div {
                                        key: "{p.id}",
                                        class: "p-3 bg-zinc-950/60 border border-zinc-800 hover:border-zinc-700 rounded-lg flex items-center justify-between group transition",
                                        div {
                                            class: "flex-1 cursor-pointer pr-2",
                                            onclick: {
                                                let s = p_settings.clone();
                                                move |_| {
                                                    on_change_settings.call(s.clone());
                                                    is_presets_open.set(false);
                                                }
                                            },
                                            div { class: "flex items-center gap-2",
                                                span { class: "text-xs font-medium text-zinc-200 group-hover:text-teal-400 transition",
                                                    "{p.name}"
                                                }
                                                if is_def {
                                                    span { class: "text-[11px] text-zinc-500",
                                                        "Default"
                                                    }
                                                }
                                            }
                                            div { class: "text-[12px] text-zinc-400 mt-0.5 tabular-nums",
                                                "{mode_upper} • {container}{enc_text}"
                                            }
                                        }
                                        div { class: "flex items-center gap-1 shrink-0",
                                            button {
                                                r#type: "button",
                                                onclick: move |_| {
                                                    let mut list = presets.read().clone();
                                                    for item in list.iter_mut() {
                                                        item.is_default = item.id == p_id_star;
                                                    }
                                                    crate::state::save_presets(&list);
                                                    presets.set(list);
                                                },
                                                title: if is_def { "Default Preset" } else { "Set as Default Preset" },
                                                class: if is_def {
                                                    "p-1.5 rounded transition text-amber-400 hover:text-amber-300 cursor-pointer"
                                                } else {
                                                    "p-1.5 rounded transition text-zinc-400 hover:text-amber-400 cursor-pointer"
                                                },
                                                svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: if is_def { "currentColor" } else { "none" }, stroke: "currentColor", stroke_width: "2",
                                                    polygon { points: "12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2" }
                                                }
                                            }
                                            button {
                                                r#type: "button",
                                                onclick: {
                                                    let s = p_settings.clone();
                                                    move |_| {
                                                        on_change_settings.call(s.clone());
                                                        is_presets_open.set(false);
                                                    }
                                                },
                                                title: "Apply Preset",
                                                class: "px-2.5 py-1 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded text-xs font-bold transition cursor-pointer",
                                                "Apply"
                                            }
                                            if presets.read().len() > 1 {
                                                button {
                                                    r#type: "button",
                                                    onclick: move |_| {
                                                        let mut list = presets.read().clone();
                                                        list.retain(|item| item.id != p_id_del);
                                                        crate::state::save_presets(&list);
                                                        presets.set(list);
                                                    },
                                                    title: "Delete Preset",
                                                    class: "p-1.5 text-rose-400 hover:text-rose-300 rounded transition cursor-pointer",
                                                    svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                        polyline { points: "3 6 5 6 21 6" }
                                                        path { d: "M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sanitize_filename() {
        assert_eq!(sanitize_filename("valid_name"), "valid_name");
        assert_eq!(sanitize_filename("illegal:chars*test?"), "illegal_chars_test");
        assert_eq!(sanitize_filename("trailing_dots...   "), "trailing_dots");
        assert_eq!(sanitize_filename("CON"), "CON_file");
        assert_eq!(sanitize_filename("aux"), "aux_file");
        assert_eq!(sanitize_filename(""), "unnamed");
        assert_eq!(sanitize_filename("multiple___underscores"), "multiple_underscores");
    }

    #[test]
    fn test_resolve_filename_pattern() {
        // Default pattern
        assert_eq!(
            resolve_filename_pattern("{name}_cut", "C:/Videos/my_clip.mp4", 0, 1),
            "my_clip"
        );
        // Default pattern with the cut range
        assert_eq!(
            resolve_output_name(DEFAULT_OUTPUT_NAME, "C:/Videos/my_clip.mp4", 0, 1, Some((70.0, 150.5))),
            "my_clip 00-01-10 - 00-02-30"
        );
        // Empty or _cut legacy pattern
        assert_eq!(
            resolve_filename_pattern("", "my_clip.mp4", 0, 1),
            "my_clip"
        );
        assert_eq!(
            resolve_filename_pattern("_cut", "my_clip.mp4", 0, 1),
            "my_clip"
        );
        // Custom name without {name}
        assert_eq!(
            resolve_filename_pattern("awesome_video", "my_clip.mp4", 0, 1),
            "awesome_video"
        );
        // Custom name with accidentally typed extension
        assert_eq!(
            resolve_filename_pattern("awesome_video.mp4", "my_clip.mp4", 0, 1),
            "awesome_video"
        );
        // Multi-segment export without {seq}
        assert_eq!(
            resolve_filename_pattern("custom_cut", "my_clip.mp4", 0, 3),
            "custom_cut_01"
        );
        assert_eq!(
            resolve_filename_pattern("custom_cut", "my_clip.mp4", 1, 3),
            "custom_cut_02"
        );
        assert_eq!(
            resolve_filename_pattern("custom_cut", "my_clip.mp4", 2, 3),
            "custom_cut_03"
        );
        // Multi-segment export with explicit {seq}
        assert_eq!(
            resolve_filename_pattern("part_{seq}", "my_clip.mp4", 0, 3),
            "part_01"
        );
        assert_eq!(
            resolve_filename_pattern("part_{seq}", "my_clip.mp4", 2, 3),
            "part_03"
        );
    }
}

/// What went wrong, for the user: the clear message if there is one, else the best line of the log.
pub fn readable_export_error(log: &str, output_file: &str) -> String {
    let container = std::path::Path::new(output_file).extension().and_then(|e| e.to_str()).unwrap_or("");
    crate::tools::video::explain_export_error(log, container).unwrap_or_else(|| short_export_error(log))
}

/// One readable line from an FFmpeg error log: the first line that says what went wrong.
fn short_export_error(log: &str) -> String {
    const KEYS: [&str; 11] = [
        "error", "invalid", "cannot", "can't", "failed", "not found", "no such", "unable",
        "permission denied", "not supported", "unknown",
    ];
    let lines: Vec<&str> = log.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    let pick = lines
        .iter()
        .find(|l| {
            let low = l.to_lowercase();
            KEYS.iter().any(|k| low.contains(k))
                && !low.starts_with("input #")
                && !low.starts_with("stream #")
                && !low.starts_with("metadata")
        })
        .or(lines.last());
    let line = pick.map(|l| l.to_string()).unwrap_or_else(|| "Unknown error.".to_string());
    if line.chars().count() > 160 {
        format!("{}…", line.chars().take(157).collect::<String>())
    } else {
        line
    }
}
