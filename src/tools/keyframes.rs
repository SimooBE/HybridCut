use dioxus::prelude::*;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

#[derive(Clone, Copy, PartialEq)]
enum ScanState {
    Idle,
    Scanning,
    Done,
    Failed,
}

/// Reads the video stream's packet index with ffprobe (no decoding) and returns every keyframe time.
/// Returns an empty list when cancelled. Also used for the automatic scan when a video loads.
pub async fn scan_keyframes(
    path: String,
    duration: f64,
    cancel: Arc<AtomicBool>,
    mut progress: Signal<f64>,
) -> Result<Vec<f64>, String> {
    let ffprobe = crate::media::probe::get_ffprobe_path();
    let args: Vec<String> = vec![
        "-v".into(),
        "error".into(),
        "-select_streams".into(),
        "v:0".into(),
        "-show_entries".into(),
        "packet=pts_time,dts_time,flags:format=start_time".into(),
        "-of".into(),
        "compact=p=0".into(),
        path.clone(),
    ];
    let log_id = crate::media::command_log::start_command(
        "Scan Keyframes",
        &ffprobe.to_string_lossy(),
        &args,
        None,
    );

    let mut cmd = Command::new(&ffprobe);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x08000000);
    }
    cmd.args(&args);
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::null());
    cmd.kill_on_drop(true);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let err = format!("Could not start ffprobe: {}", e);
            crate::media::command_log::fail_command(&log_id, &err, None);
            return Err(err);
        }
    };
    let stdout = match child.stdout.take() {
        Some(s) => s,
        None => {
            crate::media::command_log::fail_command(&log_id, "No ffprobe output", None);
            return Err("ffprobe returned no output.".to_string());
        }
    };

    let mut lines = BufReader::new(stdout).lines();
    let mut keyframes: Vec<f64> = Vec::new();
    // Files like .ts don't start at 0; timeline time (and ffmpeg -ss) count from the file start.
    let mut file_start = 0.0f64;
    let mut last_report = 0.0f64;
    let report_step = (duration / 200.0).max(0.25);

    while let Ok(Some(line)) = lines.next_line().await {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill().await;
            crate::media::command_log::fail_command(&log_id, "Cancelled", None);
            return Ok(Vec::new());
        }
        // Line format: pts_time=1.001000|dts_time=0.967633|flags=K__
        let mut pts: Option<f64> = None;
        let mut dts: Option<f64> = None;
        let mut is_key = false;
        for field in line.split('|') {
            if let Some((k, v)) = field.split_once('=') {
                match k {
                    "pts_time" => pts = v.parse().ok(),
                    "dts_time" => dts = v.parse().ok(),
                    "flags" => is_key = v.contains('K'),
                    "start_time" => file_start = v.parse().unwrap_or(0.0),
                    _ => {}
                }
            }
        }
        if let Some(t) = pts.or(dts) {
            if is_key {
                keyframes.push(t);
            }
            if duration > 0.0 && t - last_report >= report_step && t >= file_start {
                last_report = t;
                progress.set((t / duration * 100.0).clamp(0.0, 99.0));
            }
        }
    }

    let status = child.wait().await;
    if cancel.load(Ordering::Relaxed) {
        crate::media::command_log::fail_command(&log_id, "Cancelled", None);
        return Ok(Vec::new());
    }
    match status {
        Ok(st) if st.success() => {}
        _ => {
            crate::media::command_log::fail_command(&log_id, "ffprobe failed", None);
            return Err("ffprobe could not read this file.".to_string());
        }
    }

    // The format section (start_time) is printed after the packets, so shift at the end.
    if file_start.abs() > 1e-6 {
        for k in keyframes.iter_mut() {
            *k = (*k - file_start).max(0.0);
        }
    }
    keyframes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    keyframes.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    if keyframes.is_empty() {
        crate::media::command_log::fail_command(&log_id, "No keyframes found", None);
        return Err("No keyframes found in the video stream.".to_string());
    }
    crate::media::command_log::complete_command(
        &log_id,
        Some(format!("{} keyframes", keyframes.len())),
    );
    progress.set(100.0);
    Ok(keyframes)
}

/// (average gap, longest gap) in seconds, including the gap from the last keyframe to the end.
fn gap_stats(keyframes: &[f64], duration: f64) -> (f64, f64) {
    if keyframes.is_empty() {
        return (0.0, 0.0);
    }
    let mut longest = (duration - keyframes[keyframes.len() - 1]).max(0.0);
    for w in keyframes.windows(2) {
        longest = longest.max(w[1] - w[0]);
    }
    let average = if keyframes.len() > 1 {
        (keyframes[keyframes.len() - 1] - keyframes[0]) / (keyframes.len() - 1) as f64
    } else {
        duration
    };
    (average, longest)
}

