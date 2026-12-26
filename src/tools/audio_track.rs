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
use crate::time_utils::format_timecode;
use crate::tools::detection::scene::stop_scan;
use crate::tools::extract_audio::run_step;
use crate::tools::extract_tracks::probe;
use crate::tools::gif::delete_soon;
use crate::tools::modal::{options, Row, ToolProgressBar};

/// The file with the new audio.
#[derive(Clone, Debug, PartialEq)]
struct NewAudio {
    path: String,
    codec: String,
    duration: f64,
}

/// Reads the audio of a file. A video file is fine too.
fn read_audio(path: &str) -> Option<NewAudio> {
    let json = probe(path)?;
    let stream = json["streams"].as_array()?.iter().find(|s| s["codec_type"] == "audio")?;
    let seconds = |value: &serde_json::Value| value.as_str().and_then(|d| d.parse::<f64>().ok());
    Some(NewAudio {
        path: path.to_string(),
        codec: stream["codec_name"].as_str().unwrap_or("").to_lowercase(),
        duration: seconds(&stream["duration"]).or_else(|| seconds(&json["format"]["duration"])).unwrap_or(0.0),
    })
}

/// Encoder, bitrate and name for audio that this kind of video file can't hold. None: it fits as it is.
fn encoder_for(video_ext: &str, codec: &str) -> Option<(&'static str, &'static str, &'static str)> {
    const AAC: (&str, &str, &str) = ("aac", "256k", "AAC");
    const MP3: (&str, &str, &str) = ("libmp3lame", "256k", "MP3");
    let (fits, encoder): (&[&str], _) = match video_ext {
        "mp4" | "m4v" => (&["aac", "mp3", "ac3", "eac3", "alac"], AAC),
        "mov" => (&["aac", "mp3", "ac3", "eac3", "alac", "pcm_s16le", "pcm_s24le"], AAC),
        "3gp" => (&["aac"], AAC),
        "webm" => (&["opus", "vorbis"], ("libopus", "192k", "Opus")),
        "avi" | "divx" => (&["mp3", "ac3", "pcm_s16le"], MP3),
        "ts" | "m2ts" | "mts" => (&["aac", "mp3", "ac3", "eac3", "mp2"], AAC),
        "flv" => (&["aac", "mp3"], MP3),
        "wmv" | "asf" => (&["wmav2", "mp3"], ("wmav2", "256k", "WMA")),
        "mpg" | "mpeg" | "vob" => (&["mp2", "ac3"], ("mp2", "256k", "MP2")),
        // MKV holds nearly everything.
        _ => (&[], AAC),
    };
    if fits.is_empty() || fits.contains(&codec) { None } else { Some(encoder) }
}

/// Files that store when each part of the audio starts. In the others a delay has to be silence.
fn stores_start(video_ext: &str) -> bool {
    matches!(video_ext, "mp4" | "m4v" | "mov" | "mkv" | "webm" | "ts" | "m2ts" | "mts")
}

struct Job {
    video: String,
    video_ext: String,
    duration: f64,
    /// Audio tracks the video has.
    tracks: usize,
    audio: NewAudio,
    replace: bool,
    /// Seconds. Minus: the new audio starts earlier.
    delay: f64,
    out_file: PathBuf,
}

