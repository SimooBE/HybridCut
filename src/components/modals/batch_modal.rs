use crate::components::modals::settings_modal::general_tab::{Choice, Toggle};
use crate::state::{ExportSettings, Segment, StreamMetadata, VideoMetadata};
use crate::tools::modal::{options, Row};
use dioxus::prelude::*;

const VIDEO_EXTS: [&str; 16] = [
    "mp4", "mkv", "mov", "m4v", "avi", "ts", "m2ts", "mts", "webm", "wmv", "flv", "mpg", "mpeg", "vob", "3gp", "mxf",
];

/// A file's details, read with ffprobe (the same details opening a video reads).
pub fn probe_metadata(path: &str) -> Result<VideoMetadata, String> {
    let probe = crate::media::probe::probe_video(path)?;
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let (mut vid_codec, mut vid_pix_fmt, mut aud_codec) = ("none".to_string(), String::new(), "none".to_string());
    let (mut width, mut height, mut fps) = (1920u32, 1080u32, 30.0f64);
    let (mut found_video, mut has_audio, mut has_cover) = (false, false, false);
    let streams: Vec<StreamMetadata> = probe
        .streams
        .into_iter()
        .map(|s| {
            if s.codec_type == "video" && s.is_attached_pic {
                has_cover = true;
            }
            if s.codec_type == "video" && !s.is_attached_pic && !found_video {
                found_video = true;
                vid_codec = s.codec_name.clone();
                vid_pix_fmt = s.pix_fmt.clone().unwrap_or_default();
                width = s.width.unwrap_or(1920);
                height = s.height.unwrap_or(1080);
                fps = s.fps.unwrap_or(30.0);
            }
            if s.codec_type == "audio" {
                has_audio = true;
                if aud_codec == "none" {
                    aud_codec = s.codec_name.clone();
                }
            }
            StreamMetadata {
                index: s.index,
                codec_name: s.codec_name,
                codec_type: s.codec_type,
                width: s.width,
                height: s.height,
                fps: s.fps,
                channels: s.channels,
                sample_rate: s.sample_rate,
                language: s.language,
                title: s.title,
                is_default: s.is_default,
                is_forced: s.is_forced,
                pix_fmt: s.pix_fmt,
            }
        })
        .collect();
    if !found_video {
        return Err("no video track".to_string());
    }
    let is_non_native = crate::media::probe::is_media_non_native(
        &ext,
        &probe.format_name,
        &vid_codec,
        &vid_pix_fmt,
        &aud_codec,
        has_audio,
    );
    Ok(VideoMetadata {
        file_path: path.to_string(),
        file_name: probe.file_name.clone(),
        file_size: probe.file_size,
        format_name: probe.format_name,
        duration: probe.duration.max(0.1),
        width,
        height,
        fps,
        video_codec: vid_codec,
        audio_codec: aud_codec,
        has_audio,
        is_non_native,
        streams,
        chapters: probe
            .chapters
            .into_iter()
            .map(|c| crate::state::ChapterMetadata { id: c.id, start: c.start, end: c.end, title: c.title })
            .collect(),
        keyframes: Vec::new(),
        is_vfr: probe.is_vfr,
        vfr_reason: probe.vfr_reason,
        declared_fps: Some(probe.declared_fps),
        avg_fps: Some(probe.avg_fps),
        rotation: probe.rotation,
        has_cover,
        initial_poster: None,
    })
}

/// Seconds from "90", "2.5", "2,5" or "00:01:30". Empty is 0, None when it isn't a time.
fn parse_secs(text: &str) -> Option<f64> {
    let t = text.trim().replace(',', ".");
    if t.is_empty() {
        return Some(0.0);
    }
    if !t.chars().all(|c| c.is_ascii_digit() || c == ':' || c == '.') {
        return None;
    }
    if t.contains(':') {
        Some(crate::time_utils::parse_timecode(&t, 30.0).max(0.0))
    } else {
        t.parse::<f64>().ok()
    }
}

fn x_icon() -> Element {
    rsx! {
        svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
            line { x1: "18", y1: "6", x2: "6", y2: "18" }
            line { x1: "6", y1: "6", x2: "18", y2: "18" }
        }
    }
}