#[component]
pub fn KeyframeScanModal(
    video_path: String,
    duration: f64,
    existing: Vec<f64>,
    on_scanned: EventHandler<Vec<f64>>,
    on_close: EventHandler<()>,
) -> Element {
    let has_existing = !existing.is_empty();
    let mut state = use_signal(move || if has_existing { ScanState::Done } else { ScanState::Idle });
    let mut keyframes = use_signal(|| existing.clone());
    let progress = use_signal(|| 0.0f64);
    let mut error_msg = use_signal(|| None::<String>);
    let mut cancel_flag = use_signal(|| Arc::new(AtomicBool::new(false)));

    let start_scan = {
        let video_path = video_path.clone();
        move |_| {
            let path = video_path.clone();
            let flag = Arc::new(AtomicBool::new(false));
            cancel_flag.set(flag.clone());
            let mut prog = progress;
            prog.set(0.0);
            error_msg.set(None);
            state.set(ScanState::Scanning);
            spawn(async move {
                let result = scan_keyframes(path, duration, flag.clone(), prog).await;
                if flag.load(Ordering::Relaxed) {
                    state.set(ScanState::Idle);
                    return;
                }
                match result {
                    Ok(list) => {
                        keyframes.set(list.clone());
                        on_scanned.call(list);
                        state.set(ScanState::Done);
                    }
                    Err(e) => {
                        error_msg.set(Some(e));
                        state.set(ScanState::Failed);
                    }
                }
            });
        }
    };

    let cancel_scan = move |_| {
        cancel_flag.read().store(true, Ordering::Relaxed);
        state.set(ScanState::Idle);
    };

    let close = move |_| {
        if *state.peek() == ScanState::Scanning {
            cancel_flag.read().store(true, Ordering::Relaxed);
        }
        on_close.call(());
    };

    let cur_state = *state.read();
    let pct = *progress.read();
    let count = keyframes.read().len();
    let (avg_gap, max_gap) = gap_stats(&keyframes.read(), duration);

    let ghost = "px-4 py-2 text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md text-xs font-medium transition cursor-pointer";
    let secondary = "px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer";
    let primary = "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black font-semibold rounded-md text-xs transition cursor-pointer";

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4 select-none",
            onclick: close.clone(),
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden flex flex-col",
                style: "max-width: 460px;",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-6 py-4 border-b border-zinc-800 flex items-center justify-between",
                    div {
                        h3 { class: "text-sm font-semibold text-zinc-100", "Scan Keyframes" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Finds every keyframe in the video." }
                    }
                    button {
                        r#type: "button",
                        class: "text-zinc-400 hover:text-white p-1.5 rounded-md hover:bg-zinc-800 transition cursor-pointer",
                        onclick: close.clone(),
                        svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round",
                            path { d: "M18 6 6 18" }
                            path { d: "m6 6 12 12" }
                        }
                    }
                }

                div { class: "p-6 text-xs",
                    match cur_state {
                        ScanState::Idle => rsx! {
                            p { class: "text-[12px] text-zinc-400 leading-relaxed",
                                "Lossless exports can only start on a keyframe. After the scan, keyframes are marked on the timeline and the export panel can tell whether your cuts fall on them."
                            }
                        },
                        ScanState::Scanning => rsx! {
                            div { class: "space-y-2.5",
                                div { class: "flex items-center justify-between",
                                    span { class: "font-medium text-zinc-200", "Scanning…" }
                                    span { class: "tabular-nums font-semibold text-teal-400", "{pct.round() as u32}%" }
                                }
                                div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                                    div {
                                        class: "h-full rounded-full bg-teal-500 transition-all duration-300",
                                        style: "width: {pct.clamp(0.0, 100.0):.1}%;",
                                    }
                                }
                            }
                        },
                        ScanState::Done => rsx! {
                            div { class: "space-y-4",
                                div { class: "grid grid-cols-3 gap-2",
                                    div { class: "border border-zinc-800 rounded-md p-3",
                                        p { class: "text-[11px] text-zinc-500", "Keyframes" }
                                        p { class: "text-sm font-semibold text-zinc-100 tabular-nums mt-0.5", "{count}" }
                                    }
                                    div { class: "border border-zinc-800 rounded-md p-3",
                                        p { class: "text-[11px] text-zinc-500", "Average gap" }
                                        p { class: "text-sm font-semibold text-zinc-100 tabular-nums mt-0.5", "{avg_gap:.2} s" }
                                    }
                                    div { class: "border border-zinc-800 rounded-md p-3",
                                        p { class: "text-[11px] text-zinc-500", "Longest gap" }
                                        p { class: "text-sm font-semibold text-zinc-100 tabular-nums mt-0.5", "{max_gap:.2} s" }
                                    }
                                }
                                p { class: "text-[12px] text-zinc-400", "Keyframes are marked on the timeline." }
                            }
                        },
                        ScanState::Failed => rsx! {
                            div { class: "p-3 bg-[#101115] border border-zinc-800 rounded-md text-rose-200",
                                "{error_msg.read().clone().unwrap_or_else(|| \"Scan failed.\".to_string())}"
                            }
                        },
                    }
                }

                div { class: "px-6 py-4 border-t border-zinc-800 bg-[#141519] flex items-center justify-end gap-2",
                    match cur_state {
                        ScanState::Idle => rsx! {
                            button { r#type: "button", class: "{ghost}", onclick: close.clone(), "Cancel" }
                            button { r#type: "button", class: "{primary}", onclick: start_scan.clone(), "Start scan" }
                        },
                        ScanState::Scanning => rsx! {
                            button { r#type: "button", class: "{ghost}", onclick: cancel_scan, "Cancel" }
                        },
                        ScanState::Done => rsx! {
                            button { r#type: "button", class: "{secondary}", onclick: start_scan.clone(), "Scan again" }
                            button { r#type: "button", class: "{primary}", onclick: close.clone(), "Done" }
                        },
                        ScanState::Failed => rsx! {
                            button { r#type: "button", class: "{secondary}", onclick: start_scan.clone(), "Try again" }
                            button { r#type: "button", class: "{primary}", onclick: close.clone(), "Close" }
                        },
                    }
                }
            }
        }
    }
}
