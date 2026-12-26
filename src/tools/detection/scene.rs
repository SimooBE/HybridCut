use dioxus::prelude::*;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::state::Segment;
use crate::time_utils::format_timecode;
use crate::tools::modal::{Row, Slider, ToolProgressBar};

pub(super) const CLIP_PALETTE: [&str; 10] = [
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

/// Smaller changes than this are not scene changes, and the slider starts here.
const LOWEST_SCORE: f64 = 0.05;

/// Start and end of every scene. `changes`: time and score (0 to 1) of every change the scan
/// found, in order; only those above `sensitivity` count. Empty when there is no scene change.
fn scenes_from_changes(changes: &[(f64, f64)], sensitivity: f64, total_duration: f64) -> Vec<(f64, f64)> {
    let mut edges = vec![0.0];
    for (time, score) in changes {
        if *score > sensitivity && *time > edges[edges.len() - 1] && *time < total_duration {
            edges.push(*time);
        }
    }
    if edges.len() == 1 {
        return Vec::new();
    }
    edges.push(total_duration);
    edges.windows(2).map(|w| (w[0], w[1])).collect()
}

/// The number after `key` in a line of FFmpeg output.
pub(super) fn number_after(line: &str, key: &str) -> Option<f64> {
    let rest = &line[line.find(key)? + key.len()..];
    rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<String>().parse().ok()
}

/// Ends a running scan.
pub(super) fn stop_scan(cancelled: &AtomicBool, child_pid: &AtomicU32) {
    cancelled.store(true, Ordering::Relaxed);
    let pid = child_pid.swap(0, Ordering::Relaxed);
    if pid == 0 {
        return;
    }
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
        let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).spawn();
    }
    crate::media::taskbar::clear();
}

/// Reads the entire video once and returns every change of picture above LOWEST_SCORE, with its
/// score, so the sensitivity can be changed afterwards without a new scan. None: cancelled.
/// `so_far` gets what is found while the scan runs.
async fn scan_changes(
    path: String,
    duration: f64,
    cancelled: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
    mut progress: Signal<f64>,
    mut so_far: Signal<Vec<(f64, f64)>>,
) -> Result<Option<Vec<(f64, f64)>>, String> {
    let ffmpeg = crate::media::cutter::get_ffmpeg_path();
    let filter = format!(
        "[0:v]split=2[scenescan][progressclock];[scenescan]select='gt(scene,{:.2})',metadata=print:file=-:direct=1,nullsink;[progressclock]fps=10,showinfo[progress]",
        LOWEST_SCORE
    );
    let args: Vec<String> = [
        "-hide_banner", "-stats_period", "0.01", "-i", &path, "-filter_complex", &filter, "-map", "[progress]", "-f", "null", "-",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    let tracked_id = crate::media::command_log::start_command("Scene Detection", &ffmpeg.to_string_lossy(), &args, None);

    let mut cmd = Command::new(&ffmpeg);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd.args(&args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            let err = format!("Could not start FFmpeg: {}", e);
            crate::media::command_log::fail_command(&tracked_id, &err, None);
            return Err(err);
        }
    };
    child_pid.store(child.id().unwrap_or(0), Ordering::Relaxed);

    let (prog_tx, mut prog_rx) = tokio::sync::mpsc::unbounded_channel::<f64>();
    let last_lines = child.stderr.take().map(|stderr| {
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            let mut last = std::collections::VecDeque::new();
            while let Ok(Some(line)) = lines.next_line().await {
                if line.contains("showinfo") {
                    if let Some(sec) = number_after(&line, "pts_time:") {
                        let _ = prog_tx.send(sec);
                    }
                } else {
                    last.push_back(line);
                    if last.len() > 40 {
                        last.pop_front();
                    }
                }
            }
            Vec::from(last).join("\n")
        })
    });

    // Two lines for every change: its time, then its score.
    let mut changes = Vec::new();
    let mut time = None;
    let mut shown = std::time::Instant::now();
    if let Some(stdout) = child.stdout.take() {
        let mut lines = BufReader::new(stdout).lines();
        loop {
            tokio::select! {
                line = lines.next_line() => match line {
                    Ok(Some(line)) => {
                        if let Some(t) = number_after(&line, "pts_time:") {
                            time = Some(t);
                        } else if let (Some(t), Some(score)) = (time, number_after(&line, "scene_score=")) {
                            changes.push((t, score));
                            time = None;
                            // At most 10 times per second: a busy video can have thousands.
                            if shown.elapsed().as_millis() >= 100 {
                                shown = std::time::Instant::now();
                                so_far.set(changes.clone());
                            }
                        }
                    }
                    // Only when everything is read: no change at the end can be missed.
                    _ => break,
                },
                Some(sec) = prog_rx.recv() => {
                    if duration > 0.0 {
                        let pct = (sec / duration * 100.0).clamp(0.0, 99.0).floor();
                        if pct > *progress.peek() {
                            progress.set(pct);
                            if so_far.peek().len() != changes.len() {
                                so_far.set(changes.clone());
                            }
                            crate::media::taskbar::set_standalone_progress(pct / 100.0);
                        }
                    }
                }
            }
        }
    }
    let success = child.wait().await.map(|s| s.success()).unwrap_or(false);
    child_pid.store(0, Ordering::Relaxed);
    let output = match last_lines {
        Some(task) => task.await.unwrap_or_default(),
        None => String::new(),
    };
    if cancelled.load(Ordering::Relaxed) {
        crate::media::command_log::fail_command(&tracked_id, "Cancelled", None);
        return Ok(None);
    }
    if !success {
        crate::media::command_log::fail_command(&tracked_id, &output, None);
        return Err("This video can't be scanned. Command History shows why.".to_string());
    }
    crate::media::command_log::complete_command(&tracked_id, Some(format!("{} changes found", changes.len())));
    Ok(Some(changes))
}

