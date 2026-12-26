use dioxus::prelude::*;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use super::scene::{number_after, stop_scan, CLIP_PALETTE};
use super::silence::clips_between;
use crate::components::modals::settings_modal::general_tab::Choice;
use crate::state::Segment;
use crate::time_utils::format_timecode;
use crate::tools::modal::{options, Row, Slider, ToolProgressBar};

const LIST_ROWS: usize = 300;

type Span = (f64, f64);

#[derive(Clone, Debug, Default, PartialEq)]
struct Found {
    black: Vec<Span>,
    frozen: Vec<Span>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    black: bool,
    start: f64,
    end: f64,
}

impl Part {
    fn key(&self) -> (bool, u64) {
        (self.black, (self.start * 1000.0).round() as u64)
    }
}

fn read_line(line: &str, found: &mut Found, frozen_since: &mut Option<f64>) -> bool {
    if let (Some(start), Some(end)) = (number_after(line, "black_start:"), number_after(line, "black_end:")) {
        found.black.push((start, end));
    } else if let Some(start) = number_after(line, "freeze_start: ") {
        *frozen_since = Some(start);
    } else if let Some(end) = number_after(line, "freeze_end: ") {
        found.frozen.push((frozen_since.take().unwrap_or(0.0), end));
    } else {
        return false;
    }
    true
}

fn list_parts(found: &Found, show: &str, shortest: f64, duration: f64) -> Vec<Part> {
    let to_end = |end: f64| if duration - end < 0.1 { duration } else { end };
    let mut parts = Vec::new();
    if show != "frozen" {
        parts.extend(found.black.iter().map(|(start, end)| Part { black: true, start: *start, end: to_end(*end) }));
    }
    if show != "black" {
        for (start, end) in &found.frozen {
            let mut from = *start;
            for (black_start, black_end) in found.black.iter().filter(|b| b.1 > *start && b.0 < *end) {
                parts.push(Part { black: false, start: from, end: *black_start });
                from = from.max(*black_end);
            }
            parts.push(Part { black: false, start: from, end: to_end(*end) });
        }
    }
    parts.retain(|p| p.end - p.start >= shortest - 0.001);
    parts.sort_by(|a, b| a.start.total_cmp(&b.start));
    parts
}

async fn scan(
    path: String,
    duration: f64,
    tolerance: String,
    cancelled: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
    mut progress: Signal<f64>,
    mut found: Signal<Found>,
) -> Result<bool, String> {
    let (black, noise) = match tolerance.as_str() {
        "low" => (0.05, -70),
        "high" => (0.18, -45),
        _ => (0.10, -60),
    };
    let filters = format!(
        "scale='min(640,iw)':-2:flags=fast_bilinear,format=yuv420p,blackdetect=d=0.1:pix_th={black},freezedetect=n={noise}dB:d=0.1"
    );
    let ffmpeg = crate::media::cutter::get_ffmpeg_path();
    let args: Vec<String> = [
        "-hide_banner", "-nostats", "-progress", "pipe:2", "-i", &path, "-map", "0:V:0", "-vf", &filters, "-f", "null", "-",
    ]
    .map(String::from)
    .to_vec();
    let log_id =
        crate::media::command_log::start_command("Detect Black & Freeze Frames", &ffmpeg.to_string_lossy(), &args, None);

    let mut cmd = Command::new(&ffmpeg);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x08000000);
    }
    cmd.args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            let err = format!("Could not start FFmpeg: {e}");
            crate::media::command_log::fail_command(&log_id, &err, None);
            return Err(err);
        }
    };
    child_pid.store(child.id().unwrap_or(0), Ordering::Relaxed);

    let mut now = Found::default();
    let mut frozen_since = None;
    let mut last_lines: Vec<String> = Vec::new();
    if let Some(stderr) = child.stderr.take() {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(micros) = line.strip_prefix("out_time_us=") {
                if let Ok(micros) = micros.trim().parse::<f64>() {
                    let percent = (micros / 1_000_000.0 / duration.max(0.1) * 100.0).clamp(0.0, 99.0);
                    progress.set(percent);
                    crate::media::taskbar::set_standalone_progress(percent / 100.0);
                    if *found.peek() != now {
                        found.set(now.clone());
                    }
                }
            } else if !read_line(&line, &mut now, &mut frozen_since) && (line.contains(' ') || !line.contains('=')) {
                if last_lines.len() == 20 {
                    last_lines.remove(0);
                }
                last_lines.push(line);
            }
        }
    }
    let success = child.wait().await.is_ok_and(|s| s.success());
    child_pid.store(0, Ordering::Relaxed);
    if cancelled.load(Ordering::Relaxed) {
        crate::media::command_log::fail_command(&log_id, "Cancelled", None);
        return Ok(false);
    }
    if !success {
        let message = "This video can't be scanned. Command History shows why.";
        crate::media::command_log::fail_command(&log_id, message, Some(last_lines.join("\n")));
        return Err(message.to_string());
    }
    if let Some(start) = frozen_since {
        now.frozen.push((start, duration));
    }
    found.set(now);
    crate::media::command_log::complete_command(&log_id, None);
    Ok(true)
}

