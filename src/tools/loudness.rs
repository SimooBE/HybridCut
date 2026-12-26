use dioxus::prelude::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use crate::components::export_panel::sanitize_filename;
use crate::components::modals::clips_modal::NumberField;
use crate::components::modals::settings_modal::general_tab::Choice;
use crate::state::VideoMetadata;
use crate::tools::audio_track::encoder_for;
use crate::tools::detection::scene::stop_scan;
use crate::tools::extract_audio::run_step;
use crate::tools::gif::delete_soon;
use crate::tools::modal::{options, Row, ToolProgressBar};

pub const TARGETS: &[(&str, &str, f64, f64)] = &[
    ("web", "Online videos (-14 LUFS)", -14.0, -1.0),
    ("speech", "Speech (-16 LUFS)", -16.0, -1.0),
    ("eu", "TV in Europe (-23 LUFS)", -23.0, -1.0),
    ("us", "TV in the US (-24 LUFS)", -24.0, -2.0),
];
const CLOSE_ENOUGH: f64 = 0.3;
const MOST_SQUASHED: f64 = 5.0;
const EVEN_OUT: &str = "dynaudnorm=f=400:g=21:m=20:p=0.8:r=0.2";

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub codec: String,
    pub channels: u32,
    pub rate: u32,
}