/// One file ready for the export queue.
pub type BatchItem = (VideoMetadata, ExportSettings, Vec<Segment>);

/// The changes ticked in the batch window.
#[derive(Clone, PartialEq)]
struct BatchChanges {
    trim: Option<(f64, f64, bool)>, // seconds off the start, off the end, frame-exact
    rotate_deg: i32,                // 0, 90, 180, 270 (clockwise)
    flip: String,                   // "none", "horizontal", "vertical"
    remove_audio: bool,
    container: Option<String>,      // mp4 / mkv / mov
}

/// Export settings that make exactly the ticked changes (nothing else is touched).
fn settings_for(c: &BatchChanges) -> ExportSettings {
    let mut s = ExportSettings::default();
    s.mode = "fast".to_string();
    if let Some((_, _, exact)) = c.trim {
        if exact {
            // Frame-exact cut; files Smart can't handle are re-encoded instead.
            s.mode = "smart".to_string();
        }
    }
    s.rotate_deg = c.rotate_deg;
    s.flip = c.flip.clone();
    if c.remove_audio {
        s.audio_action = "mute".to_string();
    }
    if let Some(ext) = &c.container {
        s.output_container = ext.clone();
    }
    s
}

/// Tools > Batch Process Files: the changes ticked here are applied to every file, through the
/// export queue.
#[component]
pub fn BatchModal(
    default_export_dir: String,
    on_close: EventHandler<()>,
    /// The jobs, whether to start the queue now, and whether this window stays open.
    on_add_jobs: EventHandler<(Vec<BatchItem>, bool, bool)>,
) -> Element {
    let mut files = use_signal(Vec::<String>::new);
    let mut trim_start = use_signal(|| "0".to_string());
    let mut trim_end = use_signal(|| "0".to_string());
    let mut trim_exact = use_signal(|| false);
    let mut rotate_deg = use_signal(|| 0i32);
    let mut flip = use_signal(|| "none".to_string());
    let mut remove_audio = use_signal(|| false);
    let mut container = use_signal(|| "same".to_string()); // "same" | "mp4" | "mkv" | "mov"
    let mut next_to_source = use_signal(|| true);
    let start_dir = default_export_dir.clone();
    let mut out_dir = use_signal(move || {
        if !start_dir.is_empty() {
            start_dir.clone()
        } else {
            std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .map(|p| std::path::Path::new(&p).join(crate::state::videos_folder_name()).to_string_lossy().to_string())
                .unwrap_or_default()
        }
    });
    let mut name_pattern = use_signal(|| "{name}_edited".to_string());
    let mut busy = use_signal(|| None::<(usize, usize)>);
    let mut problems = use_signal(Vec::<String>::new);
    let mut queued = use_signal(|| 0usize);

    let on_add_files = move |_| {
        spawn(async move {
            if let Some(picked) = rfd::AsyncFileDialog::new()
                .add_filter("Videos", &VIDEO_EXTS)
                .add_filter("All files", &["*"])
                .pick_files()
                .await
            {
                let mut list = files.read().clone();
                for f in picked {
                    let p = f.path().to_string_lossy().to_string();
                    if !list.contains(&p) {
                        list.push(p);
                    }
                }
                files.set(list);
            }
        });
    };

    let on_browse = move |_| {
        spawn(async move {
            if let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await {
                out_dir.set(folder.path().to_string_lossy().to_string());
            }
        });
    };

    let (cut_start, cut_end) = (parse_secs(&trim_start.read()), parse_secs(&trim_end.read()));
    let bad_time = cut_start.is_none() || cut_end.is_none();
    let (cut_start, cut_end) = (cut_start.unwrap_or(0.0), cut_end.unwrap_or(0.0));
    let cuts = cut_start > 0.0 || cut_end > 0.0;
    let changes = BatchChanges {
        trim: if cuts { Some((cut_start, cut_end, *trim_exact.read())) } else { None },
        rotate_deg: *rotate_deg.read(),
        flip: flip.read().clone(),
        remove_audio: *remove_audio.read(),
        container: Some(container.read().clone()).filter(|c| c != "same"),
    };
    let has_change = cuts
        || changes.rotate_deg != 0
        || changes.flip != "none"
        || changes.remove_audio
        || changes.container.is_some();

    // Reads every file, builds its settings and clip, then hands them to the queue.
    let mut run = move |start_now: bool, changes: BatchChanges| {
        if busy.read().is_some() || files.read().is_empty() {
            return;
        }
        let list = files.read().clone();
        let to_source = *next_to_source.read();
        let dir = out_dir.read().clone();
        let pattern = name_pattern.read().trim().to_string();
        problems.set(Vec::new());
        busy.set(Some((0, list.len())));
        spawn(async move {
            let mut items: Vec<BatchItem> = Vec::new();
            let mut errs: Vec<String> = Vec::new();
            let mut skipped: Vec<String> = Vec::new();
            for (i, path) in list.iter().enumerate() {
                busy.set(Some((i, list.len())));
                let p = path.clone();
                let name = std::path::Path::new(path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.clone());
                match tokio::task::spawn_blocking(move || probe_metadata(&p))
                    .await
                    .unwrap_or_else(|_| Err("couldn't be read".to_string()))
                {
                    Err(e) => {
                        // The program's own text ("moov atom not found") says nothing to the user.
                        let reason = if e == "no video track" { "there is no video in this file" } else { "this file can't be opened as a video" };
                        errs.push(format!("{}: {}", name, reason));
                        skipped.push(path.clone());
                    }
                    Ok(meta) => {
                        let (start, end) = match changes.trim {
                            Some((a, b, _)) => (a, meta.duration - b),
                            None => (0.0, meta.duration),
                        };
                        if end - start < 0.1 {
                            errs.push(format!("{}: only {:.1} seconds long, so nothing is left after cutting", name, meta.duration));
                            skipped.push(path.clone());
                            continue;
                        }
                        let mut s = settings_for(&changes);
                        s.save_in_source_dir = to_source;
                        if !to_source {
                            s.output_dir = dir.clone();
                        }
                        s.output_filename_pattern = if pattern.is_empty() { "{name}_edited".to_string() } else { pattern.clone() };
                        let seg = Segment::new("seg-1", "Clip 1", start, end.min(meta.duration), crate::state::get_clip_color(0));
                        items.push((meta, s, vec![seg]));
                    }
                }
            }
            busy.set(None);
            problems.set(errs.clone());
            queued.set(items.len());
            if !items.is_empty() {
                on_add_jobs.call((items, start_now, !errs.is_empty()));
                if !errs.is_empty() {
                    // The others are in the queue: starting again must not make them twice.
                    files.set(skipped);
                }
            }
        });
    };

    let file_list: Vec<(String, String)> = files
        .read()
        .iter()
        .map(|f| {
            let name = std::path::Path::new(f).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            (f.clone(), name)
        })
        .collect();
    let count = file_list.len();
    let busy_text = (*busy.read())
        .map(|(done, total)| format!("Reading files {} of {}...", done + 1, total))
        .unwrap_or_default();
    let is_busy = busy.read().is_some();
    let can_run = count > 0 && has_change && !bad_time && !is_busy && (*next_to_source.read() || !out_dir.read().trim().is_empty());
    let footer_hint = if bad_time {
        "Enter a time like 90 or 00:01:30".to_string()
    } else if !problems.read().is_empty() {
        match *queued.read() {
            0 => String::new(),
            1 => "1 video is in the queue".to_string(),
            n => format!("{} videos are in the queue", n),
        }
    } else if count == 0 {
        "Add the videos to change".to_string()
    } else if !has_change {
        "Choose at least one change".to_string()
    } else {
        String::new()
    };
    let field = "h-7 bg-zinc-900 border border-zinc-700 rounded-md px-2 text-xs text-zinc-100 focus:outline-none focus:border-teal-500";
    let label = "text-[12px] font-semibold text-zinc-100";
    let button = "px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer shrink-0";
    let secondary = "px-4 py-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer";
    let primary = if can_run {
        "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-[#e2ff22] hover:bg-[#a7cb12] text-black cursor-pointer"
    } else {
        "px-4 py-1.5 rounded-md text-xs font-semibold bg-zinc-800 text-zinc-500 cursor-not-allowed"
    };
    let secondary_run = if can_run { secondary } else { "px-4 py-1.5 text-xs font-medium text-zinc-600 rounded-md cursor-not-allowed" };
    let status_text = if !busy_text.is_empty() { busy_text.clone() } else { footer_hint };
    let changes_queue = changes.clone();
    let changes_start = changes.clone();

    rsx! {
        div {
            class: "fixed inset-0 z-[100] flex items-center justify-center bg-black/70 p-4 select-none",
            onclick: move |_| {
                if !is_busy {
                    on_close.call(());
                }
            },
            div {
                class: "bg-[#18191d] border border-zinc-700/80 rounded-xl w-full max-w-2xl max-h-[90vh] shadow-2xl overflow-hidden flex flex-col",
                onclick: move |e| e.stop_propagation(),
                div { class: "px-5 py-3.5 border-b border-zinc-800 bg-[#15161a] flex items-center justify-between shrink-0",
                    div {
                        h2 { class: "text-sm font-semibold text-zinc-100", "Batch Process Files" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Make the same changes to many videos. The originals stay as they are." }
                    }
                    button {
                        r#type: "button",
                        title: "Close (Esc)",
                        disabled: is_busy,
                        onclick: move |_| on_close.call(()),
                        class: "w-7 h-7 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer",
                        {x_icon()}
                    }
                }
                div { class: "p-5 overflow-y-auto space-y-4 text-xs",
                    div { class: "space-y-2",
                        div { class: "flex items-center justify-between",
                            p { class: "{label}", if count == 0 { "Videos" } else { "Videos ({count})" } }
                            div { class: "flex gap-1",
                                if count > 0 {
                                    button { r#type: "button", onclick: move |_| { files.set(Vec::new()); problems.set(Vec::new()); }, class: "{secondary}", "Clear" }
                                }
                                button { r#type: "button", onclick: on_add_files, class: "{button}", "Add Files" }
                            }
                        }
                        if !problems.read().is_empty() {
                            div { class: "border border-zinc-800 rounded-md px-4 py-2.5 space-y-1 select-text",
                                p { class: "text-[12px] font-semibold text-rose-300", "Skipped" }
                                for p in problems.read().iter() {
                                    p { class: "text-[11px] text-zinc-300 break-words", "{p}" }
                                }
                            }
                        }
                        if count > 0 {
                            div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800 max-h-32 overflow-y-auto",
                                for (i, (f, fname)) in file_list.iter().enumerate() {
                                    div { key: "{f}", class: "flex items-center justify-between gap-2 px-4 py-1.5",
                                        span { class: "text-[12px] text-zinc-300 truncate", title: "{f}", "{fname}" }
                                        button {
                                            r#type: "button",
                                            title: "Remove",
                                            onclick: move |_| {
                                                let mut l = files.read().clone();
                                                if i < l.len() {
                                                    l.remove(i);
                                                }
                                                files.set(l);
                                            },
                                            class: "p-1 text-zinc-500 hover:text-zinc-100 rounded-md cursor-pointer shrink-0",
                                            {x_icon()}
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "space-y-2",
                        p { class: "{label}", "Changes" }
                        div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                            Row { label: "Cut the start and end", hint: "In seconds, or like 00:01:30",
                                span { class: "text-zinc-400", "Start" }
                                input { class: "w-20 {field}", value: "{trim_start}", oninput: move |e| trim_start.set(e.value()) }
                                span { class: "text-zinc-400 ml-1", "End" }
                                input { class: "w-20 {field}", value: "{trim_end}", oninput: move |e| trim_end.set(e.value()) }
                            }
                            if cuts {
                                Row {
                                    label: "How to cut",
                                    hint: if *trim_exact.read() { "On the exact frame, a little slower" } else { "Can start a little earlier than you asked" },
                                    Choice {
                                        options: options(&[("fast", "Fast"), ("exact", "Exact")]),
                                        value: if *trim_exact.read() { "exact" } else { "fast" },
                                        on_change: move |v: String| trim_exact.set(v == "exact"),
                                    }
                                }
                            }
                            Row { label: "Rotate",
                                Choice {
                                    options: options(&[("0", "Off"), ("270", "90\u{b0} left"), ("90", "90\u{b0} right"), ("180", "180\u{b0}")]),
                                    value: rotate_deg.read().to_string(),
                                    on_change: move |v: String| rotate_deg.set(v.parse().unwrap_or(0)),
                                }
                            }
                            Row {
                                label: "Flip",
                                hint: if *flip.read() == "none" { "" } else { "Re-encodes the videos, so it takes longer" },
                                Choice {
                                    options: options(&[("none", "Off"), ("horizontal", "Left to right"), ("vertical", "Upside down")]),
                                    value: flip.read().clone(),
                                    on_change: move |v| flip.set(v),
                                }
                            }
                            Row { label: "Format",
                                Choice {
                                    options: options(&[("same", "Same"), ("mp4", "MP4"), ("mkv", "MKV"), ("mov", "MOV")]),
                                    value: container.read().clone(),
                                    on_change: move |v| container.set(v),
                                }
                            }
                            Row { label: "Remove the sound",
                                Toggle { on: *remove_audio.read(), on_change: move |v| remove_audio.set(v) }
                            }
                        }
                    }

                    div { class: "space-y-2",
                        p { class: "{label}", "Save" }
                        div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                            Row { label: "Folder",
                                Choice {
                                    options: options(&[("source", "Next to each video"), ("other", "Another folder")]),
                                    value: if *next_to_source.read() { "source" } else { "other" },
                                    on_change: move |v: String| next_to_source.set(v == "source"),
                                }
                            }
                            if !*next_to_source.read() {
                                div { class: "px-4 py-2.5 flex items-center gap-2",
                                    input { class: "min-w-0 flex-1 {field}", value: "{out_dir}", oninput: move |e| out_dir.set(e.value()) }
                                    button { r#type: "button", onclick: on_browse, class: "{button}", "Browse" }
                                }
                            }
                            Row { label: "File name", hint: "{{name}} is the name of the original",
                                input { class: "{field}", style: "width: 240px;", value: "{name_pattern}", oninput: move |e| name_pattern.set(e.value()) }
                            }
                        }
                    }
                }
                footer { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] shrink-0 flex items-center justify-between gap-2",
                    span { class: "text-xs text-zinc-400 min-w-0", "{status_text}" }
                    div { class: "flex gap-2",
                        button { r#type: "button", disabled: is_busy, onclick: move |_| on_close.call(()), class: "{secondary}", "Cancel" }
                        button { r#type: "button", disabled: !can_run, onclick: move |_| run(false, changes_queue.clone()), class: "{secondary_run}", "Add to queue" }
                        button { r#type: "button", disabled: !can_run, onclick: move |_| run(true, changes_start.clone()), class: "{primary}", "Start" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> BatchChanges {
        BatchChanges { trim: None, rotate_deg: 0, flip: "none".into(), remove_audio: false, container: None }
    }

    #[test]
    fn times_are_read_or_refused() {
        assert_eq!(parse_secs("90"), Some(90.0));
        assert_eq!(parse_secs("2,5"), Some(2.5));
        assert_eq!(parse_secs(""), Some(0.0));
        assert_eq!(parse_secs("00:01:30"), Some(90.0));
        assert_eq!(parse_secs("abc"), None);
        assert_eq!(parse_secs("-3"), None);
        assert_eq!(parse_secs("1.2.3"), None);
    }

    #[test]
    fn settings_follow_the_ticked_changes() {
        let s = settings_for(&BatchChanges { trim: Some((10.0, 0.0, false)), ..none() });
        assert_eq!((s.mode.as_str(), s.output_container.as_str(), s.audio_action.as_str()), ("fast", "original", "copy"));
        let s = settings_for(&BatchChanges { trim: Some((10.0, 0.0, true)), ..none() });
        assert_eq!(s.mode, "smart");
        let s = settings_for(&BatchChanges { container: Some("mp4".into()), remove_audio: true, ..none() });
        assert_eq!((s.mode.as_str(), s.output_container.as_str(), s.audio_action.as_str()), ("fast", "mp4", "mute"));
        let s = settings_for(&BatchChanges { rotate_deg: 90, flip: "horizontal".into(), ..none() });
        assert_eq!((s.rotate_deg, s.flip.as_str()), (90, "horizontal"));
    }
}
