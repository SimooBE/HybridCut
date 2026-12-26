use dioxus::prelude::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::components::modals::settings_modal::general_tab::Choice;
use crate::state::{Segment, StreamMetadata, VideoMetadata};
use crate::time_utils::format_timecode;
use crate::tools::detection::scene::stop_scan;
use crate::tools::gif::delete_soon;
use crate::tools::modal::{options, Row, ToolProgressBar};

/// File extension for saving an audio stream without re-encoding.
/// Each codec goes into a container that accepts it; anything unusual goes into Matroska audio.
pub fn copy_ext(codec: &str) -> &'static str {
    match codec {
        "aac" | "alac" => "m4a",
        "mp3" => "mp3",
        "mp2" => "mp2",
        "ac3" => "ac3",
        "eac3" => "eac3",
        "dts" => "dts",
        "flac" => "flac",
        "opus" => "opus",
        "vorbis" => "ogg",
        c if c.starts_with("pcm_") => "wav",
        _ => "mka",
    }
}

/// "copy", except for sound a WAV file can't hold as it is (some cameras and discs):
/// that is stored in the way WAV does it, without losing anything.
pub fn copy_codec(codec: &str) -> &'static str {
    match codec {
        "pcm_s16be" | "pcm_s8" => "pcm_s16le",
        "pcm_s24be" | "pcm_bluray" | "pcm_dvd" => "pcm_s24le",
        "pcm_s32be" => "pcm_s32le",
        "pcm_f32be" => "pcm_f32le",
        "pcm_f64be" => "pcm_f64le",
        _ => "copy",
    }
}

fn file_ext(format: &str, codec: &str) -> &'static str {
    match format {
        "mp3" => "mp3",
        "aac" => "m4a",
        "wav" => "wav",
        "flac" => "flac",
        _ => copy_ext(codec),
    }
}

/// Sound that can have more than 16 bits. All other sound fits in 16 without losing anything.
fn needs_24_bit(codec: &str) -> bool {
    matches!(codec, "flac" | "alac" | "truehd" | "mlp")
        || ["pcm_s24", "pcm_s32", "pcm_f32", "pcm_f64", "pcm_bluray", "pcm_dvd"].iter().any(|c| codec.starts_with(c))
}

fn codec_args(format: &str, codec: &str, bitrate: &str) -> Vec<String> {
    let deep = needs_24_bit(codec);
    let args: Vec<&str> = match format {
        "mp3" => vec!["-c:a", "libmp3lame", "-b:a", bitrate],
        "aac" => vec!["-c:a", "aac", "-b:a", bitrate],
        "wav" => vec!["-c:a", if deep { "pcm_s24le" } else { "pcm_s16le" }],
        "flac" => vec!["-c:a", "flac", "-sample_fmt", if deep { "s32" } else { "s16" }],
        _ => vec!["-c:a", copy_codec(codec)],
    };
    args.into_iter().map(String::from).collect()
}

fn track_name(number: usize, track: &StreamMetadata) -> String {
    let mut parts = vec![track.codec_name.to_uppercase()];
    parts.push(match track.channels.unwrap_or(2) {
        1 => "Mono".to_string(),
        2 => "Stereo".to_string(),
        6 => "5.1".to_string(),
        8 => "7.1".to_string(),
        n => format!("{} channels", n),
    });
    parts.extend(track.language.clone().filter(|l| !l.is_empty() && l != "und"));
    parts.extend(track.title.clone().filter(|t| !t.is_empty()));
    format!("{}. {}", number, parts.join(", "))
}

struct Job {
    source: String,
    /// "0:2": the track to save.
    track: String,
    codec: String,
    format: String,
    bitrate: String,
    /// Start and end in seconds. None: the entire video.
    range: Option<(f64, f64)>,
    /// Length of the part that repeats, for a looped clip.
    loop_length: Option<f64>,
    duration: f64,
    out_file: PathBuf,
}