fn build_args(job: &Job) -> Vec<String> {
    let mut args: Vec<String> = ["-y", "-hide_banner", "-nostats", "-progress", "pipe:2"].map(String::from).to_vec();
    args.extend(crate::media::cutter::copy_input_fixes(&job.video));
    args.extend(["-i".to_string(), job.video.clone()]);

    let mut encoder = encoder_for(&job.video_ext, &job.audio.codec);
    let mut silence = None;
    if job.delay < 0.0 {
        // Leaves out the start of the audio. Moving it before 0 would make the video start later.
        args.extend(["-ss".to_string(), format!("{:.3}", -job.delay)]);
    } else if job.delay > 0.0 {
        if stores_start(&job.video_ext) {
            args.extend(["-itsoffset".to_string(), format!("{:.3}", job.delay)]);
        } else {
            silence = Some(format!("adelay={:.0}:all=1", job.delay * 1000.0));
            encoder = encoder.or_else(|| encoder_for(&job.video_ext, ""));
        }
    }
    args.extend(["-i".to_string(), job.audio.path.clone()]);

    let map = |args: &mut Vec<String>, what: &str| args.extend(["-map".to_string(), what.to_string()]);
    // MKV files keep a cover as an attached file, the others as a picture track.
    let is_mkv = matches!(job.video_ext.as_str(), "mkv" | "webm");
    map(&mut args, if is_mkv { "0:V" } else { "0:v" });
    let mut number = 0;
    if !job.replace {
        map(&mut args, "0:a?");
        number = job.tracks;
    }
    map(&mut args, "1:a:0");
    map(&mut args, "0:s?");
    if job.video_ext == "mkv" {
        map(&mut args, "0:t?");
    }
    args.extend(["-map_chapters", "0", "-c", "copy"].map(String::from));
    if let Some((name, bitrate, _)) = encoder {
        args.extend([format!("-c:a:{}", number), name.to_string(), format!("-b:a:{}", number), bitrate.to_string()]);
    }
    if let Some(filter) = silence {
        args.extend([format!("-filter:a:{}", number), filter]);
    }
    // Players start with the original audio when it stays.
    let is_default = if number == 0 { "default" } else { "0" };
    args.extend([format!("-disposition:a:{}", number), is_default.to_string()]);
    // The file ends with the video, also when the new audio is longer.
    if job.duration > 0.0 {
        args.extend(["-t".to_string(), format!("{:.6}", job.duration)]);
    } else {
        args.push("-shortest".to_string());
    }
    args.push(job.out_file.to_string_lossy().to_string());
    args
}

/// Makes the video. Ok(false): cancelled.
async fn make_video(
    job: Job,
    cancelled: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
    unfinished: Rc<RefCell<Vec<PathBuf>>>,
    mut progress: Signal<f64>,
) -> Result<bool, String> {
    unfinished.borrow_mut().push(job.out_file.clone());
    let args = build_args(&job);
    let log_id = crate::media::command_log::start_command(
        "Replace Audio",
        &crate::media::cutter::get_ffmpeg_path().to_string_lossy(),
        &args,
        args.last().cloned(),
    );
    let result = run_step(&args, job.duration, (0.0, 1.0), &child_pid, progress).await;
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
            "The video could not be saved. Command History has the details."
        };
        crate::media::command_log::fail_command(&log_id, message, Some(output));
        return Err(message.to_string());
    }
    crate::media::command_log::complete_command(&log_id, Some(format!("Saved to {}", job.out_file.display())));
    progress.set(100.0);
    unfinished.borrow_mut().clear();
    Ok(true)
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

