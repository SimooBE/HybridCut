use dioxus::prelude::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::components::modals::batch_modal::{probe_metadata, VIDEO_EXTS};
use crate::components::modals::open_url_modal::format_file_size;
use crate::components::modals::settings_modal::general_tab::Choice;
use crate::media::cutter::{
    copy_input_fixes, detect_available_encoders, encoder_preset_args, free_output_path, get_ffmpeg_path,
    hdr10_x265_params, resolve_safe_reencode_encoder,
};
use crate::media::video_colors::{video_colors, VideoColors};
use crate::state::VideoMetadata;
use crate::tools::detection::scene::stop_scan;
use crate::tools::extract_audio::run_step;
use crate::tools::gif::delete_soon;
use crate::tools::modal::{options, Row, ToolProgressBar};

const FORMATS: &[(&str, &str, &str)] = &[
    ("h264", "H.264", "Best compatibility. Works on almost any device"),
    ("hevc", "H.265", "Smaller file. Older devices may not play it"),
    ("av1", "AV1", "Smallest file. Only newer devices can play it"),
];
const LARGEST_SHARE: f64 = 0.85;
const HARDLY_SMALLER: f64 = 10.0;

#[derive(Clone, Debug, PartialEq)]
enum Status {
    Waiting,
    Working,
    Done { size: u64, format: String, lost_subtitles: bool },
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Item {
    path: String,
    name: String,
    size: u64,
    status: Status,
}

impl Item {
    fn new(path: String) -> Self {
        let name = Path::new(&path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Self { path, name, size, status: Status::Waiting }
    }
}

fn saved_percent(old: u64, new: u64) -> f64 {
    (1.0 - new as f64 / old.max(1) as f64) * 100.0
}

fn result_text(old: u64, new: u64) -> String {
    let saved = saved_percent(old, new);
    let sizes = format!("{} → {}", format_file_size(old), format_file_size(new));
    if saved >= 1.0 { format!("{sizes}, {saved:.0}% smaller") } else { format!("{sizes}, not smaller") }
}

fn quality(encoder: &str, width: u32, height: u32) -> f64 {
    let (small, large) = match encoder {
        "libx264" => (22.0, 27.0),
        "libx265" => (24.0, 29.0),
        "libsvtav1" => (30.0, 40.0),
        "h264_nvenc" => (24.0, 31.0),
        "hevc_nvenc" => (22.0, 29.0),
        "av1_nvenc" => (30.5, 41.5),
        "h264_qsv" | "hevc_qsv" => (23.0, 29.0),
        "av1_qsv" => (26.0, 34.0),
        "h264_amf" | "hevc_amf" => (24.0, 30.0),
        "av1_amf" => (95.0, 135.0),
        _ => (23.0, 28.0),
    };
    let (sd, uhd) = ((640.0 * 480.0f64).log2(), (3840.0 * 2160.0f64).log2());
    let place = ((width as f64 * height as f64).max(1.0).log2() - sd) / (uhd - sd);
    small + place.clamp(0.0, 1.0) * (large - small)
}

fn quality_args(encoder: &str, width: u32, height: u32, most_kbps: u32) -> Vec<String> {
    let value = quality(encoder, width, height);
    let whole = format!("{:.0}", value);
    let limit = [
        "-maxrate".to_string(),
        format!("{most_kbps}k"),
        "-bufsize".to_string(),
        format!("{}k", most_kbps.saturating_mul(2)),
    ];
    let text = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    if encoder.ends_with("_nvenc") {
        let mut args = text(&["-rc", "vbr", "-cq", &format!("{value:.1}"), "-b:v", "0", "-spatial-aq", "1"]);
        args.extend(limit);
        args
    } else if encoder.ends_with("_qsv") {
        text(&["-global_quality", &whole])
    } else if encoder.ends_with("_amf") {
        let mut args = text(&["-rc", "cqp", "-qp_i", &whole, "-qp_p", &whole]);
        if encoder == "h264_amf" {
            args.extend(text(&["-qp_b", &whole]));
        }
        args
    } else {
        let mut args = text(&["-crf", &whole]);
        args.extend(limit);
        args
    }
}

fn is_text_subtitle(codec: &str) -> bool {
    matches!(codec, "subrip" | "srt" | "ass" | "ssa" | "mov_text" | "webvtt" | "text")
}

fn most_kbps(video: &VideoMetadata) -> u32 {
    let sound = video.streams.iter().filter(|s| s.codec_type == "audio").count() as f64 * 128.0;
    let whole = video.file_size as f64 * 8.0 / 1000.0 / video.duration.max(0.1);
    ((whole - sound).max(whole * 0.3) * LARGEST_SHARE).max(100.0) as u32
}

fn picture_filter(encoder: &str, video: &VideoMetadata, colors: &VideoColors) -> Vec<String> {
    let mut filters = Vec::new();
    if colors.hdr.is_some() && encoder.contains("264") {
        filters.push(format!("scale=iw:ih{}", colors.sdr_options("bt709")));
        filters.push("setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709".to_string());
    } else if colors.rgb {
        filters.push(format!("scale=iw:ih{}", colors.scale_options(colors.matrix)));
    }
    if video.width % 2 != 0 || video.height % 2 != 0 {
        filters.push("pad=ceil(iw/2)*2:ceil(ih/2)*2".to_string());
    }
    if !filters.is_empty() || video.rotation.rem_euclid(180) == 90 {
        filters.extend(colors.tag_filter());
    }
    filters
}

fn compress_args(video: &VideoMetadata, encoder: &str, colors: &VideoColors, out_file: &Path) -> Vec<String> {
    let mut args: Vec<String> = ["-y", "-hide_banner", "-nostats", "-progress", "pipe:2"].map(String::from).to_vec();
    args.extend(copy_input_fixes(&video.file_path));
    args.extend(["-i", video.file_path.as_str(), "-map", "0:V:0"].map(String::from));

    let mut sound = Vec::new();
    for (i, track) in video.streams.iter().filter(|s| s.codec_type == "audio").enumerate() {
        args.extend(["-map".to_string(), format!("0:{}", track.index)]);
        if matches!(track.codec_name.as_str(), "aac" | "mp3") {
            sound.extend([format!("-c:a:{i}"), "copy".to_string()]);
        } else {
            let bitrate = match track.channels.unwrap_or(2) {
                1 => "96k",
                2 => "160k",
                _ => "384k",
            };
            sound.extend([format!("-c:a:{i}"), "aac".to_string(), format!("-b:a:{i}"), bitrate.to_string()]);
        }
    }
    let mut has_subtitles = false;
    for track in video.streams.iter().filter(|s| s.codec_type == "subtitle" && is_text_subtitle(&s.codec_name)) {
        args.extend(["-map".to_string(), format!("0:{}", track.index)]);
        has_subtitles = true;
    }

    args.extend(["-c:v".to_string(), encoder.to_string()]);
    args.extend(encoder_preset_args(encoder, if encoder == "libx265" { "fast" } else { "medium" }));
    args.extend(quality_args(encoder, video.width, video.height, most_kbps(video)));
    let source_format = video
        .streams
        .iter()
        .find(|s| s.codec_type == "video" && s.pix_fmt.is_some())
        .and_then(|s| s.pix_fmt.clone())
        .unwrap_or_default();
    let ten_bit = ["10", "12", "16"].iter().any(|bits| source_format.contains(bits));
    let format = match (ten_bit && !encoder.contains("264"), encoder.contains('_')) {
        (true, true) => "p010le",
        (true, false) => "yuv420p10le",
        (false, true) => "nv12",
        (false, false) => "yuv420p",
    };
    args.extend(["-pix_fmt", format, "-fps_mode", "vfr"].map(String::from));
    if encoder.contains("hevc") || encoder == "libx265" {
        args.extend(["-tag:v", "hvc1"].map(String::from));
    }
    if encoder == "libx265" {
        let hdr = hdr10_x265_params(&video.file_path).map(|p| format!(":{p}")).unwrap_or_default();
        args.extend(["-x265-params".to_string(), format!("log-level=error{hdr}")]);
    }
    let filters = picture_filter(encoder, video, colors);
    if !filters.is_empty() {
        args.extend(["-vf".to_string(), filters.join(",")]);
    }
    args.extend(sound);
    if has_subtitles {
        args.extend(["-c:s", "mov_text"].map(String::from));
    }
    args.extend(["-map_metadata", "0", "-movflags", "+faststart"].map(String::from));
    args.push(out_file.to_string_lossy().to_string());
    args
}

fn encoder_starts(encoder: &str) -> bool {
    let mut cmd = std::process::Command::new(get_ffmpeg_path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.args(["-v", "error", "-f", "lavfi", "-i", "color=black:s=640x360:r=30:d=0.2", "-c:v", encoder, "-f", "null", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn software_encoder(format: &str) -> &'static str {
    match format {
        "hevc" => "libx265",
        "av1" => "libsvtav1",
        _ => "libx264",
    }
}

fn find_encoder(format: &str) -> String {
    static FOUND: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
    if let Some(encoder) = FOUND.lock().ok().and_then(|f| f.iter().find(|(k, _)| k == format).map(|(_, e)| e.clone())) {
        return encoder;
    }
    let available = detect_available_encoders();
    let encoder = ["nvenc", "amf", "qsv"]
        .iter()
        .filter_map(|card| available.iter().find(|e| e.codec == format && e.hardware == *card))
        .find(|e| encoder_starts(&e.name))
        .map(|e| e.name.clone())
        .unwrap_or_else(|| software_encoder(format).to_string());
    if let Ok(mut found) = FOUND.lock() {
        found.push((format.to_string(), encoder.clone()));
    }
    encoder
}

fn encoder_text(encoder: &str) -> &'static str {
    match encoder.rsplit('_').next() {
        Some("nvenc") => "Uses your NVIDIA graphics card",
        Some("amf") => "Uses your AMD graphics card",
        Some("qsv") => "Uses your Intel graphics",
        _ => "Uses your processor, so this can take a while",
    }
}

fn explain(output: &str) -> &'static str {
    if output.contains("No space left") {
        "The disk is full."
    } else if output.contains("Permission denied") || output.contains("Read-only file system") {
        "HybridCut can't save in this folder. Choose another one."
    } else {
        "This video could not be compressed. Command History has the details."
    }
}

fn time_left(seconds: f64, percent: f64) -> Option<String> {
    if seconds < 5.0 || percent < 1.0 {
        return None;
    }
    let left = seconds * (100.0 - percent) / percent;
    Some(match (left / 60.0).round() as u64 {
        0 => "Less than a minute left".to_string(),
        1 => "About 1 minute left".to_string(),
        minutes if minutes < 90 => format!("About {minutes} minutes left"),
        minutes => format!("About {:.1} hours left", minutes as f64 / 60.0),
    })
}

struct Runner {
    cancelled: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
    progress: Signal<f64>,
    unfinished: Rc<RefCell<Vec<PathBuf>>>,
}

impl Runner {
    fn stopped(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    async fn compress(
        &self,
        video: &VideoMetadata,
        format: &str,
        out_file: &Path,
        bar: (f64, f64),
    ) -> Result<(), String> {
        let (path, wanted) = (video.file_path.clone(), format.to_string());
        let Ok((colors, found)) =
            tokio::task::spawn_blocking(move || (video_colors(&path), find_encoder(&wanted))).await
        else {
            return Err(explain("").to_string());
        };
        let first = resolve_safe_reencode_encoder(&found, video.width, video.height);
        let mut encoders = vec![first.clone()];
        if first != software_encoder(format) {
            encoders.push(software_encoder(format).to_string());
        }
        let mut problem = String::new();
        for encoder in encoders {
            if self.stopped() {
                break;
            }
            let args = compress_args(video, &encoder, &colors, out_file);
            let log_id = crate::media::command_log::start_command(
                "Compress Video",
                &get_ffmpeg_path().to_string_lossy(),
                &args,
                None,
            );
            self.unfinished.borrow_mut().push(out_file.to_path_buf());
            let mut progress = self.progress;
            progress.set(bar.0 * 100.0);
            let result = run_step(&args, video.duration, bar, &self.child_pid, self.progress).await;
            if self.stopped() {
                crate::media::command_log::fail_command(&log_id, "Cancelled", None);
                break;
            }
            match result {
                Ok(_) => {
                    self.unfinished.borrow_mut().clear();
                    crate::media::command_log::complete_command(&log_id, Some(format!("Saved to {}", out_file.display())));
                    return Ok(());
                }
                Err(output) => {
                    problem = explain(&output).to_string();
                    let known = output.contains("No space left") || output.contains("Permission denied");
                    crate::media::command_log::fail_command(&log_id, &problem, Some(output));
                    if known {
                        break;
                    }
                }
            }
        }
        Err(problem)
    }
}

fn x_icon(class: &str) -> Element {
    rsx! {
        svg { class: "{class}", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
            line { x1: "18", y1: "6", x2: "6", y2: "18" }
            line { x1: "6", y1: "6", x2: "18", y2: "18" }
        }
    }
}

#[component]
pub fn CompressModal(video_path: Option<String>, default_export_dir: String, on_close: EventHandler<()>) -> Element {
    let mut items = use_signal(|| video_path.clone().map(Item::new).into_iter().collect::<Vec<_>>());
    let mut format = use_signal(|| "h264".to_string());
    let mut next_to_source = use_signal(|| true);
    let mut out_dir = use_signal(|| {
        if default_export_dir.is_empty() {
            std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .map(|p| Path::new(&p).join(crate::state::videos_folder_name()).to_string_lossy().to_string())
                .unwrap_or_default()
        } else {
            default_export_dir.clone()
        }
    });

    let mut is_working = use_signal(|| false);
    let mut progress = use_signal(|| 0.0f64);
    let mut step = use_signal(String::new);
    let mut started = use_signal(Instant::now);
    let mut last_saved = use_signal(|| None::<String>);

    let encoder = use_resource(move || {
        let format = format.read().clone();
        async move { tokio::task::spawn_blocking(move || find_encoder(&format)).await.ok() }
    });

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
    let count = items.read().len();

    let add_files = move |_| {
        spawn(async move {
            if let Some(picked) = rfd::AsyncFileDialog::new()
                .add_filter("Videos", &VIDEO_EXTS)
                .add_filter("All files", &["*"])
                .pick_files()
                .await
            {
                let mut list = items.peek().clone();
                for file in picked {
                    let path = file.path().to_string_lossy().to_string();
                    if !list.iter().any(|i| i.path == path) {
                        list.push(Item::new(path));
                    }
                }
                items.set(list);
            }
        });
    };

    let browse = move |_| {
        spawn(async move {
            if let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await {
                out_dir.set(folder.path().to_string_lossy().to_string());
            }
        });
    };

    let start = {
        let (cancelled, child_pid, unfinished) = (cancelled.clone(), child_pid.clone(), unfinished.clone());
        move |_| {
            let wanted = format.peek().clone();
            let same = |i: &Item| matches!(&i.status, Status::Done { format, .. } if *format == wanted);
            let again = items.peek().iter().all(same);
            let mut todo = Vec::new();
            for (n, item) in items.write().iter_mut().enumerate() {
                if again || !same(item) {
                    item.status = Status::Waiting;
                    todo.push((n, item.path.clone()));
                }
            }
            let folder = if *next_to_source.peek() { None } else { Some(out_dir.peek().trim().to_string()) };
            cancelled.store(false, Ordering::Relaxed);
            is_working.set(true);
            progress.set(0.0);
            step.set("Reading the videos".to_string());
            started.set(Instant::now());
            crate::media::taskbar::start_standalone("Compress Video");
            let runner = Runner {
                cancelled: cancelled.clone(),
                child_pid: child_pid.clone(),
                progress,
                unfinished: unfinished.clone(),
            };
            spawn(async move {
                let mut videos = Vec::new();
                for (n, path) in todo {
                    match tokio::task::spawn_blocking(move || probe_metadata(&path)).await {
                        Ok(Ok(video)) => videos.push((n, video)),
                        Ok(Err(e)) if e == "no video track" => {
                            items.write()[n].status = Status::Failed("There is no video in this file.".to_string());
                        }
                        _ => items.write()[n].status = Status::Failed("This file can't be opened as a video.".to_string()),
                    }
                }
                let work = |v: &VideoMetadata| v.duration * v.fps.max(1.0) * (v.width as f64 * v.height as f64).max(1.0);
                let total: f64 = videos.iter().map(|(_, v)| work(v)).sum();
                let several = videos.len();
                let (mut before, mut good) = (0.0, 0);
                started.set(Instant::now());
                for (number, (n, video)) in videos.iter().enumerate() {
                    if runner.stopped() {
                        break;
                    }
                    let bar = (before / total, (before + work(video)) / total);
                    before += work(video);
                    step.set(if several > 1 {
                        format!("Compressing video {} of {several}", number + 1)
                    } else {
                        "Compressing the video".to_string()
                    });
                    items.write()[*n].status = Status::Working;
                    let source = Path::new(&video.file_path);
                    let dir = folder.clone().unwrap_or_else(|| {
                        source.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default()
                    });
                    let name = source.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    let out_file = free_output_path(&dir, &format!("{name}_compressed"), "mp4");
                    let result = runner.compress(video, &wanted, &out_file, bar).await;
                    if runner.stopped() {
                        items.write()[*n].status = Status::Waiting;
                        break;
                    }
                    items.write()[*n].status = match result {
                        Ok(()) => {
                            good += 1;
                            last_saved.set(Some(out_file.to_string_lossy().to_string()));
                            Status::Done {
                                size: std::fs::metadata(&out_file).map(|m| m.len()).unwrap_or(0),
                                format: wanted.clone(),
                                lost_subtitles: video
                                    .streams
                                    .iter()
                                    .any(|s| s.codec_type == "subtitle" && !is_text_subtitle(&s.codec_name)),
                            }
                        }
                        Err(problem) => {
                            delete_soon(runner.unfinished.take());
                            Status::Failed(problem)
                        }
                    };
                }
                if runner.stopped() {
                    crate::media::taskbar::clear();
                } else if good > 0 {
                    crate::media::taskbar::complete();
                } else {
                    crate::media::taskbar::set_error();
                }
                delete_soon(runner.unfinished.take());
                is_working.set(false);
            });
        }
    };

    let hint = FORMATS.iter().find(|f| f.0 == format.read().as_str()).map(|f| f.2).unwrap_or_default();
    let (mut old_total, mut new_total, mut finished) = (0u64, 0u64, 0usize);
    for item in items.read().iter() {
        if let Status::Done { size, .. } = &item.status {
            old_total += item.size;
            new_total += size;
            finished += 1;
        }
    }
    let info = if count == 0 {
        "Add the videos to compress".to_string()
    } else if working || finished < 2 {
        encoder.read().clone().flatten().map(|e| encoder_text(&e).to_string()).unwrap_or_default()
    } else {
        format!("All together: {}", result_text(old_total, new_total))
    };
    let can_start = count > 0 && !working && (*next_to_source.read() || !out_dir.read().trim().is_empty());

    let field = "h-7 bg-zinc-900 border border-zinc-700 rounded-md px-2 text-xs text-zinc-100 focus:outline-none focus:border-teal-500";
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
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Compress Video" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Makes smaller copies of your videos. The originals stay as they are" }
                    }
                    button {
                        r#type: "button",
                        class: "w-7 h-7 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer",
                        title: "Close",
                        onclick: move |_| on_close.call(()),
                        {x_icon("w-4 h-4")}
                    }
                }

