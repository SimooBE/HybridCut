use dioxus::prelude::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::components::modals::settings_modal::general_tab::{Choice, Toggle};
use crate::state::{ExportSettings, Segment, VideoMetadata};
use crate::tools::detection::scene::stop_scan;
use crate::tools::modal::{options, Row, ToolProgressBar};

const TEMP_NAME: &str = "hybridcut_anim_";

/// What the file is made with. A finished one can be saved as long as nothing here changed.
#[derive(Clone, PartialEq)]
struct Look {
    webp: bool,
    /// 0: the video's own width.
    width: u32,
    fps: f64,
    speed: f64,
    smooth: bool,
    quality: String,
}

impl Look {
    fn ext(&self) -> &'static str {
        if self.webp { "webp" } else { "gif" }
    }

    fn name(&self) -> &'static str {
        if self.webp { "WebP" } else { "GIF" }
    }
}

#[derive(Clone, PartialEq)]
struct Made {
    path: PathBuf,
    size: u64,
    duration: f64,
    preview_url: String,
    look: Look,
}

/// Frame rates to choose from, with the video's own one.
/// A GIF can't go above 50: its times are in 1/100 s, and players slow down shorter ones.
fn frame_rates(video_fps: f64, webp: bool) -> Vec<f64> {
    let max = if webp { 60.0 } else { 50.0 };
    let mut list: Vec<f64> = [10.0, 15.0, 20.0, 30.0, 50.0, 60.0]
        .into_iter()
        .filter(|f| *f <= max && (*f - video_fps).abs() > 0.5)
        .collect();
    if video_fps <= max + 0.5 {
        list.push(video_fps);
        list.sort_by(f64::total_cmp);
    }
    list
}

/// The wanted frame rate, or the closest lower one this format has.
fn pick_frame_rate(list: &[f64], wanted: f64) -> f64 {
    list.iter().copied().filter(|f| *f <= wanted + 0.5).last().unwrap_or(list[0])
}

fn size_text(bytes: u64) -> String {
    let kb = bytes as f64 / 1024.0;
    if kb >= 1024.0 { format!("{:.2} MB", kb / 1024.0) } else { format!("{:.0} KB", kb) }
}

/// Deletes in the background: Windows keeps a file locked until the stopped process is gone.
pub fn delete_soon(files: Vec<PathBuf>) {
    if files.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(250));
            let left = files
                .iter()
                .filter(|f| f.exists())
                // A folder is only removed when it is empty.
                .filter(|f| if f.is_dir() { std::fs::remove_dir(f) } else { std::fs::remove_file(f) }.is_err())
                .count();
            if left == 0 {
                return;
            }
        }
    });
}

/// Previews left behind when the app was closed or crashed.
fn delete_old_previews() {
    std::thread::spawn(|| {
        let Ok(dir) = std::fs::read_dir(std::env::temp_dir()) else { return };
        for file in dir.flatten() {
            let ours = file.file_name().to_string_lossy().starts_with(TEMP_NAME);
            let old = file
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > Duration::from_secs(24 * 3600));
            if ours && old {
                let _ = std::fs::remove_file(file.path());
            }
        }
    });
}

struct Job {
    video: VideoMetadata,
    /// Crop, rotation, flip and colors of the video.
    edits: ExportSettings,
    start: f64,
    end: f64,
    look: Look,
    out_path: PathBuf,
}