impl Track {
    pub fn all(video: &VideoMetadata) -> Vec<Track> {
        video
            .streams
            .iter()
            .filter(|s| s.codec_type == "audio")
            .map(|s| Track {
                codec: s.codec_name.to_lowercase(),
                channels: s.channels.unwrap_or(2),
                rate: s.sample_rate.filter(|r| *r > 0).unwrap_or(48000),
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Change {
    before: f64,
    after: f64,
}

struct Job {
    source: String,
    ext: String,
    duration: f64,
    tracks: Vec<Track>,
    target: f64,
    peak: f64,
    even: bool,
    out_file: PathBuf,
}

pub fn encoder(ext: &str, track: &Track) -> (String, String) {
    let codec = track.codec.as_str();
    let many = track.channels > 2;
    let same = match codec {
        "aac" | "ac3" | "eac3" | "alac" | "flac" | "mp2" | "wmav2" => Some(codec),
        "mp3" => Some("libmp3lame"),
        "opus" => Some("libopus"),
        "vorbis" => Some("libvorbis"),
        "pcm_bluray" | "pcm_dvd" => None,
        c if c.starts_with("pcm_") => Some(codec),
        _ => None,
    };
    let name = same.unwrap_or_else(|| encoder_for(ext, "").map_or("aac", |(name, _, _)| name));
    let bitrate = match name {
        "libopus" => if many { "384k" } else { "192k" },
        "aac" | "ac3" | "eac3" | "libvorbis" => if many { "448k" } else { "256k" },
        "libmp3lame" | "mp2" | "wmav2" => "256k",
        _ => "",
    };
    (name.to_string(), bitrate.to_string())
}

fn limiter(peak: f64) -> String {
    format!("alimiter=limit={:.4}:attack=5:release=50:level=false:latency=true", 10f64.powf((peak - 0.5) / 20.0))
}

fn read_summary(output: &str) -> Option<(f64, f64)> {
    let summary = &output[output.rfind("Integrated loudness:")?..];
    let number = |name: &str| {
        summary.lines().find_map(|l| l.trim().strip_prefix(name)?.split_whitespace().next()?.parse::<f64>().ok())
    };
    Some((number("I:")?, number("Peak:").unwrap_or(0.0)))
}

fn next_gain(tries: &[(f64, f64)], target: f64) -> f64 {
    let (gain, got) = tries[tries.len() - 1];
    let mut slope = 0.6;
    if tries.len() > 1 {
        let (old_gain, old_got) = tries[tries.len() - 2];
        if (gain - old_gain).abs() > 0.01 {
            slope = ((got - old_got) / (gain - old_gain)).clamp(0.15, 1.0);
        }
    }
    gain + ((target - got) / slope).clamp(-12.0, 12.0)
}

fn next_try(tries: &[(f64, f64)], target: f64, loudness: Option<f64>) -> Option<f64> {
    let (gain, got) = tries[tries.len() - 1];
    if let Some(loudness) = loudness {
        let squashed = loudness + gain - got;
        if squashed > MOST_SQUASHED + 1.0 {
            return Some(gain - (squashed - MOST_SQUASHED) * 1.5);
        }
        if squashed > MOST_SQUASHED - 1.5 && got < target {
            return None;
        }
    }
    if (got - target).abs() < CLOSE_ENOUGH { None } else { Some(next_gain(tries, target)) }
}

fn measure_args(job: &Job, track: usize, filters: &str) -> Vec<String> {
    let mut args: Vec<String> = ["-hide_banner", "-nostats", "-progress", "pipe:2"].map(String::from).to_vec();
    args.extend(crate::media::cutter::copy_input_fixes(&job.source));
    args.extend(["-i".to_string(), job.source.clone(), "-map".to_string(), format!("0:a:{track}")]);
    args.extend(["-af".to_string(), filters.to_string()]);
    args.extend(["-f", "null", "-"].map(String::from));
    args
}

pub fn find_filter(
    source: &str,
    duration: f64,
    place: usize,
    track: &Track,
    target: f64,
    mut run: impl FnMut(&[String], f64, f64) -> Result<String, String>,
) -> Result<Option<String>, String> {
    const TRIES: usize = 4;
    let peak_limit = TARGETS.iter().find(|t| t.2 == target).map_or(-1.0, |t| t.3);
    let job = Job {
        source: source.to_string(),
        ext: String::new(),
        duration,
        tracks: Vec::new(),
        target,
        peak: peak_limit,
        even: false,
        out_file: PathBuf::new(),
    };
    let length = 1.0 / (TRIES + 1) as f64;
    let mut measure = |filters: &str, number: usize| {
        let mut args = measure_args(&job, place, filters);
        if let Some(pipe) = args.iter_mut().find(|a| *a == "pipe:2") {
            *pipe = "pipe:1".to_string();
        }
        let output = run(&args, number as f64 * length, length)?;
        read_summary(&output).ok_or_else(|| "The loudness could not be measured.".to_string())
    };

    let (loudness, peak) = measure("ebur128=peak=true:framelog=quiet", 0)?;
    if !loudness.is_finite() || loudness <= -69.9 || (loudness - target).abs() < CLOSE_ENOUGH {
        return Ok(None);
    }
    let mut gain = target - loudness;
    let limit = peak + gain > peak_limit;
    if limit {
        let mut tries = Vec::new();
        for number in 1..=TRIES {
            let chain = format!("volume={gain:.2}dB,{},ebur128=framelog=quiet", limiter(peak_limit));
            let (got, _) = measure(&chain, number)?;
            tries.push((gain, got));
            match next_try(&tries, target, Some(loudness)) {
                Some(next) if number < TRIES => gain = next,
                _ => break,
            }
        }
    }
    Ok(Some(final_filter("", gain, limit, peak_limit, track)))
}

fn save_args(job: &Job, filters: &[Option<String>]) -> Vec<String> {
    let mut args: Vec<String> = ["-y", "-hide_banner", "-nostats", "-progress", "pipe:2"].map(String::from).to_vec();
    args.extend(crate::media::cutter::copy_input_fixes(&job.source));
    args.extend(["-i".to_string(), job.source.clone()]);
    let only_audio = matches!(job.ext.as_str(), "wav" | "ogg" | "oga" | "opus" | "aac" | "ac3" | "eac3" | "wma" | "mka");
    let mut maps = Vec::new();
    if !only_audio {
        maps.push(if matches!(job.ext.as_str(), "mkv" | "webm") { "0:V?" } else { "0:v?" });
    }
    maps.push("0:a");
    if !only_audio {
        maps.push("0:s?");
    }
    if job.ext == "mkv" {
        maps.push("0:t?");
    }
    for map in maps {
        args.extend(["-map".to_string(), map.to_string()]);
    }
    args.extend(["-c", "copy"].map(String::from));
    for (i, filter) in filters.iter().enumerate() {
        let Some(filter) = filter else { continue };
        let (name, bitrate) = encoder(&job.ext, &job.tracks[i]);
        args.extend([format!("-filter:a:{i}"), filter.clone(), format!("-c:a:{i}"), name]);
        if !bitrate.is_empty() {
            args.extend([format!("-b:a:{i}"), bitrate]);
        }
    }
    if job.ext == "wav" {
        args.extend(["-rf64", "auto"].map(String::from));
    }
    args.push(job.out_file.to_string_lossy().to_string());
    args
}

fn final_filter(before: &str, gain: f64, limit: bool, peak: f64, track: &Track) -> String {
    let mut filters = Vec::new();
    if !before.is_empty() {
        filters.push(before.to_string());
    }
    filters.push(format!("volume={gain:.2}dB"));
    if limit {
        filters.push(format!("aresample={}", if track.rate <= 48000 { track.rate * 2 } else { track.rate }));
        filters.push(limiter(peak));
        filters.push(format!("aresample={}", track.rate));
    }
    if track.codec == "opus" {
        filters.push("aformat=channel_layouts=7.1|6.1|5.1|5.0|quad|3.0|stereo|mono".to_string());
    }
    filters.join(",")
}

fn explain(output: &str) -> &'static str {
    if output.contains("No space left") {
        "The disk is full."
    } else if output.contains("Permission denied") || output.contains("Read-only file system") {
        "HybridCut can't save in this folder. Choose another one."
    } else {
        "The loudness could not be changed. Command History has the details."
    }
}

struct Runner {
    cancelled: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
    progress: Signal<f64>,
}

impl Runner {
    async fn run(&self, args: &[String], length: f64, bar: (f64, f64), done: &str) -> Result<Option<String>, String> {
        let log_id = crate::media::command_log::start_command(
            "Normalize Loudness",
            &crate::media::cutter::get_ffmpeg_path().to_string_lossy(),
            args,
            None,
        );
        let result = run_step(args, length, bar, &self.child_pid, self.progress).await;
        if self.cancelled.load(Ordering::Relaxed) {
            crate::media::command_log::fail_command(&log_id, "Cancelled", None);
            return Ok(None);
        }
        match result {
            Ok(output) => {
                crate::media::command_log::complete_command(&log_id, Some(done.to_string()));
                Ok(Some(output))
            }
            Err(output) => {
                let message = explain(&output);
                crate::media::command_log::fail_command(&log_id, message, Some(output));
                Err(message.to_string())
            }
        }
    }
}

async fn normalize(
    job: Job,
    runner: Runner,
    unfinished: Rc<RefCell<Vec<PathBuf>>>,
    mut step: Signal<&'static str>,
) -> Result<Option<Vec<Option<Change>>>, String> {
    const MEASURED: f64 = 0.6;
    const TRIES: usize = 4;
    let share = MEASURED / job.tracks.len().max(1) as f64;
    let mut filters = Vec::new();
    let mut changes = Vec::new();

    for (i, track) in job.tracks.iter().enumerate() {
        let from = i as f64 * share;
        let part = share / (TRIES + 1) as f64;
        let measure = |filters: String, number: usize| {
            let args = measure_args(&job, i, &filters);
            let bar = (from + number as f64 * part, from + (number + 1) as f64 * part);
            let runner = &runner;
            let duration = job.duration;
            async move {
                match runner.run(&args, duration, bar, "Loudness measured").await? {
                    Some(output) => read_summary(&output)
                        .map(Some)
                        .ok_or_else(|| "The loudness could not be measured. Command History has the details.".to_string()),
                    None => Ok(None),
                }
            }
        };

        let Some((loudness, peak)) = measure("ebur128=peak=true:framelog=quiet".to_string(), 0).await? else {
            return Ok(None);
        };
        if !loudness.is_finite() || loudness <= -69.9 {
            filters.push(None);
            changes.push(None);
            continue;
        }
        if !job.even && (loudness - job.target).abs() < CLOSE_ENOUGH {
            filters.push(None);
            changes.push(Some(Change { before: loudness, after: loudness }));
            continue;
        }

        let before = if job.even {
            format!("volume={:.2}dB,{},{}", TARGETS[0].2 - loudness, limiter(TARGETS[0].3), EVEN_OUT)
        } else {
            String::new()
        };
        let mut gain = if job.even { job.target - TARGETS[0].2 } else { job.target - loudness };
        let mut after = job.target;
        let limit = job.even || peak + gain > job.peak;
        if limit {
            let mut tries: Vec<(f64, f64)> = Vec::new();
            for number in 1..=TRIES {
                let mut chain = vec![format!("volume={gain:.2}dB"), limiter(job.peak), "ebur128=framelog=quiet".to_string()];
                if !before.is_empty() {
                    chain.insert(0, before.clone());
                }
                let Some((got, _)) = measure(chain.join(","), number).await? else { return Ok(None) };
                tries.push((gain, got));
                after = got;
                match next_try(&tries, job.target, if job.even { None } else { Some(loudness) }) {
                    Some(next) if number < TRIES => gain = next,
                    _ => break,
                }
            }
        }
        filters.push(Some(final_filter(&before, gain, limit, job.peak, track)));
        changes.push(Some(Change { before: loudness, after }));
    }

    if changes.iter().all(|c| c.is_none()) {
        return Err("The audio is silent, so there is nothing to change.".to_string());
    }
    if filters.iter().all(|f| f.is_none()) {
        return Err("The video already has this loudness. No new file is needed.".to_string());
    }

    step.set("Saving the video");
    unfinished.borrow_mut().push(job.out_file.clone());
    let args = save_args(&job, &filters);
    let done = format!("Saved to {}", job.out_file.display());
    if runner.run(&args, job.duration, (MEASURED, 1.0), &done).await?.is_none() {
        return Ok(None);
    }
    unfinished.borrow_mut().clear();
    Ok(Some(changes))
}

fn describe(changes: &[Option<Change>], target: f64, even: bool) -> Vec<String> {
    let several = changes.len() > 1;
    let mut lines = Vec::new();
    for (i, change) in changes.iter().enumerate() {
        let who = if several { format!("Track {}: ", i + 1) } else { String::new() };
        lines.push(match change {
            None => format!("{who}silent, not changed."),
            Some(c) if c.before == c.after => format!("{who}already {:.1} LUFS, not changed.", c.after),
            Some(c) => format!("{who}{:.1} LUFS before, {:.1} LUFS now.", c.before, c.after),
        });
    }
    if changes.iter().flatten().any(|c| c.after < target - 1.0) {
        let more = if even { "" } else { " \"Even out\" gets closer." };
        lines.push(format!("Making it even louder would distort the loud parts.{more}"));
    }
    lines
}

#[component]
pub fn LoudnessModal(video: VideoMetadata, on_close: EventHandler<()>) -> Element {
    let source = Path::new(&video.file_path);
    let ext = source.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| "mkv".to_string());
    let default_name =
        format!("{}_normalized", source.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
    let tracks = Track::all(&video);
    let track_count = tracks.len();

    let mut target = use_signal(|| "web".to_string());
    let own = use_signal(|| "-14".to_string());
    let mut mode = use_signal(|| "keep".to_string());
    let mut name = use_signal(|| default_name.clone());
    let mut folder = use_signal(|| source.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default());

    let mut is_working = use_signal(|| false);
    let mut progress = use_signal(|| 0.0f64);
    let mut step = use_signal(|| "");
    let mut error_msg = use_signal(|| None::<String>);
    let mut saved_path = use_signal(|| None::<String>);
    let mut results = use_signal(Vec::<String>::new);

    let cancelled = use_hook(|| Arc::new(AtomicBool::new(false)));
    let child_pid = use_hook(|| Arc::new(AtomicU32::new(0)));
    let unfinished = use_hook(|| Rc::new(RefCell::new(Vec::<PathBuf>::new())));
    use_drop({
        let (cancelled, child_pid, unfinished) = (cancelled.clone(), child_pid.clone(), unfinished.clone());
        move || {
            stop_scan(&cancelled, &child_pid);
            delete_soon(unfinished.take());
        }
    });

    let working = *is_working.read();
    let own_value =
        own.read().trim().replace(',', ".").parse::<f64>().ok().filter(|v| (-40.0..=-5.0).contains(v));
    let goal = match TARGETS.iter().find(|t| t.0 == target.read().as_str()) {
        Some((_, _, loudness, peak)) => Some((*loudness, *peak)),
        None => own_value.map(|v| (v, -1.0)),
    };

    let start = {
        let (cancelled, child_pid, unfinished) = (cancelled.clone(), child_pid.clone(), unfinished.clone());
        let (video, ext) = (video.clone(), ext.clone());
        move |_| {
            let Some((loudness, peak)) = goal else { return };
            if name.peek().trim().is_empty() {
                name.set(default_name.clone());
            }
            let out_file = crate::media::cutter::free_output_path(&folder.peek(), &sanitize_filename(&name.peek()), &ext);
            let even = *mode.peek() == "even";
            let job = Job {
                source: video.file_path.clone(),
                ext: ext.clone(),
                duration: video.duration,
                tracks: tracks.clone(),
                target: loudness,
                peak,
                even,
                out_file: out_file.clone(),
            };
            cancelled.store(false, Ordering::Relaxed);
            is_working.set(true);
            progress.set(0.0);
            step.set("Measuring the loudness");
            error_msg.set(None);
            saved_path.set(None);
            results.set(Vec::new());
            crate::media::taskbar::start_standalone("Normalize Loudness");
            let runner = Runner { cancelled: cancelled.clone(), child_pid: child_pid.clone(), progress };
            let unfinished = unfinished.clone();
            spawn(async move {
                match normalize(job, runner, unfinished.clone(), step).await {
                    Ok(Some(changes)) => {
                        crate::media::taskbar::complete();
                        results.set(describe(&changes, loudness, even));
                        saved_path.set(Some(out_file.to_string_lossy().to_string()));
                    }
                    Ok(None) => crate::media::taskbar::clear(),
                    Err(e) => {
                        crate::media::taskbar::set_error();
                        error_msg.set(Some(e));
                    }
                }
                delete_soon(unfinished.take());
                is_working.set(false);
            });
        }
    };

    let browse = move |_| {
        spawn(async move {
            let mut dialog = rfd::AsyncFileDialog::new();
            let now = PathBuf::from(folder.peek().as_str());
            if now.is_dir() {
                dialog = dialog.set_directory(now);
            }
            if let Some(picked) = dialog.pick_folder().await {
                folder.set(picked.path().to_string_lossy().to_string());
            }
        });
    };

    let field = "h-7 px-2.5 bg-zinc-900 border border-zinc-700 rounded-md text-xs text-zinc-100 focus:outline-none focus:border-teal-500 transition";
    let small_button = "px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer shrink-0";
    let quiet_button = "px-4 py-2 text-xs font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer";
    let main_button = "px-4 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black disabled:opacity-40 disabled:cursor-not-allowed rounded-md text-xs font-bold transition cursor-pointer";

    rsx! {
        div {
            class: "fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4 select-none",
            onclick: move |_| {
                if !working {
                    on_close.call(());
                }
            },
            div {
                class: "bg-[#18191d] border border-zinc-700/80 shadow-2xl overflow-hidden flex flex-col w-full max-w-2xl max-h-[90vh] rounded-xl",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-5 py-3.5 border-b border-zinc-800 bg-[#15161a] flex items-center justify-between shrink-0",
                    div {
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Normalize Loudness" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Makes a quiet or loud video as loud as others. The picture is not re-encoded" }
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
                        Row { label: "Loudness for",
                            select {
                                class: "{field}",
                                onchange: move |e| target.set(e.value()),
                                for (id, label, _, _) in TARGETS.iter() {
                                    option { key: "{id}", value: "{id}", selected: *id == target.read().as_str(), "{label}" }
                                }
                                option { value: "own", selected: *target.read() == "own", "My own number" }
                            }
                        }
                        if *target.read() == "own" {
                            Row {
                                label: "Loudness",
                                hint: if own_value.is_some() { "Closer to 0 is louder: -14 is louder than -23" } else { "Type a number from -40 to -5" },
                                NumberField { value: own, step: 1.0, min: -40.0 }
                                span { class: "text-xs text-zinc-400", "LUFS" }
                            }
                        }
                        Row {
                            label: "Quiet and loud parts",
                            hint: if *mode.read() == "keep" { "The difference between them stays" } else { "Quiet voices get louder, loud parts get quieter" },
                            Choice {
                                options: options(&[("keep", "Keep"), ("even", "Even out")]),
                                value: "{mode}",
                                on_change: move |v| mode.set(v),
                            }
                        }
                        Row { label: "File name",
                            input { class: "{field}", style: "width: 260px;", value: "{name}", oninput: move |e| name.set(e.value()) }
                            span { class: "text-xs text-zinc-400", ".{ext}" }
                        }
                        div { class: "px-4 py-2.5 flex items-center justify-between gap-4",
                            p { class: "text-[12px] text-zinc-100 shrink-0", "Folder" }
                            div { class: "flex items-center gap-2 min-w-0",
                                span { class: "text-xs text-zinc-400 truncate", title: "{folder}", "{folder}" }
                                button { r#type: "button", onclick: browse, class: "{small_button}", "Browse" }
                            }
                        }
                    }

                    if working {
                        ToolProgressBar { label: "{step}", progress: *progress.read(), detail: None }
                    } else if let Some(err) = error_msg.read().as_ref() {
                        p { class: "text-xs text-rose-300 select-text", "{err}" }
                    } else if !results.read().is_empty() {
                        div { class: "space-y-1",
                            for line in results.read().iter() {
                                p { key: "{line}", class: "text-xs text-zinc-200 tabular-nums", "{line}" }
                            }
                        }
                    } else if track_count == 0 {
                        p { class: "text-xs text-zinc-400", "This video has no audio." }
                    } else if track_count > 1 {
                        p { class: "text-xs text-zinc-400", "The video has {track_count} audio tracks. Each one gets this loudness." }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-between gap-4 shrink-0",
                    p { class: "text-xs text-zinc-400 min-w-0 truncate",
                        if let Some(saved) = saved_path.read().as_ref() {
                            "Saved as {Path::new(saved).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()}"
                        }
                    }
                    div { class: "flex items-center gap-2 shrink-0",
                        if working {
                            button { r#type: "button", onclick: move |_| stop_scan(&cancelled, &child_pid), class: "{quiet_button}", "Cancel" }
                        } else {
                            button { r#type: "button", onclick: move |_| on_close.call(()), class: "{quiet_button}", "Close" }
                        }
                        if let Some(saved) = saved_path.read().clone() {
                            button { r#type: "button", onclick: move |_| crate::state::show_item_in_folder(&saved), class: "{quiet_button}", "Open Folder" }
                        }
                        button {
                            r#type: "button",
                            disabled: working || track_count == 0 || goal.is_none(),
                            onclick: start,
                            class: "{main_button}",
                            "Save Video"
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

    fn track(codec: &str, channels: u32) -> Track {
        Track { codec: codec.to_string(), channels, rate: 48000 }
    }

    fn job(ext: &str, tracks: Vec<Track>) -> Job {
        Job {
            source: format!("in.{ext}"),
            ext: ext.to_string(),
            duration: 10.0,
            tracks,
            target: -14.0,
            peak: -1.0,
            even: false,
            out_file: format!("out.{ext}").into(),
        }
    }

    #[test]
    fn reads_the_measured_loudness() {
        let output = "Summary:\nIntegrated loudness:\nI:         -32.2 LUFS\nThreshold: -42.9 LUFS\nLoudness range:\nLRA:        19.0 LU\nTrue peak:\nPeak:       -9.1 dBFS";
        assert_eq!(read_summary(output), Some((-32.2, -9.1)));
        assert_eq!(read_summary("nothing here"), None);
    }

    #[test]
    fn keeps_the_audio_format_when_the_file_can_hold_it() {
        let name = |ext: &str, codec: &str| encoder(ext, &track(codec, 2)).0;
        assert_eq!(name("mkv", "ac3"), "ac3");
        assert_eq!(name("mov", "pcm_s24le"), "pcm_s24le");
        assert_eq!(name("webm", "opus"), "libopus");
        assert_eq!(name("mkv", "dts"), "aac");
        assert_eq!(name("wmv", "wmapro"), "wmav2");
        assert_eq!(encoder("mkv", &track("ac3", 6)).1, "448k");
    }

    #[test]
    fn silent_tracks_are_copied() {
        let args = save_args(&job("mkv", vec![track("aac", 2), track("ac3", 6)]), &[None, Some("volume=5.00dB".into())]).join(" ");
        assert!(args.contains("-map 0:V? -map 0:a -map 0:s? -map 0:t? -c copy -filter:a:1 volume=5.00dB -c:a:1 ac3 -b:a:1 448k out.mkv"), "{args}");
        let audio = save_args(&job("ogg", vec![track("vorbis", 2)]), &[None]).join(" ");
        assert!(audio.contains("-map 0:a -c copy out.ogg"), "{audio}");
    }

    #[test]
    fn tries_get_closer_to_the_target() {
        assert!((next_gain(&[(10.0, -17.0)], -14.0) - 15.0).abs() < 0.001);
        assert!((next_gain(&[(10.0, -17.0), (15.0, -16.0)], -14.0) - 25.0).abs() < 0.001);
        assert_eq!(next_gain(&[(10.0, -60.0)], -14.0), 22.0);
    }

    #[test]
    fn stops_before_the_sound_is_squashed() {
        assert_eq!(next_try(&[(18.0, -18.0)], -14.0, Some(-32.0)), None);
        assert_eq!(next_try(&[(18.0, -22.0)], -14.0, Some(-32.0)), Some(13.5));
        assert_eq!(next_try(&[(18.0, -14.1)], -14.0, Some(-32.0)), None);
        assert!(next_try(&[(18.0, -16.0)], -14.0, Some(-32.0)).unwrap() > 20.0);
        assert!(next_try(&[(18.0, -22.0)], -14.0, None).unwrap() > 18.0);
    }

    #[test]
    fn says_when_the_target_was_too_loud() {
        let lines = describe(&[Some(Change { before: -32.0, after: -17.0 }), None], -14.0, false);
        assert_eq!(lines[0], "Track 1: -32.0 LUFS before, -17.0 LUFS now.");
        assert_eq!(lines[1], "Track 2: silent, not changed.");
        assert_eq!(lines.len(), 3);
        assert_eq!(describe(&[Some(Change { before: -20.0, after: -14.1 })], -14.0, false).len(), 1);
    }
}
