use dioxus::prelude::*;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::state::Segment;
use crate::time_utils::format_timecode;

#[derive(Debug, Clone, PartialEq)]
pub struct DetectedCut {
    pub scene_num: usize,
    pub start: f64,
    pub end: f64,
    pub duration: f64,
}

const CLIP_PALETTE: [&str; 10] = [
    "#e2ff22", // Yellow
    "#00f0ff", // Cyan
    "#ff0055", // Magenta
    "#39ff14", // Lime
    "#ff6600", // Orange
    "#b026ff", // Violet
    "#ff4d6d", // Coral
    "#38bdf8", // Sky
    "#fbbf24", // Amber
    "#2dd4bf", // Teal
];

pub fn build_scenes_from_cuts(mut raw_cuts: Vec<f64>, total_duration: f64) -> Vec<DetectedCut> {
    if raw_cuts.is_empty() {
        return Vec::new();
    }

    raw_cuts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let effective_end = if total_duration > 0.0 {
        total_duration
    } else if let Some(&last) = raw_cuts.last() {
        last + 2.0
    } else {
        0.0
    };

    let mut boundaries = vec![0.0];
    boundaries.extend(raw_cuts);
    if let Some(&last_boundary) = boundaries.last() {
        if effective_end > last_boundary {
            boundaries.push(effective_end);
        }
    }

    let mut scenes = Vec::new();
    for i in 0..boundaries.len().saturating_sub(1) {
        let start = boundaries[i];
        let end = boundaries[i + 1];
        if end > start {
            scenes.push(DetectedCut {
                scene_num: scenes.len() + 1,
                start,
                end,
                duration: end - start,
            });
        }
    }

    scenes
}