#[component]
pub fn BlackFreezeDetectModal(
    video_path: String,
    video_duration: f64,
    on_apply: EventHandler<Vec<Segment>>,
    on_close: EventHandler<()>,
) -> Element {
    let mut show = use_signal(|| "both".to_string());
    let mut shortest = use_signal(|| 0.5f64);
    let mut tolerance = use_signal(|| "normal".to_string());
    let mut make = use_signal(|| "rest".to_string());
    let mut found = use_signal(Found::default);
    let mut unticked = use_signal(Vec::<(bool, u64)>::new);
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
        let (cancelled, child_pid, path) = (cancelled.clone(), child_pid.clone(), video_path.clone());
        move |_| {
            cancelled.store(false, Ordering::Relaxed);
            is_scanning.set(true);
            progress.set(0.0);
            found.set(Found::default());
            unticked.set(Vec::new());
            error_msg.set(None);
            crate::media::taskbar::start_standalone("Detect Black & Freeze Frames");
            let (path, cancelled, child_pid) = (path.clone(), cancelled.clone(), child_pid.clone());
            let level = tolerance.peek().clone();
            spawn(async move {
                match scan(path, video_duration, level, cancelled, child_pid, progress, found).await {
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
    let done = *scanned.read() && !scanning;
    let parts = list_parts(&found.read(), &show.read(), *shortest.read(), video_duration);
    let ticked: Vec<Part> = parts.iter().filter(|p| !unticked.read().contains(&p.key())).copied().collect();
    let only_parts = *make.read() == "parts";
    let clips: Vec<Span> = if ticked.is_empty() {
        Vec::new()
    } else if only_parts {
        ticked.iter().map(|p| (p.start, p.end)).collect()
    } else {
        let spans: Vec<Span> = ticked.iter().map(|p| (p.start, p.end)).collect();
        clips_between(&spans, 0.0, video_duration)
    };
    let count = clips.len();
    let (black_count, frozen_count) =
        (parts.iter().filter(|p| p.black).count(), parts.iter().filter(|p| !p.black).count());
    let summary = format!("{black_count} black, {frozen_count} frozen");
    let create_clips = {
        let (clips, ticked) = (clips.clone(), ticked.clone());
        move |_| {
            let segs: Vec<Segment> = clips
                .iter()
                .enumerate()
                .map(|(i, (start, end))| {
                    let kind = match (only_parts, ticked.get(i)) {
                        (true, Some(part)) if part.black => "Black",
                        (true, Some(_)) => "Frozen",
                        _ => "Clip",
                    };
                    Segment::new(
                        &format!("bf-{}", i + 1),
                        &format!("{} {}", kind, i + 1),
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
    let tick_all = {
        let parts = parts.clone();
        move |_| {
            let all = parts.iter().all(|p| !unticked.peek().contains(&p.key()));
            unticked.set(if all { parts.iter().map(Part::key).collect() } else { Vec::new() });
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
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Detect Black & Freeze Frames" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Finds parts that are black or stand still, and replaces the clips you have now" }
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
                        Row { label: "Find",
                            Choice {
                                options: options(&[("both", "Both"), ("black", "Black"), ("frozen", "Frozen")]),
                                value: "{show}",
                                on_change: move |v| show.set(v),
                            }
                        }
                        Row { label: "Shortest part", hint: "Shorter ones are not listed",
                            Slider {
                                value: *shortest.read(),
                                min: 0.1,
                                max: 5.0,
                                step: 0.1,
                                text: "{shortest.read():.1} s",
                                on_change: move |v| shortest.set(v),
                            }
                        }
                        Row { label: "Tolerance", hint: "Choose High if the video has noise and parts are missed",
                            Choice {
                                options: options(&[("low", "Low"), ("normal", "Normal"), ("high", "High")]),
                                value: "{tolerance}",
                                on_change: move |v: String| {
                                    if !*is_scanning.peek() && *tolerance.peek() != v {
                                        tolerance.set(v);
                                        scanned.set(false);
                                    }
                                },
                            }
                        }
                        if done {
                            Row { label: "Make clips of",
                                Choice {
                                    options: options(&[("rest", "Everything else"), ("parts", "Only these parts")]),
                                    value: "{make}",
                                    on_change: move |v| make.set(v),
                                }
                            }
                        }
                    }

                    if scanning {
                        ToolProgressBar { label: "Scanning the video", progress: *progress.read(), detail: "{summary}" }
                    } else if let Some(err) = error_msg.read().as_ref() {
                        p { class: "text-xs text-rose-300 select-text", "{err}" }
                    } else if done {
                        div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800 overflow-y-auto text-xs tabular-nums", style: "height: 224px;",
                            if parts.is_empty() {
                                p { class: "px-4 py-2 text-zinc-400", "Nothing found. Try a shorter part or a higher tolerance." }
                            } else {
                                label { class: "px-4 py-2 flex items-center gap-4 cursor-pointer text-zinc-400",
                                    input { r#type: "checkbox", class: "w-3.5 h-3.5 shrink-0", checked: ticked.len() == parts.len(), onchange: tick_all }
                                    "All"
                                }
                            }
                            for part in parts.iter().take(LIST_ROWS).copied() {
                                label {
                                    key: "{part.key():?}",
                                    class: "px-4 py-2 flex items-center gap-4 cursor-pointer",
                                    input {
                                        r#type: "checkbox",
                                        class: "w-3.5 h-3.5 shrink-0",
                                        checked: !unticked.read().contains(&part.key()),
                                        onchange: move |_| {
                                            let mut list = unticked.write();
                                            match list.iter().position(|k| *k == part.key()) {
                                                Some(i) => { list.remove(i); }
                                                None => list.push(part.key()),
                                            }
                                        },
                                    }
                                    span { class: "w-16 text-zinc-500", if part.black { "Black" } else { "Frozen" } }
                                    span { class: "flex-1 text-zinc-200", "{format_timecode(part.start, true)} to {format_timecode(part.end, true)}" }
                                    span { class: "text-zinc-400", "{part.end - part.start:.2} s" }
                                }
                            }
                            if parts.len() > LIST_ROWS {
                                p { class: "px-4 py-2 text-zinc-400", "And {parts.len() - LIST_ROWS} more" }
                            }
                        }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-between gap-4 shrink-0",
                    p { class: "text-xs text-zinc-400 min-w-0 tabular-nums",
                        if done && !parts.is_empty() { "{summary}" }
                    }
                    div { class: "flex items-center gap-2 shrink-0",
                        if scanning {
                            button { r#type: "button", onclick: move |_| stop_scan(&cancelled, &child_pid), class: "{quiet_button}", "Cancel" }
                        } else {
                            button { r#type: "button", onclick: move |_| on_close.call(()), class: "{quiet_button}", "Close" }
                        }
                        if done && !parts.is_empty() {
                            button { r#type: "button", onclick: start_scan, class: "{quiet_button}", "Scan Again" }
                            button { r#type: "button", disabled: count == 0, onclick: create_clips, class: "{main_button}",
                                if count == 0 { "Create Clips" } else if count == 1 { "Create 1 Clip" } else { "Create {count} Clips" }
                            }
                        } else {
                            button { r#type: "button", disabled: scanning, onclick: start_scan, class: "{main_button}",
                                if done { "Scan Again" } else { "Start Scan" }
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
    fn reads_the_scan_output() {
        let (mut found, mut since) = (Found::default(), None);
        for line in [
            "[freezedetect @ 0x1] lavfi.freezedetect.freeze_start: 5",
            "[blackdetect @ 0x1] black_start:5 black_end:7 black_duration:2",
            "[freezedetect @ 0x1] lavfi.freezedetect.freeze_end: 7",
            "[freezedetect @ 0x1] lavfi.freezedetect.freeze_start: 24.96",
        ] {
            assert!(read_line(line, &mut found, &mut since));
        }
        assert!(!read_line("frame=10", &mut found, &mut since));
        assert_eq!(found, Found { black: vec![(5.0, 7.0)], frozen: vec![(5.0, 7.0)] });
        assert_eq!(since, Some(24.96));
    }

    #[test]
    fn black_parts_are_not_listed_as_frozen_too() {
        let found = Found { black: vec![(5.0, 7.0)], frozen: vec![(4.0, 7.0), (15.0, 18.0), (20.0, 20.2)] };
        let spans = |show: &str, shortest: f64| -> Vec<(bool, f64, f64)> {
            list_parts(&found, show, shortest, 30.0).iter().map(|p| (p.black, p.start, p.end)).collect()
        };
        assert_eq!(spans("both", 0.5), [(false, 4.0, 5.0), (true, 5.0, 7.0), (false, 15.0, 18.0)]);
        assert_eq!(spans("black", 0.5), [(true, 5.0, 7.0)]);
        assert_eq!(spans("frozen", 0.1).len(), 3);
        assert_eq!(list_parts(&Found { black: vec![(28.0, 29.96)], frozen: Vec::new() }, "both", 0.5, 30.0)[0].end, 30.0);
    }
}
