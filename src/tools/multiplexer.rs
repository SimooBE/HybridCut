use dioxus::prelude::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use crate::components::export_panel::sanitize_filename;
use crate::languages;
use crate::state::{Segment, VideoMetadata};
use crate::tools::detection::scene::stop_scan;
use crate::tools::extract_audio::run_step;
use crate::tools::extract_tracks::{probe, subtitle_file};
use crate::tools::gif::delete_soon;
use crate::tools::modal::ToolProgressBar;
use crate::tools::video::parse_chapter_file;

/// In the order of the window and of the new file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Video,
    Audio,
    Subtitles,
    Chapters,
    Cover,
    Font,
}

impl Kind {
    /// Video, audio and subtitles have a name, a language and a default track.
    fn is_track(self) -> bool {
        matches!(self, Kind::Video | Kind::Audio | Kind::Subtitles)
    }

    /// A file has only one set of chapters and one cover.
    fn only_one(self) -> bool {
        matches!(self, Kind::Chapters | Kind::Cover)
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Video => "Video",
            Kind::Audio => "Audio",
            Kind::Subtitles => "Subtitles",
            Kind::Chapters => "Chapters",
            Kind::Cover => "Cover",
            Kind::Font => "Font",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Source {
    /// Stream index in the file.
    Stream(usize),
    /// Chapters of a video file.
    Chapters,
    /// The file itself: a picture, a font or a text file with chapters.
    File,
    /// Chapters made from the clips on the timeline.
    Clips,
}

#[derive(Clone, Debug, PartialEq)]
struct Item {
    id: usize,
    kind: Kind,
    source: Source,
    path: String,
    /// Part of a file that was added here, not of the open video.
    added: bool,
    enabled: bool,
    codec: String,
    details: String,
    name: String,
    /// A code from the list, a language someone added, or "und".
    language: String,
    /// The text while someone types a language that is not in the list.
    typing: Option<String>,
    is_default: bool,
    is_forced: bool,
    duration: f64,
}

fn extension(path: &str) -> String {
    Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

fn chapters_text(count: usize) -> String {
    if count == 1 { "1 chapter".to_string() } else { format!("{} chapters", count) }
}

/// An item without a name, language or other settings.
fn plain_item(kind: Kind, source: Source, path: &str, details: String) -> Item {
    Item {
        id: 0,
        kind,
        source,
        path: path.to_string(),
        added: false,
        enabled: true,
        codec: String::new(),
        details,
        name: String::new(),
        language: "und".to_string(),
        typing: None,
        is_default: false,
        is_forced: false,
        duration: 0.0,
    }
}

/// Everything in a video, audio or subtitle file that can go into an MKV, and the names of what can't.
fn read_items(json: &serde_json::Value, path: &str) -> (Vec<Item>, Vec<String>) {
    let mut items = Vec::new();
    let mut left_out = Vec::new();
    let duration = json["format"]["duration"].as_str().and_then(|d| d.parse().ok()).unwrap_or(0.0);
    for stream in json["streams"].as_array().unwrap_or(&Vec::new()) {
        let text = |value: &serde_json::Value| value.as_str().unwrap_or("").trim().to_string();
        let flag = |name: &str| stream["disposition"][name].as_u64() == Some(1);
        let codec = text(&stream["codec_name"]).to_lowercase();
        let source = Source::Stream(stream["index"].as_u64().unwrap_or(0) as usize);
        let mut details = vec![codec.to_uppercase()];
        let kind = match text(&stream["codec_type"]).as_str() {
            "video" if flag("attached_pic") => {
                details = vec!["Picture in the video".to_string()];
                Kind::Cover
            }
            "video" => {
                if let (Some(w), Some(h)) = (stream["width"].as_u64(), stream["height"].as_u64()) {
                    details.push(format!("{} x {}", w, h));
                }
                let fps = text(&stream["avg_frame_rate"]);
                if let Some((Ok(a), Ok(b))) = fps.split_once('/').map(|(a, b)| (a.parse::<f64>(), b.parse::<f64>())) {
                    if a > 0.0 && b > 0.0 {
                        details.push(format!("{} fps", ((a / b) * 100.0).round() / 100.0));
                    }
                }
                Kind::Video
            }
            "audio" => {
                details.push(match stream["channels"].as_u64().unwrap_or(2) {
                    1 => "Mono".to_string(),
                    2 => "Stereo".to_string(),
                    6 => "5.1".to_string(),
                    8 => "7.1".to_string(),
                    n => format!("{} channels", n),
                });
                Kind::Audio
            }
            "subtitle" if subtitle_file(&codec).is_some() => Kind::Subtitles,
            "subtitle" => {
                left_out.push(format!("{} subtitles", codec.to_uppercase()));
                continue;
            }
            "attachment" => {
                details = vec![text(&stream["tags"]["filename"])];
                Kind::Font
            }
            _ => continue,
        };
        let mut item = plain_item(kind, source, path, details.join(", "));
        item.duration = duration;
        if kind.is_track() {
            // MP4 files have a "handler" here, which is not a name.
            item.name = Some(text(&stream["tags"]["title"])).filter(|t| !t.to_lowercase().contains("handler")).unwrap_or_default();
            let language = text(&stream["tags"]["language"]);
            item.language = languages::code_of(&language).map(String::from).unwrap_or(language);
            if item.language.is_empty() {
                item.language = "und".to_string();
            }
            item.is_default = flag("default");
            item.is_forced = flag("forced");
        }
        item.codec = codec;
        items.push(item);
    }
    let chapters = json["chapters"].as_array().map_or(0, |c| c.len());
    if chapters > 0 {
        items.push(plain_item(Kind::Chapters, Source::Chapters, path, chapters_text(chapters)));
    }
    (items, left_out)
}

/// Reads any file that can be added. Err: why it can't be used.
fn read_file(path: &str) -> Result<(Vec<Item>, Vec<String>), String> {
    let not_usable = || format!("{} can't be added: there is nothing in it that fits into an MKV.", file_name(path));
    match extension(path).as_str() {
        "txt" | "xml" | "cue" => match parse_chapter_file(Path::new(path)) {
            Some((count, _)) if count > 0 => {
                Ok((vec![plain_item(Kind::Chapters, Source::File, path, chapters_text(count))], Vec::new()))
            }
            _ => Err(format!("{} can't be added: there are no chapters in it.", file_name(path))),
        },
        "jpg" | "jpeg" | "png" => Ok((vec![plain_item(Kind::Cover, Source::File, path, file_name(path))], Vec::new())),
        "ttf" | "otf" | "ttc" | "woff" | "woff2" => {
            Ok((vec![plain_item(Kind::Font, Source::File, path, file_name(path))], Vec::new()))
        }
        _ => {
            let (mut items, left_out) = probe(path).map(|json| read_items(&json, path)).unwrap_or_default();
            // AC3, MP3 and SRT files can't store a language: it is often in their name.
            if let [item] = items.as_mut_slice() {
                if item.language == "und" && matches!(item.kind, Kind::Audio | Kind::Subtitles) {
                    let name = Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    if let Some(code) = languages::in_file_name(&name) {
                        item.language = code.to_string();
                    }
                }
            }
            if items.is_empty() { Err(not_usable()) } else { Ok((items, left_out)) }
        }
    }
}

/// A chapter file next to the video that belongs to it: "Movie_chapters.txt" for "Movie.mkv" or
/// "Movie_1_video.mp4".
fn chapter_file_for(video_path: &str) -> Option<PathBuf> {
    let video = Path::new(video_path);
    let video_name = video.file_stem()?.to_string_lossy().to_lowercase();
    let mut found: Vec<PathBuf> = std::fs::read_dir(video.parent()?)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let ext = extension(&path.to_string_lossy());
            let name = path.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
            if ext == "cue" {
                return name == video_name;
            }
            let base = ["_chapters", "-chapters", ".chapters"].iter().find_map(|end| name.strip_suffix(end));
            matches!(ext.as_str(), "txt" | "xml")
                && base.is_some_and(|base| {
                    video_name.strip_prefix(base).is_some_and(|rest| rest.is_empty() || rest.starts_with(['_', '-']))
                })
        })
        .filter(|path| parse_chapter_file(path).is_some_and(|(count, _)| count > 0))
        .collect();
    // The closest name first.
    found.sort_by_key(|path| std::cmp::Reverse(path.as_os_str().len()));
    found.into_iter().next()
}

/// Puts new items into their group. The tracks that are there stay the default ones; new chapters
/// or a new cover take the place of the old ones.
fn add_items(items: &mut Vec<Item>, new: Vec<Item>, added: bool) {
    for mut item in new {
        item.id = items.iter().map(|i| i.id + 1).max().unwrap_or(0);
        item.added = added;
        let others = || items.iter().filter(|i| i.kind == item.kind);
        if item.is_default && others().any(|i| i.is_default) {
            item.is_default = false;
        }
        if item.kind.only_one() && others().any(|i| i.enabled) {
            if added && item.source == Source::File {
                items.iter_mut().filter(|i| i.kind == item.kind).for_each(|i| i.enabled = false);
            } else {
                item.enabled = false;
            }
        }
        items.push(item);
    }
    items.sort_by_key(|i| i.kind);
}

fn set_enabled(items: &mut [Item], id: usize, on: bool) {
    let Some(kind) = items.iter().find(|i| i.id == id).map(|i| i.kind) else { return };
    for item in items.iter_mut() {
        if item.id == id {
            item.enabled = on;
        } else if on && item.kind == kind && kind.only_one() {
            item.enabled = false;
        }
    }
}

/// One default track of each kind. It goes to the top: some TVs always play the first one.
fn set_default(items: &mut Vec<Item>, id: usize, on: bool) {
    let Some(at) = items.iter().position(|i| i.id == id) else { return };
    let kind = items[at].kind;
    items.iter_mut().filter(|i| i.kind == kind).for_each(|i| i.is_default = false);
    items[at].is_default = on;
    if on {
        let item = items.remove(at);
        let top = items.iter().position(|i| i.kind == kind).unwrap_or(at);
        items.insert(top, item);
    }
}

/// Swaps a track with the one above or below it.
fn move_item(items: &mut [Item], id: usize, up: bool) {
    let Some(at) = items.iter().position(|i| i.id == id) else { return };
    let other = if up { at.checked_sub(1) } else { Some(at + 1) };
    if let Some(other) = other.filter(|o| items.get(*o).is_some_and(|i| i.kind == items[at].kind)) {
        items.swap(at, other);
    }
}

fn clips_as_chapters(clips: &[Segment]) -> String {
    let mut text = String::from(";FFMETADATA1\n");
    for clip in clips {
        let mut name = String::new();
        for c in clip.name.chars() {
            if matches!(c, '=' | ';' | '#' | '\\' | '\n') {
                name.push('\\');
            }
            name.push(c);
        }
        let ms = |seconds: f64| (seconds * 1000.0).round() as u64;
        text.push_str(&format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n", ms(clip.start), ms(clip.end), name));
    }
    text
}

struct Plan {
    /// Saves the cover that is inside a video as a picture first: MKV files only take it as a file.
    cover_step: Option<Vec<String>>,
    args: Vec<String>,
}

/// `chapters` is the text file with the chapters, `cover` the picture for the cover.
fn build_plan(items: &[Item], chapters: Option<&Path>, cover: Option<&Path>, out_file: &Path) -> Plan {
    let used: Vec<&Item> = items.iter().filter(|i| i.enabled).collect();
    let start = || ["-y", "-hide_banner", "-nostats", "-progress", "pipe:2"].map(String::from).to_vec();
    let path_text = |path: &Path| path.to_string_lossy().to_string();

    // Files to read. A cover from a video is saved by its own step.
    let mut inputs: Vec<&str> = Vec::new();
    for item in &used {
        let from_media = matches!(item.source, Source::Stream(_) | Source::Chapters) && item.kind != Kind::Cover;
        if from_media && !inputs.contains(&item.path.as_str()) {
            inputs.push(&item.path);
        }
    }
    let mut args = start();
    for path in &inputs {
        args.extend(crate::media::cutter::copy_input_fixes(path));
        args.extend(["-i".to_string(), path.to_string()]);
    }
    if let Some(file) = chapters {
        args.extend(["-f".to_string(), "ffmetadata".to_string(), "-i".to_string(), path_text(file)]);
    }

    let input_of = |item: &Item| inputs.iter().position(|p| *p == item.path).unwrap_or(0);
    let mut settings: Vec<String> = Vec::new();
    let mut fonts = 0;
    for (kind, letter) in [(Kind::Video, "v"), (Kind::Audio, "a"), (Kind::Subtitles, "s"), (Kind::Font, "t")] {
        for (number, item) in used.iter().filter(|i| i.kind == kind && i.source != Source::File).enumerate() {
            let Source::Stream(index) = item.source else { continue };
            args.extend(["-map".to_string(), format!("{}:{}", input_of(item), index)]);
            if kind == Kind::Font {
                fonts += 1;
                continue;
            }
            // Subtitles of MP4 files don't exist in MKV files: they become SRT.
            if let Some((_, codec)) = subtitle_file(&item.codec).filter(|(_, c)| kind == Kind::Subtitles && *c != "copy") {
                settings.extend([format!("-c:s:{}", number), codec.to_string()]);
            }
            if matches!(item.codec.as_str(), "pcm_bluray" | "pcm_dvd") {
                settings.extend([format!("-c:a:{}", number), "pcm_s24le".to_string()]);
            }
            if item.codec == "mpeg4" {
                // Old AVI videos can have frames packed in a way that only works in AVI.
                settings.extend([format!("-bsf:v:{}", number), "mpeg4_unpack_bframes".to_string()]);
            }
            let (code, extra) = languages::stored_as(item.typing.as_deref().unwrap_or(&item.language));
            let name = match extra {
                Some(language) if item.name.trim().is_empty() => language,
                Some(language) => format!("{} ({})", item.name.trim(), language),
                None => item.name.trim().to_string(),
            };
            let flags = match (item.is_default, item.is_forced) {
                (true, true) => "default+forced",
                (true, false) => "default",
                (false, true) => "forced",
                (false, false) => "0",
            };
            settings.extend([
                format!("-metadata:s:{}:{}", letter, number),
                format!("title={}", name),
                format!("-metadata:s:{}:{}", letter, number),
                format!("language={}", code),
                format!("-disposition:{}:{}", letter, number),
                flags.to_string(),
            ]);
        }
    }

    let chapter_input = match used.iter().find(|i| i.kind == Kind::Chapters) {
        Some(item) if item.source == Source::Chapters => input_of(item).to_string(),
        Some(_) if chapters.is_some() => inputs.len().to_string(),
        _ => "-1".to_string(),
    };
    args.extend(["-map_chapters".to_string(), chapter_input, "-c".to_string(), "copy".to_string()]);
    args.extend(settings);

    let mut attach = |path: String, mime: &str, name: Option<&str>| {
        args.extend(["-attach".to_string(), path, format!("-metadata:s:t:{}", fonts), format!("mimetype={}", mime)]);
        if let Some(name) = name {
            args.extend([format!("-metadata:s:t:{}", fonts), format!("filename={}", name)]);
        }
        fonts += 1;
    };
    for item in used.iter().filter(|i| i.kind == Kind::Font && i.source == Source::File) {
        let mime = match extension(&item.path).as_str() {
            "ttf" => "application/x-truetype-font",
            "otf" => "application/vnd.ms-opentype",
            "ttc" => "font/collection",
            "woff" => "application/font-woff",
            _ => "application/font-woff2",
        };
        attach(item.path.clone(), mime, None);
    }
    let mut cover_step = None;
    if let (Some(item), Some(picture)) = (used.iter().find(|i| i.kind == Kind::Cover), cover) {
        if extension(&path_text(picture)) == "png" {
            attach(path_text(picture), "image/png", Some("cover.png"));
        } else {
            attach(path_text(picture), "image/jpeg", Some("cover.jpg"));
        }
        if let Source::Stream(index) = item.source {
            let codec = if matches!(item.codec.as_str(), "mjpeg" | "png") { "copy" } else { "png" };
            let mut step = start();
            step.extend(["-i".to_string(), item.path.clone(), "-map".to_string(), format!("0:{}", index)]);
            step.extend(["-c", codec, "-frames:v", "1", "-update", "1", "-f", "image2"].map(String::from));
            step.push(path_text(picture));
            cover_step = Some(step);
        }
    }
    args.push(path_text(out_file));
    Plan { cover_step, args }
}

/// Makes the MKV file. Ok(false): cancelled.
async fn make_file(
    items: Vec<Item>,
    clips: Vec<Segment>,
    out_file: PathBuf,
    cancelled: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
    unfinished: Rc<RefCell<Vec<PathBuf>>>,
    mut progress: Signal<f64>,
) -> Result<bool, String> {
    let temp = |name: &str| std::env::temp_dir().join(format!("hybridcut_mux_{}_{}", std::process::id(), name));
    unfinished.borrow_mut().push(out_file.clone());

    let mut chapter_file = None;
    if let Some(item) = items.iter().find(|i| i.enabled && i.kind == Kind::Chapters) {
        let text = match item.source {
            Source::Clips => Some(clips_as_chapters(&clips)),
            Source::File => parse_chapter_file(Path::new(&item.path)).map(|(_, text)| text),
            _ => None,
        };
        if let Some(text) = text {
            let file = temp("chapters.txt");
            unfinished.borrow_mut().push(file.clone());
            std::fs::write(&file, text).map_err(|_| "The chapters could not be prepared.".to_string())?;
            chapter_file = Some(file);
        }
    }
    let cover = items.iter().find(|i| i.enabled && i.kind == Kind::Cover).map(|item| {
        if item.source == Source::File {
            return PathBuf::from(&item.path);
        }
        let file = temp(if item.codec == "mjpeg" { "cover.jpg" } else { "cover.png" });
        unfinished.borrow_mut().push(file.clone());
        file
    });

    let duration = items.iter().filter(|i| i.enabled).map(|i| i.duration).fold(0.0, f64::max);
    let plan = build_plan(&items, chapter_file.as_deref(), cover.as_deref(), &out_file);
    let ffmpeg = crate::media::cutter::get_ffmpeg_path();
    for args in plan.cover_step.iter().chain([&plan.args]) {
        let is_main = args == &plan.args;
        let log_id = crate::media::command_log::start_command(
            "Track Multiplexer",
            &ffmpeg.to_string_lossy(),
            args,
            args.last().cloned(),
        );
        let bar = if is_main { (0.0, 1.0) } else { (0.0, 0.0) };
        let result = run_step(args, duration, bar, &child_pid, progress).await;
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
                "The file could not be made. Command History has the details."
            };
            crate::media::command_log::fail_command(&log_id, message, Some(output));
            return Err(message.to_string());
        }
        crate::media::command_log::complete_command(&log_id, args.last().map(|out| format!("Saved to {}", out)));
    }
    progress.set(100.0);
    unfinished.borrow_mut().retain(|f| f != &out_file);
    Ok(true)
}