#[component]
pub fn AudioTrackModal(video: VideoMetadata, on_close: EventHandler<()>) -> Element {
    let source = Path::new(&video.file_path);
    let video_ext = source.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| "mkv".to_string());
    let default_name =
        format!("{}_newaudio", source.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
    let tracks = video.streams.iter().filter(|s| s.codec_type == "audio").count();

    let mut audio = use_signal(|| None::<NewAudio>);
    let mut mode = use_signal(|| "replace".to_string());
    let delay = use_signal(|| "0".to_string());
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

    let choose_audio = move |_| {
        spawn(async move {
            let audio_files = ["mp3", "wav", "m4a", "flac", "aac", "ogg", "opus", "wma", "ac3", "eac3", "dts", "mka"];
            let video_files = ["mp4", "mkv", "mov", "webm", "avi", "ts", "m2ts", "wmv", "flv", "mpg", "m4v"];
            let mut dialog = rfd::AsyncFileDialog::new()
                .add_filter("Audio", &audio_files)
                .add_filter("Videos with sound", &video_files)
                .add_filter("All files", &["*"]);
            let now = PathBuf::from(folder.peek().as_str());
            if now.is_dir() {
                dialog = dialog.set_directory(now);
            }
            let Some(file) = dialog.pick_file().await else { return };
            let path = file.path().to_string_lossy().to_string();
            let found = tokio::task::spawn_blocking({
                let path = path.clone();
                move || read_audio(&path)
            })
            .await
            .ok()
            .flatten();
            error_msg.set(if found.is_none() { Some(format!("There is no sound in {}.", file_name(&path))) } else { None });
            saved_path.set(None);
            if found.is_some() {
                audio.set(found);
            }
        });
    };

    let working = *is_working.read();
    let delay_value = delay.read().trim().replace(',', ".").parse::<f64>().ok().filter(|d| d.is_finite());
    let replace = tracks == 0 || *mode.read() == "replace";

    // What the new audio needs, before anything is made.
    let mut notes: Vec<String> = Vec::new();
    if let (Some(new), Some(delay)) = (audio.read().as_ref(), delay_value) {
        if let Some((_, _, codec)) = encoder_for(&video_ext, &new.codec) {
            notes.push(format!(
                "{} audio doesn't fit into {} files, so it is converted to {}.",
                if new.codec.starts_with("pcm_") { "WAV".to_string() } else { new.codec.to_uppercase() },
                video_ext.to_uppercase(),
                codec
            ));
        }
        let rest = video.duration - (new.duration + delay);
        if new.duration > 0.0 && video.duration > 0.0 {
            if -delay >= new.duration || delay >= video.duration {
                notes.push("With this delay nothing of the new audio is left.".to_string());
            } else if rest > 0.5 {
                notes.push(format!("The new audio ends {} before the video. The rest is silent.", format_timecode(rest, false)));
            } else if rest < -0.5 {
                notes.push(format!("The new audio is {} longer than the video. The rest is cut off.", format_timecode(-rest, false)));
            }
        }
    }

    let start = {
        let (cancelled, child_pid, unfinished) = (cancelled.clone(), child_pid.clone(), unfinished.clone());
        let (video, video_ext) = (video.clone(), video_ext.clone());
        move |_| {
            let (Some(new), Some(delay)) = (audio.peek().clone(), delay_value) else { return };
            if name.peek().trim().is_empty() {
                name.set(default_name.clone());
            }
            let out_file =
                crate::media::cutter::free_output_path(&folder.peek(), &sanitize_filename(&name.peek()), &video_ext);
            let job = Job {
                video: video.file_path.clone(),
                video_ext: video_ext.clone(),
                duration: video.duration,
                tracks,
                audio: new,
                replace,
                delay,
                out_file: out_file.clone(),
            };
            cancelled.store(false, Ordering::Relaxed);
            is_working.set(true);
            progress.set(0.0);
            error_msg.set(None);
            saved_path.set(None);
            crate::media::taskbar::start_standalone("Replace Audio");
            let (cancelled, child_pid, unfinished) = (cancelled.clone(), child_pid.clone(), unfinished.clone());
            spawn(async move {
                match make_video(job, cancelled, child_pid, unfinished.clone(), progress).await {
                    Ok(true) => {
                        crate::media::taskbar::complete();
                        saved_path.set(Some(out_file.to_string_lossy().to_string()));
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
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Replace Audio" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Puts other audio into the video. The picture is not re-encoded" }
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
                        div { class: "px-4 py-2.5 flex items-center justify-between gap-4",
                            p { class: "text-[12px] text-zinc-100 shrink-0", "New audio" }
                            div { class: "flex items-center gap-2 min-w-0",
                                if let Some(new) = audio.read().as_ref() {
                                    span { class: "text-xs text-zinc-200 truncate", title: "{new.path}", "{file_name(&new.path)}" }
                                    span { class: "text-xs text-zinc-500 tabular-nums shrink-0", "{format_timecode(new.duration, false)}" }
                                } else {
                                    span { class: "text-xs text-zinc-500", "No file chosen" }
                                }
                                button { r#type: "button", disabled: working, onclick: choose_audio, class: "{small_button}",
                                    if audio.read().is_some() { "Change" } else { "Choose File" }
                                }
                            }
                        }
                        if tracks > 0 {
                            Row {
                                label: "Original audio",
                                hint: if replace { "Only the new audio is in the video" } else { "Players start with the original. You can switch to the new one" },
                                Choice {
                                    options: options(&[("replace", "Replace"), ("add", "Keep both")]),
                                    value: "{mode}",
                                    on_change: move |v| mode.set(v),
                                }
                            }
                        }
                        Row { label: "Delay", hint: if delay_value.is_some() { "Starts the new audio later. With a minus it starts earlier" } else { "Type a number, for example 0.5 or -0.5" },
                            NumberField { value: delay, step: 0.05, min: -86400.0 }
                            span { class: "text-xs text-zinc-400", "seconds" }
                        }
                        Row { label: "File name",
                            input { class: "{field}", style: "width: 260px;", value: "{name}", oninput: move |e| name.set(e.value()) }
                            span { class: "text-xs text-zinc-400", ".{video_ext}" }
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
                        ToolProgressBar { label: "Saving the video", progress: *progress.read(), detail: None }
                    } else if let Some(err) = error_msg.read().as_ref() {
                        p { class: "text-xs text-rose-300 select-text", "{err}" }
                    } else if !notes.is_empty() {
                        div { class: "space-y-1",
                            for note in notes {
                                p { key: "{note}", class: "text-xs text-zinc-400", "{note}" }
                            }
                        }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-between gap-4 shrink-0",
                    p { class: "text-xs text-zinc-400 min-w-0 truncate",
                        if let Some(saved) = saved_path.read().as_ref() {
                            "Saved as {file_name(saved)}"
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
                            disabled: working || audio.read().is_none() || delay_value.is_none(),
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

    fn args(video: &str, codec: &str, replace: bool, delay: f64) -> String {
        let video_ext = video.rsplit('.').next().unwrap().to_string();
        build_args(&Job {
            video: video.to_string(),
            duration: 12.5,
            tracks: 1,
            audio: NewAudio { path: "new.x".into(), codec: codec.into(), duration: 20.0 },
            replace,
            delay,
            out_file: format!("out.{video_ext}").into(),
            video_ext,
        })
        .join(" ")
    }

    #[test]
    fn replaces_or_keeps_the_original_audio() {
        let replace = args("in.mp4", "aac", true, 0.0);
        assert!(replace.contains("-map 0:v -map 1:a:0 -map 0:s? -map_chapters 0 -c copy"), "{replace}");
        assert!(replace.contains("-disposition:a:0 default -t 12.500000 out.mp4"), "{replace}");
        let both = args("in.mkv", "aac", false, 0.0);
        assert!(both.contains("-map 0:V -map 0:a? -map 1:a:0 -map 0:s? -map 0:t?"), "{both}");
        assert!(both.contains("-disposition:a:1 0"), "{both}");
    }

    #[test]
    fn delay_works_in_every_file_type() {
        assert!(args("in.mp4", "mp3", true, 0.25).contains("-i in.mp4 -itsoffset 0.250 -i new.x"));
        assert!(args("in.mkv", "mp3", true, -0.5).contains("-i in.mkv -ss 0.500 -i new.x"));
        // AVI can't store it: real silence, so the audio has to be encoded.
        let avi = args("in.avi", "mp3", true, 0.5);
        assert!(avi.contains("-c:a:0 libmp3lame") && avi.contains("-filter:a:0 adelay=500:all=1"), "{avi}");
        assert!(!avi.contains("itsoffset"));
    }

    #[test]
    fn audio_is_only_converted_when_it_does_not_fit() {
        for (ext, codec, name) in [("mp4", "pcm_s16le", Some("AAC")), ("mp4", "mp3", None), ("mkv", "flac", None), ("webm", "mp3", Some("Opus")), ("flv", "pcm_s16le", Some("MP3"))] {
            assert_eq!(encoder_for(ext, codec).map(|e| e.2), name, "{codec} in {ext}");
        }
    }
}