/// The ffmpeg arguments, and the color table to delete afterwards.
fn build_args(job: &Job) -> Result<(Vec<String>, Option<PathBuf>), String> {
    let path = &job.video.file_path;
    let look = &job.look;
    let (seek, trim) = crate::media::frame_time::clip_input(path, job.start, job.end, job.video.fps, job.video.duration);
    let colors = crate::media::video_colors::video_colors(path);

    let mut picture = crate::media::cutter::frame_filters(&job.edits, &job.video);
    let mut lut_file = None;
    if job.edits.color_grade.is_active() {
        let (filters, file) =
            crate::media::color_science::build_ffmpeg_color_filters(&job.edits.color_grade, colors.matrix, Some("yuv444p"))?;
        picture.extend(filters);
        picture.extend(colors.matrix_tag_filter());
        lut_file = file;
    }
    // GIF/WebP have no pixel aspect: DVD-style (non-square pixel) video is first brought to
    // square pixels, otherwise a 16:9 DVD would come out 5:4.
    let square_px = "scale=trunc(iw*sar/2)*2:ih,setsar=1";
    let scale = if look.width > 0 {
        format!("{},scale='min({},iw)':-2:flags=lanczos", square_px, look.width)
    } else {
        format!("{},scale=trunc(iw/2)*2:trunc(ih/2)*2:flags=lanczos", square_px)
    };
    // Keep the video's colors: say which ones it uses, and WebP is always shown as BT.601.
    picture.push(if colors.hdr.is_some() {
        // GIF and WebP have no HDR: convert it, or everything looks gray.
        format!(
            "{},scale=iw:ih{},setparams=colorspace=smpte170m:color_primaries=bt709:color_trc=bt709",
            scale,
            colors.sdr_options("bt601")
        )
    } else if look.webp {
        format!("{}+accurate_rnd+full_chroma_int:out_color_matrix=bt601", scale)
    } else {
        scale
    });

    let mut chain = vec![trim];
    if !colors.rgb {
        chain.extend(colors.tag_filter());
    }
    if (look.speed - 1.0).abs() > 0.001 {
        chain.push(format!("setpts={:.4}*PTS", 1.0 / look.speed));
    }
    if look.smooth {
        // Draws real in-between frames (not blended ones). At output size: far faster.
        chain.extend(picture);
        // It never writes the last frames it gets, so it gets a few extra ones.
        let frames = ((job.end - job.start) / look.speed * look.fps).round().max(1.0);
        chain.push(format!(
            "tpad=stop=4:stop_mode=clone,minterpolate=fps={:.3}:mi_mode=mci:mc_mode=aobmc:me_mode=bidir:vsbmc=1,trim=end_frame={}",
            look.fps, frames
        ));
    } else {
        chain.push(format!("fps={:.3}", look.fps));
        chain.extend(picture);
    }
    let chain = chain.join(",");

    let mut args: Vec<String> = ["-hide_banner", "-stats_period", "0.05"].map(String::from).to_vec();
    args.extend(seek);
    args.extend(["-i".to_string(), path.clone()]);
    if look.webp {
        let quality = match look.quality.as_str() {
            "high" => "85",
            "medium" => "70",
            _ => "50",
        };
        args.extend(["-map".to_string(), "0:V:0".to_string(), "-vf".to_string(), chain]);
        args.extend(["-vcodec", "libwebp", "-lossless", "0", "-q:v", quality, "-an"].map(String::from));
    } else {
        let (max_colors, dither) = match look.quality.as_str() {
            "high" => (256, "sierra2_4a"),
            "medium" => (128, "bayer:bayer_scale=5"),
            _ => (64, "bayer:bayer_scale=5"),
        };
        // The palette needs every frame before the first one is written, so ffmpeg's own
        // progress stays at 0 for most of the time. showinfo reports the frames as they come.
        args.extend([
            "-filter_complex".to_string(),
            format!(
                "[0:V:0]{chain},showinfo=checksum=0,split[a][b];\
                 [a]palettegen=stats_mode=full:max_colors={max_colors}[p];\
                 [b][p]paletteuse=dither={dither}:diff_mode=rectangle"
            ),
        ]);
    }
    args.extend(["-progress", "pipe:2", "-loop", "0", "-y"].map(String::from));
    args.push(job.out_path.to_string_lossy().to_string());
    Ok((args, lut_file))
}