#[component]
pub fn SceneDetectModal(
    video_path: String,
    video_duration: f64,
    on_apply: EventHandler<Vec<Segment>>,
    on_close: EventHandler<()>,
) -> Element {
    let mut sensitivity = use_signal(|| 0.30f64);
    let mut is_scanning = use_signal(|| false);
    let mut progress = use_signal(|| 0.0f64);
    let mut so_far = use_signal(Vec::<(f64, f64)>::new);
    // Every change in the video, once it has been scanned.
    let mut changes = use_signal(|| None::<Vec<(f64, f64)>>);
    let mut error_msg = use_signal(|| None::<String>);

    let cancelled = use_hook(|| Arc::new(AtomicBool::new(false)));
    let child_pid = use_hook(|| Arc::new(AtomicU32::new(0)));
    use_drop({
        let (cancelled, child_pid) = (cancelled.clone(), child_pid.clone());
        move || stop_scan(&cancelled, &child_pid)
    });

    let start_scan = {
        let (cancelled, child_pid) = (cancelled.clone(), child_pid.clone());
        move |_| {
            cancelled.store(false, Ordering::Relaxed);
            is_scanning.set(true);
            progress.set(0.0);
            so_far.set(Vec::new());
            error_msg.set(None);
            crate::media::taskbar::start_standalone("Scene Detection");
            let (path, cancelled, child_pid) = (video_path.clone(), cancelled.clone(), child_pid.clone());
            spawn(async move {
                match scan_changes(path, video_duration, cancelled, child_pid, progress, so_far).await {
                    Ok(Some(found)) => {
                        crate::media::taskbar::complete();
                        changes.set(Some(found));
                    }
                    Ok(None) => crate::media::taskbar::clear(),
                    Err(e) => {
                        crate::media::taskbar::set_error();
                        error_msg.set(Some(e));
                    }
                }
                is_scanning.set(false);
            });
        }
    };

    let scanning = *is_scanning.read();
    let scanned = changes.read().is_some();
    let scenes = match changes.read().as_ref() {
        Some(found) => scenes_from_changes(found, *sensitivity.read(), video_duration),
        None => Vec::new(),
    };
    let count = scenes.len();
    let summary = if scanned { "Move the slider to find more or fewer" } else { "" };

    let create_clips = {
        let scenes = scenes.clone();
        move |_| {
            let segs: Vec<Segment> = scenes
                .iter()
                .enumerate()
                .map(|(i, (start, end))| {
                    Segment::new(
                        &format!("scene-{}", i + 1),
                        &format!("Scene {:02}", i + 1),
                        *start,
                        *end,
                        CLIP_PALETTE[i % CLIP_PALETTE.len()],
                    )
                })
                .collect();
            on_apply.call(segs);
            on_close.call(());
        }
    };
    let quiet_button = "px-4 py-2 text-xs font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer";
    let main_button = "px-4 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black disabled:opacity-40 disabled:cursor-not-allowed rounded-md text-xs font-bold transition cursor-pointer";

    rsx! {
        div {
            class: "fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4 select-none",
            onclick: move |_| {
                if !scanning {
                    on_close.call(());
                }
            },
            div {
                class: "bg-[#18191d] border border-zinc-700/80 shadow-2xl overflow-hidden flex flex-col w-full max-w-2xl max-h-[90vh] rounded-xl",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-5 py-3.5 border-b border-zinc-800 bg-[#15161a] flex items-center justify-between shrink-0",
                    div {
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Scene Detection" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Makes a clip of every scene and replaces the clips you have now" }
                    }
                    button {
                        r#type: "button",
                        class: "w-7 h-7 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer",
                        title: "Close",
                        onclick: move |_| on_close.call(()),
                        svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "p-5 space-y-4 overflow-y-auto",
                    div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                        Row { label: "Sensitivity", hint: "A lower number finds more scenes",
                            Slider {
                                value: *sensitivity.read(),
                                min: LOWEST_SCORE,
                                max: 0.80,
                                step: 0.01,
                                text: "{sensitivity.read():.2}",
                                on_change: move |v| sensitivity.set(v),
                            }
                        }
                    }

                    if scanning {
                        ToolProgressBar {
                            label: "Scanning the video",
                            progress: *progress.read(),
                            detail: format!("{} clips found", scenes_from_changes(&so_far.read(), *sensitivity.read(), video_duration).len()),
                        }
                    } else if let Some(err) = error_msg.read().as_ref() {
                        p { class: "text-xs text-rose-300 select-text", "{err}" }
                    } else if scanned {
                        // Always the same height: the slider must not move away while it is dragged.
                        div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800 overflow-y-auto text-xs tabular-nums", style: "height: 224px;",
                            if count == 0 {
                                p { class: "px-4 py-2 text-zinc-400", "No scene changes found. Try a lower number." }
                            }
                            for (i, (start, end)) in scenes.iter().enumerate() {
                                div { key: "{i}", class: "px-4 py-2 flex items-center gap-4",
                                    span { class: "w-16 text-zinc-500", "Scene {i + 1}" }
                                    span { class: "flex-1 text-zinc-200", "{format_timecode(*start, true)} to {format_timecode(*end, true)}" }
                                    span { class: "text-zinc-400", "{end - start:.2} s" }
                                }
                            }
                        }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-between gap-4 shrink-0",
                    p { class: "text-xs text-zinc-400 min-w-0", "{summary}" }
                    div { class: "flex items-center gap-2 shrink-0",
                        if scanning {
                            button { r#type: "button", onclick: move |_| stop_scan(&cancelled, &child_pid), class: "{quiet_button}", "Cancel" }
                        } else {
                            button { r#type: "button", onclick: move |_| on_close.call(()), class: "{quiet_button}", "Close" }
                        }
                        if scanned {
                            button { r#type: "button", disabled: count == 0, onclick: create_clips, class: "{main_button}",
                                if count == 0 { "Create Clips" } else { "Create {count} Clips" }
                            }
                        } else {
                            button { r#type: "button", disabled: scanning, onclick: start_scan, class: "{main_button}", "Find Scenes" }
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
    fn slider_picks_the_scenes() {
        let changes = [(6.0, 0.58), (10.0, 0.12), (15.0, 1.0), (24.0, 0.9)];
        assert_eq!(scenes_from_changes(&changes, 0.3, 24.0), [(0.0, 6.0), (6.0, 15.0), (15.0, 24.0)]);
        assert_eq!(scenes_from_changes(&changes, 0.1, 24.0).len(), 4);
        assert_eq!(scenes_from_changes(&changes, 0.7, 24.0), [(0.0, 15.0), (15.0, 24.0)]);
        assert!(scenes_from_changes(&[(10.0, 0.12)], 0.3, 24.0).is_empty());
    }

    #[test]
    fn numbers_are_read_from_the_output() {
        assert_eq!(number_after("frame:0    pts:92160   pts_time:6", "pts_time:"), Some(6.0));
        assert_eq!(number_after("lavfi.scene_score=0.580489", "scene_score="), Some(0.580489));
        assert_eq!(number_after("nothing", "scene_score="), None);
    }
}
