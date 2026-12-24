use crate::state::{ExportSettings, Segment, StreamMetadata, VideoMetadata};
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

fn parse_secs(text: &str) -> f64 {
    let t = text.trim();
    if t.contains(':') {
        crate::time_utils::parse_timecode(t, 30.0).max(0.0)
    } else {
        t.parse::<f64>().unwrap_or(0.0).max(0.0)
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
    /// The jobs, and whether to start the queue now.
    on_add_jobs: EventHandler<(Vec<BatchItem>, bool)>,
) -> Element {
    let mut files = use_signal(Vec::<String>::new);
    let mut do_trim = use_signal(|| false);
    let mut trim_start = use_signal(|| "0".to_string());
    let mut trim_end = use_signal(|| "0".to_string());
    let mut trim_exact = use_signal(|| false);
    let mut do_rotate = use_signal(|| false);
    let mut rotate_deg = use_signal(|| 90i32);
    let mut flip = use_signal(|| "none".to_string());
    let mut do_mute = use_signal(|| false);
    let mut do_format = use_signal(|| false);
    let mut container = use_signal(|| "mp4".to_string());
    let mut menu_open = use_signal(|| false);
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

    let trim_values = (parse_secs(&trim_start.read()), parse_secs(&trim_end.read()));
    let rotate_active = *do_rotate.read() && (*rotate_deg.read() != 0 || *flip.read() != "none");
    let changes = BatchChanges {
        trim: if *do_trim.read() && (trim_values.0 > 0.0 || trim_values.1 > 0.0) {
            Some((trim_values.0, trim_values.1, *trim_exact.read()))
        } else {
            None
        },
        rotate_deg: if rotate_active { *rotate_deg.read() } else { 0 },
        flip: if rotate_active { flip.read().clone() } else { "none".to_string() },
        remove_audio: *do_mute.read(),
        container: if *do_format.read() { Some(container.read().clone()) } else { None },
    };
    let has_change = changes.trim.is_some()
        || rotate_active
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
                    Err(e) => errs.push(format!("{}: {}", name, e)),
                    Ok(meta) => {
                        let (start, end) = match changes.trim {
                            Some((a, b, _)) => (a, meta.duration - b),
                            None => (0.0, meta.duration),
                        };
                        if end - start < 0.1 {
                            errs.push(format!("{}: nothing left after cutting ({:.1} s long)", name, meta.duration));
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
            if !items.is_empty() {
                on_add_jobs.call((items, start_now));
                if errs.is_empty() {
                    on_close.call(());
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
    let can_run = count > 0 && has_change && !is_busy && (*next_to_source.read() || !out_dir.read().trim().is_empty());
    let footer_hint = if count == 0 {
        "Add the videos to change."
    } else if !has_change {
        "Add at least one change."
    } else {
        ""
    };
    let field = "bg-zinc-900 border border-zinc-700 rounded-md px-2.5 py-1.5 text-xs text-zinc-100 focus:outline-none focus:border-teal-500";
    let label = "text-[12px] font-semibold text-zinc-100";
    let change_title = "text-[12px] font-semibold text-zinc-100";
    let sub = "pt-1.5 flex items-center gap-2 flex-wrap text-zinc-400";
    let menu_item = "w-full text-left px-3 py-1.5 text-xs text-zinc-200 hover:bg-teal-500/15 hover:text-teal-200 cursor-pointer";
    let remove_btn = "p-1 text-zinc-500 hover:text-zinc-100 hover:bg-zinc-800 rounded-md cursor-pointer";
    let any_added = *do_trim.read() || *do_rotate.read() || *do_mute.read() || *do_format.read();
    let all_added = *do_trim.read() && *do_rotate.read() && *do_mute.read() && *do_format.read();
    let note = "text-[11px] text-zinc-500";
    let secondary = "px-4 py-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer";
    let primary = if can_run {
        "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-[#e2ff22] hover:bg-[#a7cb12] text-black cursor-pointer"
    } else {
        "px-4 py-1.5 rounded-md text-xs font-semibold bg-zinc-800 text-zinc-500 cursor-not-allowed"
    };
    let secondary_run = if can_run { secondary } else { "px-4 py-1.5 text-xs font-medium text-zinc-600 rounded-md cursor-not-allowed" };
    let status_text = if !busy_text.is_empty() { busy_text.clone() } else { footer_hint.to_string() };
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
                class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden flex flex-col",
                style: "max-width: 640px; max-height: 90vh;",
                onclick: move |e| {
                    e.stop_propagation();
                    menu_open.set(false);
                },
                div { class: "px-6 py-4 border-b border-zinc-800",
                    h2 { class: "text-sm font-semibold text-zinc-100", "Batch process files" }
                    p { class: "text-[12px] text-zinc-400 mt-1", "Apply the same changes to many videos. Each video is saved as a new file through the export queue." }
                }
                div { class: "px-6 py-4 overflow-y-auto space-y-5 text-xs",
                    div { class: "space-y-2",
                        div { class: "flex items-center justify-between",
                            p { class: "{label}", if count == 0 { "1. Videos" } else { "1. Videos ({count})" } }
                            div { class: "flex gap-1",
                                if count > 0 {
                                    button { r#type: "button", onclick: move |_| files.set(Vec::new()), class: "{secondary}", "Clear" }
                                }
                                button { r#type: "button", onclick: on_add_files, class: "px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer", "Add files..." }
                            }
                        }
                        if count == 0 {
                            p { class: "text-[11px] text-zinc-500 border border-dashed border-zinc-700 rounded-md px-3 py-4 text-center", "No videos yet. Use Add files to choose them." }
                        } else {
                            div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800 max-h-48 overflow-y-auto",
                                for (i, (f, fname)) in file_list.iter().enumerate() {
                                    div { key: "{f}", class: "flex items-center justify-between gap-2 px-3 py-1.5",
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
                                            svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                                line { x1: "18", y1: "6", x2: "6", y2: "18" }
                                                line { x1: "6", y1: "6", x2: "18", y2: "18" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "space-y-2",
                        div { class: "flex items-center justify-between",
                            p { class: "{label}", "2. Changes" }
                            div { class: "relative",
                                button {
                                    r#type: "button",
                                    disabled: all_added,
                                    onclick: move |e| {
                                        e.stop_propagation();
                                        let open = *menu_open.read();
                                        menu_open.set(!open);
                                    },
                                    class: if all_added { "px-3 py-1.5 bg-zinc-800 text-zinc-500 rounded-md text-xs font-medium cursor-not-allowed flex items-center gap-1.5" } else { "px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer flex items-center gap-1.5" },
                                    "Add a change"
                                    svg { class: "w-3 h-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                        polyline { points: "6 9 12 15 18 9" }
                                    }
                                }
                                if *menu_open.read() {
                                    div { class: "absolute right-0 top-full mt-1 bg-zinc-900 border border-zinc-700 rounded-lg shadow-2xl py-1 z-50",
                                        style: "width: 14rem;",
                                        onclick: move |e| e.stop_propagation(),
                                        if !*do_trim.read() {
                                            button { r#type: "button", class: "{menu_item}", onclick: move |_| { do_trim.set(true); menu_open.set(false); }, "Cut the start / end" }
                                        }
                                        if !*do_rotate.read() {
                                            button { r#type: "button", class: "{menu_item}", onclick: move |_| { do_rotate.set(true); menu_open.set(false); }, "Rotate / flip" }
                                        }
                                        if !*do_mute.read() {
                                            button { r#type: "button", class: "{menu_item}", onclick: move |_| { do_mute.set(true); menu_open.set(false); }, "Remove the audio" }
                                        }
                                        if !*do_format.read() {
                                            button { r#type: "button", class: "{menu_item}", onclick: move |_| { do_format.set(true); menu_open.set(false); }, "Change the format" }
                                        }
                                    }
                                }
                            }
                        }
                        if !any_added {
                            p { class: "text-[11px] text-zinc-500 border border-dashed border-zinc-700 rounded-md px-3 py-4 text-center", "No changes yet. Use Add a change." }
                        } else {
                            div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                                if *do_trim.read() {
                                    div { class: "px-3 py-2.5",
                                        div { class: "flex items-center justify-between",
                                            p { class: "{change_title}", "Cut the start / end" }
                                            button { r#type: "button", title: "Remove this change", class: "{remove_btn}", onclick: move |_| do_trim.set(false), {x_icon()} }
                                        }
                                        div { class: "{sub}",
                                            span { "Remove the first" }
                                            input { class: "w-20 {field}", value: "{trim_start}", oninput: move |e| trim_start.set(e.value()) }
                                            span { "and the last" }
                                            input { class: "w-20 {field}", value: "{trim_end}", oninput: move |e| trim_end.set(e.value()) }
                                            span { "seconds (or 00:01:30)" }
                                        }
                                        label { class: "pt-1.5 flex items-center gap-2 cursor-pointer text-zinc-400",
                                            input { r#type: "checkbox", checked: *trim_exact.read(), onchange: move |e| trim_exact.set(e.value() == "true") }
                                            "Frame-exact (Smart). Off: fast, cuts land on keyframes."
                                        }
                                    }
                                }
                                if *do_rotate.read() {
                                    div { class: "px-3 py-2.5",
                                        div { class: "flex items-center justify-between",
                                            p { class: "{change_title}", "Rotate / flip" }
                                            button { r#type: "button", title: "Remove this change", class: "{remove_btn}", onclick: move |_| do_rotate.set(false), {x_icon()} }
                                        }
                                        div { class: "{sub}",
                                            select {
                                                class: "{field}",
                                                value: "{rotate_deg}",
                                                onchange: move |e| rotate_deg.set(e.value().parse().unwrap_or(0)),
                                                option { value: "0", "No rotation" }
                                                option { value: "90", "Rotate 90° right" }
                                                option { value: "180", "Rotate 180°" }
                                                option { value: "270", "Rotate 90° left" }
                                            }
                                            select {
                                                class: "{field}",
                                                value: "{flip}",
                                                onchange: move |e| flip.set(e.value()),
                                                option { value: "none", "No flip" }
                                                option { value: "horizontal", "Flip horizontally" }
                                                option { value: "vertical", "Flip vertically" }
                                            }
                                        }
                                        p { class: "pt-1 {note}", "Rotating alone is instant. Flipping re-encodes the video." }
                                    }
                                }
                                if *do_mute.read() {
                                    div { class: "px-3 py-2.5 flex items-center justify-between",
                                        p { class: "{change_title}", "Remove the audio" }
                                        button { r#type: "button", title: "Remove this change", class: "{remove_btn}", onclick: move |_| do_mute.set(false), {x_icon()} }
                                    }
                                }
                                if *do_format.read() {
                                    div { class: "px-3 py-2.5",
                                        div { class: "flex items-center justify-between",
                                            p { class: "{change_title}", "Change the format" }
                                            button { r#type: "button", title: "Remove this change", class: "{remove_btn}", onclick: move |_| do_format.set(false), {x_icon()} }
                                        }
                                        div { class: "{sub}",
                                            select {
                                                class: "{field}",
                                                value: "{container}",
                                                onchange: move |e| container.set(e.value()),
                                                option { value: "mp4", "MP4" }
                                                option { value: "mkv", "MKV" }
                                                option { value: "mov", "MOV" }
                                            }
                                            span { class: "{note}", "No re-encoding: fast and lossless." }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "space-y-1.5",
                        p { class: "{label}", "3. Save" }
                        label { class: "flex items-center gap-2 cursor-pointer text-zinc-300",
                            input { r#type: "checkbox", checked: *next_to_source.read(), onchange: move |e| next_to_source.set(e.value() == "true") }
                            "Next to each original video"
                        }
                        if !*next_to_source.read() {
                            div { class: "flex gap-2",
                                input { class: "min-w-0 flex-1 {field}", value: "{out_dir}", oninput: move |e| out_dir.set(e.value()) }
                                button { r#type: "button", onclick: on_browse, class: "shrink-0 px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer", "Browse" }
                            }
                        }
                        div { class: "flex items-center gap-2 pt-1",
                            span { class: "text-zinc-400 shrink-0", "File name" }
                            input { class: "min-w-0 flex-1 {field}", value: "{name_pattern}", oninput: move |e| name_pattern.set(e.value()) }
                        }
                        p { class: "{note}", "{{name}} is the original name. The originals are never changed or replaced." }
                    }
                    if !problems.read().is_empty() {
                        div { class: "space-y-1",
                            p { class: "text-[12px] font-semibold text-rose-400", "Skipped:" }
                            for p in problems.read().iter() {
                                p { class: "text-[11px] text-zinc-400 truncate", title: "{p}", "{p}" }
                            }
                        }
                    }
                }
                footer { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex items-center justify-between gap-2",
                    span { class: "text-[11px] text-zinc-500", "{status_text}" }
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