/// Makes the file. Ok(false): cancelled.
async fn make_file(
    mut job: Job,
    cancelled: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
    temp_files: Rc<RefCell<Vec<PathBuf>>>,
    mut progress: Signal<f64>,
) -> Result<bool, String> {
    let name = job.look.name();
    let failed = format!("The {} could not be made. Command History has the details.", name);
    let duration = ((job.end - job.start) / job.look.speed).max(0.001);
    let (smooth, webp) = (job.look.smooth, job.look.webp);
    let out_path = job.out_path.clone();
    temp_files.borrow_mut().push(out_path.clone());

    // Reads the video, so not on the window's own thread.
    let prepared = tokio::task::spawn_blocking(move || {
        crate::media::cutter::find_black_borders(&mut job.edits, &job.video.file_path, &job.video);
        build_args(&job)
    })
    .await
    .map_err(|_| failed.clone())?;
    let (args, lut_file) = prepared?;
    temp_files.borrow_mut().extend(lut_file);
    if cancelled.load(Ordering::Relaxed) {
        return Ok(false);
    }

    let ffmpeg = crate::media::cutter::get_ffmpeg_path();
    let log_id = crate::media::command_log::start_command(
        &format!("Export as {}", name),
        &ffmpeg.to_string_lossy(),
        &args,
        Some(out_path.to_string_lossy().to_string()),
    );
    let mut cmd = Command::new(&ffmpeg);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x08000000);
    }
    cmd.args(&args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            crate::media::command_log::fail_command(&log_id, &e.to_string(), None);
            return Err(failed);
        }
    };
    child_pid.store(child.id().unwrap_or(0), Ordering::Relaxed);

    // Part of the bar for preparing a GIF's frames. Writing it is the rest.
    let prepare_share = match (webp, smooth) {
        (true, _) => 0.0,
        (false, true) => 0.9,
        (false, false) => 0.5,
    };
    let mut last_lines: Vec<String> = Vec::new();
    if let Some(stderr) = child.stderr.take() {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let line = line.trim();
            let done = if line.starts_with("[Parsed_showinfo") {
                line.split_once("pts_time:")
                    .and_then(|(_, rest)| rest.split_whitespace().next()?.parse::<f64>().ok())
                    .map(|sec| (sec / duration).clamp(0.0, 1.0) * prepare_share)
            } else if let Some(micros) = line.strip_prefix("out_time_us=") {
                micros
                    .parse::<f64>()
                    .ok()
                    .filter(|m| *m > 0.0)
                    .map(|m| prepare_share + (m / 1_000_000.0 / duration).min(1.0) * (1.0 - prepare_share))
            } else {
                if !line.is_empty() && (line.contains(' ') || !line.contains('=')) {
                    if last_lines.len() == 12 {
                        last_lines.remove(0);
                    }
                    last_lines.push(line.to_string());
                }
                None
            };
            if let Some(done) = done {
                let percent = (done * 100.0).min(99.0);
                if percent >= *progress.peek() + 0.5 {
                    progress.set(percent);
                    crate::media::taskbar::set_standalone_progress(percent / 100.0);
                }
            }
        }
    }
    let status = child.wait().await;
    child_pid.store(0, Ordering::Relaxed);

    if cancelled.load(Ordering::Relaxed) {
        crate::media::command_log::fail_command(&log_id, "Cancelled", None);
        return Ok(false);
    }
    if status.is_ok_and(|s| s.success()) && out_path.exists() {
        crate::media::command_log::complete_command(&log_id, Some(format!("Created {}", out_path.display())));
        return Ok(true);
    }
    let output = last_lines.join("\n");
    crate::media::command_log::fail_command(&log_id, &failed, Some(output.clone()));
    if output.contains("No space left") {
        return Err("The disk is full.".to_string());
    }
    Err(failed)
}