const TRACK_COLUMNS: &str = "display: grid; grid-template-columns: 14px minmax(0, 1fr) 160px 170px 48px 48px 74px; column-gap: 12px; align-items: center;";
const OTHER_COLUMNS: &str = "display: grid; grid-template-columns: 14px 64px minmax(0, 1fr) 74px; column-gap: 12px; align-items: center;";
const FIELD: &str = "h-7 px-2.5 bg-zinc-900 border border-zinc-700 rounded-md text-xs text-zinc-100 focus:outline-none focus:border-teal-500 transition";
const ICON_BUTTON: &str = "w-5 h-5 flex items-center justify-center rounded text-zinc-400 hover:text-white hover:bg-zinc-800 transition cursor-pointer disabled:opacity-20 disabled:cursor-not-allowed";

#[component]
fn RemoveButton(items: Signal<Vec<Item>>, id: usize) -> Element {
    let mut items = items;
    rsx! {
        button {
            r#type: "button",
            class: "{ICON_BUTTON}",
            title: "Remove",
            onclick: move |_| items.write().retain(|i| i.id != id),
            svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                line { x1: "18", y1: "6", x2: "6", y2: "18" }
                line { x1: "6", y1: "6", x2: "18", y2: "18" }
            }
        }
    }
}

/// The languages of the list, the ones someone added, and "Add a language...".
#[component]
fn LanguageField(item: Item, items: Signal<Vec<Item>>, own_languages: Signal<Vec<String>>) -> Element {
    const ADD: &str = "add";
    let mut items = items;
    let mut own_languages = own_languages;
    let id = item.id;
    let mut change = move |language: Option<String>, typing: Option<String>| {
        if let Some(item) = items.write().iter_mut().find(|i| i.id == id) {
            if let Some(language) = language {
                item.language = language;
            }
            item.typing = typing;
        }
    };
    let mut add = move |typed: String| {
        let typed = typed.trim().to_string();
        if typed.is_empty() {
            change(None, None);
        } else if let Some(code) = languages::code_of(&typed) {
            change(Some(code.to_string()), None);
        } else {
            if !own_languages.peek().contains(&typed) {
                own_languages.write().push(typed.clone());
            }
            change(Some(typed), None);
        }
    };

    if let Some(text) = item.typing.clone() {
        let typed = text.clone();
        return rsx! {
            div { class: "flex items-center gap-1 min-w-0",
                input {
                    class: "{FIELD} min-w-0 flex-1",
                    placeholder: "Name or code",
                    value: "{text}",
                    onmounted: move |e| async move { let _ = e.set_focus(true).await; },
                    oninput: move |e| change(None, Some(e.value())),
                    onkeydown: move |e| {
                        if e.key() == Key::Enter {
                            add(text.clone());
                        } else if e.key() == Key::Escape {
                            e.stop_propagation();
                            change(None, None);
                        }
                    },
                }
                button {
                    r#type: "button",
                    class: "h-7 px-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer shrink-0",
                    onclick: move |_| add(typed.clone()),
                    "Add"
                }
            }
        };
    }

    let language = item.language.clone();
    let mut own = own_languages.read().clone();
    let is_own = own.contains(&language);
    // A code the video has that is not in the list.
    if !is_own && language != "und" && languages::code_of(&language).is_none() {
        own.push(language.clone());
    }
    rsx! {
        div { class: "flex items-center gap-1 min-w-0",
            select {
                class: "{FIELD} min-w-0 flex-1",
                onchange: move |e| {
                    if e.value() == ADD {
                        change(None, Some(String::new()));
                    } else {
                        change(Some(e.value()), None);
                    }
                },
                option { value: "und", selected: language == "und", "Not set" }
                option { value: ADD, "Add a language..." }
                if !own.is_empty() {
                    optgroup { label: "Yours",
                        for name in own {
                            option { key: "{name}", value: "{name}", selected: name == language, "{name}" }
                        }
                    }
                }
                optgroup { label: "Common",
                    for (code, name) in languages::common() {
                        option { key: "{code}", value: "{code}", selected: code == language, "{name}" }
                    }
                }
                optgroup { label: "All",
                    for (code, name) in languages::all().filter(|(code, _)| languages::common().all(|(c, _)| c != *code)) {
                        option { key: "{code}", value: "{code}", selected: code == language, "{name}" }
                    }
                }
            }
            if is_own {
                button {
                    r#type: "button",
                    class: "{ICON_BUTTON} shrink-0",
                    title: "Remove {language} from the list",
                    onclick: {
                        let language = language.clone();
                        move |_| {
                            own_languages.write().retain(|l| *l != language);
                            change(Some("und".to_string()), None);
                        }
                    },
                    svg { class: "w-3 h-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                        line { x1: "18", y1: "6", x2: "6", y2: "18" }
                        line { x1: "6", y1: "6", x2: "18", y2: "18" }
                    }
                }
            }
        }
    }
}

