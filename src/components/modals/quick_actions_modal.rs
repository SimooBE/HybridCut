use dioxus::prelude::*;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::components::modals::settings_modal::general_tab::{Choice, Toggle};
use crate::media::cutter::{cancel_active_cut, execute_cut_job, get_ffmpeg_path};
use crate::state::{load_presets, ExportSettings, Segment, VideoMetadata, CLIP_PALETTE};
use crate::tools::modal::{options, Row};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QuickActionState {
    Config,
    Running,
    Finished,
    Error,
}

fn build_black_freeze_segments(
    mut glitches: Vec<(String, f64, f64)>,
    dur: f64,
    mode: &str,
) -> Vec<Segment> {
    if glitches.is_empty() {
        return vec![Segment {
            id: "seg-1".to_string(),
            name: "Clean Clip 1".to_string(),
            start: 0.0,
            end: dur,
            color: CLIP_PALETTE[0].to_string(),
            loop_start: None,
            loop_end: None,
            audio_muted: false,
        }];
    }

    glitches.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

    if mode == "defect" {
        // A black part does not move either, so it is also found as frozen: keep it once.
        let black: Vec<(f64, f64)> = glitches.iter().filter(|g| g.0 == "black").map(|g| (g.1, g.2)).collect();
        glitches.retain(|g| g.0 == "black" || !black.iter().any(|b| b.0 <= g.1 + 0.1 && b.1 >= g.2 - 0.1));
        return glitches
            .into_iter()
            .enumerate()
            .map(|(i, (g_type, start, end))| Segment {
                id: format!("seg-defect-{}", i + 1),
                name: format!(
                    "{} {}",
                    if g_type == "black" {
                        "Black Gap"
                    } else {
                        "Freeze Frame"
                    },
                    i + 1
                ),
                start: (start * 1000.0).round() / 1000.0,
                end: (end * 1000.0).round() / 1000.0,
                color: CLIP_PALETTE[i % CLIP_PALETTE.len()].to_string(),
                loop_start: None,
                loop_end: None,
                audio_muted: false,
            })
            .collect();
    }

    let mut merged_defects: Vec<(f64, f64)> = Vec::new();
    for (_t, s, e) in glitches {
        if let Some(last) = merged_defects.last_mut() {
            if s <= last.1 + 0.05 {
                last.1 = last.1.max(e);
                continue;
            }
        }
        merged_defects.push((s, e));
    }

    let mut clean_segs = Vec::new();
    let mut cursor = 0.0f64;
    for (ds, de) in merged_defects {
        if ds > cursor + 0.08 {
            let idx = clean_segs.len();
            clean_segs.push(Segment {
                id: format!("seg-clean-{}", idx + 1),
                name: format!("Clean Clip {}", idx + 1),
                start: (cursor * 1000.0).round() / 1000.0,
                end: (ds * 1000.0).round() / 1000.0,
                color: CLIP_PALETTE[idx % CLIP_PALETTE.len()].to_string(),
                loop_start: None,
                loop_end: None,
                audio_muted: false,
            });
        }
        cursor = cursor.max(de);
    }

    if cursor < dur - 0.08 {
        let idx = clean_segs.len();
        clean_segs.push(Segment {
            id: format!("seg-clean-{}", idx + 1),
            name: format!("Clean Clip {}", idx + 1),
            start: (cursor * 1000.0).round() / 1000.0,
            end: (dur * 1000.0).round() / 1000.0,
            color: CLIP_PALETTE[idx % CLIP_PALETTE.len()].to_string(),
            loop_start: None,
            loop_end: None,
            audio_muted: false,
        });
    }

    if clean_segs.is_empty() {
        clean_segs.push(Segment {
            id: "seg-1".to_string(),
            name: "Clean Clip 1".to_string(),
            start: 0.0,
            end: dur,
            color: CLIP_PALETTE[0].to_string(),
            loop_start: None,
            loop_end: None,
            audio_muted: false,
        });
    }

    clean_segs
}

/// Slider with its value next to it.
#[component]
fn Slider(value: f64, min: f64, max: f64, step: f64, text: String, on_change: EventHandler<f64>) -> Element {
    rsx! {
        input {
            r#type: "range",
            min: "{min}",
            max: "{max}",
            step: "{step}",
            class: "w-32 accent-teal-500 cursor-pointer",
            value: "{value}",
            oninput: move |e: Event<FormData>| {
                if let Ok(v) = e.value().parse::<f64>() {
                    on_change.call(v);
                }
            },
        }
        span { class: "w-16 text-right text-xs text-zinc-200 tabular-nums whitespace-nowrap", "{text}" }
    }
}