                div { class: "p-5 space-y-4 overflow-y-auto",
                    div { class: "space-y-2",
                        div { class: "flex items-center justify-between",
                            p { class: "text-[12px] font-semibold text-zinc-100", if count == 0 { "Videos" } else { "Videos ({count})" } }
                            if !working {
                                div { class: "flex gap-1",
                                    if count > 0 {
                                        button { r#type: "button", onclick: move |_| items.set(Vec::new()), class: "{quiet_button}", "Clear" }
                                    }
                                    button { r#type: "button", onclick: add_files, class: "{small_button}", "Add Files" }
                                }
                            }
                        }
                        if count > 0 {
                            div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800 overflow-y-auto", style: "max-height: 220px;",
                                for (n, item) in items.read().iter().cloned().enumerate() {
                                    div { key: "{item.path}", class: "px-4 py-2",
                                        div { class: "flex items-center justify-between gap-4",
                                            span { class: "text-[12px] text-zinc-300 truncate", title: "{item.path}", "{item.name}" }
                                            div { class: "flex items-center gap-2 shrink-0",
                                                span { class: "text-xs text-zinc-400 tabular-nums whitespace-nowrap",
                                                    match &item.status {
                                                        Status::Done { size, .. } => result_text(item.size, *size),
                                                        Status::Working => format!("{}, working", format_file_size(item.size)),
                                                        _ => format_file_size(item.size),
                                                    }
                                                }
                                                if !working {
                                                    button {
                                                        r#type: "button",
                                                        title: "Remove from the list",
                                                        onclick: move |_| {
                                                            let mut list = items.write();
                                                            if n < list.len() {
                                                                list.remove(n);
                                                            }
                                                        },
                                                        class: "p-1 text-zinc-500 hover:text-zinc-100 rounded-md cursor-pointer shrink-0",
                                                        {x_icon("w-3.5 h-3.5")}
                                                    }
                                                }
                                            }
                                        }
                                        match &item.status {
                                            Status::Failed(problem) => rsx! {
                                                p { class: "text-[11px] text-rose-300 mt-0.5 select-text", "{problem}" }
                                            },
                                            Status::Done { size, lost_subtitles, .. } => rsx! {
                                                if saved_percent(item.size, *size) < HARDLY_SMALLER {
                                                    p { class: "text-[11px] text-amber-400 mt-0.5", "This video was already well compressed. Better keep the original." }
                                                }
                                                if *lost_subtitles {
                                                    p { class: "text-[11px] text-amber-400 mt-0.5", "Picture subtitles can't be saved in an MP4, so they were left out." }
                                                }
                                            },
                                            _ => rsx! {},
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                        Row { label: "Format", hint: "{hint}",
                            Choice {
                                options: options(&FORMATS.iter().map(|f| (f.0, f.1)).collect::<Vec<_>>()),
                                value: "{format}",
                                on_change: move |v| {
                                    if !*is_working.peek() {
                                        format.set(v);
                                    }
                                },
                            }
                        }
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
                                button { r#type: "button", onclick: browse, class: "{small_button}", "Browse" }
                            }
                        }
                    }

                    if working {
                        ToolProgressBar {
                            label: "{step}",
                            progress: *progress.read(),
                            detail: time_left(started.read().elapsed().as_secs_f64(), *progress.read()),
                        }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-between gap-4 shrink-0",
                    p { class: "text-xs text-zinc-400 min-w-0 truncate", "{info}" }
                    div { class: "flex items-center gap-2 shrink-0",
                        if working {
                            button { r#type: "button", onclick: move |_| stop_scan(&cancelled, &child_pid), class: "{quiet_button}", "Cancel" }
                        } else {
                            button { r#type: "button", onclick: move |_| on_close.call(()), class: "{quiet_button}", "Close" }
                            if let Some(saved) = last_saved.read().clone() {
                                button { r#type: "button", onclick: move |_| crate::state::show_item_in_folder(&saved), class: "{quiet_button}", "Open Folder" }
                            }
                        }
                        button { r#type: "button", disabled: !can_start, onclick: start, class: "{main_button}", "Compress" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::StreamMetadata;

    fn track(index: usize, kind: &str, codec: &str) -> StreamMetadata {
        StreamMetadata {
            index,
            codec_type: kind.to_string(),
            codec_name: codec.to_string(),
            channels: Some(2),
            pix_fmt: (kind == "video").then(|| "yuv420p10le".to_string()),
            ..Default::default()
        }
    }

    fn video() -> VideoMetadata {
        VideoMetadata {
            file_path: "in.mkv".to_string(),
            file_size: 100_000_000,
            duration: 100.0,
            width: 1920,
            height: 1080,
            streams: vec![
                track(0, "video", "hevc"),
                track(1, "audio", "aac"),
                track(2, "audio", "ac3"),
                track(3, "subtitle", "subrip"),
                track(4, "subtitle", "hdmv_pgs_subtitle"),
            ],
            ..Default::default()
        }
    }

    fn plain() -> VideoColors {
        VideoColors { matrix: "bt709", tagged: true, hdr: None, rgb: false }
    }

    #[test]
    fn bigger_pictures_get_a_higher_number() {
        assert_eq!(quality("av1_nvenc", 640, 480), 30.5);
        assert_eq!(quality("av1_nvenc", 3840, 2160), 41.5);
        assert_eq!(quality("libx264", 7680, 4320), 27.0);
        assert!((quality("libx264", 1920, 1080) - 24.9).abs() < 0.1);
    }

    #[test]
    fn keeps_what_an_mp4_can_hold() {
        let args = compress_args(&video(), "libx264", &plain(), Path::new("out.mp4")).join(" ");
        assert!(args.contains("-map 0:V:0 -map 0:1 -map 0:2 -map 0:3 -c:v libx264"), "{args}");
        assert!(args.contains("-c:a:0 copy -c:a:1 aac -b:a:1 160k -c:s mov_text"), "{args}");
        assert!(args.contains("-pix_fmt yuv420p "), "{args}");
        assert!(!args.contains("0:4"), "{args}");
    }

    #[test]
    fn every_card_gets_its_own_settings() {
        let args = |encoder: &str| compress_args(&video(), encoder, &plain(), Path::new("out.mp4")).join(" ");
        assert!(args("hevc_nvenc").contains("-cq 26.1 -b:v 0 -spatial-aq 1 -maxrate 6582k"), "{}", args("hevc_nvenc"));
        assert!(args("hevc_nvenc").contains("-pix_fmt p010le -fps_mode vfr -tag:v hvc1"));
        assert!(args("h264_qsv").contains("-global_quality 26"));
        assert!(args("h264_amf").contains("-rc cqp -qp_i 27 -qp_p 27 -qp_b 27"));
        assert!(args("libsvtav1").contains("-crf 36 -maxrate"));
        for card in ["h264_nvenc", "h264_qsv", "h264_amf"] {
            assert!(args(card).contains("-pix_fmt nv12 "));
        }
    }

    #[test]
    fn says_how_much_was_saved() {
        let mb = 1024 * 1024;
        assert_eq!(result_text(100 * mb, 28 * mb), "100.0 MB → 28.0 MB, 72% smaller");
        assert_eq!(result_text(100 * mb, 104 * mb), "100.0 MB → 104.0 MB, not smaller");
        assert_eq!(time_left(60.0, 50.0).as_deref(), Some("About 1 minute left"));
        assert_eq!(time_left(2.0, 50.0), None);
    }
}