#[component]
fn TrackRow(item: Item, first: bool, last: bool, items: Signal<Vec<Item>>, own_languages: Signal<Vec<String>>) -> Element {
    let mut items = items;
    let id = item.id;
    let dim = if item.enabled { "" } else { "opacity-50" };
    rsx! {
        div { class: "px-4 py-2 text-xs", style: "{TRACK_COLUMNS}",
            input {
                r#type: "checkbox",
                class: "w-3.5 h-3.5",
                checked: item.enabled,
                onchange: move |_| {
                    let on = !item.enabled;
                    set_enabled(&mut items.write(), id, on);
                },
            }
            div { class: "min-w-0 {dim}",
                p { class: "text-zinc-200 truncate", title: "{item.details}", "{item.details}" }
                if item.added {
                    p { class: "text-[11px] text-zinc-500 truncate mt-0.5", title: "{item.path}", {file_name(&item.path)} }
                }
            }
            input {
                class: "{FIELD} w-full min-w-0 {dim}",
                placeholder: "No name",
                value: "{item.name}",
                oninput: move |e| {
                    if let Some(i) = items.write().iter_mut().find(|i| i.id == id) {
                        i.name = e.value();
                    }
                },
            }
            div { class: "min-w-0 {dim}", LanguageField { item: item.clone(), items, own_languages } }
            div { class: "flex justify-center {dim}",
                input {
                    r#type: "checkbox",
                    class: "w-3.5 h-3.5",
                    title: "Players start with this track",
                    checked: item.is_default,
                    onchange: move |_| set_default(&mut items.write(), id, !item.is_default),
                }
            }
            div { class: "flex justify-center {dim}",
                if item.kind == Kind::Subtitles {
                    input {
                        r#type: "checkbox",
                        class: "w-3.5 h-3.5",
                        title: "Shown even when subtitles are off, for example to translate signs",
                        checked: item.is_forced,
                        onchange: move |_| {
                            if let Some(i) = items.write().iter_mut().find(|i| i.id == id) {
                                i.is_forced = !i.is_forced;
                            }
                        },
                    }
                }
            }
            div { class: "flex items-center justify-end gap-1",
                if !(first && last) {
                    button {
                        r#type: "button",
                        class: "{ICON_BUTTON}",
                        title: "Move up",
                        disabled: first,
                        onclick: move |_| move_item(&mut items.write(), id, true),
                        svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            polyline { points: "18 15 12 9 6 15" }
                        }
                    }
                    button {
                        r#type: "button",
                        class: "{ICON_BUTTON}",
                        title: "Move down",
                        disabled: last,
                        onclick: move |_| move_item(&mut items.write(), id, false),
                        svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            polyline { points: "6 9 12 15 18 9" }
                        }
                    }
                }
                if item.added {
                    RemoveButton { items, id }
                }
            }
        }
    }
}

