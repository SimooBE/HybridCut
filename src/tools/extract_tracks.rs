use dioxus::prelude::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use crate::components::export_panel::sanitize_filename;
use crate::state::VideoMetadata;
use crate::tools::detection::scene::stop_scan;
use crate::tools::extract_audio::{copy_codec, copy_ext, run_step};
use crate::tools::gif::delete_soon;
use crate::tools::modal::ToolProgressBar;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Video,
    Sound,
    Subtitles,
    Cover,
    /// Fonts and other files inside the video.
    File,
    Chapters,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Video => "Video",
            Kind::Sound => "Sound",
            Kind::Subtitles => "Subtitles",
            Kind::Cover => "Cover",
            Kind::File => "File",
            Kind::Chapters => "Chapters",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Track {
    kind: Kind,
    /// Stream index in the video. Not used for chapters.
    index: usize,
    codec: String,
    /// Shown in the list, for example "AAC, Stereo, eng".
    details: String,
    /// Name of the saved file, without the name of the video in front.
    file: String,
}

/// Extension and codec for saving subtitles. None: there is no file type for them.
pub fn subtitle_file(codec: &str) -> Option<(&'static str, &'static str)> {
    match codec {
        "subrip" | "srt" => Some(("srt", "copy")),
        "ass" | "ssa" => Some(("ass", "copy")),
        "webvtt" => Some(("vtt", "copy")),
        // Subtitles of MP4 files only exist inside a video: save them as text.
        "mov_text" | "text" => Some(("srt", "srt")),
        "hdmv_pgs_subtitle" => Some(("sup", "copy")),
        "dvd_subtitle" | "dvb_subtitle" => Some(("mks", "copy")),
        _ => None,
    }
}

/// The tracks in ffprobe's answer, and the names of the ones that can't be saved.
fn read_tracks(json: &serde_json::Value) -> (Vec<Track>, Vec<String>) {
    let mut tracks: Vec<Track> = Vec::new();
    let mut left_out = Vec::new();
    for stream in json["streams"].as_array().unwrap_or(&Vec::new()) {
        let text = |value: &serde_json::Value| value.as_str().unwrap_or("").trim().to_string();
        let index = stream["index"].as_u64().unwrap_or(0) as usize;
        let codec = text(&stream["codec_name"]).to_lowercase();
        let language = Some(text(&stream["tags"]["language"])).filter(|l| !l.is_empty() && l != "und");
        let title = Some(text(&stream["tags"]["title"])).filter(|t| !t.is_empty());
        let file_name = text(&stream["tags"]["filename"]);
        let number = tracks.len() + 1;
        let is_cover = stream["disposition"]["attached_pic"].as_u64() == Some(1);

        let mut details = vec![codec.to_uppercase()];
        let (kind, name, ext) = match text(&stream["codec_type"]).as_str() {
            "video" if is_cover => {
                let ext = match codec.as_str() {
                    "mjpeg" => "jpg",
                    "png" => "png",
                    "webp" => "webp",
                    "bmp" => "bmp",
                    _ => "mkv",
                };
                (Kind::Cover, "cover".to_string(), ext)
            }
            "video" => {
                let ext = if matches!(codec.as_str(), "h264" | "hevc" | "mpeg4" | "av1") { "mp4" } else { "mkv" };
                if let (Some(w), Some(h)) = (stream["width"].as_u64(), stream["height"].as_u64()) {
                    details.push(format!("{} x {}", w, h));
                }
                (Kind::Video, "video".to_string(), ext)
            }
            "audio" => {
                details.push(match stream["channels"].as_u64().unwrap_or(2) {
                    1 => "Mono".to_string(),
                    2 => "Stereo".to_string(),
                    6 => "5.1".to_string(),
                    8 => "7.1".to_string(),
                    n => format!("{} channels", n),
                });
                (Kind::Sound, "sound".to_string(), copy_ext(&codec))
            }
            "subtitle" => match subtitle_file(&codec) {
                Some((ext, _)) => (Kind::Subtitles, "subtitles".to_string(), ext),
                None => {
                    left_out.push(codec.to_uppercase());
                    continue;
                }
            },
            "attachment" => {
                // Only the bare file name, so a crafted name can't write outside the folder.
                let bare = file_name.rsplit(['/', '\\']).next().unwrap_or("").to_string();
                let bare = if bare.is_empty() { format!("file_{}", number) } else { sanitize_filename(&bare) };
                let taken = tracks.iter().any(|t| t.file.eq_ignore_ascii_case(&bare));
                let file = if taken { format!("{}_{}", number, bare) } else { bare };
                tracks.push(Track { kind: Kind::File, index, codec, details: file.clone(), file });
                continue;
            }
            // Timecodes and other data that is useless as a file.
            _ => continue,
        };
        details.extend(language.clone());
        // A name like "Stereo" only repeats what is already there.
        let title = title.filter(|t| !details.iter().any(|d| d.eq_ignore_ascii_case(t)));
        details.extend(title.clone());
        let mut parts = vec![number.to_string(), name];
        parts.extend(language);
        parts.extend(title.map(|t| t.chars().take(40).collect::<String>()));
        let file = format!("{}.{}", sanitize_filename(&parts.join("_")), ext);
        tracks.push(Track { kind, index, codec, details: details.join(", "), file });
    }
    let chapters = json["chapters"].as_array().map_or(0, |c| c.len());
    if chapters > 0 {
        tracks.push(Track {
            kind: Kind::Chapters,
            index: 0,
            codec: String::new(),
            details: if chapters == 1 { "1 chapter".to_string() } else { format!("{} chapters", chapters) },
            file: "chapters.txt".to_string(),
        });
    }
    (tracks, left_out)
}