#[component]
pub fn GifMakerModal(
    video: VideoMetadata,
    edits: ExportSettings,
    active_segment: Option<Segment>,
    export_dir: String,
    on_close: EventHandler<()>,
) -> Element {
    let mut webp = use_signal(|| false);
    let mut width = use_signal(|| 480u32);
    // As smooth as the video itself, until another one is chosen.
    let video_fps = if video.fps > 0.0 { video.fps } else { 30.0 };
    let mut fps = use_signal(|| video_fps);
    let mut speed = use_signal(|| "1".to_string());
    let mut smooth = use_signal(|| true);
    let mut quality = use_signal(|| "high".to_string());

    let mut is_working = use_signal(|| false);
    let mut progress = use_signal(|| 0.0f64);
    let mut made = use_signal(|| None::<Made>);
    let mut saved_path = use_signal(|| None::<String>);
    let mut error_msg = use_signal(|| None::<String>);

    let cancelled = use_hook(|| Arc::new(AtomicBool::new(false)));
    let child_pid = use_hook(|| Arc::new(AtomicU32::new(0)));
    // Previews and color tables of this window.
    let temp_files = use_hook(|| {
        delete_old_previews();
        Rc::new(RefCell::new(Vec::<PathBuf>::new()))
    });
    use_drop({
        let (cancelled, child_pid, temp_files) = (cancelled.clone(), child_pid.clone(), temp_files.clone());
        move || {
            stop_scan(&cancelled, &child_pid);
            delete_soon(temp_files.take());
        }
    });

    let (start, end) = active_segment.as_ref().map(|s| (s.start.max(0.0), s.end)).unwrap_or((0.0, 0.0));
    let has_clip = end > start;
    let rates = frame_rates(video_fps, *webp.read());
    let speed_value = speed.read().parse::<f64>().unwrap_or(1.0);
    let picked_fps = pick_frame_rate(&rates, *fps.read());
    // More frames per second than the video has at this speed: draw them, or they only repeat.
    let can_smooth = picked_fps > video_fps * speed_value + 0.5;
    let look = Look {
        webp: *webp.read(),
        width: *width.read(),
        fps: picked_fps,
        speed: speed_value,
        smooth: can_smooth && *smooth.read(),
        quality: quality.read().clone(),
    };
    let duration = (end - start).max(0.0) / speed_value;
    let working = *is_working.read();
    let ready = !working && made.read().as_ref().is_some_and(|m| m.look == look);

    let create = {
        let (video, edits, look) = (video.clone(), edits.clone(), look.clone());
        let (cancelled, child_pid, temp_files) = (cancelled.clone(), child_pid.clone(), temp_files.clone());
        move |_| {
            cancelled.store(false, Ordering::Relaxed);
            is_working.set(true);
            progress.set(0.0);
            error_msg.set(None);
            saved_path.set(None);
            crate::media::taskbar::start_standalone(&format!("Export as {}", look.name()));
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let out_path =
                std::env::temp_dir().join(format!("{}{}_{}.{}", TEMP_NAME, stamp, std::process::id(), look.ext()));
            let job = Job {
                video: video.clone(),
                edits: edits.clone(),
                start,
                end,
                look: look.clone(),
                out_path: out_path.clone(),
            };
            let look = look.clone();
            let (cancelled, child_pid, temp_files) = (cancelled.clone(), child_pid.clone(), temp_files.clone());
            spawn(async move {
                let result = make_file(job, cancelled, child_pid, temp_files.clone(), progress).await;
                match result {
                    Ok(true) => {
                        crate::media::taskbar::complete();
                        let port = crate::media::server::SERVER_PORT.load(Ordering::Relaxed);
                        let preview_url = format!(
                            "http://127.0.0.1:{}/file?path={}&t={}",
                            port,
                            urlencoding::encode(&out_path.to_string_lossy()),
                            stamp
                        );
                        let size = std::fs::metadata(&out_path).map(|m| m.len()).unwrap_or(0);
                        made.set(Some(Made { path: out_path, size, duration, preview_url, look }));
                    }
                    Ok(false) => crate::media::taskbar::clear(),
                    Err(e) => {
                        crate::media::taskbar::set_error();
                        error_msg.set(Some(e));
                    }
                }
                // Only the file on screen is still needed.
                let shown = made.peek().as_ref().map(|m| m.path.clone());
                let (keep, unused): (Vec<_>, Vec<_>) =
                    temp_files.take().into_iter().partition(|f| Some(f) == shown.as_ref());
                temp_files.replace(keep);
                delete_soon(unused);
                is_working.set(false);
            });
        }
    };

    let base_name = Path::new(&video.file_path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "animation".to_string());
    let file_name = format!("{}_{}s", base_name, start.round() as i64);
    let mut save_to = move |target: PathBuf| {
        let Some(file) = made.peek().clone() else { return };
        match std::fs::copy(&file.path, &target) {
            Ok(_) => {
                error_msg.set(None);
                saved_path.set(Some(target.to_string_lossy().to_string()));
            }
            Err(e) => error_msg.set(Some(format!("The file could not be saved: {}", e))),
        }
    };
    let save_as = {
        let (file_name, export_dir, look) = (file_name.clone(), export_dir.clone(), look.clone());
        let video_dir = Path::new(&video.file_path).parent().map(Path::to_path_buf);
        move |_| {
            let mut dialog = rfd::AsyncFileDialog::new()
                .set_title("Save As")
                .set_file_name(format!("{}.{}", file_name, look.ext()))
                .add_filter(look.name(), &[look.ext()]);
            let dir = if export_dir.is_empty() { video_dir.clone() } else { Some(PathBuf::from(&export_dir)) };
            if let Some(dir) = dir.filter(|d| d.is_dir()) {
                dialog = dialog.set_directory(dir);
            }
            spawn(async move {
                if let Some(file) = dialog.save_file().await {
                    save_to(file.path().to_path_buf());
                }
            });
        }
    };
    let save_to_folder = {
        let (file_name, export_dir, ext) = (file_name.clone(), export_dir.clone(), look.ext());
        move |_| save_to(crate::media::cutter::free_output_path(&export_dir, &file_name, ext))
    };

    let rate_options: Vec<(String, String)> =
        rates.iter().map(|f| (format!("{:.3}", f), format!("{:.0}", f))).collect();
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
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Export as GIF/WebP" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Turns the selected clip into a moving picture without sound" }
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
                        Row {
                            label: "Format",
                            hint: if look.webp { "Better colors and a much smaller file" } else { "Works everywhere, but makes big files" },
                            Choice {
                                options: options(&[("gif", "GIF"), ("webp", "WebP")]),
                                value: look.ext(),
                                on_change: move |v: String| webp.set(v == "webp"),
                            }
                        }
                        Row { label: "Width",
                            Choice {
                                options: options(&[("320", "320"), ("480", "480"), ("640", "640"), ("720", "720"), ("0", "Original")]),
                                value: "{width}",
                                on_change: move |v: String| width.set(v.parse().unwrap_or(480)),
                            }
                        }
                        Row { label: "Frames per second",
                            Choice {
                                options: rate_options,
                                value: "{picked_fps:.3}",
                                on_change: move |v: String| fps.set(v.parse().unwrap_or(video_fps)),
                            }
                        }
                        Row { label: "Speed",
                            Choice {
                                options: options(&[("0.5", "0.5x"), ("0.75", "0.75x"), ("1", "1x"), ("1.25", "1.25x"), ("1.5", "1.5x"), ("2", "2x")]),
                                value: "{speed}",
                                on_change: move |v| speed.set(v),
                            }
                        }
                        if can_smooth {
                            Row { label: "Smooth motion", hint: "Draws the frames the video doesn't have. Slower, and fast movement can look bent",
                                Toggle { on: *smooth.read(), on_change: move |v| smooth.set(v) }
                            }
                        }
                        Row { label: "Quality", hint: "Lower makes a smaller file",
                            Choice {
                                options: options(&[("high", "High"), ("medium", "Medium"), ("low", "Low")]),
                                value: "{quality}",
                                on_change: move |v| quality.set(v),
                            }
                        }
                    }

                    if working {
                        ToolProgressBar { label: "Making the {look.name()}", progress: *progress.read(), detail: None }
                    } else if let Some(err) = error_msg.read().as_ref() {
                        p { class: "text-xs text-rose-300 select-text", "{err}" }
                    }
                    if !working {
                        if let Some(file) = made.read().as_ref() {
                            div { class: "border border-zinc-800 rounded-md overflow-hidden",
                                div { class: "px-4 py-2 flex items-center justify-between text-xs border-b border-zinc-800",
                                    span { class: "text-zinc-200",
                                        if ready { "{file.look.name()} preview" } else { "{file.look.name()} from before your changes" }
                                    }
                                    span { class: "text-zinc-400 tabular-nums", "{file.duration:.2} s, {size_text(file.size)}" }
                                }
                                div { class: "p-3 flex items-center justify-center",
                                    img {
                                        src: "{file.preview_url}",
                                        id: "hc-gif-preview",
                                        class: "max-w-full object-contain",
                                        style: "max-height: 168px;",
                                        // Bring the finished picture into view.
                                        onload: move |_| {
                                            let _ = dioxus::document::eval(
                                                "document.getElementById('hc-gif-preview')?.scrollIntoView({ block: 'end', behavior: 'smooth' });",
                                            );
                                        },
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-between gap-4 shrink-0",
                    p { class: "text-xs text-zinc-400 min-w-0 truncate tabular-nums",
                        if let Some(saved) = saved_path.read().as_ref() {
                            "Saved as {Path::new(saved).file_name().unwrap_or_default().to_string_lossy()}"
                        } else if let Some(clip) = active_segment.as_ref().filter(|_| has_clip) {
                            "{clip.name}, {duration:.2} s"
                            if duration > 15.0 && !ready { ". Long clips make big files" }
                        } else {
                            "Select a clip first"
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
                        if ready {
                            if !export_dir.is_empty() {
                                button { r#type: "button", onclick: save_to_folder, class: "{quiet_button}", "Save to Output Folder" }
                            }
                            button { r#type: "button", onclick: save_as, class: "{main_button}", "Save As..." }
                        } else {
                            button { r#type: "button", disabled: working || !has_clip, onclick: create, class: "{main_button}", "Create {look.name()}" }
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
    fn frame_rates_fit_the_format() {
        assert_eq!(frame_rates(24.0, false), [10.0, 15.0, 20.0, 24.0, 30.0, 50.0]);
        assert_eq!(frame_rates(29.97, true), [10.0, 15.0, 20.0, 29.97, 50.0, 60.0]);
        assert_eq!(frame_rates(60.0, false), [10.0, 15.0, 20.0, 30.0, 50.0]);
        assert_eq!(frame_rates(59.94, true).last(), Some(&59.94));
        assert_eq!(frame_rates(120.0, true).last(), Some(&60.0));
    }

    #[test]
    fn starts_as_smooth_as_the_video() {
        for (own, webp, picked) in [(24.0, false, 24.0), (29.97, true, 29.97), (60.0, false, 50.0), (59.94, true, 59.94), (120.0, true, 60.0), (5.0, false, 5.0)] {
            assert_eq!(pick_frame_rate(&frame_rates(own, webp), own), picked);
        }
    }
}