/// Runs ffmpeg and moves the bar from `bar.0` to `bar.1`. Err: its last lines.
pub async fn run_step(
    args: &[String],
    length: f64,
    bar: (f64, f64),
    child_pid: &AtomicU32,
    mut progress: Signal<f64>,
) -> Result<(), String> {
    let mut cmd = Command::new(crate::media::cutter::get_ffmpeg_path());
    #[cfg(windows)]
    {
        cmd.creation_flags(0x08000000);
    }
    cmd.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    child_pid.store(child.id().unwrap_or(0), Ordering::Relaxed);

    let mut last_lines: Vec<String> = Vec::new();
    if let Some(stderr) = child.stderr.take() {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let line = line.trim();
            if let Some(micros) = line.strip_prefix("out_time_us=") {
                if let Ok(micros) = micros.parse::<f64>() {
                    let done = (micros / 1_000_000.0 / length.max(0.1)).clamp(0.0, 1.0);
                    let percent = ((bar.0 + done * (bar.1 - bar.0)) * 100.0).min(99.0);
                    if percent >= *progress.peek() + 0.5 {
                        progress.set(percent);
                        crate::media::taskbar::set_standalone_progress(percent / 100.0);
                    }
                }
            } else if !line.is_empty() && (line.contains(' ') || !line.contains('=')) {
                if last_lines.len() == 12 {
                    last_lines.remove(0);
                }
                last_lines.push(line.to_string());
            }
        }
    }
    let status = child.wait().await;
    child_pid.store(0, Ordering::Relaxed);
    if status.is_ok_and(|s| s.success()) { Ok(()) } else { Err(last_lines.join("\n")) }
}

/// The arguments of each step. A looped clip needs two: its own content first, then the repeats.
fn build_steps(job: &Job, loop_file: &Path) -> Vec<Vec<String>> {
    let start = || ["-y", "-hide_banner", "-nostats", "-progress", "pipe:2"].map(String::from).to_vec();
    let copy = job.format == "copy";
    let out = job.out_file.to_string_lossy().to_string();
    let codec = codec_args(&job.format, &job.codec, &job.bitrate);
    let mut end_args = Vec::new();
    if job.out_file.extension().is_some_and(|e| e == "wav") {
        // A normal WAV file can't be larger than 4 GB.
        end_args.extend(["-rf64".to_string(), "auto".to_string()]);
    }

    let range: Vec<String> = match job.range {
        Some((from, to)) => {
            let to = job.loop_length.map_or(to, |length| from + length);
            vec!["-ss".to_string(), format!("{:.6}", from), "-to".to_string(), format!("{:.6}", to)]
        }
        None => Vec::new(),
    };
    let mut first = start();
    // Copy: the range goes after -i. Before -i, ffmpeg seeks to the video keyframe before
    // the start, and with copy that extra audio would stay in the file. Re-encoding decodes,
    // so the faster input seek is exact there.
    if !copy {
        first.extend(range.iter().cloned());
    }
    first.extend(["-i".to_string(), job.source.clone()]);
    if copy {
        first.extend(range);
    }
    first.extend(["-vn".to_string(), "-map".to_string(), job.track.clone()]);

    if job.loop_length.is_none() {
        first.extend(codec);
        first.extend(end_args);
        first.push(out);
        return vec![first];
    }
    // Encoded formats go through WAV, so the repeats join without gaps.
    first.extend(codec_args(if copy { "copy" } else { "wav" }, &job.codec, ""));
    first.push(loop_file.to_string_lossy().to_string());
    let mut second = start();
    second.extend(["-stream_loop", "-1", "-i"].map(String::from));
    second.push(loop_file.to_string_lossy().to_string());
    second.extend(["-t".to_string(), format!("{:.6}", job.duration), "-map".to_string(), "0".to_string()]);
    // FLAC can't be repeated by stream copy; re-encoding FLAC is still lossless.
    let again = copy && job.out_file.extension().is_some_and(|e| e == "flac");
    second.extend(if again { vec!["-c:a".to_string(), "flac".to_string()] } else { codec });
    second.extend(end_args);
    second.push(out);
    vec![first, second]
}