pub fn probe(path: &str) -> Option<serde_json::Value> {
    let mut cmd = std::process::Command::new(crate::media::probe::get_ffprobe_path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let out = cmd.args(["-v", "error", "-show_format", "-show_streams", "-show_chapters", "-of", "json", path]).output().ok()?;
    serde_json::from_slice(&out.stdout).ok()
}

/// Where a track is saved: files of the video keep their own name.
fn track_path(folder: &Path, video_name: &str, track: &Track) -> PathBuf {
    if track.kind == Kind::File {
        folder.join(&track.file)
    } else {
        folder.join(format!("{}_{}", video_name, track.file))
    }
}

/// One run saves all tracks, so the video is read only once.
fn build_args(source: &str, tracks: &[Track], folder: &Path, video_name: &str) -> Vec<String> {
    let mut args: Vec<String> = ["-y", "-hide_banner", "-nostats", "-progress", "pipe:2"].map(String::from).to_vec();
    let mut outputs: Vec<String> = Vec::new();
    for track in tracks {
        let path = track_path(folder, video_name, track).to_string_lossy().to_string();
        let map = format!("0:{}", track.index);
        let codec = match track.kind {
            Kind::File => {
                args.extend([format!("-dump_attachment:{}", track.index), path]);
                continue;
            }
            Kind::Chapters => {
                // Only without the global ones: a plain "-map_metadata -1" also removes the chapter names.
                outputs.extend(["-map_metadata:g", "-1", "-map_chapters", "0", "-f", "ffmetadata"].map(String::from));
                outputs.push(path);
                continue;
            }
            Kind::Sound => copy_codec(&track.codec),
            Kind::Subtitles => subtitle_file(&track.codec).map_or("copy", |(_, codec)| codec),
            _ => "copy",
        };
        outputs.extend(["-map", &map, "-c", codec, "-map_chapters", "-1"].map(String::from));
        if track.kind == Kind::Cover && !path.ends_with(".mkv") {
            outputs.extend(["-frames:v", "1", "-update", "1", "-f", "image2"].map(String::from));
        }
        if path.ends_with(".wav") {
            // A normal WAV file can't be larger than 4 GB.
            outputs.extend(["-rf64", "auto"].map(String::from));
        }
        outputs.push(path);
    }
    if outputs.is_empty() {
        // Only files are saved: ffmpeg still wants an output.
        outputs.extend(["-map_metadata", "-1", "-f", "ffmetadata", "-"].map(String::from));
    }
    args.extend(["-i".to_string(), source.to_string()]);
    args.extend(outputs);
    args
}

#[component]
pub fn TrackExtractorModal(video: VideoMetadata, on_close: EventHandler<()>) -> Element {
    let source = Path::new(&video.file_path);
    let video_name = source.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let mut tracks = use_signal(|| None::<Vec<Track>>);
    let mut left_out = use_signal(Vec::<String>::new);
    let mut chosen = use_signal(Vec::<bool>::new);
    let mut folder =
        use_signal(|| source.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default());

    let mut is_working = use_signal(|| false);
    let mut progress = use_signal(|| 0.0f64);
    let mut error_msg = use_signal(|| None::<String>);
    // The new folder and one file in it.
    let mut saved = use_signal(|| None::<(PathBuf, PathBuf)>);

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
    use_hook({
        let path = video.file_path.clone();
        move || {
            spawn(async move {
                let json = tokio::task::spawn_blocking(move || probe(&path)).await.ok().flatten();
                let (list, not_possible) = json.map(|j| read_tracks(&j)).unwrap_or_default();
                chosen.set(vec![true; list.len()]);
                left_out.set(not_possible);
                tracks.set(Some(list));
            });
        }
    });

    let working = *is_working.read();
    let count = chosen.read().iter().filter(|c| **c).count();
    let total = chosen.read().len();

    let start = {
        let (cancelled, child_pid, unfinished) = (cancelled.clone(), child_pid.clone(), unfinished.clone());
        let (source, video_name, duration) = (video.file_path.clone(), video_name.clone(), video.duration);
        move |_| {
            let picked: Vec<Track> = tracks
                .peek()
                .iter()
                .flatten()
                .zip(chosen.peek().iter())
                .filter(|(_, on)| **on)
                .map(|(t, _)| t.clone())
                .collect();
            error_msg.set(None);
            saved.set(None);
            // A new folder each time: "name", else "name (2)"...
            let out_dir = crate::media::cutter::free_dir_path(Path::new(folder.peek().as_str()), &video_name);
            if std::fs::create_dir_all(&out_dir).is_err() {
                error_msg.set(Some("HybridCut can't save in this folder. Choose another one.".to_string()));
                return;
            }
            // Removed again if it fails or is cancelled: the files, then the empty folder.
            let files: Vec<PathBuf> = picked.iter().map(|t| track_path(&out_dir, &video_name, t)).collect();
            let first_file = files[0].clone();
            let mut all = files;
            all.push(out_dir.clone());
            unfinished.replace(all);

            cancelled.store(false, Ordering::Relaxed);
            is_working.set(true);
            progress.set(0.0);
            crate::media::taskbar::start_standalone("Extract Tracks");
            let args = build_args(&source, &picked, &out_dir, &video_name);
            let (cancelled, child_pid, unfinished) = (cancelled.clone(), child_pid.clone(), unfinished.clone());
            spawn(async move {
                let log_id = crate::media::command_log::start_command(
                    "Extract Tracks",
                    &crate::media::cutter::get_ffmpeg_path().to_string_lossy(),
                    &args,
                    Some(out_dir.to_string_lossy().to_string()),
                );
                let result = run_step(&args, duration, (0.0, 1.0), &child_pid, progress).await;
                if cancelled.load(Ordering::Relaxed) {
                    crate::media::command_log::fail_command(&log_id, "Cancelled", None);
                    crate::media::taskbar::clear();
                    delete_soon(unfinished.take());
                } else if let Err(output) = result {
                    let message = if output.contains("No space left") {
                        "The disk is full."
                    } else {
                        "The tracks could not be saved. Command History has the details."
                    };
                    crate::media::command_log::fail_command(&log_id, message, Some(output));
                    crate::media::taskbar::set_error();
                    error_msg.set(Some(message.to_string()));
                    delete_soon(unfinished.take());
                } else {
                    crate::media::command_log::complete_command(&log_id, Some(format!("Saved to {}", out_dir.display())));
                    crate::media::taskbar::complete();
                    unfinished.take();
                    saved.set(Some((out_dir, first_file)));
                }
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

    let row = "px-4 py-2 flex items-center gap-3 text-xs cursor-pointer hover:bg-zinc-800/50";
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
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Extract Tracks" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Saves the parts of the video as separate files, exactly as they are" }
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
                    if let Some(list) = tracks.read().as_ref() {
                        if list.is_empty() {
                            p { class: "text-xs text-zinc-300", "No tracks were found in this video." }
                        } else {
                            div { class: "border border-zinc-800 rounded-md overflow-hidden",
                                if list.len() > 1 {
                                    label { class: "{row} border-b border-zinc-800 bg-[#15161a] text-zinc-400",
                                        input {
                                            r#type: "checkbox",
                                            class: "w-3.5 h-3.5",
                                            checked: count == total,
                                            onchange: move |_| chosen.set(vec![count != total; total]),
                                        }
                                        span { "{count} of {total} selected" }
                                    }
                                }
                                div { class: "divide-y divide-zinc-800 overflow-y-auto", style: "max-height: 300px;",
                                    for (i, t) in list.iter().enumerate() {
                                        label { key: "{i}", class: "{row}",
                                            input {
                                                r#type: "checkbox",
                                                class: "w-3.5 h-3.5 shrink-0",
                                                checked: chosen.read().get(i).copied().unwrap_or(false),
                                                onchange: move |_| {
                                                    if let Some(on) = chosen.write().get_mut(i) {
                                                        *on = !*on;
                                                    }
                                                },
                                            }
                                            span { class: "w-16 text-zinc-500 shrink-0", "{t.kind.name()}" }
                                            span { class: "flex-1 min-w-0 truncate text-zinc-200", title: "{t.details}", "{t.details}" }
                                            span { class: "text-zinc-500 shrink-0", {t.file.rsplit('.').next().unwrap_or("").to_uppercase()} }
                                        }
                                    }
                                }
                            }
                            if !left_out.read().is_empty() {
                                p { class: "text-xs text-zinc-400", "Subtitles that can't be saved as a file: {left_out.read().join(\", \")}" }
                            }
                            div { class: "border border-zinc-800 rounded-md px-4 py-2.5 flex items-center justify-between gap-4",
                                p { class: "text-[12px] text-zinc-100 shrink-0", "Folder" }
                                div { class: "flex items-center gap-2 min-w-0",
                                    span { class: "text-xs text-zinc-400 truncate", title: "{folder}", "{folder}" }
                                    button { r#type: "button", onclick: browse, class: "{small_button}", "Browse" }
                                }
                            }
                        }
                    } else {
                        p { class: "text-xs text-zinc-400", "Reading the tracks..." }
                    }

                    if working {
                        ToolProgressBar { label: "Saving the tracks", progress: *progress.read(), detail: None }
                    } else if let Some(err) = error_msg.read().as_ref() {
                        p { class: "text-xs text-rose-300 select-text", "{err}" }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-between gap-4 shrink-0",
                    p { class: "text-xs text-zinc-400 min-w-0 truncate",
                        if let Some((dir, _)) = saved.read().as_ref() {
                            "Saved in the folder {dir.file_name().unwrap_or_default().to_string_lossy()}"
                        } else if total > 0 {
                            "Saved in a new folder: {video_name}"
                        }
                    }
                    div { class: "flex items-center gap-2 shrink-0",
                        if working {
                            button { r#type: "button", onclick: move |_| stop_scan(&cancelled, &child_pid), class: "{quiet_button}", "Cancel" }
                        } else {
                            button { r#type: "button", onclick: move |_| on_close.call(()), class: "{quiet_button}", "Close" }
                        }
                        if let Some((_, file)) = saved.read().clone() {
                            button { r#type: "button", onclick: move |_| crate::state::show_item_in_folder(&file.to_string_lossy()), class: "{quiet_button}", "Open Folder" }
                        }
                        button { r#type: "button", disabled: working || count == 0, onclick: start, class: "{main_button}",
                            if count == 1 { "Extract 1 Track" } else if count == 0 { "Extract Tracks" } else { "Extract {count} Tracks" }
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

    fn sample() -> (Vec<Track>, Vec<String>) {
        read_tracks(&serde_json::json!({
            "streams": [
                {"index": 0, "codec_type": "video", "codec_name": "h264", "width": 1920, "height": 1080},
                {"index": 1, "codec_type": "audio", "codec_name": "pcm_s16be", "channels": 2, "tags": {"language": "eng"}},
                {"index": 2, "codec_type": "data", "codec_name": "bin_data"},
                {"index": 3, "codec_type": "subtitle", "codec_name": "mov_text", "tags": {"language": "fre", "title": "Signs / Songs"}},
                {"index": 4, "codec_type": "subtitle", "codec_name": "eia_608"},
                {"index": 5, "codec_type": "video", "codec_name": "mjpeg", "disposition": {"attached_pic": 1}},
                {"index": 6, "codec_type": "attachment", "tags": {"filename": "../../bad.ttf"}},
            ],
            "chapters": [{}, {}],
        }))
    }

    #[test]
    fn every_track_gets_a_fitting_file() {
        let (tracks, left_out) = sample();
        let files: Vec<&str> = tracks.iter().map(|t| t.file.as_str()).collect();
        assert_eq!(files, ["1_video.mp4", "2_sound_eng.wav", "3_subtitles_fre_Signs _ Songs.srt", "4_cover.jpg", "bad.ttf", "chapters.txt"]);
        assert_eq!(left_out, ["EIA_608"]);
        assert_eq!(tracks[1].details, "PCM_S16BE, Stereo, eng");
    }

    #[test]
    fn only_the_chosen_tracks_are_saved() {
        let (tracks, _) = sample();
        let args = build_args("in.mp4", &tracks[1..3], Path::new("out"), "in").join(" ");
        assert!(args.contains("-map 0:1 -c pcm_s16le"), "{args}");
        assert!(args.contains("-map 0:3 -c srt"), "{args}");
        assert!(!args.contains("0:0") && !args.contains("dump_attachment"), "{args}");
        let font = build_args("in.mp4", &tracks[4..5], Path::new("out"), "in").join(" ");
        assert!(font.find("-dump_attachment:6") < font.find("-i in.mp4"), "{font}");
    }
}