#[component]
pub fn SceneDetectModal(
    video_path: String,
    video_duration: f64,
    on_apply: EventHandler<(Vec<Segment>, bool)>, // (segments, is_replace)
    on_close: EventHandler<()>,
) -> Element {
    let threshold = use_signal(|| 0.30f64);
    let threshold_input = use_signal(|| "0.30".to_string());
    let mut apply_mode = use_signal(|| "replace".to_string()); // "replace" or "append"

    let is_detecting = use_signal(|| false);
    let progress_pct = use_signal(|| 0.0f64);
    let cuts_count = use_signal(|| 0usize);
    let detected_scenes = use_signal(|| Vec::<DetectedCut>::new());
    let error_msg = use_signal(|| None::<String>);
    let has_finished = use_signal(|| false);

    let cancel_flag = use_signal(|| Arc::new(AtomicBool::new(false)));
    let child_pid = use_signal(|| Arc::new(AtomicU32::new(0)));
    let v_path = use_signal(|| video_path.clone());
    let v_dur = video_duration;

    let handle_step_threshold = move |delta: f64| {
        if *is_detecting.read() {
            return;
        }
        let mut threshold = threshold;
        let mut threshold_input = threshold_input;
        let cur = *threshold.read();
        let next = ((cur + delta) * 100.0).round() / 100.0;
        let clamped = next.clamp(0.05, 1.0);
        threshold.set(clamped);
        threshold_input.set(format!("{:.2}", clamped));
    };

    let handle_select_preset = move |val: f64| {
        if *is_detecting.read() {
            return;
        }
        let mut threshold = threshold;
        let mut threshold_input = threshold_input;
        let clamped = val.clamp(0.01, 1.0);
        threshold.set(clamped);
        threshold_input.set(format!("{:.2}", clamped));
    };

    let handle_threshold_change = move |val_str: String| {
        let mut threshold_input = threshold_input;
        let mut threshold = threshold;
        threshold_input.set(val_str.clone());
        if let Ok(parsed) = val_str.parse::<f64>() {
            if parsed > 0.0 && parsed <= 1.0 {
                threshold.set(parsed);
            }
        }
    };

    let handle_threshold_blur = move |_| {
        let mut threshold = threshold;
        let mut threshold_input = threshold_input;
        let input_str = threshold_input.read().clone();
        if let Ok(parsed) = input_str.parse::<f64>() {
            if parsed <= 0.0 || parsed > 1.0 {
                threshold.set(0.30);
                threshold_input.set("0.30".to_string());
            } else {
                let clamped = parsed.clamp(0.01, 1.0);
                threshold.set(clamped);
                threshold_input.set(format!("{:.2}", clamped));
            }
        } else {
            threshold.set(0.30);
            threshold_input.set("0.30".to_string());
        }
    };

    let cancel_detection = move || {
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
        let mut is_detecting = is_detecting;
        let mut progress_pct = progress_pct;
        let mut error_msg = error_msg;
        let mut has_finished = has_finished;
        is_detecting.set(false);
        progress_pct.set(0.0);
        error_msg.set(None);
        has_finished.set(false);
        crate::media::taskbar::clear();
    };

    let handle_close = move || {
        if *is_detecting.read() {
            cancel_detection();
        }
        let mut error_msg = error_msg;
        error_msg.set(None);
        on_close.call(());
    };

    let start_detection = move |_| {
        let path = v_path.read().clone();
        if path.is_empty() {
            return;
        }
        let dur = v_dur;
        let thresh = *threshold.read();
        let flag = cancel_flag.read().clone();
        flag.store(false, Ordering::Relaxed);
        let pid_holder = child_pid.read().clone();

        let mut is_detecting = is_detecting;
        let mut progress_pct = progress_pct;
        let mut cuts_count = cuts_count;
        let mut detected_scenes = detected_scenes;
        let mut error_msg = error_msg;
        let mut has_finished = has_finished;

        is_detecting.set(true);
        progress_pct.set(0.0);
        crate::media::taskbar::start_standalone("Scene Detection");
        cuts_count.set(0);
        detected_scenes.set(Vec::new());
        error_msg.set(None);
        has_finished.set(false);

        spawn(async move {
            let ffmpeg = crate::media::cutter::get_ffmpeg_path();
            let mut cmd = Command::new(&ffmpeg);

            #[cfg(windows)]
            {
                cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
            }

            let filter = format!(
                "[0:v]split=2[scenescan][progressclock];[scenescan]select='gt(scene,{:.2})',metadata=print:file=-:direct=1,nullsink;[progressclock]fps=10,showinfo[progress]",
                thresh
            );

            let args = vec![
                "-hide_banner".to_string(),
                "-stats_period".to_string(),
                "0.01".to_string(),
                "-i".to_string(),
                path.clone(),
                "-filter_complex".to_string(),
                filter,
                "-map".to_string(),
                "[progress]".to_string(),
                "-f".to_string(),
                "null".to_string(),
                "-".to_string(),
            ];

            let tracked_id = crate::media::command_log::start_command(
                &format!("Scene Detection (threshold={:.2})", thresh),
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

                    let flag_stdout = flag.clone();
                    let (cut_tx, mut cut_rx) = tokio::sync::mpsc::unbounded_channel::<f64>();

                    // Task 1: Read cut timestamps from stdout
                    tokio::spawn(async move {
                        let reader = BufReader::new(stdout);
                        let mut lines = reader.lines();
                        while let Ok(Some(line)) = lines.next_line().await {
                            if flag_stdout.load(Ordering::Relaxed) {
                                break;
                            }
                            if let Some(pos) = line.find("pts_time:") {
                                let rest = &line[pos + 9..];
                                let num_str: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                                if let Ok(sec) = num_str.parse::<f64>() {
                                    if sec > 0.0 {
                                        let _ = cut_tx.send(sec);
                                    }
                                }
                            }
                        }
                    });

                    // Task 2: Read progress from stderr
                    let flag_stderr = flag.clone();
                    let (prog_tx, mut prog_rx) = tokio::sync::mpsc::unbounded_channel::<f64>();

                    tokio::spawn(async move {
                        let reader = BufReader::new(stderr);
                        let mut lines = reader.lines();
                        while let Ok(Some(line)) = lines.next_line().await {
                            if flag_stderr.load(Ordering::Relaxed) {
                                break;
                            }
                            if let Some(pos) = line.find("showinfo") {
                                if let Some(p) = line[pos..].find("pts_time:") {
                                    let rest = &line[pos + p + 9..];
                                    let num_str: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                                    if let Ok(sec) = num_str.parse::<f64>() {
                                        let pct = if dur > 0.0 { (sec / dur * 100.0).clamp(0.0, 99.0) } else { 0.0 };
                                        let _ = prog_tx.send(pct);
                                    }
                                }
                            } else if let Some(pos) = line.find("time=") {
                                let rest = &line[pos + 5..];
                                let t_str: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
                                let parts: Vec<&str> = t_str.split(':').collect();
                                if parts.len() == 3 {
                                    if let (Ok(h), Ok(m), Ok(s)) = (parts[0].parse::<f64>(), parts[1].parse::<f64>(), parts[2].parse::<f64>()) {
                                        let cur_sec = h * 3600.0 + m * 60.0 + s;
                                        let pct = if dur > 0.0 { (cur_sec / dur * 100.0).clamp(0.0, 99.0) } else { 0.0 };
                                        let _ = prog_tx.send(pct);
                                    }
                                }
                            }
                        }
                    });

                    let mut cut_pts = Vec::<f64>::new();
                    let mut highest_ts = 0.0f64;

                    loop {
                        tokio::select! {
                            maybe_cut = cut_rx.recv() => {
                                if let Some(sec) = maybe_cut {
                                    if sec > highest_ts {
                                        highest_ts = sec;
                                    }
                                    let last_cut = cut_pts.last().copied().unwrap_or(-1.0);
                                    if sec > last_cut {
                                        cut_pts.push(sec);
                                        cuts_count.set(cut_pts.len());
                                    }
                                }
                            }
                            maybe_prog = prog_rx.recv() => {
                                if let Some(pct) = maybe_prog {
                                    progress_pct.set(pct);
                                    crate::media::taskbar::set_standalone_progress(pct / 100.0);
                                }
                            }
                            res = child.wait() => {
                                pid_holder.store(0, Ordering::Relaxed);
                                if flag.load(Ordering::Relaxed) {
                                    crate::media::taskbar::clear();
                                    return;
                                }
                                let success = res.map(|st| st.success()).unwrap_or(false);
                                if success {
                                    let scenes = build_scenes_from_cuts(cut_pts, dur);
                                    crate::media::command_log::complete_command(
                                        &tracked_id,
                                        Some(format!("Detected {} scene(s)", scenes.len())),
                                    );
                                    detected_scenes.set(scenes);
                                    progress_pct.set(100.0);
                                    crate::media::taskbar::complete();
                                    is_detecting.set(false);
                                    has_finished.set(true);
                                } else {
                                    let err = "FFmpeg scene detection exited with an error.".to_string();
                                    crate::media::command_log::fail_command(&tracked_id, &err, None);
                                    crate::media::taskbar::set_error();
                                    error_msg.set(Some(err));
                                    is_detecting.set(false);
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
                    is_detecting.set(false);
                }
            }
        });
    };

    let apply_scenes_action = move |_| {
        let scenes = detected_scenes.read().clone();
        if scenes.is_empty() {
            return;
        }
        let is_replace = *apply_mode.read() == "replace";

        let segs: Vec<Segment> = scenes
            .into_iter()
            .enumerate()
            .map(|(idx, s)| {
                let color = CLIP_PALETTE[idx % CLIP_PALETTE.len()];
                Segment::new(
                    &format!("scene-{}", idx + 1),
                    &format!("Scene {:02}", s.scene_num),
                    s.start,
                    s.end,
                    color,
                )
            })
            .collect();

        on_apply.call((segs, is_replace));
        on_close.call(());
    };

    let heading = if *has_finished.read() {
        format!("{} scenes found", detected_scenes.read().len())
    } else if *is_detecting.read() {
        "Scanning video".to_string()
    } else {
        "Ready to scan".to_string()
    };
    let dur_str = format_timecode(v_dur, false);

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4",
            div {
                class: "bg-[#18191d] border border-zinc-700/80 rounded-xl max-w-5xl w-full shadow-2xl overflow-hidden flex flex-col h-[820px] max-h-[94vh]",

                div { class: "px-6 py-4 border-b border-zinc-800 flex items-center justify-between shrink-0",
                    div {
                        h2 { class: "text-base font-semibold text-zinc-100", "Scene detection" }
                        p { class: "text-xs text-zinc-400 mt-0.5", "Find visual cuts and turn them into timeline clips" }
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| handle_close(),
                        class: "text-zinc-400 hover:text-white p-2 rounded-lg hover:bg-zinc-800 transition-colors cursor-pointer",
                        svg { class: "w-5 h-5 shrink-0", width: "20", height: "20", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            path { d: "M18 6 6 18" }
                            path { d: "m6 6 12 12" }
                        }
                    }
                }

                div { class: "grid grid-cols-1 md:grid-cols-[0.85fr_1.15fr] flex-1 min-h-0 overflow-hidden",

                    section { class: "p-6 border-b md:border-b-0 md:border-r border-zinc-800 bg-[#15161a] overflow-y-auto",
                        p { class: "text-xs font-semibold text-zinc-400", "Detection settings" }
                        div { class: "mt-6",
                            div { class: "flex items-end justify-between",
                                div {
                                    h3 { class: "text-base font-semibold text-zinc-100", "Sensitivity" }
                                    p { class: "mt-1 text-sm text-zinc-400", "Lower values find more cuts." }
                                }
                                div { class: "flex items-center bg-[#101115] border border-zinc-700 rounded-lg overflow-hidden focus-within:border-teal-400 transition-colors",
                                    input {
                                        r#type: "text",
                                        inputmode: "decimal",
                                        disabled: *is_detecting.read(),
                                        value: "{threshold_input}",
                                        oninput: move |e| handle_threshold_change(e.value()),
                                        onfocusout: handle_threshold_blur,
                                        onkeydown: move |e| {
                                            if e.key() == Key::Enter {
                                                // blur
                                            } else if e.key() == Key::ArrowUp {
                                                handle_step_threshold(0.05);
                                            } else if e.key() == Key::ArrowDown {
                                                handle_step_threshold(-0.05);
                                            }
                                        },
                                        class: "w-16 h-10 px-2 text-center text-base text-zinc-100 font-semibold bg-transparent focus:outline-none",
                                    }
                                    div { class: "flex flex-col border-l border-zinc-700 h-10 justify-center",
                                        button {
                                            r#type: "button",
                                            disabled: *is_detecting.read() || *threshold.read() >= 1.0,
                                            onclick: move |_| handle_step_threshold(0.05),
                                            title: "Increase (+0.05)",
                                            class: "px-1.5 h-5 flex items-center justify-center text-zinc-400 hover:text-teal-300 hover:bg-zinc-800 transition disabled:opacity-30 cursor-pointer disabled:cursor-not-allowed",
                                            svg { class: "w-3.5 h-3.5 shrink-0", width: "14", height: "14", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                                path { d: "m18 15-6-6-6 6" }
                                            }
                                        }
                                        button {
                                            r#type: "button",
                                            disabled: *is_detecting.read() || *threshold.read() <= 0.05,
                                            onclick: move |_| handle_step_threshold(-0.05),
                                            title: "Decrease (-0.05)",
                                            class: "px-1.5 h-5 flex items-center justify-center text-zinc-400 hover:text-teal-300 hover:bg-zinc-800 transition border-t border-zinc-700 disabled:opacity-30 cursor-pointer disabled:cursor-not-allowed",
                                            svg { class: "w-3.5 h-3.5 shrink-0", width: "14", height: "14", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                                path { d: "m6 9 6 6 6-6" }
                                            }
                                        }
                                    }
                                }
                            }

                            input {
                                r#type: "range",
                                min: "0.1",
                                max: "0.8",
                                step: "0.01",
                                disabled: *is_detecting.read(),
                                value: "{threshold}",
                                oninput: move |e| {
                                    if let Ok(v) = e.value().parse::<f64>() {
                                        handle_select_preset(v);
                                    }
                                },
                                class: "mt-5 w-full accent-teal-400 h-2 cursor-pointer",
                            }
                            div { class: "mt-2.5 flex justify-between text-xs text-zinc-400 font-medium",
                                span { "More cuts" }
                                span { "Fewer cuts" }
                            }
                        }

                        div { class: "mt-6",
                            h3 { class: "text-sm font-semibold text-zinc-100", "Presets" }
                            div { class: "mt-2.5 border border-zinc-800 rounded-lg overflow-hidden",
                                for (val, label, detail) in [
                                    (0.30f64, "Sensitive", "Fast edits and subtle changes"),
                                    (0.40f64, "Balanced", "Recommended starting point"),
                                    (0.50f64, "Strict", "Only major visual changes"),
                                ] {
                                    button {
                                        r#type: "button",
                                        key: "{label}",
                                        disabled: *is_detecting.read(),
                                        onclick: move |_| handle_select_preset(val),
                                        class: if (*threshold.read() - val).abs() < 0.02 {
                                            "w-full px-3.5 py-2.5 border-b last:border-b-0 border-zinc-800 flex items-center gap-3 text-left transition bg-zinc-800 cursor-pointer"
                                        } else {
                                            "w-full px-3.5 py-2.5 border-b last:border-b-0 border-zinc-800 flex items-center gap-3 text-left transition hover:bg-zinc-800/60 cursor-pointer"
                                        },
                                        span {
                                            class: if (*threshold.read() - val).abs() < 0.02 {
                                                "w-2 h-2 rounded-full shrink-0 bg-teal-300"
                                            } else {
                                                "w-2 h-2 rounded-full shrink-0 bg-zinc-700"
                                            }
                                        }
                                        span { class: "flex-1 min-w-0",
                                            span {
                                                class: if (*threshold.read() - val).abs() < 0.02 {
                                                    "block text-xs font-semibold text-teal-100"
                                                } else {
                                                    "block text-xs font-semibold text-zinc-200"
                                                },
                                                "{label}"
                                            }
                                            span { class: "block mt-0.5 text-[11px] text-zinc-400 truncate",
                                                "{detail}"
                                            }
                                        }
                                        span { class: "text-xs text-zinc-300 font-medium shrink-0",
                                            "{val:.2}"
                                        }
                                    }
                                }
                            }
                        }

                        div { class: "mt-7 pt-6 border-t border-zinc-800",
                            h3 { class: "text-base font-semibold text-zinc-100", "Apply results" }
                            div { class: "mt-3 grid grid-cols-2 gap-2.5",
                                button {
                                    r#type: "button",
                                    disabled: *is_detecting.read(),
                                    onclick: move |_| apply_mode.set("replace".to_string()),
                                    class: if *apply_mode.read() == "replace" {
                                        "h-11 rounded-lg border text-sm font-semibold transition border-zinc-600 bg-zinc-800 text-zinc-100 shadow-xs cursor-pointer"
                                    } else {
                                        "h-11 rounded-lg border text-sm font-semibold transition border-zinc-800 text-zinc-300 hover:text-white hover:border-zinc-700 bg-[#101115] cursor-pointer"
                                    },
                                    "Replace cuts"
                                }
                                button {
                                    r#type: "button",
                                    disabled: *is_detecting.read(),
                                    onclick: move |_| apply_mode.set("append".to_string()),
                                    class: if *apply_mode.read() == "append" {
                                        "h-11 rounded-lg border text-sm font-semibold transition border-zinc-600 bg-zinc-800 text-zinc-100 shadow-xs cursor-pointer"
                                    } else {
                                        "h-11 rounded-lg border text-sm font-semibold transition border-zinc-800 text-zinc-300 hover:text-white hover:border-zinc-700 bg-[#101115] cursor-pointer"
                                    },
                                    "Add to cuts"
                                }
                            }
                            p { class: "mt-2.5 text-sm text-zinc-400",
                                if *apply_mode.read() == "replace" {
                                    "Existing cuts will be replaced."
                                } else {
                                    "Detected scenes will be added to the existing cut list."
                                }
                            }
                        }
                    }

                    section { class: "p-6 flex flex-col h-full min-h-0",
                        div { class: "flex items-start justify-between shrink-0",
                            div {
                                p { class: "text-xs font-semibold text-zinc-400", "Scan result" }
                                h3 { class: "mt-2 text-base font-semibold text-zinc-100", "{heading}" }
                            }
                            span { class: "text-sm text-zinc-300 font-medium", "{dur_str}" }
                        }

                        div { class: "mt-6 flex-1 min-h-0 border border-zinc-800 bg-[#101115] overflow-hidden flex flex-col",
                            if *is_detecting.read() {
                                div { class: "p-5",
                                    div { class: "space-y-2",
                                        div { class: "flex items-center justify-between text-xs",
                                            div { class: "flex items-center gap-2 font-semibold text-teal-400 truncate",
                                                svg { class: "w-3.5 h-3.5 animate-spin shrink-0", width: "14", height: "14", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                                    path { d: "M21 12a9 9 0 1 1-6.219-8.56" }
                                                }
                                                span { class: "truncate", "Analyzing frames" }
                                            }
                                            span { class: "font-semibold text-xs text-zinc-100",
                                                "{progress_pct.read().round() as i64}%"
                                            }
                                        }
                                        div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                                            div {
                                                style: "width: {progress_pct.read().clamp(0.0, 100.0)}%;",
                                                class: "h-full rounded-full bg-teal-500 transition-all duration-300",
                                            }
                                        }
                                        div { class: "flex justify-between items-center text-sm font-medium",
                                            span { class: "text-zinc-300", "Cuts found" }
                                            span { class: "text-zinc-100 font-semibold", "{cuts_count} cuts" }
                                        }
                                    }
                                }
                            } else if *has_finished.read() && !detected_scenes.read().is_empty() {
                                div { class: "h-full overflow-y-auto divide-y divide-zinc-800",
                                    for scene in detected_scenes.read().iter() {
                                        div {
                                            key: "{scene.scene_num}",
                                            class: "px-5 py-3.5 flex items-center gap-5 hover:bg-zinc-800/50 transition-colors",
                                            span { class: "w-9 text-xs text-zinc-400 font-medium",
                                                "{scene.scene_num:02}"
                                            }
                                            span { class: "flex-1 text-sm text-zinc-200",
                                                "{format_timecode(scene.start, true)} "
                                                span { class: "mx-2.5 text-zinc-500", "→" }
                                                " {format_timecode(scene.end, true)}"
                                            }
                                            span { class: "text-sm text-zinc-100 font-medium",
                                                "{scene.duration:.2}s"
                                            }
                                        }
                                    }
                                }
                            } else if *has_finished.read() {
                                div { class: "h-full flex flex-col items-center justify-center text-center px-8",
                                    svg { class: "w-6 h-6 text-zinc-500 shrink-0", width: "24", height: "24", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                        circle { cx: "12", cy: "12", r: "10" }
                                        line { x1: "12", y1: "8", x2: "12", y2: "12" }
                                        line { x1: "12", y1: "16", x2: "12.01", y2: "16" }
                                    }
                                    p { class: "mt-3 text-sm text-zinc-300", "No scene changes found" }
                                    p { class: "mt-1 text-xs text-zinc-400", "Try the Sensitive preset to detect smaller transitions." }
                                }
                            } else {
                                div { class: "h-full flex flex-col items-center justify-center text-center px-8",
                                    svg { class: "w-7 h-7 text-teal-400/60 shrink-0", width: "28", height: "28", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                        path { d: "M11.017 2.814a1 1 0 0 1 1.966 0l1.051 5.558a2 2 0 0 0 1.594 1.594l5.558 1.051a1 1 0 0 1 0 1.966l-5.558 1.051a2 2 0 0 0-1.594 1.594l-1.051 5.558a1 1 0 0 1-1.966 0l-1.051-5.558a2 2 0 0 0-1.594-1.594l-5.558-1.051a1 1 0 0 1 0-1.966l5.558-1.051a2 2 0 0 0 1.594-1.594z" }
                                        path { d: "M20 2v4" }
                                        path { d: "M22 4h-4" }
                                        circle { cx: "4", cy: "20", r: "2" }
                                    }
                                    p { class: "mt-3 text-sm text-zinc-300", "Choose a sensitivity and start scanning" }
                                    p { class: "mt-1 text-xs text-zinc-400", "Results will appear here as a compact scene list." }
                                }
                            }
                        }

                        if let Some(err) = error_msg.read().as_ref() {
                            div { class: "mt-4 p-3 bg-[#101115] border border-zinc-800 rounded-md flex gap-2 text-xs text-rose-200 shrink-0",
                                svg { class: "w-4 h-4 shrink-0", width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                    circle { cx: "12", cy: "12", r: "10" }
                                    line { x1: "12", y1: "8", x2: "12", y2: "12" }
                                    line { x1: "12", y1: "16", x2: "12.01", y2: "16" }
                                }
                                "{err}"
                            }
                        }

                        if *has_finished.read() && !detected_scenes.read().is_empty() {
                            div { class: "mt-4 flex items-center gap-2.5 text-sm text-emerald-400 font-medium shrink-0",
                                svg { class: "w-4 h-4 shrink-0", width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                    circle { cx: "12", cy: "12", r: "10" }
                                    path { d: "m16 9-5.5 5.5L8 12" }
                                }
                                "{detected_scenes.read().len().saturating_sub(1)} cuts are ready to apply."
                            }
                        }
                    }
                }

                div { class: "px-6 py-4 border-t border-zinc-800 flex items-center justify-between shrink-0",
                    div {
                        if *is_detecting.read() {
                            button {
                                r#type: "button",
                                onclick: move |_| cancel_detection(),
                                class: "px-4 py-2 bg-zinc-800 border border-zinc-600 hover:bg-zinc-700 text-rose-200 rounded-md font-medium transition-colors text-xs flex items-center gap-1.5 cursor-pointer",
                                "Cancel Detection"
                            }
                        } else if *has_finished.read() && !detected_scenes.read().is_empty() {
                            button {
                                r#type: "button",
                                onclick: start_detection,
                                class: "px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-lg text-xs font-medium transition-colors flex items-center gap-1.5 cursor-pointer border border-zinc-700",
                                "Re-detect"
                            }
                        } else {
                            span { class: "text-xs text-zinc-400",
                                if !v_path.read().is_empty() {
                                    "Ready to analyze"
                                } else {
                                    "No video file loaded"
                                }
                            }
                        }
                    }

                    div { class: "flex items-center gap-2.5",
                        button {
                            r#type: "button",
                            disabled: *is_detecting.read(),
                            onclick: move |_| handle_close(),
                            class: "px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-lg font-medium text-xs transition-colors disabled:opacity-50 cursor-pointer border border-zinc-700",
                            "Close"
                        }

                        if *has_finished.read() && !detected_scenes.read().is_empty() {
                            button {
                                r#type: "button",
                                onclick: apply_scenes_action,
                                class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md font-bold text-xs transition-colors flex items-center gap-2 cursor-pointer",
                                "Apply {detected_scenes.read().len()} Scenes to Cut List"
                            }
                        } else {
                            button {
                                r#type: "button",
                                disabled: *is_detecting.read() || v_path.read().is_empty(),
                                onclick: start_detection,
                                class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] disabled:bg-zinc-800 disabled:text-zinc-600 disabled:border-zinc-700 disabled:opacity-40 text-black rounded-md font-bold text-xs transition-colors flex items-center gap-2 cursor-pointer disabled:cursor-not-allowed",
                                if *is_detecting.read() {
                                    svg { class: "w-3.5 h-3.5 animate-spin shrink-0", width: "14", height: "14", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                        path { d: "M21 12a9 9 0 1 1-6.219-8.56" }
                                    }
                                    "Detecting..."
                                } else {
                                    "Start Detection"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