#[component]
pub fn QuickActionsModal(
    metadata: VideoMetadata,
    current_timeline_segments: Vec<Segment>,
    on_apply: EventHandler<(Vec<Segment>, i32)>,
    on_close: EventHandler<()>,
) -> Element {
    let mut current_state = use_signal(|| QuickActionState::Config);
    let presets = use_signal(load_presets);

    // How to cut: only one way at a time, because each one makes the list of clips.
    let mut cut_by = use_signal(|| "none".to_string()); // "none" | "scene" | "silence" | "black_freeze"
    let mut scene_threshold = use_signal(|| 0.30f64);
    let mut silence_noise_db = use_signal(|| -30.0f64);
    let mut glitch_action = use_signal(|| "clean".to_string()); // "clean" | "defect"
    let mut loudness_on = use_signal(|| false);
    let mut loudness_target = use_signal(|| -14.0f64);
    let mut stereo_repair = use_signal(|| "none".to_string()); // "none" | "left_to_both" | "right_to_both" | "downmix_mono"
    let mut sound_offset = use_signal(|| 0.0f64);
    let mut rotation = use_signal(|| 0i32);

    let mut selected_preset_id = use_signal(|| {
        let p_list = presets.read();
        p_list
            .iter()
            .find(|p| p.is_default)
            .map(|p| p.id.clone())
            .or_else(|| p_list.first().map(|p| p.id.clone()))
            .unwrap_or_else(|| "preset-fast".to_string())
    });

    let mut overall_progress = use_signal(|| 0.0f64);
    let mut phase_label = use_signal(|| "Analyzing video...".to_string());
    let mut created_output_files = use_signal(|| Vec::<String>::new());
    let mut produced_segments = use_signal(|| Vec::<Segment>::new());
    let mut applied_rotation_deg = use_signal(|| 0i32);
    let mut error_msg = use_signal(|| None::<String>);

    let cancel_flag = use_signal(|| Arc::new(AtomicBool::new(false)));
    let child_pid = use_signal(|| Arc::new(AtomicU32::new(0)));

    let cancel_execution = move || {
        cancel_flag.read().store(true, Ordering::Relaxed);
        let pid = child_pid.read().swap(0, Ordering::Relaxed);
        if pid != 0 {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let mut kill_cmd = std::process::Command::new("taskkill");
                kill_cmd.args(["/pid", &pid.to_string(), "/f", "/t"]);
                kill_cmd.creation_flags(0x08000000);
                let _ = kill_cmd.spawn();
            }
            #[cfg(not(windows))]
            {
                let _ = std::process::Command::new("kill")
                    .args(["-9", &pid.to_string()])
                    .spawn();
            }
        }
        cancel_active_cut();
        crate::media::taskbar::clear();
        let mut cur_state = current_state;
        let mut prog = overall_progress;
        cur_state.set(QuickActionState::Config);
        prog.set(0.0);
    };

    let handle_close_modal = move || {
        if *current_state.read() == QuickActionState::Running {
            cancel_execution();
        }
        on_close.call(());
    };

    let run_action = {
        let meta = metadata.clone();
        let timeline_segs = current_timeline_segments.clone();
        move |_| {
            let target_preset_id = selected_preset_id.read().clone();

            let all_presets = presets.read().clone();
            let preset_settings = all_presets
                .iter()
                .find(|p| p.id == target_preset_id)
                .map(|p| p.settings.clone())
                .unwrap_or_else(|| ExportSettings::default());

            let rotate_val = *rotation.read();
            let has_scene = *cut_by.read() == "scene";
            let scene_thresh = *scene_threshold.read();
            let has_silence = *cut_by.read() == "silence";
            let silence_noise = *silence_noise_db.read();
            let silence_dur = 0.50f64;
            let has_loudness = *loudness_on.read();
            let target_lufs = *loudness_target.read();
            let channel_repair_mode = Some(stereo_repair.read().clone()).filter(|m| m != "none");
            let sync_offset = *sound_offset.read();
            let has_black_freeze = *cut_by.read() == "black_freeze";
            let black_freeze_action = glitch_action.read().clone();

            applied_rotation_deg.set(rotate_val);
            cancel_flag.read().store(false, Ordering::Relaxed);
            child_pid.read().store(0, Ordering::Relaxed);

            current_state.set(QuickActionState::Running);
            overall_progress.set(0.0);
            error_msg.set(None);
            created_output_files.set(Vec::new());
            produced_segments.set(Vec::new());

            crate::media::taskbar::start_standalone("Quick Action");

            let flag = cancel_flag.read().clone();
            let pid_holder = child_pid.read().clone();
            let meta_clone = meta.clone();
            let timeline_segs_clone = timeline_segs.clone();

            let (prog_tx, mut prog_rx) = tokio::sync::mpsc::unbounded_channel::<f64>();
            let (phase_tx, mut phase_rx) = tokio::sync::mpsc::unbounded_channel::<String>();

            spawn(async move {
                while let Some(pct) = prog_rx.recv().await {
                    overall_progress.set(pct);
                    crate::media::taskbar::set_standalone_progress(pct / 100.0);
                }
            });
            spawn(async move {
                while let Some(phase) = phase_rx.recv().await {
                    phase_label.set(phase);
                }
            });

            spawn(async move {
                let mut segments_to_export: Vec<Segment> = Vec::new();

                // Phase 1: Detection
                if has_scene {
                    let _ = phase_tx.send("Analyzing frames for scenes...".to_string());

                    let ffmpeg = get_ffmpeg_path();
                    let mut cmd = Command::new(&ffmpeg);
                    #[cfg(windows)]
                    {
                        cmd.creation_flags(0x08000000);
                    }

                    let filter = format!(
                        "[0:v]split=2[scenescan][progressclock];[scenescan]select='gt(scene,{:.2})',metadata=print:file=-:direct=1,nullsink;[progressclock]fps=10,showinfo[progress]",
                        scene_thresh
                    );

                    let args = vec![
                        "-hide_banner".to_string(),
                        "-stats_period".to_string(),
                        "0.02".to_string(),
                        "-i".to_string(),
                        meta_clone.file_path.clone(),
                        "-filter_complex".to_string(),
                        filter,
                        "-map".to_string(),
                        "[progress]".to_string(),
                        "-f".to_string(),
                        "null".to_string(),
                        "-".to_string(),
                    ];

                    let tracked_id = crate::media::command_log::start_command(
                        &format!("Quick Action: Scene Detect ({:.2})", scene_thresh),
                        &ffmpeg.to_string_lossy(),
                        &args,
                        None,
                    );

                    cmd.args(&args);
                    cmd.stdout(Stdio::piped());
                    cmd.stderr(Stdio::piped());

                    match cmd.spawn() {
                        Ok(mut child) => {
                            if let Some(pid) = child.id() {
                                pid_holder.store(pid, Ordering::Relaxed);
                            }

                            let stdout = child.stdout.take().unwrap();
                            let stderr = child.stderr.take().unwrap();

                            let flag_out = flag.clone();
                            let (cut_tx, mut cut_rx) = tokio::sync::mpsc::unbounded_channel::<f64>();

                            tokio::spawn(async move {
                                let reader = BufReader::new(stdout);
                                let mut lines = reader.lines();
                                while let Ok(Some(line)) = lines.next_line().await {
                                    if flag_out.load(Ordering::Relaxed) {
                                        break;
                                    }
                                    if let Some(pos) = line.find("pts_time:") {
                                        let rest = &line[pos + 9..];
                                        let num_str: String = rest
                                            .chars()
                                            .take_while(|c| c.is_ascii_digit() || *c == '.')
                                            .collect();
                                        if let Ok(sec) = num_str.parse::<f64>() {
                                            if sec > 0.0 {
                                                let _ = cut_tx.send(sec);
                                            }
                                        }
                                    }
                                }
                            });

                            let flag_err = flag.clone();
                            let dur = meta_clone.duration;
                            let (detect_prog_tx, mut detect_prog_rx) =
                                tokio::sync::mpsc::unbounded_channel::<f64>();

                            tokio::spawn(async move {
                                let reader = BufReader::new(stderr);
                                let mut lines = reader.lines();
                                while let Ok(Some(line)) = lines.next_line().await {
                                    if flag_err.load(Ordering::Relaxed) {
                                        break;
                                    }
                                    if let Some(pos) = line.find("showinfo") {
                                        if let Some(p) = line[pos..].find("pts_time:") {
                                            let rest = &line[pos + p + 9..];
                                            let num_str: String = rest
                                                .chars()
                                                .take_while(|c| c.is_ascii_digit() || *c == '.')
                                                .collect();
                                            if let Ok(sec) = num_str.parse::<f64>() {
                                                let pct = if dur > 0.0 {
                                                    (sec / dur * 100.0).clamp(0.0, 99.0)
                                                } else {
                                                    0.0
                                                };
                                                let _ = detect_prog_tx.send(pct);
                                            }
                                        }
                                    } else if let Some(pos) = line.find("time=") {
                                        let rest = &line[pos + 5..];
                                        let t_str: String =
                                            rest.chars().take_while(|c| !c.is_whitespace()).collect();
                                        let parts: Vec<&str> = t_str.split(':').collect();
                                        if parts.len() == 3 {
                                            if let (Ok(h), Ok(m), Ok(s)) = (
                                                parts[0].parse::<f64>(),
                                                parts[1].parse::<f64>(),
                                                parts[2].parse::<f64>(),
                                            ) {
                                                let cur_sec = h * 3600.0 + m * 60.0 + s;
                                                let pct = if dur > 0.0 {
                                                    (cur_sec / dur * 100.0).clamp(0.0, 99.0)
                                                } else {
                                                    0.0
                                                };
                                                let _ = detect_prog_tx.send(pct);
                                            }
                                        }
                                    }
                                }
                            });

                            let mut cut_pts = Vec::<f64>::new();
                            loop {
                                tokio::select! {
                                    maybe_cut = cut_rx.recv() => {
                                        if let Some(sec) = maybe_cut {
                                            let last = cut_pts.last().copied().unwrap_or(-1.0);
                                            if sec > last {
                                                cut_pts.push(sec);
                                            }
                                        }
                                    }
                                    maybe_pct = detect_prog_rx.recv() => {
                                        if let Some(pct) = maybe_pct {
                                            let _ = prog_tx.send(pct * 0.5);
                                        }
                                    }
                                    res = child.wait() => {
                                        pid_holder.store(0, Ordering::Relaxed);
                                        if flag.load(Ordering::Relaxed) {
                                            return;
                                        }
                                        let ok = res.map(|st| st.success()).unwrap_or(false);
                                        if !ok {
                                            let err = "Scene detection failed.".to_string();
                                            crate::media::command_log::fail_command(&tracked_id, &err, None);
                                            error_msg.set(Some(err));
                                            current_state.set(QuickActionState::Error);
                                            return;
                                        }
                                        let scenes = crate::tools::detection::scene::build_scenes_from_cuts(cut_pts, dur);
                                        crate::media::command_log::complete_command(
                                            &tracked_id,
                                            Some(format!("Detected {} scene(s)", scenes.len())),
                                        );

                                        if scenes.is_empty() {
                                            segments_to_export.push(Segment {
                                                id: "seg-1".to_string(),
                                                name: "Scene 1".to_string(),
                                                start: 0.0,
                                                end: dur,
                                                color: CLIP_PALETTE[0].to_string(),
                                                loop_start: None,
                                                loop_end: None,
                                                audio_muted: false,
                                            });
                                        } else {
                                            for (i, sc) in scenes.iter().enumerate() {
                                                segments_to_export.push(Segment {
                                                    id: format!("seg-{}", i + 1),
                                                    name: format!("Scene {}", sc.scene_num),
                                                    start: sc.start,
                                                    end: sc.end,
                                                    color: CLIP_PALETTE[i % CLIP_PALETTE.len()].to_string(),
                                                    loop_start: None,
                                                    loop_end: None,
                                                    audio_muted: false,
                                                });
                                            }
                                        }
                                        break;
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            let err = format!("Failed to spawn FFmpeg: {}", e);
                            crate::media::command_log::fail_command(&tracked_id, &err, None);
                            error_msg.set(Some(err));
                            current_state.set(QuickActionState::Error);
                            return;
                        }
                    }
                } else if has_silence {
                    let _ = phase_tx.send("Scanning audio track...".to_string());

                    let ffmpeg = get_ffmpeg_path();
                    let mut cmd = Command::new(&ffmpeg);
                    #[cfg(windows)]
                    {
                        cmd.creation_flags(0x08000000);
                    }

                    let args = vec![
                        "-hide_banner".to_string(),
                        "-stats_period".to_string(),
                        "0.02".to_string(),
                        "-vn".to_string(),
                        "-i".to_string(),
                        meta_clone.file_path.clone(),
                        "-af".to_string(),
                        format!("silencedetect=noise={:.1}dB:d={:.2}", silence_noise, silence_dur),
                        "-f".to_string(),
                        "null".to_string(),
                        "-".to_string(),
                    ];

                    let tracked_id = crate::media::command_log::start_command(
                        "Quick Action: Silence Detect",
                        &ffmpeg.to_string_lossy(),
                        &args,
                        None,
                    );

                    cmd.args(&args);
                    cmd.stderr(Stdio::piped());

                    match cmd.spawn() {
                        Ok(mut child) => {
                            if let Some(pid) = child.id() {
                                pid_holder.store(pid, Ordering::Relaxed);
                            }

                            let stderr = child.stderr.take().unwrap();
                            let reader = BufReader::new(stderr);
                            let mut lines = reader.lines();

                            let mut sil_list: Vec<(f64, f64)> = Vec::new();
                            let mut cur_sil_start: Option<f64> = None;
                            let dur = meta_clone.duration;

                            while let Ok(Some(line)) = lines.next_line().await {
                                if flag.load(Ordering::Relaxed) {
                                    let _ = child.kill().await;
                                    return;
                                }
                                let trimmed = line.trim();
                                if let Some(pos) = trimmed.find("silence_start:") {
                                    let rest = trimmed[pos + 14..].trim_start();
                                    let s_str: String = rest
                                        .chars()
                                        .take_while(|c| c.is_ascii_digit() || *c == '.')
                                        .collect();
                                    if let Ok(sec) = s_str.parse::<f64>() {
                                        cur_sil_start = Some(sec);
                                    }
                                } else if let Some(pos) = trimmed.find("silence_end:") {
                                    let rest = trimmed[pos + 12..].trim_start();
                                    let s_str: String = rest
                                        .chars()
                                        .take_while(|c| c.is_ascii_digit() || *c == '.')
                                        .collect();
                                    if let Ok(end_sec) = s_str.parse::<f64>() {
                                        let start_sec = cur_sil_start.unwrap_or(0.0);
                                        if end_sec > start_sec {
                                            sil_list.push((start_sec, end_sec));
                                        }
                                        cur_sil_start = None;
                                    }
                                } else if let Some(pos) = trimmed.find("time=") {
                                    let rest = &trimmed[pos + 5..];
                                    let t_str: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
                                    let parts: Vec<&str> = t_str.split(':').collect();
                                    if parts.len() == 3 {
                                        if let (Ok(h), Ok(m), Ok(s)) = (
                                            parts[0].parse::<f64>(),
                                            parts[1].parse::<f64>(),
                                            parts[2].parse::<f64>(),
                                        ) {
                                            let cur_sec = h * 3600.0 + m * 60.0 + s;
                                            let pct = if dur > 0.0 { (cur_sec / dur * 100.0).clamp(0.0, 99.0) } else { 0.0 };
                                            let _ = prog_tx.send(pct * 0.5);
                                        }
                                    }
                                }
                            }

                            let _ = child.wait().await;
                            pid_holder.store(0, Ordering::Relaxed);
                            if flag.load(Ordering::Relaxed) {
                                return;
                            }

                            sil_list.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                            let mut prev_end = 0.0f64;
                            let mut idx = 1;
                            for (s_start, s_end) in sil_list {
                                if s_start > prev_end + 0.1 {
                                    segments_to_export.push(Segment {
                                        id: format!("seg-{}", idx),
                                        name: format!("Speech {}", idx),
                                        start: prev_end,
                                        end: s_start,
                                        color: CLIP_PALETTE[idx % CLIP_PALETTE.len()].to_string(),
                                        loop_start: None,
                                        loop_end: None,
                                        audio_muted: false,
                                    });
                                    idx += 1;
                                }
                                prev_end = prev_end.max(s_end);
                            }
                            if prev_end < dur - 0.1 {
                                segments_to_export.push(Segment {
                                    id: format!("seg-{}", idx),
                                    name: format!("Speech {}", idx),
                                    start: prev_end,
                                    end: dur,
                                    color: CLIP_PALETTE[idx % CLIP_PALETTE.len()].to_string(),
                                    loop_start: None,
                                    loop_end: None,
                                    audio_muted: false,
                                });
                            }

                            if segments_to_export.is_empty() {
                                segments_to_export.push(Segment {
                                    id: "seg-1".to_string(),
                                    name: "Speech 1".to_string(),
                                    start: 0.0,
                                    end: dur,
                                    color: CLIP_PALETTE[0].to_string(),
                                    loop_start: None,
                                    loop_end: None,
                                    audio_muted: false,
                                });
                            }

                            crate::media::command_log::complete_command(
                                &tracked_id,
                                Some(format!("Found {} speech segment(s)", segments_to_export.len())),
                            );
                        }
                        Err(e) => {
                            let err = format!("Failed to spawn FFmpeg: {}", e);
                            error_msg.set(Some(err));
                            current_state.set(QuickActionState::Error);
                            return;
                        }
                    }
                } else if has_black_freeze {
                    let _ = phase_tx.send("Scanning for black & freeze frames...".to_string());

                    let ffmpeg = get_ffmpeg_path();
                    let mut cmd = Command::new(&ffmpeg);
                    #[cfg(windows)]
                    {
                        cmd.creation_flags(0x08000000);
                    }

                    let args = vec![
                        "-hide_banner".to_string(),
                        "-stats_period".to_string(),
                        "0.01".to_string(),
                        "-i".to_string(),
                        meta_clone.file_path.clone(),
                        "-vf".to_string(),
                        "blackdetect=d=0.50:pix_th=0.10,freezedetect=n=-60dB:d=0.50".to_string(),
                        "-f".to_string(),
                        "null".to_string(),
                        "-".to_string(),
                    ];

                    let tracked_id = crate::media::command_log::start_command(
                        "Quick Action: Black & Freeze Detection",
                        &ffmpeg.to_string_lossy(),
                        &args,
                        None,
                    );

                    cmd.args(&args);
                    cmd.stderr(Stdio::piped());

                    match cmd.spawn() {
                        Ok(mut child) => {
                            if let Some(pid) = child.id() {
                                pid_holder.store(pid, Ordering::Relaxed);
                            }

                            let stderr = child.stderr.take().unwrap();
                            let reader = BufReader::new(stderr);
                            let mut lines = reader.lines();

                            let mut glitch_list: Vec<(String, f64, f64)> = Vec::new();
                            let mut black_start: Option<f64> = None;
                            let mut freeze_start: Option<f64> = None;
                            let dur = meta_clone.duration;

                            while let Ok(Some(line)) = lines.next_line().await {
                                if flag.load(Ordering::Relaxed) {
                                    let _ = child.kill().await;
                                    return;
                                }

                                if let Some(pos) = line.find("black_start:") {
                                    let rest = &line[pos + 12..].trim_start();
                                    let s: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                                    if let Ok(v) = s.parse::<f64>() { black_start = Some(v); }
                                }
                                if let Some(pos) = line.find("black_end:") {
                                    let rest = &line[pos + 10..].trim_start();
                                    let s: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                                    if let Ok(e) = s.parse::<f64>() {
                                        let start = black_start.unwrap_or(0.0);
                                        if e > start {
                                            glitch_list.push(("black".to_string(), start, e));
                                        }
                                        black_start = None;
                                    }
                                }

                                if let Some(pos) = line.find("freeze_start:") {
                                    let rest = &line[pos + 13..].trim_start();
                                    let s: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                                    if let Ok(v) = s.parse::<f64>() { freeze_start = Some(v); }
                                }
                                if let Some(pos) = line.find("freeze_end:") {
                                    let rest = &line[pos + 11..].trim_start();
                                    let s: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                                    if let Ok(e) = s.parse::<f64>() {
                                        let start = freeze_start.unwrap_or(0.0);
                                        if e > start {
                                            glitch_list.push(("freeze".to_string(), start, e));
                                        }
                                        freeze_start = None;
                                    }
                                }

                                if let Some(pos) = line.find("time=") {
                                    let rest = &line[pos + 5..];
                                    let t_str: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
                                    let parts: Vec<&str> = t_str.split(':').collect();
                                    if parts.len() == 3 {
                                        if let (Ok(h), Ok(m), Ok(s)) = (
                                            parts[0].parse::<f64>(),
                                            parts[1].parse::<f64>(),
                                            parts[2].parse::<f64>(),
                                        ) {
                                            let cur_sec = h * 3600.0 + m * 60.0 + s;
                                            let pct = if dur > 0.0 { (cur_sec / dur * 100.0).clamp(0.0, 99.0) } else { 0.0 };
                                            let _ = prog_tx.send(pct * 0.5);
                                        }
                                    }
                                }
                            }

                            let _ = child.wait().await;
                            pid_holder.store(0, Ordering::Relaxed);
                            if flag.load(Ordering::Relaxed) {
                                return;
                            }

                            if glitch_list.is_empty() && black_freeze_action == "defect" {
                                crate::media::command_log::complete_command(&tracked_id, Some("Nothing found".to_string()));
                                crate::media::taskbar::clear();
                                error_msg.set(Some("No black or frozen parts were found, so there is nothing to save.".to_string()));
                                current_state.set(QuickActionState::Error);
                                return;
                            }

                            segments_to_export = build_black_freeze_segments(
                                glitch_list,
                                dur,
                                &black_freeze_action,
                            );

                            crate::media::command_log::complete_command(
                                &tracked_id,
                                Some(format!("Produced {} segment(s)", segments_to_export.len())),
                            );
                        }
                        Err(e) => {
                            let err = format!("Failed to spawn FFmpeg: {}", e);
                            error_msg.set(Some(err));
                            current_state.set(QuickActionState::Error);
                            return;
                        }
                    }
                } else {
                    let _ = phase_tx.send("Preparing video...".to_string());
                    let _ = prog_tx.send(50.0);
                    if timeline_segs_clone.is_empty() {
                        segments_to_export.push(Segment {
                            id: "seg-1".to_string(),
                            name: "Clip 1".to_string(),
                            start: 0.0,
                            end: meta_clone.duration,
                            color: CLIP_PALETTE[0].to_string(),
                            loop_start: None,
                            loop_end: None,
                            audio_muted: false,
                        });
                    } else {
                        segments_to_export = timeline_segs_clone;
                    }
                }

                if flag.load(Ordering::Relaxed) {
                    return;
                }

                produced_segments.set(segments_to_export.clone());
                let _ = prog_tx.send(50.0);

                // Phase 2: Exporting using Preset settings + pipeline transformations
                let _ = phase_tx.send("Processing video...".to_string());

                let mut settings = preset_settings.clone();
                if rotate_val != 0 {
                    settings.rotate_deg = rotate_val;
                }
                if has_loudness {
                    settings.normalize_audio = true;
                    settings.target_lufs = target_lufs;
                }
                if let Some(repair_mode) = channel_repair_mode {
                    settings.audio_channel_repair = Some(repair_mode);
                }
                if sync_offset.abs() > 0.5 {
                    settings.audio_sync_offset_ms = sync_offset;
                }

                if settings.normalize_audio
                    || settings.audio_channel_repair.is_some()
                    || settings.audio_sync_offset_ms.abs() > 0.5
                {
                    if settings.audio_action == "copy" {
                        settings.audio_action = "aac".to_string();
                        if settings.audio_bitrate.is_empty() {
                            settings.audio_bitrate = "192k".to_string();
                        }
                    }
                }

                if settings.output_dir.is_empty() {
                    let app_s = crate::state::load_settings();
                    if !app_s.default_export_dir.is_empty() {
                        settings.output_dir = app_s.default_export_dir;
                    }
                }

                let src_file = meta_clone.file_path.clone();
                let segs_for_cut = segments_to_export.clone();
                let meta_for_cut = meta_clone.clone();

                let prog_tx_export = prog_tx.clone();
                let export_handle = tokio::task::spawn_blocking(move || {
                    execute_cut_job(
                        &settings,
                        &src_file,
                        &segs_for_cut,
                        &meta_for_cut,
                        move |cut_pct| {
                            let overall = 50.0 + (cut_pct * 0.5);
                            let _ = prog_tx_export.send(overall);
                        },
                    )
                });

                match export_handle.await {
                    Ok(Ok(files)) => {
                        let _ = prog_tx.send(100.0);
                        created_output_files.set(files.clone());
                        crate::media::taskbar::complete();
                        crate::media::notification::notify_export_complete(
                            "Export Complete",
                            format!("Successfully exported {} file(s).", files.len()),
                            files.first().map(|s| s.as_str()),
                        );
                        current_state.set(QuickActionState::Finished);
                    }
                    Ok(Err(err)) => {
                        if flag.load(Ordering::Relaxed) || err.contains("cancelled") {
                            crate::media::taskbar::clear();
                            current_state.set(QuickActionState::Config);
                        } else {
                            crate::media::taskbar::set_error();
                            error_msg.set(Some(err));
                            current_state.set(QuickActionState::Error);
                        }
                    }
                    Err(join_err) => {
                        crate::media::taskbar::set_error();
                        error_msg.set(Some(format!("Export task error: {}", join_err)));
                        current_state.set(QuickActionState::Error);
                    }
                }
            });
        }
    };

    let p_pct = *overall_progress.read();
    let state = *current_state.read();

    let cut = cut_by.read().clone();
    let cut_hint = match cut.as_str() {
        "scene" => "A new clip at every scene change",
        "silence" => "Leaves out the silent parts",
        "black_freeze" => "Finds the black and frozen parts",
        _ => "Uses the clips you have now",
    };
    let nothing_chosen = cut == "none"
        && !*loudness_on.read()
        && *stereo_repair.read() == "none"
        && *sound_offset.read() == 0.0
        && *rotation.read() == 0;

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4 select-none",
            onclick: {
                let hc = handle_close_modal.clone();
                move |_| hc()
            },

            div {
                class: "bg-[#18191d] border border-zinc-700/80 rounded-xl w-full max-w-2xl max-h-[90vh] shadow-2xl overflow-hidden flex flex-col",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-5 py-3.5 border-b border-zinc-800 bg-[#15161a] flex items-center justify-between shrink-0",
                    div {
                        h3 { class: "text-sm font-semibold text-zinc-100", "Quick Actions" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Choose what to do, then export everything at once" }
                    }

                    if state != QuickActionState::Running {
                        button {
                            r#type: "button",
                            class: "text-zinc-400 hover:text-white p-1.5 rounded-md hover:bg-zinc-800 transition cursor-pointer",
                            onclick: {
                                let hc = handle_close_modal.clone();
                                move |_| hc()
                            },
                            svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                path { d: "M18 6 6 18" }
                                path { d: "m6 6 12 12" }
                            }
                        }
                    }
                }

                if state == QuickActionState::Config {
                    div { class: "p-5 overflow-y-auto",
                        div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                            Row { label: "Cut", hint: "{cut_hint}",
                                Choice {
                                    options: options(&[("none", "Off"), ("scene", "Scenes"), ("silence", "Silence"), ("black_freeze", "Black & Freeze")]),
                                    value: cut.clone(),
                                    on_change: move |v| cut_by.set(v),
                                }
                            }
                            if cut == "scene" {
                                Row { label: "Sensitivity", hint: "A lower number finds more scenes",
                                    Slider {
                                        value: *scene_threshold.read(),
                                        min: 0.10,
                                        max: 0.80,
                                        step: 0.05,
                                        text: "{scene_threshold.read():.2}",
                                        on_change: move |v| scene_threshold.set(v),
                                    }
                                }
                            } else if cut == "silence" {
                                Row { label: "Silent below", hint: "For at least half a second",
                                    Slider {
                                        value: *silence_noise_db.read(),
                                        min: -50.0,
                                        max: -15.0,
                                        step: 1.0,
                                        text: "{silence_noise_db.read():.0} dB",
                                        on_change: move |v| silence_noise_db.set(v),
                                    }
                                }
                            } else if cut == "black_freeze" {
                                Row { label: "Save",
                                    Choice {
                                        options: options(&[("clean", "Everything else"), ("defect", "Only these parts")]),
                                        value: glitch_action.read().clone(),
                                        on_change: move |v| glitch_action.set(v),
                                    }
                                }
                            }
                            Row { label: "Normalize loudness", hint: "Makes the sound equally loud",
                                if *loudness_on.read() {
                                    Slider {
                                        value: *loudness_target.read(),
                                        min: -30.0,
                                        max: -9.0,
                                        step: 1.0,
                                        text: "{loudness_target.read():.0} LUFS",
                                        on_change: move |v| loudness_target.set(v),
                                    }
                                }
                                div { class: "ml-1",
                                    Toggle { on: *loudness_on.read(), on_change: move |v| loudness_on.set(v) }
                                }
                            }
                            Row { label: "Repair stereo", hint: "When one side has no sound",
                                Choice {
                                    options: options(&[("none", "Off"), ("left_to_both", "Left to both"), ("right_to_both", "Right to both"), ("downmix_mono", "Mono")]),
                                    value: stereo_repair.read().clone(),
                                    on_change: move |v| stereo_repair.set(v),
                                }
                            }
                            Row {
                                label: "Move the sound",
                                hint: match *sound_offset.read() {
                                    v if v > 0.0 => "The sound starts later",
                                    v if v < 0.0 => "The sound starts earlier",
                                    _ => "When it doesn't match the picture",
                                },
                                Slider {
                                    value: *sound_offset.read(),
                                    min: -1000.0,
                                    max: 1000.0,
                                    step: 25.0,
                                    text: if *sound_offset.read() == 0.0 { "0 ms".to_string() } else { format!("{:+.0} ms", *sound_offset.read()) },
                                    on_change: move |v| sound_offset.set(v),
                                }
                            }
                            Row { label: "Rotate",
                                Choice {
                                    options: options(&[("0", "Off"), ("270", "90\u{b0} left"), ("90", "90\u{b0} right"), ("180", "180\u{b0}")]),
                                    value: rotation.read().to_string(),
                                    on_change: move |v: String| rotation.set(v.parse().unwrap_or(0)),
                                }
                            }
                            Row { label: "Export preset",
                                select {
                                    class: "bg-zinc-900 border border-zinc-700 rounded-md px-3 py-1.5 text-zinc-200 text-xs focus:outline-none focus:border-teal-500 cursor-pointer",
                                    style: "width: 240px;",
                                    value: "{selected_preset_id}",
                                    onchange: move |e: Event<FormData>| selected_preset_id.set(e.value()),
                                    for p in presets.read().iter() {
                                        option {
                                            key: "{p.id}",
                                            value: "{p.id}",
                                            selected: *selected_preset_id.read() == p.id,
                                            "{p.name}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                } else {
                    div { class: "p-6 text-xs text-zinc-300",
                        match state {
                        QuickActionState::Running => rsx! {
                            div { class: "space-y-2.5 py-1",
                                div { class: "flex items-center justify-between text-xs",
                                    div { class: "flex items-center gap-2 font-medium text-zinc-200 truncate",
                                        svg {
                                            class: "w-3.5 h-3.5 animate-spin shrink-0",
                                            view_box: "0 0 24 24",
                                            fill: "none",
                                            stroke: "currentColor",
                                            stroke_width: "2",
                                            stroke_linecap: "round",
                                            stroke_linejoin: "round",
                                            path { d: "M21 12a9 9 0 1 1-6.219-8.56" }
                                        }
                                        span { class: "truncate", "{phase_label}" }
                                    }
                                    span { class: "tabular-nums font-semibold text-xs text-teal-400",
                                        "{p_pct.round() as u32}%"
                                    }
                                }
                                div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                                    div {
                                        class: "h-full rounded-full bg-teal-500 transition-all duration-300",
                                        style: "width: {p_pct.clamp(0.0, 100.0):.1}%;",
                                    }
                                }
                            }
                        },

                        QuickActionState::Finished => rsx! {
                            div { class: "space-y-3 py-1",
                                div { class: "space-y-2.5",
                                    div { class: "flex items-center justify-between text-xs",
                                        div { class: "flex items-center gap-2 font-medium text-zinc-200 truncate",
                                            svg { class: "w-4 h-4 shrink-0 text-emerald-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                                polyline { points: "20 6 9 17 4 12" }
                                            }
                                            span { class: "truncate",
                                                {
                                                    let n = created_output_files.read().len();
                                                    if n == 1 { "Saved 1 file".to_string() } else { format!("Saved {} files", n) }
                                                }
                                            }
                                        }
                                        span { class: "tabular-nums font-semibold text-xs text-emerald-400", "100%" }
                                    }
                                    div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                                        div {
                                            class: "h-full rounded-full bg-teal-500 transition-all duration-300",
                                            style: "width: 100%;",
                                        }
                                    }
                                }
                            }
                        },

                        QuickActionState::Error => rsx! {
                            div { class: "p-3 bg-rose-500/10 border border-rose-500/25 rounded-md flex gap-2.5 text-xs text-rose-200",
                                svg { class: "w-4 h-4 text-rose-300 shrink-0 mt-0.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    circle { cx: "12", cy: "12", r: "10" }
                                    line { x1: "12", y1: "8", x2: "12", y2: "12" }
                                    line { x1: "12", y1: "16", x2: "12.01", y2: "16" }
                                }
                                span { class: "break-all",
                                    "{error_msg.read().clone().unwrap_or_else(|| \"Operation failed\".to_string())}"
                                }
                            }
                        },
                            QuickActionState::Config => rsx! {},
                        }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 flex items-center justify-between gap-3 shrink-0 bg-[#15161a]",
                    match state {
                        QuickActionState::Config => rsx! {
                            p { class: "text-xs text-zinc-400 min-w-0", if nothing_chosen { "Choose at least one action" } }
                            div { class: "flex items-center gap-2 shrink-0",
                                button {
                                    r#type: "button",
                                    class: "px-4 py-2 text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md text-xs font-medium transition cursor-pointer",
                                    onclick: {
                                        let hc = handle_close_modal.clone();
                                        move |_| hc()
                                    },
                                    "Cancel"
                                }
                                button {
                                    r#type: "button",
                                    disabled: nothing_chosen,
                                    class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black font-semibold rounded-md text-xs transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed",
                                    onclick: run_action,
                                    "Start"
                                }
                            }
                        },

                        QuickActionState::Running => rsx! {
                            div {}
                            button {
                                r#type: "button",
                                class: "px-4 py-2 rounded-md text-xs font-medium text-rose-300 hover:bg-rose-500/15 transition cursor-pointer",
                                onclick: move |_| cancel_execution(),
                                "Cancel"
                            }
                        },

                        QuickActionState::Finished => rsx! {
                            div { class: "flex items-center gap-2",
                                if let Some(first_path) = created_output_files.read().first().cloned() {
                                    button {
                                        r#type: "button",
                                        class: "px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer",
                                        onclick: move |_| crate::state::show_item_in_folder(&first_path),
                                        "Open Folder"
                                    }
                                }
                                if !produced_segments.read().is_empty() {
                                    button {
                                        r#type: "button",
                                        class: "px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer",
                                        onclick: {
                                            let segs = produced_segments.read().clone();
                                            let rot = *applied_rotation_deg.read();
                                            let on_apply = on_apply.clone();
                                            let hc = handle_close_modal.clone();
                                            move |_| {
                                                on_apply.call((segs.clone(), rot));
                                                hc();
                                            }
                                        },
                                        "Apply to Timeline"
                                    }
                                }
                            }
                            button {
                                r#type: "button",
                                class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black font-semibold rounded-md text-xs transition cursor-pointer",
                                onclick: {
                                    let hc = handle_close_modal.clone();
                                    move |_| hc()
                                },
                                "Done"
                            }
                        },

                        QuickActionState::Error => rsx! {
                            button {
                                r#type: "button",
                                class: "px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer",
                                onclick: move |_| current_state.set(QuickActionState::Config),
                                "Back"
                            }
                            button {
                                r#type: "button",
                                class: "px-4 py-2 text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md text-xs font-medium transition cursor-pointer",
                                onclick: {
                                    let hc = handle_close_modal.clone();
                                    move |_| hc()
                                },
                                "Close"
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
    fn test_black_part_is_saved_once() {
        let found = vec![
            ("freeze".to_string(), 0.0, 6.0),
            ("black".to_string(), 15.0, 17.0),
            ("freeze".to_string(), 15.03, 17.0),
        ];
        let parts = build_black_freeze_segments(found, 24.0, "defect");
        assert_eq!(parts.iter().map(|p| (p.start, p.end)).collect::<Vec<_>>(), [(0.0, 6.0), (15.0, 17.0)]);
        assert_eq!(parts[1].name, "Black Gap 2");
    }
}
