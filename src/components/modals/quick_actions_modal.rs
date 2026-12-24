use dioxus::prelude::*;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::media::cutter::{cancel_active_cut, execute_cut_job, get_ffmpeg_path};
use crate::state::{load_presets, ExportSettings, Segment, VideoMetadata, CLIP_PALETTE};

#[derive(Debug, Clone, PartialEq)]
pub struct PipelineStep {
    pub id: usize,
    pub tool_type: String, // "rotate" | "scene" | "silence" | "loudness" | "channel_repair" | "audio_sync" | "black_freeze"
    pub rotate_deg: i32,    // 90 | 180 | 270
    pub scene_threshold: f64,
    pub silence_noise_db: f64,
    pub silence_duration: f64,
    pub target_lufs: f64,
    pub repair_mode: String,
    pub sync_offset_ms: f64,
    pub glitch_action: String,
}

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

fn tool_label(tool: &str) -> &'static str {
    match tool {
        "scene" => "Scene Detection",
        "silence" => "Remove Silence",
        "loudness" => "Normalize Audio Loudness",
        "channel_repair" => "Repair Stereo Channel",
        "audio_sync" => "Fix Audio / Video Sync",
        "black_freeze" => "Detect Black & Freeze Frames",
        "rotate" => "Rotate Video",
        _ => "Step",
    }
}

fn tool_description(tool: &str) -> &'static str {
    match tool {
        "scene" => "Splits the video into clips at scene changes.",
        "silence" => "Removes the parts quieter than the noise floor.",
        "loudness" => "Normalizes the audio to the target loudness.",
        "channel_repair" => "Copies or mixes one audio channel to both sides.",
        "audio_sync" => "Shifts the audio by the offset.",
        "black_freeze" => "Finds black and frozen sections.",
        "rotate" => "Rotates the video.",
        _ => "",
    }
}