/// Saves the sound. Ok(false): cancelled.
async fn extract(
    job: Job,
    cancelled: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
    unfinished: Rc<RefCell<Vec<PathBuf>>>,
    mut progress: Signal<f64>,
) -> Result<bool, String> {
    let ext = if job.format == "copy" { copy_ext(&job.codec) } else { "wav" };
    let loop_file = std::env::temp_dir().join(format!("hybridcut_audio_loopbase_{}.{}", std::process::id(), ext));
    unfinished.borrow_mut().push(job.out_file.clone());
    if job.loop_length.is_some() {
        unfinished.borrow_mut().push(loop_file.clone());
    }

    let steps = build_steps(&job, &loop_file);
    let count = steps.len() as f64;
    let ffmpeg = crate::media::cutter::get_ffmpeg_path();
    for (i, args) in steps.iter().enumerate() {
        let log_id = crate::media::command_log::start_command(
            "Extract Audio",
            &ffmpeg.to_string_lossy(),
            args,
            Some(job.out_file.to_string_lossy().to_string()),
        );
        let length = if i == 0 { job.loop_length.unwrap_or(job.duration) } else { job.duration };
        let bar = (i as f64 / count, (i + 1) as f64 / count);
        let result = run_step(args, length, bar, &child_pid, progress).await;
        if cancelled.load(Ordering::Relaxed) {
            crate::media::command_log::fail_command(&log_id, "Cancelled", None);
            return Ok(false);
        }
        if let Err(output) = result {
            let message = if output.contains("No space left") {
                "The disk is full."
            } else if output.contains("Permission denied") || output.contains("Read-only file system") {
                "HybridCut can't save in this folder. Choose another one."
            } else {
                "The sound could not be saved. Command History has the details."
            };
            crate::media::command_log::fail_command(&log_id, message, Some(output));
            return Err(message.to_string());
        }
        crate::media::command_log::complete_command(&log_id, Some(format!("Saved to {}", job.out_file.display())));
    }
    progress.set(100.0);
    // Finished: only the temporary file still has to go.
    unfinished.borrow_mut().retain(|f| f != &job.out_file);
    Ok(true)
}

