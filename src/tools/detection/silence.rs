use dioxus::prelude::*;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use super::scene::{number_after, stop_scan, CLIP_PALETTE};
use crate::state::Segment;
use crate::time_utils::format_timecode;
use crate::tools::modal::{Row, Slider, ToolProgressBar};

/// Rows shown in the list. A long recording can have thousands of clips.
const LIST_ROWS: usize = 300;

/// The loudest point (dB) of one short piece of sound, and when that piece starts.
type Level = (f64, f32);

/// Pauses where everything is quieter than `below_db` for at least `min_pause` seconds.
fn find_pauses(levels: &[Level], below_db: f64, min_pause: f64, duration: f64) -> Vec<(f64, f64)> {
    let mut pauses = Vec::new();
    let mut start = None;
    for (time, db) in levels {
        if (*db as f64) < below_db {
            start = start.or(Some(*time));
        } else if let Some(s) = start.take() {
            pauses.push((s, *time));
        }
    }
    // Silent until the last sound: until the end of the video.
    if let Some(s) = start {
        pauses.push((s, duration));
    }
    pauses.retain(|(s, e)| e - s >= min_pause);
    pauses
}

/// The clips between the pauses, each one `extra` seconds longer on both sides.
fn clips_between(pauses: &[(f64, f64)], extra: f64, duration: f64) -> Vec<(f64, f64)> {
    let mut parts = Vec::new();
    let mut from = 0.0f64;
    for (start, end) in pauses {
        if *start > from + 0.05 {
            parts.push((from, *start));
        }
        from = from.max(*end);
    }
    if from < duration - 0.05 {
        parts.push((from, duration));
    }
    let mut clips: Vec<(f64, f64)> = Vec::new();
    for (start, end) in parts {
        let (start, end) = ((start - extra).max(0.0), (end + extra).min(duration));
        match clips.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => clips.push((start, end)),
        }
    }
    clips.retain(|(start, end)| end - start >= 0.1);
    clips
}

/// Measures the sound level all along the video, so every setting can be changed afterwards
/// without a new scan. False: cancelled.
async fn scan_levels(
    path: String,
    duration: f64,
    cancelled: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
    mut progress: Signal<f64>,
    mut levels: Signal<Vec<Level>>,
) -> Result<bool, String> {
    let ffmpeg = crate::media::cutter::get_ffmpeg_path();
    // 441 samples: about a hundredth of a second.
    let args: Vec<String> = [
        "-hide_banner", "-nostats", "-vn", "-i", &path, "-af",
        "asetnsamples=n=441,astats=metadata=1:reset=1:measure_perchannel=none:measure_overall=Peak_level,ametadata=print:key=lavfi.astats.Overall.Peak_level:file=-:direct=1",
        "-f", "null", "-",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    let tracked_id = crate::media::command_log::start_command("Remove Silence", &ffmpeg.to_string_lossy(), &args, None);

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

    let output = child.stderr.take().map(|stderr| {
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            let mut last = std::collections::VecDeque::new();
            while let Ok(Some(line)) = lines.next_line().await {
                last.push_back(line);
                if last.len() > 40 {
                    last.pop_front();
                }
            }
            Vec::from(last).join("\n")
        })
    });

    // Two lines for every piece: its time, then its level.
    let mut new_levels: Vec<Level> = Vec::new();
    let mut time = None;
    let mut shown = std::time::Instant::now();
    if let Some(stdout) = child.stdout.take() {
        let mut lines = BufReader::new(stdout).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(t) = number_after(&line, "pts_time:") {
                time = Some(t);
            } else if let (Some(t), Some((_, db))) = (time.take(), line.split_once("Peak_level=")) {
                // Complete silence is written as "-inf".
                new_levels.push((t, db.trim().parse().unwrap_or(f32::NEG_INFINITY)));
                if shown.elapsed().as_millis() >= 200 {
                    shown = std::time::Instant::now();
                    levels.write().append(&mut new_levels);
                    if duration > 0.0 {
                        let pct = (t / duration * 100.0).clamp(0.0, 99.0);
                        progress.set(pct);
                        crate::media::taskbar::set_standalone_progress(pct / 100.0);
                    }
                }
            }
        }
    }
    levels.write().append(&mut new_levels);
    let success = child.wait().await.map(|s| s.success()).unwrap_or(false);
    child_pid.store(0, Ordering::Relaxed);
    let output = match output {
        Some(task) => task.await.unwrap_or_default(),
        None => String::new(),
    };
    if cancelled.load(Ordering::Relaxed) {
        crate::media::command_log::fail_command(&tracked_id, "Cancelled", None);
        return Ok(false);
    }
    if !success || levels.peek().is_empty() {
        crate::media::command_log::fail_command(&tracked_id, &output, None);
        return Err(if success || output.contains("does not contain any stream") {
            "This video has no sound.".to_string()
        } else {
            "This video can't be scanned. Command History shows why.".to_string()
        });
    }
    crate::media::command_log::complete_command(&tracked_id, None);
    Ok(true)
}