#[component]
fn OtherRow(item: Item, items: Signal<Vec<Item>>) -> Element {
    let mut items = items;
    let id = item.id;
    let dim = if item.enabled { "" } else { "opacity-50" };
    let from = match item.source {
        Source::Clips => String::new(),
        _ if item.added && item.details != file_name(&item.path) => format!("From {}", file_name(&item.path)),
        _ => String::new(),
    };
    rsx! {
        div { class: "px-4 py-2 text-xs", style: "{OTHER_COLUMNS}",
            input {
                r#type: "checkbox",
                class: "w-3.5 h-3.5",
                checked: item.enabled,
                onchange: move |_| {
                    let on = !item.enabled;
                    set_enabled(&mut items.write(), id, on);
                },
            }
            span { class: "text-zinc-500 {dim}", "{item.kind.name()}" }
            div { class: "min-w-0 {dim}",
                p { class: "text-zinc-200 truncate", title: "{item.details}", "{item.details}" }
                if !from.is_empty() {
                    p { class: "text-[11px] text-zinc-500 truncate mt-0.5", title: "{item.path}", "{from}" }
                }
            }
            div { class: "flex justify-end",
                if item.added {
                    RemoveButton { items, id }
                }
            }
        }
    }
}

#[component]
pub fn MultiplexerModal(
    video: Option<VideoMetadata>,
    clips: Vec<Segment>,
    own_languages: Vec<String>,
    on_change_languages: EventHandler<Vec<String>>,
    on_close: EventHandler<()>,
) -> Element {
    let video_path = video.as_ref().map(|v| v.file_path.clone()).unwrap_or_default();
    let mut items = use_signal(Vec::<Item>::new);
    let mut is_reading = use_signal(|| !video_path.is_empty());
    let mut notes = use_signal(Vec::<String>::new);
    let own_languages = use_signal(|| own_languages);
    let mut saved_languages = use_signal(|| own_languages.peek().clone());
    use_effect(move || {
        let now = own_languages.read().clone();
        if *saved_languages.peek() != now {
            saved_languages.set(now.clone());
            on_change_languages.call(now);
        }
    });

    let default_name = |path: &str| {
        let name = Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        if name.is_empty() { String::new() } else { format!("{}_muxed", name) }
    };
    let folder_of = |path: &str| Path::new(path).parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let mut name = use_signal(|| default_name(&video_path));
    let mut folder = use_signal(|| folder_of(&video_path));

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

    // What is in the open video.
    use_hook({
        let clips = clips.clone();
        move || {
            if video_path.is_empty() {
                return;
            }
            spawn(async move {
                let (read, chapters) = tokio::task::spawn_blocking(move || {
                    let chapters = chapter_file_for(&video_path)
                        .and_then(|file| read_file(&file.to_string_lossy()).ok())
                        .map(|(chapters, _)| chapters)
                        .unwrap_or_default();
                    (read_file(&video_path), chapters)
                })
                .await
                .unwrap_or_else(|_| (Err("The video could not be read.".to_string()), Vec::new()));
                let mut list = Vec::new();
                match read {
                    Ok((found, left_out)) => {
                        add_items(&mut list, found, false);
                        notes.set(left_out.iter().map(|what| format!("{} can't go into an MKV file.", what)).collect());
                    }
                    Err(e) => notes.set(vec![e]),
                }
                let own_chapters = list.iter().find(|i| i.kind == Kind::Chapters).map(|i| i.id);
                add_items(&mut list, chapters, true);
                if let Some(id) = own_chapters {
                    set_enabled(&mut list, id, true);
                }
                if clips.len() > 1 {
                    let mut item = plain_item(Kind::Chapters, Source::Clips, "", format!("Your {} clips as chapters", clips.len()));
                    item.enabled = false;
                    item.id = list.iter().map(|i| i.id + 1).max().unwrap_or(0);
                    list.push(item);
                    list.sort_by_key(|i| i.kind);
                }
                items.set(list);
                is_reading.set(false);
            });
        }
    });

    let add_files = move |_| {
        spawn(async move {
            let video = ["mp4", "mkv", "mov", "webm", "avi", "ts", "m2ts", "flv", "wmv", "vob"];
            let audio = ["mp3", "aac", "wav", "m4a", "flac", "ogg", "opus", "mka", "ac3", "eac3", "dts", "wma"];
            let subtitles = ["srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "mks"];
            let others = ["txt", "xml", "cue", "jpg", "jpeg", "png", "ttf", "otf", "ttc", "woff", "woff2"];
            let everything: Vec<&str> = [&video[..], &audio, &subtitles, &others].concat();
            let mut dialog = rfd::AsyncFileDialog::new()
                .add_filter("All supported files", &everything)
                .add_filter("Video", &video)
                .add_filter("Audio", &audio)
                .add_filter("Subtitles", &subtitles)
                .add_filter("Chapters, cover and fonts", &others)
                .add_filter("All files", &["*"]);
            let now = PathBuf::from(folder.peek().as_str());
            if now.is_dir() {
                dialog = dialog.set_directory(now);
            }
            let Some(picked) = dialog.pick_files().await else { return };
            is_reading.set(true);
            notes.set(Vec::new());
            error_msg.set(None);
            saved_path.set(None);
            for file in picked {
                let path = file.path().to_string_lossy().to_string();
                if items.peek().iter().any(|i| i.path.eq_ignore_ascii_case(&path)) {
                    notes.write().push(format!("{} is already in the list.", file_name(&path)));
                    continue;
                }
                let read = tokio::task::spawn_blocking({
                    let path = path.clone();
                    move || read_file(&path)
                })
                .await
                .unwrap_or_else(|_| Err(format!("{} could not be read.", file_name(&path))));
                match read {
                    Ok((found, left_out)) => {
                        add_items(&mut items.write(), found, true);
                        for what in left_out {
                            notes.write().push(format!("{} of {} can't go into an MKV file.", what, file_name(&path)));
                        }
                        if folder.peek().is_empty() {
                            folder.set(folder_of(&path));
                        }
                        if name.peek().is_empty() {
                            name.set(default_name(&path));
                        }
                    }
                    Err(e) => notes.write().push(e),
                }
            }
            is_reading.set(false);
        });
    };

    let list = items.read().clone();
    let working = *is_working.read();
    let count = list.iter().filter(|i| i.enabled && i.kind.is_track()).count();
    let can_start = !working && !*is_reading.read() && count > 0 && !folder.read().is_empty();

    let start = {
        let (cancelled, child_pid, unfinished) = (cancelled.clone(), child_pid.clone(), unfinished.clone());
        let clips = clips.clone();
        move |_| {
            if name.peek().trim().is_empty() {
                name.set("output".to_string());
            }
            let out_file =
                crate::media::cutter::free_output_path(&folder.peek(), &sanitize_filename(&name.peek()), "mkv");
            let (now, clips) = (items.peek().clone(), clips.clone());
            cancelled.store(false, Ordering::Relaxed);
            is_working.set(true);
            progress.set(0.0);
            error_msg.set(None);
            saved_path.set(None);
            crate::media::taskbar::start_standalone("Track Multiplexer");
            let (cancelled, child_pid, unfinished) = (cancelled.clone(), child_pid.clone(), unfinished.clone());
            spawn(async move {
                match make_file(now, clips, out_file.clone(), cancelled, child_pid, unfinished.clone(), progress).await {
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

    let small_button = "px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer shrink-0";
    let quiet_button = "px-4 py-2 text-xs font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer";
    let main_button = "px-4 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black disabled:opacity-40 disabled:cursor-not-allowed rounded-md text-xs font-bold transition cursor-pointer";
    let group = "border border-zinc-800 rounded-md overflow-hidden";
    let group_title = "px-4 py-2 bg-[#15161a] border-b border-zinc-800 text-[11px] text-zinc-500";
    let others: Vec<Item> = list.iter().filter(|i| !i.kind.is_track()).cloned().collect();

    rsx! {
        div {
            class: "fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4 select-none",
            onclick: move |_| {
                if !working {
                    on_close.call(());
                }
            },
            div {
                class: "bg-[#18191d] border border-zinc-700/80 shadow-2xl overflow-hidden flex flex-col w-full max-h-[90vh] rounded-xl",
                style: "max-width: 920px;",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-5 py-3.5 border-b border-zinc-800 bg-[#15161a] flex items-center justify-between gap-4 shrink-0",
                    div { class: "min-w-0",
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Track Multiplexer" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Puts everything that is ticked into one MKV file, without re-encoding" }
                    }
                    div { class: "flex items-center gap-3 shrink-0",
                        button { r#type: "button", disabled: working, onclick: add_files, class: "{small_button}", "Add Files" }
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
                }

                div { class: "p-5 space-y-4 overflow-y-auto",
                    for (kind, title) in [(Kind::Video, "Video tracks"), (Kind::Audio, "Audio tracks"), (Kind::Subtitles, "Subtitle tracks")] {
                        {
                            let tracks: Vec<Item> = list.iter().filter(|i| i.kind == kind).cloned().collect();
                            let last = tracks.len().saturating_sub(1);
                            rsx! {
                                div { key: "{title}", class: "{group}",
                                    div { class: "{group_title}", style: "{TRACK_COLUMNS}",
                                        span { class: "text-xs font-semibold text-zinc-200 whitespace-nowrap", style: "grid-column: 1 / 3;", "{title}" }
                                        if !tracks.is_empty() {
                                            span { "Name" }
                                            span { "Language" }
                                            span { class: "text-center", "Default" }
                                            span { class: "text-center", if kind == Kind::Subtitles { "Forced" } }
                                        }
                                    }
                                    div { class: "divide-y divide-zinc-800",
                                        if tracks.is_empty() {
                                            p { class: "px-4 py-2 text-xs text-zinc-500", if *is_reading.read() { "Reading..." } else { "None" } }
                                        }
                                        for (n, item) in tracks.into_iter().enumerate() {
                                            TrackRow { key: "{item.id}", first: n == 0, last: n == last, item: item.clone(), items, own_languages }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    div { class: "{group}",
                        div { class: "{group_title}",
                            span { class: "text-xs font-semibold text-zinc-200", "Others" }
                        }
                        div { class: "divide-y divide-zinc-800",
                            if others.is_empty() {
                                p { class: "px-4 py-2 text-xs text-zinc-500",
                                    if *is_reading.read() { "Reading..." } else { "None. You can add chapters, a cover picture and fonts." }
                                }
                            }
                            for item in others {
                                OtherRow { key: "{item.id}", item: item.clone(), items }
                            }
                        }
                    }
                }

                // From here on always in view, also with a long list.
                div { class: "px-5 py-3 border-t border-zinc-800 flex items-center justify-between gap-4 shrink-0",
                    div { class: "flex items-center gap-2 shrink-0",
                        span { class: "text-[12px] text-zinc-100", "File name" }
                        input { class: "{FIELD}", style: "width: 260px;", value: "{name}", oninput: move |e| name.set(e.value()) }
                        span { class: "text-xs text-zinc-400", ".mkv" }
                    }
                    div { class: "flex items-center gap-2 min-w-0",
                        span { class: "text-xs text-zinc-400 truncate", title: "{folder}", "{folder}" }
                        button { r#type: "button", onclick: browse, class: "{small_button}", "Browse" }
                    }
                }

                if working || error_msg.read().is_some() || !notes.read().is_empty() {
                    div { class: "px-5 py-3 border-t border-zinc-800 space-y-2 shrink-0",
                        for (n, note) in notes.read().iter().enumerate() {
                            p { key: "{n}", class: "text-xs text-amber-300 select-text", "{note}" }
                        }
                        if working {
                            ToolProgressBar { label: "Making the file", progress: *progress.read(), detail: None }
                        } else if let Some(err) = error_msg.read().as_ref() {
                            p { class: "text-xs text-rose-300 select-text", "{err}" }
                        }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-between gap-4 shrink-0",
                    p { class: "text-xs text-zinc-400 min-w-0 truncate",
                        if let Some(saved) = saved_path.read().as_ref() {
                            "Saved as {file_name(saved)}"
                        } else if count == 1 {
                            "1 track"
                        } else if count > 1 {
                            "{count} tracks"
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
                        button { r#type: "button", disabled: !can_start, onclick: start, class: "{main_button}", "Create MKV" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Item> {
        let json = serde_json::json!({
            "format": {"duration": "20.5"},
            "streams": [
                {"index": 0, "codec_type": "video", "codec_name": "h264", "width": 1920, "height": 1080, "avg_frame_rate": "30000/1001", "tags": {"title": "VideoHandler"}},
                {"index": 1, "codec_type": "audio", "codec_name": "aac", "channels": 2, "tags": {"language": "fre"}, "disposition": {"default": 1}},
                {"index": 2, "codec_type": "subtitle", "codec_name": "mov_text", "tags": {"language": "eng"}},
                {"index": 3, "codec_type": "video", "codec_name": "mjpeg", "disposition": {"attached_pic": 1}},
                {"index": 4, "codec_type": "attachment", "tags": {"filename": "a.ttf"}},
                {"index": 5, "codec_type": "subtitle", "codec_name": "eia_608"},
            ],
            "chapters": [{}, {}],
        });
        let (found, left_out) = read_items(&json, "in.mp4");
        assert_eq!(left_out, ["EIA_608 subtitles"]);
        let mut items = Vec::new();
        add_items(&mut items, found, false);
        items
    }

    fn args(items: &[Item]) -> String {
        build_plan(items, Some(Path::new("ch.txt")), Some(Path::new("c.jpg")), Path::new("out.mkv")).args.join(" ")
    }

    #[test]
    fn everything_is_in_its_group() {
        let items = sample();
        let kinds: Vec<Kind> = items.iter().map(|i| i.kind).collect();
        assert_eq!(kinds, [Kind::Video, Kind::Audio, Kind::Subtitles, Kind::Chapters, Kind::Cover, Kind::Font]);
        assert_eq!(items[0].details, "H264, 1920 x 1080, 29.97 fps");
        assert_eq!((items[0].name.as_str(), items[1].language.as_str()), ("", "fra"));
    }

    #[test]
    fn mp4_subtitles_cover_and_chapters_fit_into_mkv() {
        let items = sample();
        let plan = build_plan(&items, None, Some(Path::new("c.jpg")), Path::new("out.mkv"));
        let args = plan.args.join(" ");
        assert!(args.contains("-map 0:0 -map 0:1 -map 0:2 -map 0:4 -map_chapters 0 -c copy"), "{args}");
        assert!(args.contains("-c:s:0 srt"), "{args}");
        assert!(args.contains("-attach c.jpg -metadata:s:t:1 mimetype=image/jpeg"), "{args}");
        assert!(plan.cover_step.unwrap().join(" ").contains("-i in.mp4 -map 0:3 -c copy"));
    }

    #[test]
    fn typed_languages_and_names_are_saved() {
        let mut items = sample();
        items[1].language = "Elvish".to_string();
        items[2].typing = Some("Hebrew".to_string());
        items[2].name = "Songs".to_string();
        let args = args(&items);
        assert!(args.contains("-metadata:s:a:0 title=Elvish -metadata:s:a:0 language=und"), "{args}");
        assert!(args.contains("-metadata:s:s:0 title=Songs -metadata:s:s:0 language=heb"), "{args}");
    }

    #[test]
    fn added_files_go_into_the_groups() {
        let mut items = sample();
        let mut audio = plain_item(Kind::Audio, Source::Stream(0), "b.mp3", "MP3".into());
        audio.is_default = true;
        add_items(&mut items, vec![audio, plain_item(Kind::Chapters, Source::File, "b.txt", "3 chapters".into())], true);
        assert!(!items.iter().any(|i| i.path == "b.mp3" && i.is_default));
        let chapters: Vec<bool> = items.iter().filter(|i| i.kind == Kind::Chapters).map(|i| i.enabled).collect();
        assert_eq!(chapters, [false, true]);
        let now = args(&items);
        assert!(now.contains("-map 0:1 -map 1:0 -map 0:2") && now.contains("-map_chapters 2"), "{now}");

        // The new sound first.
        let id = items.iter().find(|i| i.path == "b.mp3").unwrap().id;
        set_default(&mut items, id, true);
        assert!(args(&items).contains("-map 0:0 -map 1:0 -map 0:1"));
        move_item(&mut items, id, false);
        assert!(args(&items).contains("-map 0:0 -map 0:1 -map 1:0"));
        // Never out of its group.
        move_item(&mut items, id, false);
        assert!(args(&items).contains("-map 0:0 -map 0:1 -map 1:0"));
    }
}