#[component]
pub fn AudioExtractModal(video: VideoMetadata, active_segment: Option<Segment>, on_close: EventHandler<()>) -> Element {
    let clip = active_segment.filter(|s| s.end > s.start);
    let has_clip = clip.is_some();
    let tracks: Vec<StreamMetadata> = video.streams.iter().filter(|s| s.codec_type == "audio").cloned().collect();
    let has_sound = !tracks.is_empty() || (video.streams.is_empty() && video.has_audio);

    let source = Path::new(&video.file_path);
    let default_name = format!("{}_audio", source.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
    let mut track = use_signal(|| 0usize);
    let mut format = use_signal(|| "copy".to_string());
    let mut bitrate = use_signal(|| "320k".to_string());
    let mut part = use_signal(|| if has_clip { "clip" } else { "all" }.to_string());
    let mut name = use_signal(|| default_name.clone());
    let mut folder =
        use_signal(|| source.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default());

    let mut is_working = use_signal(|| false);
    let mut progress = use_signal(|| 0.0f64);
    let mut error_msg = use_signal(|| None::<String>);
    let mut saved_path = use_signal(|| None::<String>);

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

    let chosen = tracks.get(*track.read());
    let codec = chosen.map(|t| t.codec_name.to_lowercase()).unwrap_or_else(|| "aac".to_string());
    let ext = file_ext(&format.read(), &codec);
    let range = clip.as_ref().filter(|_| *part.read() == "clip").map(|c| (c.start, c.end));
    let duration = range.map_or(video.duration, |(from, to)| to - from);
    // Out point of the clip's own content, when it was looped with "Loop clip".
    let loop_length = clip
        .as_ref()
        .filter(|_| *part.read() == "clip")
        .and_then(|c| c.loop_end.map(|end| end - c.start).filter(|l| *l > 0.02 && c.end - c.start > l + 0.02));
    let working = *is_working.read();

    let start = {
        let (cancelled, child_pid, unfinished) = (cancelled.clone(), child_pid.clone(), unfinished.clone());
        let (source, codec) = (video.file_path.clone(), codec.clone());
        let stream = chosen.map(|t| format!("0:{}", t.index)).unwrap_or_else(|| "0:a:0".to_string());
        move |_| {
            if name.peek().trim().is_empty() {
                name.set(default_name.clone());
            }
            let file_name = crate::components::export_panel::sanitize_filename(&name.peek());
            let job = Job {
                source: source.clone(),
                track: stream.clone(),
                codec: codec.clone(),
                format: format.peek().clone(),
                bitrate: bitrate.peek().clone(),
                range,
                loop_length,
                duration,
                out_file: crate::media::cutter::free_output_path(&folder.peek(), &file_name, ext),
            };
            cancelled.store(false, Ordering::Relaxed);
            is_working.set(true);
            progress.set(0.0);
            error_msg.set(None);
            saved_path.set(None);
            crate::media::taskbar::start_standalone("Extract Audio");
            let out_file = job.out_file.to_string_lossy().to_string();
            let (cancelled, child_pid, unfinished) = (cancelled.clone(), child_pid.clone(), unfinished.clone());
            spawn(async move {
                match extract(job, cancelled, child_pid, unfinished.clone(), progress).await {
                    Ok(true) => {
                        crate::media::taskbar::complete();
                        saved_path.set(Some(out_file));
                    }
                    Ok(false) => crate::media::taskbar::clear(),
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

    let format_hint = match format.read().as_str() {
        "mp3" => "Plays everywhere",
        "aac" => "Small file with good sound",
        "wav" => "Not compressed, a big file. Good for editing",
        "flac" => "Smaller than WAV, with the same quality",
        _ => "Keeps the sound exactly as it is",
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
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Extract Audio" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Saves the sound of the video as its own file" }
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
                    if has_sound {
                        div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                            if tracks.len() > 1 {
                                Row { label: "Track",
                                    select {
                                        class: "{field}",
                                        style: "max-width: 340px;",
                                        onchange: move |e| track.set(e.value().parse().unwrap_or(0)),
                                        for (i, t) in tracks.iter().enumerate() {
                                            option { key: "{i}", value: "{i}", selected: i == *track.read(), "{track_name(i + 1, t)}" }
                                        }
                                    }
                                }
                            }
                            Row { label: "Format", hint: "{format_hint}",
                                Choice {
                                    options: options(&[("copy", "Original"), ("mp3", "MP3"), ("aac", "AAC"), ("wav", "WAV"), ("flac", "FLAC")]),
                                    value: "{format}",
                                    on_change: move |v| format.set(v),
                                }
                            }
                            if matches!(format.read().as_str(), "mp3" | "aac") {
                                Row { label: "Quality (kbps)", hint: "Higher sounds better and makes a bigger file",
                                    Choice {
                                        options: options(&[("128k", "128"), ("192k", "192"), ("256k", "256"), ("320k", "320")]),
                                        value: "{bitrate}",
                                        on_change: move |v| bitrate.set(v),
                                    }
                                }
                            }
                            if has_clip {
                                Row { label: "What to save",
                                    Choice {
                                        options: options(&[("all", "Entire video"), ("clip", "Selected clip")]),
                                        value: "{part}",
                                        on_change: move |v| part.set(v),
                                    }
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
                    } else {
                        p { class: "text-xs text-zinc-300", "This video has no sound." }
                    }

                    if working {
                        ToolProgressBar { label: "Saving the sound", progress: *progress.read(), detail: None }
                    } else if let Some(err) = error_msg.read().as_ref() {
                        p { class: "text-xs text-rose-300 select-text", "{err}" }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-between gap-4 shrink-0",
                    p { class: "text-xs text-zinc-400 min-w-0 truncate tabular-nums",
                        if let Some(saved) = saved_path.read().as_ref() {
                            "Saved as {Path::new(saved).file_name().unwrap_or_default().to_string_lossy()}"
                        } else if has_sound {
                            "{format_timecode(duration, true)} of sound"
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
                        button { r#type: "button", disabled: working || !has_sound, onclick: start, class: "{main_button}", "Extract Audio" }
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
    fn keeps_all_bits_only_when_there_are_more() {
        assert_eq!(codec_args("wav", "aac", ""), ["-c:a", "pcm_s16le"]);
        assert_eq!(codec_args("wav", "pcm_s24le", ""), ["-c:a", "pcm_s24le"]);
        assert_eq!(codec_args("flac", "opus", "")[3], "s16");
        assert_eq!(codec_args("flac", "truehd", "")[3], "s32");
        assert_eq!(codec_args("copy", "pcm_s16be", "")[1], "pcm_s16le");
        assert_eq!(codec_args("copy", "aac", "")[1], "copy");
        assert_eq!(file_ext("copy", "opus"), "opus");
        assert_eq!(file_ext("aac", "opus"), "m4a");
    }

    #[test]
    fn a_looped_clip_is_repeated_from_its_own_content() {
        let job = Job {
            source: "in.mp4".into(),
            track: "0:1".into(),
            codec: "aac".into(),
            format: "mp3".into(),
            bitrate: "192k".into(),
            range: Some((5.0, 14.0)),
            loop_length: Some(3.0),
            duration: 9.0,
            out_file: "out.mp3".into(),
        };
        let steps = build_steps(&job, Path::new("base.wav"));
        assert_eq!(steps.len(), 2);
        assert!(steps[0].join(" ").contains("-ss 5.000000 -to 8.000000 -i in.mp4"));
        assert!(steps[1].join(" ").contains("-stream_loop -1 -i base.wav -t 9.000000"));
        assert_eq!(build_steps(&Job { loop_length: None, ..job }, Path::new("base.wav")).len(), 1);
    }
}