fn length_text(seconds: f64) -> String {
    if seconds < 60.0 { format!("{:.1} s", seconds) } else { format_timecode(seconds, false) }
}

#[component]
pub fn SilenceDetectModal(
    video_path: String,
    video_duration: f64,
    on_apply: EventHandler<Vec<Segment>>,
    on_close: EventHandler<()>,
) -> Element {
    let mut below_db = use_signal(|| -30.0f64);
    let mut min_pause = use_signal(|| 0.50f64);
    let mut extra = use_signal(|| 0.15f64);
    let mut levels = use_signal(Vec::<Level>::new);
    let mut is_scanning = use_signal(|| false);
    let mut scanned = use_signal(|| false);
    let mut progress = use_signal(|| 0.0f64);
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
            levels.set(Vec::new());
            error_msg.set(None);
            crate::media::taskbar::start_standalone("Remove Silence");
            let (path, cancelled, child_pid) = (video_path.clone(), cancelled.clone(), child_pid.clone());
            spawn(async move {
                match scan_levels(path, video_duration, cancelled, child_pid, progress, levels).await {
                    Ok(true) => {
                        crate::media::taskbar::complete();
                        scanned.set(true);
                    }
                    Ok(false) => crate::media::taskbar::clear(),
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
    let done = *scanned.read();
    let pauses = find_pauses(&levels.read(), *below_db.read(), *min_pause.read(), video_duration);
    let clips = if pauses.is_empty() { Vec::new() } else { clips_between(&pauses, *extra.read(), video_duration) };
    let count = clips.len();
    let removed = (video_duration - clips.iter().map(|(start, end)| end - start).sum::<f64>()).max(0.0);
    let clips_text = if count == 1 { "1 clip".to_string() } else { format!("{} clips", count) };

    let create_clips = {
        let clips = clips.clone();
        move |_| {
            let segs: Vec<Segment> = clips
                .iter()
                .enumerate()
                .map(|(i, (start, end))| {
                    Segment::new(
                        &format!("sil-{}", i + 1),
                        &format!("Clip {}", i + 1),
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
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Remove Silence" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Makes clips of everything between the pauses and replaces the clips you have now" }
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
                        Row { label: "Silent below", hint: "Move it to the right to find more silence",
                            Slider {
                                value: *below_db.read(),
                                min: -60.0,
                                max: -10.0,
                                step: 1.0,
                                text: "{below_db.read():.0} dB",
                                on_change: move |v| below_db.set(v),
                            }
                        }
                        Row { label: "Shortest pause", hint: "Shorter pauses stay in the video",
                            Slider {
                                value: *min_pause.read(),
                                min: 0.10,
                                max: 5.0,
                                step: 0.05,
                                text: "{min_pause.read():.2} s",
                                on_change: move |v| min_pause.set(v),
                            }
                        }
                        Row { label: "Extra time", hint: "Around each clip, so no word is cut off",
                            Slider {
                                value: *extra.read(),
                                min: 0.0,
                                max: 1.0,
                                step: 0.05,
                                text: "{extra.read():.2} s",
                                on_change: move |v| extra.set(v),
                            }
                        }
                    }

                    if scanning {
                        ToolProgressBar { label: "Scanning the sound", progress: *progress.read(), detail: "{clips_text} found" }
                    } else if let Some(err) = error_msg.read().as_ref() {
                        p { class: "text-xs text-rose-300 select-text", "{err}" }
                    } else if done {
                        // Always the same height: a slider must not move away while it is dragged.
                        div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800 overflow-y-auto text-xs tabular-nums", style: "height: 224px;",
                            if pauses.is_empty() {
                                p { class: "px-4 py-2 text-zinc-400", "No silence found. Move the first slider to the right, or choose a shorter pause." }
                            } else if count == 0 {
                                p { class: "px-4 py-2 text-zinc-400", "The entire video is silent. Move the first slider to the left." }
                            }
                            for (i, (start, end)) in clips.iter().take(LIST_ROWS).enumerate() {
                                div { key: "{i}", class: "px-4 py-2 flex items-center gap-4",
                                    span { class: "w-16 text-zinc-500", "Clip {i + 1}" }
                                    span { class: "flex-1 text-zinc-200", "{format_timecode(*start, true)} to {format_timecode(*end, true)}" }
                                    span { class: "text-zinc-400", "{end - start:.2} s" }
                                }
                            }
                            if count > LIST_ROWS {
                                p { class: "px-4 py-2 text-zinc-400", "And {count - LIST_ROWS} more" }
                            }
                        }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-between gap-4 shrink-0",
                    p { class: "text-xs text-zinc-400 min-w-0 tabular-nums",
                        if done && !scanning && count > 0 { "Removes {length_text(removed)} of silence" }
                    }
                    div { class: "flex items-center gap-2 shrink-0",
                        if scanning {
                            button { r#type: "button", onclick: move |_| stop_scan(&cancelled, &child_pid), class: "{quiet_button}", "Cancel" }
                        } else {
                            button { r#type: "button", onclick: move |_| on_close.call(()), class: "{quiet_button}", "Close" }
                        }
                        if done {
                            button { r#type: "button", disabled: count == 0, onclick: create_clips, class: "{main_button}",
                                if count == 0 { "Create Clips" } else if count == 1 { "Create 1 Clip" } else { "Create {count} Clips" }
                            }
                        } else {
                            button { r#type: "button", disabled: scanning, onclick: start_scan, class: "{main_button}", "Find Silence" }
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

    /// Levels every 0.01 s: loud (-10 dB), except in the given parts (-50 dB).
    fn levels(duration: f64, quiet: &[(f64, f64)]) -> Vec<Level> {
        (0..(duration * 100.0) as usize)
            .map(|i| i as f64 / 100.0)
            .map(|t| (t, if quiet.iter().any(|q| t >= q.0 && t < q.1) { -50.0 } else { -10.0 }))
            .collect()
    }

    #[test]
    fn pauses_follow_the_settings() {
        let l = levels(20.0, &[(5.0, 8.0), (12.0, 12.3), (18.0, 20.0)]);
        assert_eq!(find_pauses(&l, -30.0, 0.5, 20.0), [(5.0, 8.0), (18.0, 20.0)]);
        assert_eq!(find_pauses(&l, -30.0, 0.2, 20.0).len(), 3);
        assert!(find_pauses(&l, -55.0, 0.5, 20.0).is_empty());
        assert_eq!(find_pauses(&l, -5.0, 0.5, 20.0), [(0.0, 20.0)]);
    }

    #[test]
    fn clips_are_between_the_pauses() {
        assert_eq!(clips_between(&[(5.0, 8.0), (18.0, 20.0)], 0.0, 20.0), [(0.0, 5.0), (8.0, 18.0)]);
        assert_eq!(clips_between(&[(5.0, 8.0)], 0.5, 20.0), [(0.0, 5.5), (7.5, 20.0)]);
        // The extra time fills a short pause: one clip.
        assert_eq!(clips_between(&[(5.0, 5.6)], 0.5, 20.0), [(0.0, 20.0)]);
        assert!(clips_between(&[(0.0, 20.0)], 0.15, 20.0).is_empty());
    }
}