fn step_summary(step: &PipelineStep) -> String {
    match step.tool_type.as_str() {
        "scene" => format!("Sensitivity {:.2}", step.scene_threshold),
        "silence" => format!("Below {:.0} dB", step.silence_noise_db),
        "loudness" => format!("{:.0} LUFS", step.target_lufs),
        "channel_repair" => match step.repair_mode.as_str() {
            "left_to_both" => "Left to both".to_string(),
            "right_to_both" => "Right to both".to_string(),
            _ => "Downmix mono".to_string(),
        },
        "audio_sync" => format!("{:+.0} ms", step.sync_offset_ms),
        "black_freeze" => if step.glitch_action == "defect" { "Defect clips only".to_string() } else { "Keep clean clips".to_string() },
        "rotate" => match step.rotate_deg {
            180 => "180°".to_string(),
            270 => "90° counter-clockwise".to_string(),
            _ => "90° clockwise".to_string(),
        },
        _ => String::new(),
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

    let mut steps = use_signal(|| {
        vec![PipelineStep {
            id: 1,
            tool_type: "scene".to_string(),
            rotate_deg: 90,
            scene_threshold: 0.30,
            silence_noise_db: -30.0,
            silence_duration: 0.50,
            target_lufs: -14.0,
            repair_mode: "left_to_both".to_string(),
            sync_offset_ms: 0.0,
            glitch_action: "clean".to_string(),
        }]
    });
    let next_step_id = use_signal(|| 2usize);
    let mut selected_step_id = use_signal(|| 1usize);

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

    let handle_add_step = move |_| {
        let mut s_sig = steps;
        let mut n_sig = next_step_id;
        let mut list = s_sig.read().clone();
        let nid = *n_sig.read();
        n_sig.set(nid + 1);
        list.push(PipelineStep {
            id: nid,
            tool_type: "rotate".to_string(),
            rotate_deg: 90,
            scene_threshold: 0.30,
            silence_noise_db: -30.0,
            silence_duration: 0.50,
            target_lufs: -14.0,
            repair_mode: "left_to_both".to_string(),
            sync_offset_ms: 0.0,
            glitch_action: "clean".to_string(),
        });
        s_sig.set(list);
        let mut sel = selected_step_id;
        sel.set(nid);
    };

    let handle_remove_step = move |id: usize| {
        let mut s_sig = steps;
        let mut list = s_sig.read().clone();
        if list.len() > 1 {
            let removed_pos = list.iter().position(|s| s.id == id).unwrap_or(0);
            list.retain(|s| s.id != id);
            let mut sel = selected_step_id;
            if *sel.peek() == id {
                let next = list[removed_pos.min(list.len() - 1)].id;
                sel.set(next);
            }
            s_sig.set(list);
        }
    };

    let run_action = {
        let meta = metadata.clone();
        let timeline_segs = current_timeline_segments.clone();
        move |_| {
            let current_steps = steps.read().clone();
            let target_preset_id = selected_preset_id.read().clone();

            let all_presets = presets.read().clone();
            let preset_settings = all_presets
                .iter()
                .find(|p| p.id == target_preset_id)
                .map(|p| p.settings.clone())
                .unwrap_or_else(|| ExportSettings::default());

            // Extract pipeline properties from steps
            let mut rotate_val = 0i32;
            let mut has_scene = false;
            let mut scene_thresh = 0.30f64;
            let mut has_silence = false;
            let mut silence_noise = -30.0f64;
            let mut silence_dur = 0.50f64;
            let mut has_loudness = false;
            let mut target_lufs = -14.0f64;
            let mut channel_repair_mode: Option<String> = None;
            let mut sync_offset = 0.0f64;
            let mut has_black_freeze = false;
            let mut black_freeze_action = "clean".to_string();

            for step in &current_steps {
                match step.tool_type.as_str() {
                    "rotate" => {
                        rotate_val = step.rotate_deg;
                    }
                    "scene" => {
                        has_scene = true;
                        scene_thresh = step.scene_threshold;
                    }
                    "silence" => {
                        has_silence = true;
                        silence_noise = step.silence_noise_db;
                        silence_dur = step.silence_duration;
                    }
                    "loudness" => {
                        has_loudness = true;
                        target_lufs = step.target_lufs;
                    }
                    "channel_repair" => {
                        channel_repair_mode = Some(step.repair_mode.clone());
                    }
                    "audio_sync" => {
                        sync_offset = step.sync_offset_ms;
                    }
                    "black_freeze" => {
                        has_black_freeze = true;
                        black_freeze_action = step.glitch_action.clone();
                    }
                    _ => {}
                }
            }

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

    let sel_id = *selected_step_id.read();
    let step_list = steps.read().clone();
    let step_count = step_list.len();
    let selected_pos = step_list.iter().position(|s| s.id == sel_id).unwrap_or(0);
    let selected_step = step_list.get(selected_pos).cloned();

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4 select-none",
            onclick: {
                let hc = handle_close_modal.clone();
                move |_| hc()
            },

            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden flex flex-col",
                style: "max-width: 780px; max-height: 90vh;",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-6 py-4 border-b border-zinc-800 flex items-center justify-between shrink-0",
                    div {
                        h3 { class: "text-sm font-semibold text-zinc-100", "Quick Actions" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Runs the steps in order, then exports." }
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
                    div {
                        class: "text-xs text-zinc-300 min-h-0",
                        style: "display: grid; grid-template-columns: 260px 1fr; height: 360px;",

                        div { class: "bg-[#15161a] border-r border-zinc-800 p-3 flex flex-col min-h-0",
                            p { class: "text-[12px] font-semibold text-zinc-100 px-2 pt-1 pb-2.5", "Steps" }
                            div { class: "flex-1 min-h-0 overflow-y-auto space-y-0.5",
                                for (idx, step) in step_list.iter().enumerate() {
                                    {
                                        let sid = step.id;
                                        let is_sel = idx == selected_pos;
                                        let title = tool_label(&step.tool_type);
                                        let summary = step_summary(step);
                                        rsx! {
                                            div {
                                                key: "{sid}",
                                                class: if is_sel {
                                                    "relative flex items-start gap-2.5 px-2.5 py-2 rounded-md cursor-pointer"
                                                } else {
                                                    "relative flex items-start gap-2.5 px-2.5 py-2 rounded-md hover:bg-zinc-800/50 cursor-pointer transition"
                                                },
                                                style: if is_sel { "background: var(--hc-row-sel, #232429);" } else { "" },
                                                onclick: move |_| selected_step_id.set(sid),
                                                if is_sel {
                                                    div { class: "absolute left-0 top-2 bottom-2 rounded-full", style: "width: 2px; background: rgb(var(--accent-500-rgb));" }
                                                }
                                                span {
                                                    class: "w-5 h-5 shrink-0 rounded flex items-center justify-center text-[11px] tabular-nums",
                                                    style: if is_sel { "background: rgb(var(--accent-500-rgb)); color: var(--accent-fg, #000); font-weight: 600;" } else { "background: var(--hc-chip-bg, #27272a); color: var(--hc-chip-fg, #a1a1aa);" },
                                                    "{idx + 1}"
                                                }
                                                div { class: "min-w-0 flex-1",
                                                    p { class: "text-[12px] text-zinc-200 truncate", "{title}" }
                                                    p { class: "text-[11px] text-zinc-500 truncate", "{summary}" }
                                                }
                                                if is_sel && step_count > 1 {
                                                    button {
                                                        r#type: "button",
                                                        title: "Remove step",
                                                        class: "shrink-0 p-1 text-rose-400 hover:text-rose-300 rounded transition cursor-pointer",
                                                        onclick: move |e| {
                                                            e.stop_propagation();
                                                            handle_remove_step(sid);
                                                        },
                                                        svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round",
                                                            path { d: "M18 6 6 18" }
                                                            path { d: "m6 6 12 12" }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            button {
                                r#type: "button",
                                class: "mt-2 shrink-0 w-full flex items-center gap-1.5 px-2.5 py-2 rounded-md border border-dashed border-zinc-700 text-[12px] text-zinc-400 hover:text-zinc-200 hover:border-zinc-500 transition cursor-pointer",
                                onclick: handle_add_step,
                                svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round",
                                    path { d: "M12 5v14M5 12h14" }
                                }
                                span { "Add step" }
                            }
                        }

                        div { class: "p-6 overflow-y-auto min-h-0",
                            if let Some(step) = selected_step.clone() {
                                {
                                    let step_id = step.id;
                                    let current_tool = step.tool_type.clone();
                                    let current_rot = step.rotate_deg;
                                    let current_thresh = step.scene_threshold;
                                    let current_sil_db = step.silence_noise_db;
                                    let current_lufs = step.target_lufs;
                                    let current_repair = step.repair_mode.clone();
                                    let current_sync = step.sync_offset_ms;
                                    let current_glitch_action = step.glitch_action.clone();
                                    let description = tool_description(&current_tool);
                                    rsx! {
                                        div {
                                            label { class: "block text-[11px] text-zinc-400 mb-1.5", "Step {selected_pos + 1} · Tool" }
                                            select {
                                                class: "w-full bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500 cursor-pointer",
                                                value: "{current_tool}",
                                                onchange: move |e: Event<FormData>| {
                                                    let val = e.value();
                                                    let mut list = steps.read().clone();
                                                    if let Some(target) = list.iter_mut().find(|s| s.id == step_id) {
                                                        target.tool_type = val;
                                                    }
                                                    steps.set(list);
                                                },
                                                    option { value: "scene", selected: current_tool == "scene", "Scene Detection" }
                                                    option { value: "silence", selected: current_tool == "silence", "Remove Silence" }
                                                    option { value: "loudness", selected: current_tool == "loudness", "Normalize Audio Loudness" }
                                                    option { value: "channel_repair", selected: current_tool == "channel_repair", "Repair Stereo Channel" }
                                                    option { value: "audio_sync", selected: current_tool == "audio_sync", "Fix Audio / Video Sync" }
                                                    option { value: "black_freeze", selected: current_tool == "black_freeze", "Detect Black & Freeze Frames" }
                                                    option { value: "rotate", selected: current_tool == "rotate", "Rotate Video" }
                                            }
                                            p { class: "text-[11px] text-zinc-500 mt-2", "{description}" }
                                        }
                                        div { class: "border-t border-zinc-800", style: "margin: 20px 0;" }
                                        if current_tool == "rotate" {
                                            div { class: "space-y-2",
                                                label { class: "block text-[11px] text-zinc-400 mb-1.5", "Angle" }
                                                select {
                                                    class: "w-full bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500 cursor-pointer",
                                                    value: "{current_rot}",
                                                    onchange: move |e: Event<FormData>| {
                                                        if let Ok(v) = e.value().parse::<i32>() {
                                                            let mut list = steps.read().clone();
                                                            if let Some(target) = list.iter_mut().find(|s| s.id == step_id) {
                                                                target.rotate_deg = v;
                                                            }
                                                            steps.set(list);
                                                        }
                                                    },
                                                    option { value: "90", "90° Clockwise" }
                                                    option { value: "180", "180°" }
                                                    option { value: "270", "270° Clockwise (90° CCW)" }
                                                }
                                            }
                                        } else if current_tool == "scene" {
                                            div { class: "space-y-2",
                                                div { class: "flex items-center justify-between text-[11px] text-zinc-400",
                                                    span { "Sensitivity" }
                                                    span { class: "tabular-nums text-zinc-200", "{current_thresh:.2}" }
                                                }
                                                input {
                                                    r#type: "range",
                                                    min: "0.10",
                                                    max: "0.80",
                                                    step: "0.05",
                                                    class: "w-full accent-teal-500 cursor-pointer",
                                                    value: "{current_thresh}",
                                                    oninput: move |e: Event<FormData>| {
                                                        if let Ok(v) = e.value().parse::<f64>() {
                                                            let mut list = steps.read().clone();
                                                            if let Some(target) = list.iter_mut().find(|s| s.id == step_id) {
                                                                target.scene_threshold = v;
                                                            }
                                                            steps.set(list);
                                                        }
                                                    }
                                                }
                                                div { class: "flex justify-between text-[11px] text-zinc-500",
                                                    span { "0.10" }
                                                    span { "0.80" }
                                                }
                                            }
                                        } else if current_tool == "silence" {
                                            div { class: "space-y-2",
                                                div { class: "flex items-center justify-between text-[11px] text-zinc-400",
                                                    span { "Noise Floor" }
                                                    span { class: "tabular-nums text-zinc-200", "{current_sil_db:.0} dB" }
                                                }
                                                input {
                                                    r#type: "range",
                                                    min: "-50.0",
                                                    max: "-15.0",
                                                    step: "1.0",
                                                    class: "w-full accent-teal-500 cursor-pointer",
                                                    value: "{current_sil_db}",
                                                    oninput: move |e: Event<FormData>| {
                                                        if let Ok(v) = e.value().parse::<f64>() {
                                                            let mut list = steps.read().clone();
                                                            if let Some(target) = list.iter_mut().find(|s| s.id == step_id) {
                                                                target.silence_noise_db = v;
                                                            }
                                                            steps.set(list);
                                                        }
                                                    }
                                                }
                                                div { class: "flex justify-between text-[11px] text-zinc-500",
                                                    span { "−50 dB" }
                                                    span { "−15 dB" }
                                                }
                                            }
                                        } else if current_tool == "loudness" {
                                            div { class: "space-y-2",
                                                div { class: "flex items-center justify-between text-[11px] text-zinc-400",
                                                    span { "Target LUFS" }
                                                    span { class: "tabular-nums text-zinc-200", "{current_lufs:.1} LUFS" }
                                                }
                                                input {
                                                    r#type: "range",
                                                    min: "-30.0",
                                                    max: "-9.0",
                                                    step: "1.0",
                                                    class: "w-full accent-teal-500 cursor-pointer",
                                                    value: "{current_lufs}",
                                                    oninput: move |e: Event<FormData>| {
                                                        if let Ok(v) = e.value().parse::<f64>() {
                                                            let mut list = steps.read().clone();
                                                            if let Some(target) = list.iter_mut().find(|s| s.id == step_id) {
                                                                target.target_lufs = v;
                                                            }
                                                            steps.set(list);
                                                        }
                                                    }
                                                }
                                                div { class: "flex justify-between text-[11px] text-zinc-500",
                                                    span { "−30 LUFS" }
                                                    span { "−9 LUFS" }
                                                }
                                            }
                                        } else if current_tool == "channel_repair" {
                                            div { class: "space-y-2",
                                                label { class: "block text-[11px] text-zinc-400 mb-1.5", "Routing" }
                                                select {
                                                    class: "w-full bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500 cursor-pointer",
                                                    value: "{current_repair}",
                                                    onchange: move |e: Event<FormData>| {
                                                        let val = e.value();
                                                        let mut list = steps.read().clone();
                                                        if let Some(target) = list.iter_mut().find(|s| s.id == step_id) {
                                                            target.repair_mode = val;
                                                        }
                                                        steps.set(list);
                                                    },
                                                    option { value: "left_to_both", "Left to Both" }
                                                    option { value: "right_to_both", "Right to Both" }
                                                    option { value: "downmix_mono", "Downmix Mono" }
                                                }
                                            }
                                        } else if current_tool == "audio_sync" {
                                            div { class: "space-y-2",
                                                div { class: "flex items-center justify-between text-[11px] text-zinc-400",
                                                    span { "Offset" }
                                                    span { class: "tabular-nums text-zinc-200", "{current_sync:.0} ms" }
                                                }
                                                input {
                                                    r#type: "range",
                                                    min: "-1000.0",
                                                    max: "1000.0",
                                                    step: "25.0",
                                                    class: "w-full accent-teal-500 cursor-pointer",
                                                    value: "{current_sync}",
                                                    oninput: move |e: Event<FormData>| {
                                                        if let Ok(v) = e.value().parse::<f64>() {
                                                            let mut list = steps.read().clone();
                                                            if let Some(target) = list.iter_mut().find(|s| s.id == step_id) {
                                                                target.sync_offset_ms = v;
                                                            }
                                                            steps.set(list);
                                                        }
                                                    }
                                                }
                                                div { class: "flex justify-between text-[11px] text-zinc-500",
                                                    span { "−1000 ms" }
                                                    span { "+1000 ms" }
                                                }
                                            }
                                        } else if current_tool == "black_freeze" {
                                            div { class: "space-y-2",
                                                label { class: "block text-[11px] text-zinc-400 mb-1.5", "Mode" }
                                                select {
                                                    class: "w-full bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500 cursor-pointer",
                                                    value: "{current_glitch_action}",
                                                    onchange: move |e: Event<FormData>| {
                                                        let val = e.value();
                                                        let mut list = steps.read().clone();
                                                        if let Some(target) = list.iter_mut().find(|s| s.id == step_id) {
                                                            target.glitch_action = val;
                                                        }
                                                        steps.set(list);
                                                    },
                                                    option { value: "clean", "Remove Defects (Clean Clips)" }
                                                    option { value: "defect", "Defect Clips Only" }
                                                }
                                            }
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
                                            span { class: "truncate", "Export complete." }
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

                div { class: "px-6 py-4 border-t border-zinc-800 flex items-center justify-between gap-3 shrink-0 bg-[#141519]",
                    match state {
                        QuickActionState::Config => rsx! {
                            div { class: "flex items-center gap-2.5 min-w-0",
                                label { class: "text-[11px] text-zinc-400 shrink-0", "Export preset" }
                                select {
                                    class: "bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500 cursor-pointer",
                                    style: "width: 220px;",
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
                                    class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black font-semibold rounded-md text-xs transition cursor-pointer",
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
