use dioxus::prelude::*;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::state::Segment;
use crate::time_utils::format_timecode;

#[derive(Debug, Clone, PartialEq)]
pub struct DetectedInterval {
    pub num: usize,
    pub start: f64,
    pub end: f64,
    pub duration: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DetectedSilenceInterval {
    pub start: f64,
    pub end: f64,
    pub duration: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SilenceSegment {
    pub segment_number: usize,
    pub name: String,
    pub start: f64,
    pub end: f64,
    pub duration: f64,
    pub is_silence: bool,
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

#[component]
fn NumberStepper(
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    decimals: usize,
    unit: String,
    disabled: bool,
    on_change: EventHandler<f64>,
) -> Element {
    let is_focused = use_signal(|| false);
    let local_str = use_signal(|| format!("{:.*}", decimals, value));

    use_effect(use_reactive((&value, &decimals), move |(val, dec)| {
        let mut local_str = local_str;
        if !*is_focused.read() {
            local_str.set(format!("{:.*}", dec, val));
        }
    }));

    let step_value = move |dir: f64| {
        if disabled {
            return;
        }
        let mut local_str = local_str;
        let factor = 10f64.powi(decimals as i32);
        let next_val = ((value + dir * step) * factor).round() / factor;
        let clamped = next_val.clamp(min, max);
        let rounded = (clamped * factor).round() / factor;
        on_change.call(rounded);
        local_str.set(format!("{:.*}", decimals, rounded));
    };

    let commit_str = move || {
        let mut local_str = local_str;
        let parsed = local_str.read().parse::<f64>();
        match parsed {
            Ok(val) => {
                let clamped = val.clamp(min, max);
                let factor = 10f64.powi(decimals as i32);
                let rounded = (clamped * factor).round() / factor;
                on_change.call(rounded);
                local_str.set(format!("{:.*}", decimals, rounded));
            }
            Err(_) => {
                local_str.set(format!("{:.*}", decimals, value));
            }
        }
    };

    let container_cls = if disabled {
        "flex items-center bg-[#101115] border border-zinc-800 rounded-lg overflow-hidden shrink-0 transition-colors opacity-50 pointer-events-none"
    } else {
        "flex items-center bg-[#101115] border border-zinc-800 rounded-lg overflow-hidden shrink-0 focus-within:border-teal-500/60 transition-colors"
    };

    rsx! {
        div { class: "{container_cls}",
            input {
                r#type: "text",
                inputmode: "decimal",
                disabled: disabled,
                value: "{local_str}",
                onfocusin: move |_| {
                    let mut is_focused = is_focused;
                    is_focused.set(true);
                },
                oninput: move |e| {
                    let mut local_str = local_str;
                    local_str.set(e.value());
                    if let Ok(num) = e.value().parse::<f64>() {
                        let clamped = num.clamp(min, max);
                        on_change.call(clamped);
                    }
                },
                onfocusout: move |_| {
                    let mut is_focused = is_focused;
                    is_focused.set(false);
                    commit_str();
                },
                onkeydown: move |e| {
                    if e.key() == Key::Enter {
                        commit_str();
                    } else if e.key() == Key::ArrowUp {
                        step_value(1.0);
                    } else if e.key() == Key::ArrowDown {
                        step_value(-1.0);
                    }
                },
                class: "w-16 px-2.5 py-1.5 text-sm text-right font-semibold text-zinc-100 bg-transparent focus:outline-none",
            }
            span { class: "text-xs text-zinc-400 pr-2.5 pl-0.5 select-none", "{unit}" }
            div { class: "flex flex-col border-l border-zinc-800",
                button {
                    r#type: "button",
                    disabled: disabled || value >= max,
                    onclick: move |_| step_value(1.0),
                    title: "Increase ({step}{unit})",
                    class: "px-1.5 py-0.5 text-zinc-400 hover:text-teal-300 hover:bg-zinc-800 transition disabled:opacity-40 cursor-pointer disabled:cursor-not-allowed",
                    svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                        path { d: "m18 15-6-6-6 6" }
                    }
                }
                button {
                    r#type: "button",
                    disabled: disabled || value <= min,
                    onclick: move |_| step_value(-1.0),
                    title: "Decrease ({step}{unit})",
                    class: "px-1.5 py-0.5 text-zinc-400 hover:text-amber-300 hover:bg-zinc-800 transition border-t border-zinc-800 disabled:opacity-40 cursor-pointer disabled:cursor-not-allowed",
                    svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                        path { d: "m6 9 6 6 6-6" }
                    }
                }
            }
        }
    }
}

#[component]
pub fn SilenceDetectModal(
    video_path: String,
    video_duration: f64,
    on_apply: EventHandler<(Vec<Segment>, bool)>,
    on_close: EventHandler<()>,
) -> Element {
    let mode = use_signal(|| "remove-silence".to_string()); // "remove-silence" or "keep-silence"
    let noise_threshold_db = use_signal(|| -30.0f64);
    let min_silence_duration_sec = use_signal(|| 0.50f64);
    let padding_sec = use_signal(|| 0.15f64);
    let apply_mode = use_signal(|| "replace".to_string()); // "replace" or "append"

    let is_detecting = use_signal(|| false);
    let progress = use_signal(|| 0.0f64);
    let current_time = use_signal(|| 0.0f64);
    let detected_silence_count = use_signal(|| 0usize);
    let silences = use_signal(|| Vec::<SilenceSegment>::new());
    let speeches = use_signal(|| Vec::<SilenceSegment>::new());
    let total_silence_duration = use_signal(|| 0.0f64);
    let error_msg = use_signal(|| None::<String>);
    let has_finished = use_signal(|| false);

    let cancel_flag = use_signal(|| Arc::new(AtomicBool::new(false)));
    let child_pid = use_signal(|| Arc::new(AtomicU32::new(0)));
    let v_path = use_signal(|| video_path.clone());
    let v_dur = video_duration;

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
        let mut progress = progress;
        let mut error_msg = error_msg;
        let mut has_finished = has_finished;
        is_detecting.set(false);
        progress.set(0.0);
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
        let ndb = *noise_threshold_db.read();
        let md = *min_silence_duration_sec.read();
        let pad = *padding_sec.read();
        let flag = cancel_flag.read().clone();
        flag.store(false, Ordering::Relaxed);
        let pid_holder = child_pid.read().clone();

        let mut is_detecting = is_detecting;
        let mut progress = progress;
        let mut current_time = current_time;
        let mut detected_silence_count = detected_silence_count;
        let mut silences = silences;
        let mut speeches = speeches;
        let mut total_silence_duration = total_silence_duration;
        let mut error_msg = error_msg;
        let mut has_finished = has_finished;

        is_detecting.set(true);
        progress.set(0.0);
        crate::media::taskbar::start_standalone("Silence Detection");
        current_time.set(0.0);
        detected_silence_count.set(0);
        silences.set(Vec::new());
        speeches.set(Vec::new());
        total_silence_duration.set(0.0);
        error_msg.set(None);
        has_finished.set(false);

        spawn(async move {
            let mut is_detecting = is_detecting;
            let mut progress = progress;
            let mut current_time = current_time;
            let mut detected_silence_count = detected_silence_count;
            let mut silences = silences;
            let mut speeches = speeches;
            let mut total_silence_duration = total_silence_duration;
            let mut error_msg = error_msg;
            let mut has_finished = has_finished;

            let ffmpeg = crate::media::cutter::get_ffmpeg_path();
            let mut cmd = Command::new(&ffmpeg);

            #[cfg(windows)]
            {
                cmd.creation_flags(0x08000000);
            }

            let filter = format!("silencedetect=noise={:.1}dB:d={:.2}", ndb, md);

            let args = vec![
                "-hide_banner".to_string(),
                "-stats_period".to_string(),
                "0.01".to_string(),
                "-vn".to_string(),
                "-i".to_string(),
                path.clone(),
                "-af".to_string(),
                filter,
                "-f".to_string(),
                "null".to_string(),
                "-".to_string(),
            ];

            let tracked_id = crate::media::command_log::start_command(
                &format!("Silence Detection (noise={:.1}dB, min={:.2}s)", ndb, md),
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

                    let mut sil_list = Vec::<DetectedSilenceInterval>::new();
                    let mut cur_sil_start: Option<f64> = None;

                    while let Ok(Some(line)) = lines.next_line().await {
                        if flag.load(Ordering::Relaxed) {
                            let _ = child.kill().await;
                            break;
                        }

                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }

                        if let Some(pos) = trimmed.find("silence_start:") {
                            let rest = trimmed[pos + 14..].trim_start();
                            let s_str: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                            if let Ok(sec) = s_str.parse::<f64>() {
                                cur_sil_start = Some(sec);
                            }
                        } else if let Some(pos) = trimmed.find("silence_end:") {
                            let rest = trimmed[pos + 12..].trim_start();
                            let s_str: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                            if let Ok(end_sec) = s_str.parse::<f64>() {
                                let start_sec = cur_sil_start.unwrap_or(0.0);
                                if end_sec > start_sec {
                                    let dur_sec = end_sec - start_sec;
                                    sil_list.push(DetectedSilenceInterval {
                                        start: (start_sec * 1000.0).round() / 1000.0,
                                        end: (end_sec * 1000.0).round() / 1000.0,
                                        duration: (dur_sec * 1000.0).round() / 1000.0,
                                    });
                                    detected_silence_count.set(sil_list.len());
                                }
                                cur_sil_start = None;
                            }
                        }

                        if let Some(pos) = trimmed.find("time=") {
                            let rest = &trimmed[pos + 5..];
                            let t_str: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
                            let parts: Vec<&str> = t_str.split(':').collect();
                            if parts.len() == 3 {
                                if let (Ok(h), Ok(m), Ok(s)) = (parts[0].parse::<f64>(), parts[1].parse::<f64>(), parts[2].parse::<f64>()) {
                                    let cur_sec = h * 3600.0 + m * 60.0 + s;
                                    current_time.set(cur_sec);
                                    let pct = if dur > 0.0 { (cur_sec / dur * 100.0).clamp(0.0, 99.5) } else { 0.0 };
                                    progress.set(pct);
                                    crate::media::taskbar::set_standalone_progress(pct / 100.0);
                                }
                            }
                        }
                    }

                    pid_holder.store(0, Ordering::Relaxed);

                    if flag.load(Ordering::Relaxed) {
                        crate::media::taskbar::clear();
                        return;
                    }

                    // Finalize trailing silence interval
                    if let Some(start_sec) = cur_sil_start {
                        if start_sec < dur {
                            let dur_sec = dur - start_sec;
                            if dur_sec >= md {
                                sil_list.push(DetectedSilenceInterval {
                                    start: (start_sec * 1000.0).round() / 1000.0,
                                    end: (dur * 1000.0).round() / 1000.0,
                                    duration: (dur_sec * 1000.0).round() / 1000.0,
                                });
                            }
                        }
                    }

                    sil_list.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));

                    // Invert silences to compute speech intervals
                    let mut raw_speech: Vec<(f64, f64)> = Vec::new();
                    let mut prev_end = 0.0f64;
                    for s in &sil_list {
                        if s.start > prev_end + 0.05 {
                            raw_speech.push((prev_end, s.start));
                        }
                        prev_end = prev_end.max(s.end);
                    }
                    if prev_end < dur - 0.05 {
                        raw_speech.push((prev_end, dur));
                    }

                    // Apply padding
                    let padded_speech: Vec<(f64, f64)> = raw_speech
                        .into_iter()
                        .map(|(st, en)| {
                            (
                                ((st - pad).max(0.0) * 1000.0).round() / 1000.0,
                                ((en + pad).min(dur) * 1000.0).round() / 1000.0,
                            )
                        })
                        .collect();

                    // Merge overlaps caused by padding
                    let mut merged_speech: Vec<(f64, f64)> = Vec::new();
                    for (st, en) in padded_speech {
                        if merged_speech.is_empty() {
                            merged_speech.push((st, en));
                        } else {
                            let last = merged_speech.last_mut().unwrap();
                            if st <= last.1 {
                                last.1 = last.1.max(en);
                            } else {
                                merged_speech.push((st, en));
                            }
                        }
                    }

                    // Filter out speech blips (< 0.1s)
                    let sp_list: Vec<SilenceSegment> = merged_speech
                        .into_iter()
                        .filter(|(st, en)| en - st >= 0.1)
                        .enumerate()
                        .map(|(idx, (st, en))| SilenceSegment {
                            segment_number: idx + 1,
                            name: format!("Speech {}", idx + 1),
                            start: st,
                            end: en,
                            duration: ((en - st) * 1000.0).round() / 1000.0,
                            is_silence: false,
                        })
                        .collect();

                    let silence_segments: Vec<SilenceSegment> = sil_list
                        .iter()
                        .enumerate()
                        .map(|(idx, s)| SilenceSegment {
                            segment_number: idx + 1,
                            name: format!("Silence {}", idx + 1),
                            start: s.start,
                            end: s.end,
                            duration: s.duration,
                            is_silence: true,
                        })
                        .collect();

                    let total_sil_dur = ((sil_list.iter().map(|s| s.duration).sum::<f64>() * 100.0).round()) / 100.0;

                    crate::media::command_log::complete_command(
                        &tracked_id,
                        Some(format!("Detected {} silent interval(s)", sil_list.len())),
                    );

                    detected_silence_count.set(sil_list.len());
                    total_silence_duration.set(total_sil_dur);
                    silences.set(silence_segments);
                    speeches.set(sp_list);
                    progress.set(100.0);
                    crate::media::taskbar::complete();
                    current_time.set(dur);
                    is_detecting.set(false);
                    has_finished.set(true);
                }
                Err(e) => {
                    let err = format!("FFmpeg failed: {}", e);
                    crate::media::command_log::fail_command(&tracked_id, &err, None);
                    crate::media::taskbar::set_error();
                    error_msg.set(Some(err));
                    is_detecting.set(false);
                }
            }
        });
    };

    let is_speech_mode = *mode.read() == "remove-silence";
    let current_segments = if is_speech_mode {
        speeches.read().clone()
    } else {
        silences.read().clone()
    };

    let apply_action = move |_| {
        let is_speech = *mode.read() == "remove-silence";
        let intervals = if is_speech { speeches.read().clone() } else { silences.read().clone() };
        if intervals.is_empty() {
            return;
        }

        let is_replace = *apply_mode.read() == "replace";
        let segs: Vec<Segment> = intervals
            .into_iter()
            .enumerate()
            .map(|(idx, it)| {
                let color = CLIP_PALETTE[idx % CLIP_PALETTE.len()];
                Segment::new(
                    &format!("sil-{}", idx + 1),
                    &it.name,
                    it.start,
                    it.end,
                    color,
                )
            })
            .collect();

        on_apply.call((segs, is_replace));
        on_close.call(());
    };

    let total_sil_dur = *total_silence_duration.read();
    let silence_percentage = if v_dur > 0.0 {
        ((total_sil_dur / v_dur) * 100.0).round() as u64
    } else {
        0
    };

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4 select-none",
            onclick: move |_| handle_close(),
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-xl max-w-5xl xl:max-w-6xl w-full shadow-2xl overflow-hidden flex flex-col h-[780px] max-h-[92vh]",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-6 py-4 border-b border-zinc-800 flex items-center justify-between shrink-0",
                    div {
                        h2 { class: "text-base font-semibold text-zinc-100", "Remove silence" }
                        p { class: "text-xs text-zinc-400 mt-0.5", "Find quiet sections and turn them into clean cut-list clips." }
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| handle_close(),
                        class: "p-2 text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-lg transition-colors cursor-pointer",
                        "aria-label": "Close",
                        svg { class: "w-5 h-5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            path { d: "M18 6 6 18" }
                            path { d: "m6 6 12 12" }
                        }
                    }
                }

                div { class: "grid grid-cols-1 md:grid-cols-[0.96fr_1.2fr] flex-1 min-h-0 overflow-hidden",

                    section { class: "p-6 bg-[#15161a] border-b md:border-b-0 md:border-r border-zinc-800 overflow-y-auto",
                        div { class: "flex items-center gap-2 text-base font-semibold text-zinc-100",
                            svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                line { x1: "21", x2: "14", y1: "4", y2: "4" }
                                line { x1: "10", x2: "3", y1: "4", y2: "4" }
                                line { x1: "21", x2: "12", y1: "12", y2: "12" }
                                line { x1: "8", x2: "3", y1: "12", y2: "12" }
                                line { x1: "21", x2: "16", y1: "20", y2: "20" }
                                line { x1: "12", x2: "3", y1: "20", y2: "20" }
                                line { x1: "14", x2: "14", y1: "2", y2: "6" }
                                line { x1: "8", x2: "8", y1: "10", y2: "14" }
                                line { x1: "16", x2: "16", y1: "18", y2: "22" }
                            }
                            "Scan settings"
                        }
                        p { class: "text-sm text-zinc-400 mt-1 mb-5", "Tune how HybridCut identifies silent pauses." }

                        div { class: "grid grid-cols-2 gap-2.5 mb-5",
                            button {
                                r#type: "button",
                                disabled: *is_detecting.read(),
                                onclick: move |_| {
                                    let mut mode = mode;
                                    mode.set("remove-silence".to_string());
                                },
                                class: if *mode.read() == "remove-silence" {
                                    "p-3.5 rounded-lg border text-left transition-colors bg-zinc-800 border-zinc-600 shadow-sm cursor-pointer"
                                } else {
                                    "p-3.5 rounded-lg border text-left transition-colors bg-[#101115] border-zinc-800 hover:border-zinc-700 cursor-pointer"
                                },
                                div { class: "flex justify-between items-center",
                                    if *mode.read() == "remove-silence" {
                                        svg { class: "w-3.5 h-3.5 text-teal-300", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                            path { d: "M20 6 9 17l-5-5" }
                                        }
                                    }
                                }
                                p { class: "text-sm font-semibold text-zinc-100 mt-2", "Keep speech" }
                                p { class: "text-xs text-zinc-400 mt-0.5", "Create jump-cuts" }
                            }

                            button {
                                r#type: "button",
                                disabled: *is_detecting.read(),
                                onclick: move |_| {
                                    let mut mode = mode;
                                    mode.set("keep-silence".to_string());
                                },
                                class: if *mode.read() == "keep-silence" {
                                    "p-3.5 rounded-lg border text-left transition-colors bg-zinc-800 border-zinc-600 shadow-sm cursor-pointer"
                                } else {
                                    "p-3.5 rounded-lg border text-left transition-colors bg-[#101115] border-zinc-800 hover:border-zinc-700 cursor-pointer"
                                },
                                div { class: "flex justify-between items-center",
                                    if *mode.read() == "keep-silence" {
                                        svg { class: "w-3.5 h-3.5 text-teal-300", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                            path { d: "M20 6 9 17l-5-5" }
                                        }
                                    }
                                }
                                p { class: "text-sm font-semibold text-zinc-100 mt-2", "Keep silence" }
                                p { class: "text-xs text-zinc-400 mt-0.5", "Inspect dead air" }
                            }
                        }

                        div { class: "bg-[#101115] border border-zinc-800 rounded-lg p-4",
                            div { class: "py-4 first:pt-0 last:pb-0 border-b border-zinc-800 last:border-b-0",
                                div { class: "mb-2.5",
                                    p { class: "text-sm font-semibold text-zinc-100", "Silence threshold" }
                                    p { class: "text-xs text-zinc-400 mt-0.5", "Anything below this level is quiet." }
                                }
                                div { class: "flex items-center gap-3",
                                    input {
                                        r#type: "range",
                                        min: "-50",
                                        max: "-15",
                                        step: "1",
                                        disabled: *is_detecting.read(),
                                        value: "{noise_threshold_db}",
                                        oninput: move |e| {
                                            if let Ok(val) = e.value().parse::<f64>() {
                                                let mut noise_threshold_db = noise_threshold_db;
                                                noise_threshold_db.set(val);
                                            }
                                        },
                                        class: "flex-1 accent-teal-500 cursor-pointer",
                                    }
                                    NumberStepper {
                                        value: *noise_threshold_db.read(),
                                        min: -60.0,
                                        max: -10.0,
                                        step: 1.0,
                                        decimals: 0,
                                        unit: "dB".to_string(),
                                        disabled: *is_detecting.read(),
                                        on_change: move |v| {
                                            let mut noise_threshold_db = noise_threshold_db;
                                            noise_threshold_db.set(v);
                                        },
                                    }
                                }
                            }

                            div { class: "py-4 first:pt-0 last:pb-0 border-b border-zinc-800 last:border-b-0",
                                div { class: "mb-2.5",
                                    p { class: "text-sm font-semibold text-zinc-100", "Minimum pause" }
                                    p { class: "text-xs text-zinc-400 mt-0.5", "Ignore silence shorter than this." }
                                }
                                div { class: "flex items-center gap-3",
                                    input {
                                        r#type: "range",
                                        min: "0.1",
                                        max: "2.5",
                                        step: "0.05",
                                        disabled: *is_detecting.read(),
                                        value: "{min_silence_duration_sec}",
                                        oninput: move |e| {
                                            if let Ok(val) = e.value().parse::<f64>() {
                                                let mut min_silence_duration_sec = min_silence_duration_sec;
                                                min_silence_duration_sec.set(val);
                                            }
                                        },
                                        class: "flex-1 accent-teal-500 cursor-pointer",
                                    }
                                    NumberStepper {
                                        value: *min_silence_duration_sec.read(),
                                        min: 0.1,
                                        max: 5.0,
                                        step: 0.05,
                                        decimals: 2,
                                        unit: "s".to_string(),
                                        disabled: *is_detecting.read(),
                                        on_change: move |v| {
                                            let mut min_silence_duration_sec = min_silence_duration_sec;
                                            min_silence_duration_sec.set(v);
                                        },
                                    }
                                }
                            }

                            div { class: "py-4 first:pt-0 last:pb-0 border-b border-zinc-800 last:border-b-0",
                                div { class: "mb-2.5",
                                    p { class: "text-sm font-semibold text-zinc-100", "Speech padding" }
                                    p { class: "text-xs text-zinc-400 mt-0.5", "Protects the edge of each spoken phrase." }
                                }
                                div { class: "flex items-center gap-3",
                                    input {
                                        r#type: "range",
                                        min: "0",
                                        max: "0.5",
                                        step: "0.02",
                                        disabled: *is_detecting.read(),
                                        value: "{padding_sec}",
                                        oninput: move |e| {
                                            if let Ok(val) = e.value().parse::<f64>() {
                                                let mut padding_sec = padding_sec;
                                                padding_sec.set(val);
                                            }
                                        },
                                        class: "flex-1 accent-teal-500 cursor-pointer",
                                    }
                                    NumberStepper {
                                        value: *padding_sec.read(),
                                        min: 0.0,
                                        max: 1.0,
                                        step: 0.02,
                                        decimals: 2,
                                        unit: "s".to_string(),
                                        disabled: *is_detecting.read(),
                                        on_change: move |v| {
                                            let mut padding_sec = padding_sec;
                                            padding_sec.set(v);
                                        },
                                    }
                                }
                            }
                        }
                    }

                    section { class: "p-6 flex flex-col h-full min-h-0",
                        div { class: "flex items-center gap-2 text-base font-semibold text-zinc-100 shrink-0",
                            svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                path { d: "m3 17 2 2 4-4" }
                                path { d: "m3 7 2 2 4-4" }
                                path { d: "M13 6h8" }
                                path { d: "M13 12h8" }
                                path { d: "M13 18h8" }
                            }
                            "Detection results"
                        }
                        p { class: "text-sm text-zinc-400 mt-1 mb-4 shrink-0", "Review the scan, then add the generated clips to your cut list." }

                        div { class: "flex items-center justify-between p-3.5 bg-[#101115] border border-zinc-800 rounded-lg mb-4 shrink-0",
                            div {
                                p { class: "text-sm font-semibold text-zinc-100", "Cut-list placement" }
                                p { class: "text-xs text-zinc-400 mt-0.5", "Choose what happens when you apply results." }
                            }
                            div { class: "flex p-1 bg-zinc-900 rounded-md gap-1",
                                button {
                                    r#type: "button",
                                    disabled: *is_detecting.read(),
                                    onclick: move |_| {
                                        let mut apply_mode = apply_mode;
                                        apply_mode.set("replace".to_string());
                                    },
                                    class: if *apply_mode.read() == "replace" {
                                        "px-3.5 py-1.5 text-xs font-semibold rounded transition-colors cursor-pointer bg-zinc-800 text-zinc-100"
                                    } else {
                                        "px-3.5 py-1.5 text-xs font-semibold rounded transition-colors cursor-pointer text-zinc-400 hover:text-zinc-200"
                                    },
                                    "Replace"
                                }
                                button {
                                    r#type: "button",
                                    disabled: *is_detecting.read(),
                                    onclick: move |_| {
                                        let mut apply_mode = apply_mode;
                                        apply_mode.set("append".to_string());
                                    },
                                    class: if *apply_mode.read() == "append" {
                                        "px-3.5 py-1.5 text-xs font-semibold rounded transition-colors cursor-pointer bg-zinc-800 text-zinc-100"
                                    } else {
                                        "px-3.5 py-1.5 text-xs font-semibold rounded transition-colors cursor-pointer text-zinc-400 hover:text-zinc-200"
                                    },
                                    "Append"
                                }
                            }
                        }

                        if *is_detecting.read() {
                            div { class: "p-3.5 rounded-xl border border-zinc-800 bg-[#101115] space-y-2 mb-4 shrink-0",
                                div { class: "flex items-center justify-between text-xs",
                                    div { class: "flex items-center gap-2 font-semibold text-emerald-400 truncate",
                                        svg { class: "w-3.5 h-3.5 animate-spin shrink-0", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                            path { d: "M21 12a9 9 0 1 1-6.219-8.56" }
                                        }
                                        span { class: "truncate", "Scanning audio track" }
                                    }
                                    span { class: "font-semibold text-xs text-emerald-400", "{progress.read().round() as u32}%" }
                                }
                                div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                                    div {
                                        class: "h-full rounded-full bg-teal-500 transition-all duration-300",
                                        style: "width: {*progress.read():.1}%",
                                    }
                                }
                                div { class: "flex justify-between items-center text-sm font-medium",
                                    span { class: "text-zinc-300",
                                        "{format_timecode(*current_time.read(), false)} / {format_timecode(v_dur, false)}"
                                    }
                                    span { class: "text-teal-400 font-semibold", "{*detected_silence_count.read()} pauses found" }
                                }
                            }
                        }

                        if let Some(err) = error_msg.read().as_ref() {
                            div { class: "p-3.5 bg-[#101115] border border-zinc-800 rounded-lg flex gap-2.5 text-rose-200 shrink-0 mb-4",
                                svg { class: "w-4 h-4 shrink-0 mt-0.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                    circle { cx: "12", cy: "12", r: "10" }
                                    line { x1: "12", x2: "12", y1: "8", y2: "12" }
                                    line { x1: "12", x2: "12.01", y1: "16", y2: "16" }
                                }
                                div {
                                    p { class: "text-sm font-semibold", "Scan failed" }
                                    p { class: "text-xs text-rose-300/80 mt-1 whitespace-pre-wrap", "{err}" }
                                }
                            }
                        }

                        if *has_finished.read() && !*is_detecting.read() {
                            div { class: "flex-1 flex flex-col min-h-0",
                                div { class: "grid grid-cols-3 gap-2.5 mb-3 shrink-0",
                                    div { class: "p-3 bg-[#101115] border border-zinc-800 rounded-lg",
                                        p { class: "text-xs text-zinc-400 font-semibold", "Pauses" }
                                        p { class: "text-base font-semibold text-zinc-100 mt-1", "{*detected_silence_count.read()}" }
                                    }
                                    div { class: "p-3 bg-[#101115] border border-zinc-800 rounded-lg",
                                        p { class: "text-xs text-zinc-400 font-semibold", "Dead air" }
                                        p { class: "text-base font-semibold text-zinc-100 mt-1", "{format_timecode(total_sil_dur, false)}" }
                                    }
                                    div { class: "p-3 bg-[#101115] border border-zinc-800 rounded-lg",
                                        p { class: "text-xs text-zinc-400 font-semibold", "Removed" }
                                        p { class: "text-base font-semibold text-zinc-100 mt-1", "{silence_percentage}%" }
                                    }
                                }

                                if !current_segments.is_empty() {
                                    div { class: "border border-zinc-800 rounded-lg overflow-y-auto bg-[#101115] flex-1 min-h-0 divide-y divide-zinc-800",
                                        for seg in current_segments.iter() {
                                            div { key: "{seg.segment_number}", class: "px-4 py-3 flex items-center justify-between gap-4 hover:bg-zinc-800/40 transition-colors",
                                                div { class: "flex items-center gap-2.5 min-w-0",
                                                    if seg.is_silence {
                                                        svg { class: "w-4 h-4 text-zinc-400 shrink-0", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                                            polygon { points: "11 5 6 9 2 9 2 15 6 15 11 19 11 5" }
                                                            line { x1: "22", x2: "16", y1: "9", y2: "15" }
                                                            line { x1: "16", x2: "22", y1: "9", y2: "15" }
                                                        }
                                                    } else {
                                                        svg { class: "w-4 h-4 text-teal-400 shrink-0", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                                            path { d: "M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Z" }
                                                            path { d: "M19 10v2a7 7 0 0 1-14 0v-2" }
                                                            line { x1: "12", x2: "12", y1: "19", y2: "22" }
                                                        }
                                                    }
                                                    span { class: "text-sm font-medium text-zinc-200 truncate", "{seg.name}" }
                                                }
                                                span { class: "text-sm text-zinc-300 whitespace-nowrap",
                                                    "{format_timecode(seg.start, true)} - {format_timecode(seg.end, true)}"
                                                }
                                                span { class: "text-sm text-zinc-100 font-medium w-14 text-right",
                                                    "{seg.duration:.2}s"
                                                }
                                            }
                                        }
                                    }
                                } else {
                                    div { class: "p-5 bg-[#101115] border border-zinc-800 rounded-lg text-center text-sm text-zinc-400",
                                        "No silence was found. Raise the threshold or lower the minimum pause duration."
                                    }
                                }
                            }
                        } else if !*is_detecting.read() && error_msg.read().is_none() {
                            div { class: "flex-1 min-h-0 flex flex-col items-center justify-center text-center border border-dashed border-zinc-800 rounded-lg px-8",
                                div { class: "w-10 h-10 rounded-lg bg-zinc-900 flex items-center justify-center mb-3",
                                    svg { class: "w-4 h-4 text-zinc-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                        polygon { points: "11 5 6 9 2 9 2 15 6 15 11 19 11 5" }
                                        line { x1: "22", x2: "16", y1: "9", y2: "15" }
                                        line { x1: "16", x2: "22", y1: "9", y2: "15" }
                                    }
                                }
                                p { class: "text-sm font-medium text-zinc-200", "Ready to scan" }
                                p { class: "text-xs text-zinc-400 mt-1.5 max-w-[260px]", "Run a detection scan to review quiet intervals before changing your timeline." }
                            }
                        }
                    }
                }

                div { class: "px-6 py-4 border-t border-zinc-800 bg-[#141519] flex items-center justify-between gap-3 shrink-0",
                    div {
                        if *is_detecting.read() {
                            button {
                                r#type: "button",
                                onclick: move |_| cancel_detection(),
                                class: "px-3.5 py-2 text-xs font-semibold text-rose-300 hover:bg-zinc-700 rounded-md transition-colors flex items-center gap-1.5 cursor-pointer",
                                "Cancel scan"
                            }
                        } else if *has_finished.read() && !current_segments.is_empty() {
                            button {
                                r#type: "button",
                                onclick: start_detection,
                                class: "px-3.5 py-2 text-xs font-semibold text-zinc-300 hover:text-white hover:bg-zinc-800 rounded-md transition-colors flex items-center gap-1.5 cursor-pointer border border-zinc-700",
                                "Re-scan"
                            }
                        } else {
                            span { class: "text-sm text-zinc-300 font-medium",
                                if !video_path.is_empty() { "Ready to scan audio" } else { "No video loaded" }
                            }
                        }
                    }

                    div { class: "flex gap-2.5",
                        button {
                            r#type: "button",
                            disabled: *is_detecting.read(),
                            onclick: move |_| handle_close(),
                            class: "px-4 py-2 text-sm font-semibold text-zinc-300 hover:text-white hover:bg-zinc-800 rounded-md disabled:opacity-40 transition-colors cursor-pointer",
                            "Close"
                        }
                        if *has_finished.read() && !current_segments.is_empty() {
                            button {
                                r#type: "button",
                                onclick: apply_action,
                                class: "px-5 py-2.5 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md text-sm font-bold flex gap-1.5 items-center transition-colors cursor-pointer",
                                "Apply {current_segments.len()} clips"
                            }
                        } else {
                            button {
                                r#type: "button",
                                disabled: *is_detecting.read() || video_path.is_empty(),
                                onclick: start_detection,
                                class: "px-5 py-2.5 bg-[#e2ff22] hover:bg-[#a7cb12] disabled:bg-zinc-800 disabled:text-zinc-600 disabled:border-zinc-700 disabled:opacity-40 disabled:cursor-not-allowed text-black rounded-md text-sm font-bold flex gap-1.5 items-center transition-colors cursor-pointer",
                                if *is_detecting.read() {
                                    svg { class: "w-4 h-4 animate-spin", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                        path { d: "M21 12a9 9 0 1 1-6.219-8.56" }
                                    }
                                    "Scanning..."
                                } else {
                                    "Start detection"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
