use dioxus::prelude::*;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::state::{Segment, VideoMetadata};
use crate::tools::modal::{ToolModalShell, ToolProgressBar};

#[derive(Clone, Debug, PartialEq)]
pub struct GifMakerResult {
    pub output_path: String,
    pub file_size: u64,
    pub format: String,
    pub duration: f64,
    pub width: i32,
    pub height: i32,
    pub preview_url: String,
}

fn format_file_size(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1.0 {
        format!("{:.2} MB", mb)
    } else {
        let kb = bytes as f64 / 1024.0;
        format!("{:.1} KB", kb)
    }
}

#[component]
pub fn GifNumberStepper(
    value: f64,
    on_change: EventHandler<f64>,
    #[props(default = 0.0)] min: f64,
    #[props(default = 999999.0)] max: f64,
    #[props(default = 1.0)] step: f64,
    #[props(default = 2)] decimals: usize,
    #[props(default = String::new())] unit: String,
    #[props(default = false)] disabled: bool,
    #[props(default = String::new())] class_name: String,
) -> Element {
    let mut is_focused = use_signal(|| false);
    let mut local_str = use_signal(|| {
        if decimals > 0 {
            format!("{:.*}", decimals, value)
        } else {
            format!("{}", value.round() as i64)
        }
    });

    use_effect(use_reactive((&value, &decimals), move |(val, dec)| {
        if !*is_focused.read() {
            if dec > 0 {
                local_str.set(format!("{:.*}", dec, val));
            } else {
                local_str.set(format!("{}", val.round() as i64));
            }
        }
    }));

    let mut commit_val = move |v: f64| {
        let factor = 10f64.powi(decimals as i32);
        let rounded = if decimals > 0 {
            (v * factor).round() / factor
        } else {
            v.round()
        };
        let clamped = rounded.clamp(min, max);
        on_change.call(clamped);
        if decimals > 0 {
            local_str.set(format!("{:.*}", decimals, clamped));
        } else {
            local_str.set(format!("{}", clamped.round() as i64));
        }
    };

    let mut handle_step = move |dir: f64| {
        if disabled {
            return;
        }
        let factor = 10f64.powi(decimals as i32);
        let next = ((value + dir * step) * factor).round() / factor;
        commit_val(next);
    };

    let container_cls = format!(
        "flex items-center bg-[#101115] border border-zinc-700 rounded-md overflow-hidden focus-within:border-teal-400 transition-colors {} {}",
        if disabled { "opacity-50" } else { "" },
        class_name
    );

    rsx! {
        div { class: "{container_cls}",
            input {
                r#type: "text",
                inputmode: "decimal",
                disabled: disabled,
                value: "{local_str}",
                onfocusin: move |_| is_focused.set(true),
                oninput: move |e| {
                    local_str.set(e.value());
                    if let Ok(num) = e.value().parse::<f64>() {
                        let clamped = num.clamp(min, max);
                        on_change.call(clamped);
                    }
                },
                onfocusout: move |_| {
                    is_focused.set(false);
                    let parsed = local_str.read().parse::<f64>();
                    if let Ok(num) = parsed {
                        commit_val(num);
                    } else if decimals > 0 {
                        local_str.set(format!("{:.*}", decimals, value));
                    } else {
                        local_str.set(format!("{}", value.round() as i64));
                    }
                },
                onkeydown: move |e| {
                    if e.key() == Key::Enter {
                        if let Ok(num) = local_str.read().parse::<f64>() {
                            commit_val(num);
                        }
                    } else if e.key() == Key::ArrowUp {
                        handle_step(1.0);
                    } else if e.key() == Key::ArrowDown {
                        handle_step(-1.0);
                    }
                },
                class: "w-full bg-transparent px-2.5 py-1.5 text-sm text-zinc-100 font-semibold focus:outline-none",
            }
            if !unit.is_empty() {
                span { class: "text-xs text-zinc-400 pr-2.5 select-none shrink-0", "{unit}" }
            }
            div { class: "flex flex-col border-l border-zinc-700 justify-center shrink-0",
                button {
                    r#type: "button",
                    disabled: disabled || value >= max,
                    onclick: move |_| handle_step(1.0),
                    class: "px-1.5 py-0.5 flex items-center justify-center text-zinc-400 hover:text-teal-300 hover:bg-zinc-800 transition disabled:opacity-30 cursor-pointer disabled:cursor-not-allowed",
                    title: "Increase",
                    svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                        polyline { points: "18 15 12 9 6 15" }
                    }
                }
                button {
                    r#type: "button",
                    disabled: disabled || value <= min,
                    onclick: move |_| handle_step(-1.0),
                    class: "px-1.5 py-0.5 flex items-center justify-center text-zinc-400 hover:text-teal-300 hover:bg-zinc-800 transition border-t border-zinc-700 disabled:opacity-30 cursor-pointer disabled:cursor-not-allowed",
                    title: "Decrease",
                    svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                        polyline { points: "6 9 12 15 18 9" }
                    }
                }
            }
        }
    }
}

#[component]
pub fn GifMakerModal(
    video_path: String,
    video_fps: f64,
    video_duration: f64,
    active_segment: Option<Segment>,
    #[props(default)] default_export_dir: Option<String>,
    on_close: EventHandler<()>,
) -> Element {
    let mut format = use_signal(|| "gif".to_string()); // gif, webp

    let (start_time, end_time) = active_segment
        .as_ref()
        .map(|s| {
            let start = s.start.max(0.0);
            let end = s.end.max(start);
            (start, end)
        })
        .unwrap_or((0.0, 0.0));

    let mut width = use_signal(|| 480i32);
    let mut fps = use_signal(|| 30u32);
    let mut is_custom_fps = use_signal(|| false);
    let mut custom_fps = use_signal(|| 60u32);
    let mut speed = use_signal(|| 1.0f64);
    let mut dither = use_signal(|| "sierra2_4a".to_string()); // sierra2_4a, bayer, none
    let mut max_colors = use_signal(|| 256u32); // GIF palette size
    let mut quality = use_signal(|| 75u32);
    let loop_anim = use_signal(|| true);
    let mut motion_smoothing = use_signal(|| false);

    let mut is_generating = use_signal(|| false);
    let mut progress = use_signal(|| 0.0f64);
    let mut result = use_signal(|| None::<GifMakerResult>);
    let mut error_msg = use_signal(|| None::<String>);
    let mut saved_path = use_signal(|| None::<String>);
    let mut is_saving = use_signal(|| false);

    let cancel_flag = use_signal(|| Arc::new(AtomicBool::new(false)));
    let child_pid = use_signal(|| Arc::new(AtomicU32::new(0)));

    let clip_duration = (end_time - start_time).max(0.0);
    let has_active_clip = active_segment.is_some() && clip_duration > 0.0;
    let current_speed = *speed.read();
    let effective_duration = if current_speed > 0.0 {
        clip_duration / current_speed
    } else {
        clip_duration
    };

    let cancel_flag_clone = cancel_flag.clone();
    let child_pid_clone = child_pid.clone();
    let handle_cancel = move |_| {
        cancel_flag_clone.read().store(true, Ordering::Relaxed);
        let pid = child_pid_clone.read().swap(0, Ordering::Relaxed);
        if pid != 0 {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let mut kill_cmd = std::process::Command::new("taskkill");
                kill_cmd.args(["/pid", &pid.to_string(), "/f", "/t"]);
                kill_cmd.creation_flags(0x08000000);
                let _ = kill_cmd.spawn();
            }
            #[cfg(not(windows))]
            {
                let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).spawn();
            }
        }
        is_generating.set(false);
        progress.set(0.0);
        error_msg.set(None);
        crate::media::taskbar::clear();
    };

    let v_path_gen = video_path.clone();
    let cancel_flag_for_gen = cancel_flag.clone();
    let child_pid_for_gen = child_pid.clone();
    let handle_generate = use_callback(move |_: Event<MouseData>| {
        if v_path_gen.is_empty() || !has_active_clip {
            return;
        }

        let path = v_path_gen.clone();
        let fmt = format.read().clone();
        let s_time = start_time;
        let dur = clip_duration.max(0.001);
        let w = *width.read();
        let selected_fps = if *is_custom_fps.read() { *custom_fps.read() } else { *fps.read() };
        // GIF delays are stored in 1/100 s; above 50 FPS frames get 1/100 s delays, which players slow to 1/10 s.
        let selected_fps = if fmt == "gif" { selected_fps.min(50) } else { selected_fps };
        let colors = *max_colors.read();
        let spd = *speed.read();
        let eff_dur = dur / spd;
        let dith = dither.read().clone();
        let qual = *quality.read();
        let is_loop = *loop_anim.read();
        let motion_smooth = *motion_smoothing.read();

        cancel_flag_for_gen.read().store(false, Ordering::Relaxed);
        is_generating.set(true);
        progress.set(0.0);
        crate::media::taskbar::start_standalone("GIF Maker");
        result.set(None);
        error_msg.set(None);
        saved_path.set(None);

        let cancel_flag_task = cancel_flag_for_gen.read().clone();
        let child_pid_task = child_pid_for_gen.read().clone();

        spawn(async move {
            let temp_dir = std::env::temp_dir();
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            let pid_num = std::process::id();
            let ext = if fmt == "webp" { "webp" } else { "gif" };
            let out_path = temp_dir.join(format!("hybridcut_anim_{}_{}.{}", now_ms, pid_num, ext));
            let out_path_str = out_path.to_string_lossy().to_string();

            // Motion-compensated interpolation draws real in-between frames (not blended ones).
            let fps_filter = if motion_smooth {
                format!("minterpolate=fps={}:mi_mode=mci:mc_mode=aobmc:me_mode=bidir:vsbmc=1", selected_fps)
            } else {
                format!("fps={}", selected_fps)
            };

            // GIF/WebP have no pixel aspect: DVD-style (non-square pixel) video is first brought to
            // square pixels, otherwise a 16:9 DVD would come out 5:4.
            let square_px = "scale=trunc(iw*sar/2)*2:ih,setsar=1";
            let scale_filter = if w > 0 {
                format!("{},scale={}:-2:flags=lanczos", square_px, w)
            } else {
                format!("{},scale=trunc(iw/2)*2:trunc(ih/2)*2:flags=lanczos", square_px)
            };
            // Keep the video's colors: say which ones it uses, and WebP is always shown as BT.601.
            let source_colors = crate::media::video_colors::video_colors(&path);
            let scale_filter = if source_colors.hdr.is_some() {
                // GIF and WebP have no HDR: convert it, or everything looks gray.
                format!(
                    "{},scale=iw:ih{},setparams=colorspace=smpte170m:color_primaries=bt709:color_trc=bt709",
                    scale_filter,
                    source_colors.sdr_options("bt601")
                )
            } else if fmt == "webp" {
                format!("{}+accurate_rnd+full_chroma_int:out_color_matrix=bt601", scale_filter)
            } else {
                scale_filter
            };

            let (seek, trim) = {
                let path = path.clone();
                tokio::task::spawn_blocking(move || crate::media::frame_time::clip_input(&path, s_time, s_time + dur, video_fps, video_duration))
                    .await
                    .unwrap_or_else(|_| (vec!["-ss".to_string(), format!("{:.3}", s_time)], format!("trim=duration={:.3}", dur)))
            };

            let mut chain: Vec<String> = Vec::new();
            chain.push(trim);
            if !source_colors.rgb {
                chain.extend(source_colors.tag_filter());
            }
            if (spd - 1.0).abs() > 0.001 {
                chain.push(format!("setpts={:.4}*PTS", 1.0 / spd));
            }
            if motion_smooth {
                // Interpolate at output size: far faster than at source size.
                chain.push(scale_filter.clone());
                chain.push(fps_filter);
            } else {
                chain.push(fps_filter);
                chain.push(scale_filter.clone());
            }
            let video_chain = chain.join(",");

            let mut args = vec![
                "-hide_banner".to_string(),
                "-stats_period".to_string(),
                "0.01".to_string(),
            ];
            args.extend(seek);
            args.extend(["-i".to_string(), path.clone()]);

            if fmt == "gif" {
                let mut dither_params = format!("dither={}", dith);
                if dith == "bayer" {
                    dither_params.push_str(":bayer_scale=2");
                }
                dither_params.push_str(":diff_mode=rectangle");

                // The palette needs every frame before the first one is written, so ffmpeg's own
                // progress stays at 0 for most of the time. showinfo reports the frames as they come.
                let filter_complex = format!(
                    "[0:v] {},showinfo=checksum=0,split [a][b]; [a] palettegen=stats_mode=full:max_colors={} [p]; [b][p] paletteuse={}",
                    video_chain, colors, dither_params
                );

                args.extend(vec![
                    "-filter_complex".to_string(),
                    filter_complex,
                    "-progress".to_string(),
                    "pipe:2".to_string(),
                    "-loop".to_string(),
                    if is_loop { "0".to_string() } else { "-1".to_string() },
                    "-y".to_string(),
                    out_path_str.clone(),
                ]);
            } else {
                let video_filter = video_chain.clone();
                args.extend(vec![
                    "-vf".to_string(),
                    video_filter,
                    "-vcodec".to_string(),
                    "libwebp".to_string(),
                    "-lossless".to_string(),
                    "0".to_string(),
                    "-q:v".to_string(),
                    format!("{}", qual),
                    "-progress".to_string(),
                    "pipe:2".to_string(),
                    "-loop".to_string(),
                    // WebP: 0 = repeat forever, 1 = play once (-1 is rejected by the WebP muxer).
                    if is_loop { "0".to_string() } else { "1".to_string() },
                    "-an".to_string(),
                    "-y".to_string(),
                    out_path_str.clone(),
                ]);
            }

            let ffmpeg = crate::media::cutter::get_ffmpeg_path();
            let tracked_id = crate::media::command_log::start_command(
                &format!("Animated {} Maker", fmt.to_uppercase()),
                &ffmpeg.to_string_lossy(),
                &args,
                Some(out_path_str.clone()),
            );

            let mut cmd = Command::new(&ffmpeg);
            #[cfg(windows)]
            {
                cmd.creation_flags(0x08000000);
            }
            cmd.args(&args);
            cmd.stderr(Stdio::piped());

            match cmd.spawn() {
                Ok(mut child) => {
                    if let Some(id) = child.id() {
                        child_pid_task.store(id, Ordering::Relaxed);
                    }
                    let stderr = child.stderr.take().unwrap();
                    let reader = BufReader::new(stderr);
                    let mut lines = reader.lines();
                    // Part of the bar for preparing a GIF's frames. Writing it is the rest.
                    let prepare_share = match (fmt.as_str(), motion_smooth) {
                        ("gif", true) => 0.9,
                        ("gif", false) => 0.5,
                        _ => 0.0,
                    };

                    while let Ok(Some(line)) = lines.next_line().await {
                        if cancel_flag_task.load(Ordering::Relaxed) {
                            break;
                        }
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }

                        if trimmed.starts_with("[Parsed_showinfo") {
                            let frame_sec = trimmed
                                .split_once("pts_time:")
                                .and_then(|(_, rest)| rest.split_whitespace().next()?.parse::<f64>().ok());
                            if let Some(sec) = frame_sec.filter(|_| eff_dur > 0.0) {
                                let pct = (sec / eff_dur).clamp(0.0, 1.0) * prepare_share * 100.0;
                                if pct >= *progress.peek() + 0.5 {
                                    progress.set(pct);
                                    crate::media::taskbar::set_standalone_progress(pct / 100.0);
                                }
                            }
                        } else if let Some(rest) = trimmed
                            .strip_prefix("out_time_us=")
                            .or_else(|| trimmed.strip_prefix("out_time_ms="))
                        {
                            if let Ok(micros) = rest.parse::<f64>() {
                                let cur_sec = micros / 1_000_000.0;
                                if cur_sec > 0.0 && eff_dur > 0.0 {
                                    let written = (cur_sec / eff_dur).min(1.0);
                                    let pct = ((prepare_share + written * (1.0 - prepare_share)) * 100.0).min(99.0);
                                    progress.set(pct);
                                    crate::media::taskbar::set_standalone_progress(pct / 100.0);
                                }
                            }
                        } else if let Some(pos) = trimmed.find("time=") {
                            let rest = &trimmed[pos + 5..];
                            let t_str: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
                            let parts: Vec<&str> = t_str.split(':').collect();
                            if parts.len() == 3 {
                                if let (Ok(h), Ok(m), Ok(s)) = (parts[0].parse::<f64>(), parts[1].parse::<f64>(), parts[2].parse::<f64>()) {
                                    let cur_sec = h * 3600.0 + m * 60.0 + s;
                                    if cur_sec > 0.0 && eff_dur > 0.0 {
                                        let written = (cur_sec / eff_dur).min(1.0);
                                        let pct = ((prepare_share + written * (1.0 - prepare_share)) * 100.0).min(99.0);
                                        progress.set(pct);
                                        crate::media::taskbar::set_standalone_progress(pct / 100.0);
                                    }
                                }
                            }
                        }
                    }

                    let status = child.wait().await;
                    child_pid_task.store(0, Ordering::Relaxed);

                    if cancel_flag_task.load(Ordering::Relaxed) {
                        crate::media::command_log::fail_command(&tracked_id, "Cancelled", None);
                        crate::media::taskbar::clear();
                        is_generating.set(false);
                        return;
                    }

                    match status {
                        Ok(st) if st.success() => {
                            let p = Path::new(&out_path_str);
                            if p.exists() {
                                let file_size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
                                let port = crate::media::server::SERVER_PORT.load(std::sync::atomic::Ordering::Relaxed);
                                let now_ts = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_millis())
                                    .unwrap_or(0);
                                let preview_url = format!(
                                    "http://127.0.0.1:{}/file?path={}&t={}",
                                    port,
                                    urlencoding::encode(&out_path_str),
                                    now_ts
                                );

                                crate::media::command_log::complete_command(
                                    &tracked_id,
                                    Some(format!("Created {}", out_path_str)),
                                );
                                progress.set(100.0);
                                crate::media::taskbar::complete();
                                result.set(Some(GifMakerResult {
                                    output_path: out_path_str,
                                    file_size,
                                    format: fmt,
                                    duration: eff_dur,
                                    width: w,
                                    height: 0,
                                    preview_url,
                                }));
                            } else {
                                let err = format!("Output file was not generated at: {}", out_path_str);
                                crate::media::command_log::fail_command(&tracked_id, &err, None);
                                crate::media::taskbar::set_error();
                                error_msg.set(Some(err));
                            }
                        }
                        Ok(st) => {
                            let code = st.code().unwrap_or(-1);
                            let err = format!("FFmpeg exited with error code {}. Check format and dimensions.", code);
                            crate::media::command_log::fail_command(&tracked_id, &err, None);
                            crate::media::taskbar::set_error();
                            error_msg.set(Some(err));
                        }
                        Err(e) => {
                            let err = format!("Failed to wait on FFmpeg: {}", e);
                            crate::media::command_log::fail_command(&tracked_id, &err, None);
                            crate::media::taskbar::set_error();
                            error_msg.set(Some(err));
                        }
                    }
                    is_generating.set(false);
                }
                Err(e) => {
                    let err = format!("Could not spawn FFmpeg: {}", e);
                    crate::media::command_log::fail_command(&tracked_id, &err, None);
                    error_msg.set(Some(err));
                    is_generating.set(false);
                }
            }
        });
    });

    let v_path_save_as = video_path.clone();
    let handle_save_as = {
        let v_path = v_path_save_as.clone();
        move |_| {
            let res = match result.read().clone() {
                Some(r) => r,
                None => return,
            };
            let start_sec = start_time;
            let fmt = format.read().clone();
            let base_name = Path::new(&v_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("animation")
                .to_string();
            let ext = if fmt == "webp" { "webp" } else { "gif" };
            let filter_name = if fmt == "webp" { "WebP Image (*.webp)" } else { "GIF Image (*.gif)" };
            let default_name = format!("{}_{}s.{}", base_name, start_sec.round() as i64, ext);

            is_saving.set(true);
            spawn(async move {
                if let Some(file) = rfd::AsyncFileDialog::new()
                    .set_title("Save Animation As")
                    .set_file_name(&default_name)
                    .add_filter(filter_name, &[ext])
                    .add_filter("All Files (*.*)", &["*"])
                    .save_file()
                    .await
                {
                    let target = file.path().to_string_lossy().to_string();
                    if let Err(e) = std::fs::copy(&res.output_path, &target) {
                        error_msg.set(Some(format!("Failed to save animation: {}", e)));
                    } else {
                        saved_path.set(Some(target));
                    }
                }
                is_saving.set(false);
            });
        }
    };

    let v_path_save_dir = video_path.clone();
    let default_export_dir_clone = default_export_dir.clone();
    let handle_save_to_export_folder = {
        let v_path = v_path_save_dir.clone();
        let exp_dir = default_export_dir_clone.clone();
        move |_| {
            let res = match result.read().clone() {
                Some(r) => r,
                None => return,
            };
            let target_dir = exp_dir.clone().unwrap_or_default();
            if target_dir.is_empty() {
                return;
            }
            let start_sec = start_time;
            let fmt = format.read().clone();
            let base_name = Path::new(&v_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("animation")
                .to_string();
            let ext = if fmt == "webp" { "webp" } else { "gif" };
            let target_path = crate::media::cutter::free_output_path(
                &target_dir,
                &format!("{}_{}s", base_name, start_sec.round() as i64),
                ext,
            );

            is_saving.set(true);
            spawn(async move {
                if let Err(e) = std::fs::copy(&res.output_path, &target_path) {
                    error_msg.set(Some(format!("Failed to save to folder: {}", e)));
                } else {
                    saved_path.set(Some(target_path.to_string_lossy().to_string()));
                }
                is_saving.set(false);
            });
        }
    };

    let handle_reveal_in_folder = move |path_str: String| {
        crate::state::show_item_in_folder(&path_str);
    };

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4 select-none",
            onclick: move |_| on_close.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-700/80 rounded-xl max-w-5xl xl:max-w-6xl w-full shadow-2xl overflow-hidden flex flex-col h-[800px] max-h-[92vh]",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-6 py-4 border-b border-zinc-800 flex items-center justify-between shrink-0 bg-[#16171d]",
                    div {
                        h2 { class: "text-base font-semibold text-zinc-100", "Animated Export" }
                        p { class: "text-xs text-zinc-400 mt-0.5", "Create a GIF or animated WebP from the active clip" }
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| on_close.call(()),
                        class: "text-zinc-400 hover:text-white p-2 rounded-lg hover:bg-zinc-800 transition-colors cursor-pointer",
                        svg { class: "w-5 h-5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "grid grid-cols-1 md:grid-cols-[0.8fr_1.2fr] flex-1 min-h-0 overflow-y-auto",
                    section { class: "p-6 border-b md:border-b-0 md:border-r border-zinc-800 bg-[#15161a] overflow-y-auto",
                        div {
                            p { class: "text-xs font-semibold text-zinc-400", "Format" }
                            div { class: "mt-3 grid grid-cols-2 border border-zinc-800 rounded-lg overflow-hidden",
                                button {
                                    r#type: "button",
                                    disabled: *is_generating.read(),
                                    onclick: move |_| {
                                        format.set("gif".to_string());
                                        if *fps.peek() > 50 { fps.set(50); }
                                        if *custom_fps.peek() > 50 { custom_fps.set(50); }
                                    },
                                    class: format!(
                                        "p-4 border-r border-zinc-800 text-left transition cursor-pointer {}",
                                        if *format.read() == "gif" { "bg-zinc-800 text-zinc-100" } else { "text-zinc-400 hover:bg-zinc-800/60 hover:text-zinc-200" }
                                    ),
                                    div { class: "font-semibold text-sm text-zinc-100 flex items-center justify-between mb-1",
                                        div { class: "flex items-center gap-1.5",
                                            " GIF"
                                        }
                                        if *format.read() == "gif" {
                                            svg { class: "w-4 h-4 text-teal-300", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                                polyline { points: "20 6 9 17 4 12" }
                                            }
                                        }
                                    }
                                    p { class: "text-xs text-zinc-400 leading-tight",
                                        "Best for apps that require GIF."
                                    }
                                }

                                button {
                                    r#type: "button",
                                    disabled: *is_generating.read(),
                                    onclick: move |_| format.set("webp".to_string()),
                                    class: format!(
                                        "p-4 text-left transition cursor-pointer {}",
                                        if *format.read() == "webp" { "bg-zinc-800 text-zinc-100" } else { "text-zinc-400 hover:bg-zinc-800/60 hover:text-zinc-200" }
                                    ),
                                    div { class: "font-semibold text-sm text-zinc-100 flex items-center justify-between mb-1",
                                        div { class: "flex items-center gap-1.5",
                                            " WebP"
                                        }
                                        if *format.read() == "webp" {
                                            svg { class: "w-4 h-4 text-teal-300", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                                polyline { points: "20 6 9 17 4 12" }
                                            }
                                        }
                                    }
                                    p { class: "text-xs text-zinc-400 leading-tight",
                                        "Recommended: smoother, smaller, richer color."
                                    }
                                }
                            }
                        }

                        div { class: "mt-7 pt-6 border-t border-zinc-800 space-y-3",
                            p { class: "text-xs font-semibold text-zinc-400", "Active Clip" }

                            if let Some(ref seg) = active_segment {
                                div { class: "bg-[#101115] border border-zinc-800 rounded-lg p-4 space-y-3",
                                    div { class: "flex items-center justify-between gap-2",
                                        div { class: "flex items-center gap-2.5 min-w-0",
                                            span {
                                                class: "w-2.5 h-2.5 rounded-full shrink-0",
                                                style: "background-color: {seg.color};",
                                            }
                                            span { class: "text-sm font-semibold text-zinc-100 truncate",
                                                "{seg.name}"
                                            }
                                        }
                                        span { class: "px-2 py-0.5 rounded bg-[#101115] border border-zinc-800 text-xs font-bold text-zinc-200 shrink-0",
                                            "{clip_duration:.2}s"
                                        }
                                    }

                                    div { class: "pt-2.5 border-t border-zinc-800/80 space-y-1.5 text-xs",
                                        div { class: "flex items-center justify-between text-zinc-400",
                                            span { "Range" }
                                            span { class: "text-zinc-200",
                                                "{crate::time_utils::format_timecode(start_time, true)} \u{2192} {crate::time_utils::format_timecode(end_time, true)}"
                                            }
                                        }
                                        if (current_speed - 1.0).abs() > 0.001 {
                                            div { class: "flex items-center justify-between text-zinc-400",
                                                span { "Playback ({current_speed}x)" }
                                                span { class: "text-teal-300 font-bold",
                                                    "{effective_duration:.2}s"
                                                }
                                            }
                                        }
                                    }
                                }
                            } else {
                                div { class: "bg-[#101115] border border-zinc-800 rounded-lg p-4 text-xs text-zinc-400",
                                    "No active clip selected on the timeline."
                                }
                            }

                            if clip_duration > 15.0 {
                                p { class: "text-xs text-amber-300/90 flex items-center gap-1.5 pt-1",
                                    svg { class: "w-4 h-4 shrink-0", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                        circle { cx: "12", cy: "12", r: "10" }
                                        line { x1: "12", y1: "8", x2: "12", y2: "12" }
                                        line { x1: "12", y1: "16", x2: "12.01", y2: "16" }
                                    }
                                    "Clips longer than 15 seconds may result in large file sizes. Consider reducing framerate or scale."
                                }
                            }
                        }
                    }

                    section { class: "p-6 space-y-6 flex flex-col bg-[#18191d] overflow-y-auto",
                        div {
                            p { class: "text-xs font-semibold text-zinc-400", "Output settings" }
                            div { class: "mt-3 grid grid-cols-3 gap-3",
                                div {
                                    label { class: "block text-xs font-semibold text-zinc-300 mb-1.5", "Resolution Width" }
                                    select {
                                        disabled: *is_generating.read(),
                                        value: "{width}",
                                        onchange: move |e| {
                                            if let Ok(w_val) = e.value().parse::<i32>() {
                                                width.set(w_val);
                                            }
                                        },
                                        class: "w-full bg-[#101115] border border-zinc-700/80 hover:border-zinc-600 rounded-lg px-3 py-2 text-sm text-zinc-100 focus:outline-none focus:border-teal-400 cursor-pointer transition-colors",
                                        option { value: "320", "320px" }
                                        option { value: "480", "480px" }
                                        option { value: "640", "640px" }
                                        option { value: "720", "720px" }
                                        option { value: "-1", "Original Resolution" }
                                    }
                                }

                                div {
                                    label { class: "block text-xs font-semibold text-zinc-300 mb-1.5", "Framerate (FPS)" }
                                    div { class: "space-y-1.5",
                                        select {
                                            disabled: *is_generating.read(),
                                            value: if *is_custom_fps.read() { "custom" } else { match *fps.read() { 10 => "10", 12 => "12", 15 => "15", 20 => "20", 24 => "24", 30 => "30", 50 => "50", 60 => "60", _ => "custom" } },
                                            onchange: move |e| {
                                                if e.value() == "custom" {
                                                    is_custom_fps.set(true);
                                                } else if let Ok(val) = e.value().parse::<u32>() {
                                                    is_custom_fps.set(false);
                                                    fps.set(val);
                                                }
                                            },
                                            class: "w-full bg-[#101115] border border-zinc-700/80 hover:border-zinc-600 rounded-lg px-3 py-2 text-sm text-zinc-100 focus:outline-none focus:border-teal-400 cursor-pointer transition-colors",
                                            option { value: "10", "10 FPS" }
                                            option { value: "12", "12 FPS" }
                                            option { value: "15", "15 FPS" }
                                            option { value: "20", "20 FPS" }
                                            option { value: "24", "24 FPS" }
                                            option { value: "30", "30 FPS" }
                                            option { value: "50", "50 FPS" }
                                            if *format.read() == "webp" {
                                                option { value: "60", "60 FPS" }
                                            }
                                            option { value: "custom", "Custom FPS..." }
                                        }
                                        if *is_custom_fps.read() {
                                            div { class: "pt-0.5",
                                                GifNumberStepper {
                                                    value: *custom_fps.read() as f64,
                                                    on_change: move |v| custom_fps.set(v as u32),
                                                    min: 1.0,
                                                    max: if *format.read() == "gif" { 50.0 } else { 120.0 },
                                                    step: 1.0,
                                                    decimals: 0,
                                                    unit: "FPS".to_string(),
                                                    disabled: *is_generating.read(),
                                                    class_name: "w-full border-teal-400/50".to_string(),
                                                }
                                            }
                                        }
                                    }
                                }

                                div {
                                    label { class: "block text-xs font-semibold text-zinc-300 mb-1.5", "Speed Multiplier" }
                                    select {
                                        disabled: *is_generating.read(),
                                        value: "{speed}",
                                        onchange: move |e| {
                                            if let Ok(spd_val) = e.value().parse::<f64>() {
                                                speed.set(spd_val);
                                            }
                                        },
                                        class: "w-full bg-[#101115] border border-zinc-700/80 hover:border-zinc-600 rounded-lg px-3 py-2 text-sm text-zinc-100 focus:outline-none focus:border-teal-400 cursor-pointer transition-colors",
                                        option { value: "0.5", "0.5x" }
                                        option { value: "0.75", "0.75x" }
                                        option { value: "1", "1.0x" }
                                        option { value: "1.25", "1.25x" }
                                        option { value: "1.5", "1.5x" }
                                        option { value: "2", "2.0x" }
                                    }
                                }
                            }
                        }

                        div { class: "border border-zinc-800 rounded-lg divide-y divide-zinc-800",
                            div { class: "flex items-center justify-between px-4 py-3.5",
                                div {
                                    span { class: "text-sm font-semibold text-zinc-100 block", "Generate Intermediate Frames" }
                                    span { class: "text-xs text-zinc-400", "Motion-interpolates new frames when the output FPS is above the source FPS. Slower to render; fast motion can warp." }
                                }
                                label { class: "relative inline-flex items-center cursor-pointer shrink-0",
                                    input {
                                        r#type: "checkbox",
                                        disabled: *is_generating.read(),
                                        checked: *motion_smoothing.read(),
                                        onchange: move |e| motion_smoothing.set(e.checked()),
                                        class: "sr-only peer",
                                    }
                                    div { class: "w-9 h-5 bg-zinc-700 rounded-full peer peer-checked:after:translate-x-full peer-checked:after:border-white after:content-[''] after:absolute after:top-[2px] after:left-[2px] after:bg-white after:border-zinc-300 after:border after:rounded-full after:h-4 after:w-4 after:transition-all peer-checked:bg-[#a4cb1a]" }
                                }
                            }

                            // Format-specific: Dithering for GIF, Quality for WebP
                            div { class: "flex items-center justify-between px-4 py-3.5",
                                if *format.read() == "gif" {
                                    span { class: "text-sm font-semibold text-zinc-200", "Dithering Algorithm:" }
                                    div { class: "flex items-center gap-2",
                                        button {
                                            r#type: "button",
                                            disabled: *is_generating.read(),
                                            onclick: move |_| dither.set("sierra2_4a".to_string()),
                                            class: format!(
                                                "px-3 py-1.5 rounded-lg text-xs font-semibold transition-colors cursor-pointer {}",
                                                if *dither.read() == "sierra2_4a" { "bg-zinc-800 text-zinc-100 border border-zinc-600" } else { "text-zinc-400 hover:text-zinc-200" }
                                            ),
                                            "Sierra"
                                        }
                                        button {
                                            r#type: "button",
                                            disabled: *is_generating.read(),
                                            onclick: move |_| dither.set("bayer".to_string()),
                                            class: format!(
                                                "px-3 py-1.5 rounded-lg text-xs font-semibold transition-colors cursor-pointer {}",
                                                if *dither.read() == "bayer" { "bg-zinc-800 text-zinc-100 border border-zinc-600" } else { "text-zinc-400 hover:text-zinc-200" }
                                            ),
                                            "Bayer"
                                        }
                                        button {
                                            r#type: "button",
                                            disabled: *is_generating.read(),
                                            onclick: move |_| dither.set("none".to_string()),
                                            class: format!(
                                                "px-3 py-1.5 rounded-lg text-xs font-semibold transition-colors cursor-pointer {}",
                                                if *dither.read() == "none" { "bg-zinc-800 text-zinc-100 border border-zinc-600" } else { "text-zinc-400 hover:text-zinc-200" }
                                            ),
                                            "None"
                                        }
                                    }
                                } else {
                                    span { class: "text-sm font-semibold text-zinc-200", "WebP Compression Quality:" }
                                    div { class: "flex items-center gap-3",
                                        input {
                                            r#type: "range",
                                            min: "30",
                                            max: "95",
                                            step: "5",
                                            disabled: *is_generating.read(),
                                            value: "{quality}",
                                            oninput: move |e| {
                                                if let Ok(q) = e.value().parse::<u32>() {
                                                    quality.set(q);
                                                }
                                            },
                                            class: "w-32 accent-teal-400 cursor-pointer",
                                        }
                                        span { class: "text-sm font-semibold text-zinc-100 min-w-[36px]", "{quality}%" }
                                    }
                                }
                            }

                            // GIF palette size: fewer colours = smaller file
                            if *format.read() == "gif" {
                                div { class: "flex items-center justify-between px-4 py-3.5",
                                    span { class: "text-sm font-semibold text-zinc-200", "Colors:" }
                                    div { class: "flex items-center gap-2",
                                        button {
                                            r#type: "button",
                                            disabled: *is_generating.read(),
                                            onclick: move |_| max_colors.set(256),
                                            class: format!(
                                                "px-3 py-1.5 rounded-lg text-xs font-semibold transition-colors cursor-pointer {}",
                                                if *max_colors.read() == 256 { "bg-zinc-800 text-zinc-100 border border-zinc-600" } else { "text-zinc-400 hover:text-zinc-200" }
                                            ),
                                            "256"
                                        }
                                        button {
                                            r#type: "button",
                                            disabled: *is_generating.read(),
                                            onclick: move |_| max_colors.set(128),
                                            class: format!(
                                                "px-3 py-1.5 rounded-lg text-xs font-semibold transition-colors cursor-pointer {}",
                                                if *max_colors.read() == 128 { "bg-zinc-800 text-zinc-100 border border-zinc-600" } else { "text-zinc-400 hover:text-zinc-200" }
                                            ),
                                            "128"
                                        }
                                        button {
                                            r#type: "button",
                                            disabled: *is_generating.read(),
                                            onclick: move |_| max_colors.set(64),
                                            class: format!(
                                                "px-3 py-1.5 rounded-lg text-xs font-semibold transition-colors cursor-pointer {}",
                                                if *max_colors.read() == 64 { "bg-zinc-800 text-zinc-100 border border-zinc-600" } else { "text-zinc-400 hover:text-zinc-200" }
                                            ),
                                            "64"
                                        }
                                    }
                                }
                            }
                        }

                        if *is_generating.read() {
                            div { class: "p-3.5 rounded-xl border border-zinc-800 bg-[#101115] w-full space-y-2",
                                div { class: "flex items-center justify-between text-xs",
                                    div { class: "flex items-center gap-2 min-w-0 font-semibold truncate text-teal-400",
                                        svg { class: "w-3.5 h-3.5 animate-spin shrink-0", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                            path { d: "M21 12a9 9 0 1 1-6.219-8.56" }
                                        }
                                        span { class: "truncate",
                                            if *format.read() == "gif" {
                                                "Generating 2-Pass Palette & Rendering GIF..."
                                            } else {
                                                "Rendering Animated WebP..."
                                            }
                                        }
                                    }
                                    div { class: "flex items-center gap-2 shrink-0 ml-2",
                                        span { class: "font-semibold text-xs text-zinc-100", "{progress.read().round() as u32}%" }
                                    }
                                }
                                div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                                    div {
                                        class: "h-full rounded-full bg-teal-500 transition-all duration-300",
                                        style: "width: {progress.read()}%",
                                    }
                                }
                            }
                        }

                        if let Some(ref err) = *error_msg.read() {
                            div { class: "p-3.5 bg-[#101115] border border-zinc-800 rounded-lg flex items-start gap-3 text-red-200",
                                svg { class: "w-4 h-4 text-red-400 shrink-0 mt-0.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                    circle { cx: "12", cy: "12", r: "10" }
                                    line { x1: "12", y1: "8", x2: "12", y2: "12" }
                                    line { x1: "12", y1: "16", x2: "12.01", y2: "16" }
                                }
                                div { class: "space-y-1",
                                    p { class: "font-semibold text-sm", "Animation Generation Failed" }
                                    p { class: "text-xs text-red-300/90 whitespace-pre-wrap", "{err}" }
                                }
                            }
                        }

                        if let Some(ref res) = *result.read() {
                            if !*is_generating.read() {
                                // shrink-0: without it the box gets squeezed and cuts off the preview.
                                div { class: "shrink-0 border border-zinc-800 bg-[#101115] rounded-lg overflow-hidden",
                                    div { class: "px-4 py-3 flex items-center justify-between border-b border-zinc-800",
                                        div { class: "flex items-center gap-2",
                                            svg { class: "w-4 h-4 text-emerald-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                                path { d: "M12 22c5.523 0 10-4.477 10-10S17.523 2 12 2 2 6.477 2 12s4.477 10 10 10z" }
                                                path { d: "m9 12 2 2 4-4" }
                                            }
                                            span { class: "font-semibold text-sm text-zinc-100",
                                                "{res.format.to_uppercase()} Generated Successfully"
                                            }
                                        }
                                        div { class: "flex items-center gap-2",
                                            span { class: "px-2.5 py-0.5 rounded-md bg-[#101115] text-zinc-200 text-xs font-bold border border-zinc-800",
                                                "{format_file_size(res.file_size)}"
                                            }
                                            span { class: "text-xs text-zinc-400",
                                                "{res.duration:.2}s"
                                            }
                                        }
                                    }

                                    div { class: "flex flex-col items-center justify-center p-4 overflow-hidden max-h-64",
                                        img {
                                            src: "{res.preview_url}",
                                            alt: "Animated Preview",
                                            id: "hc-gif-preview",
                                            class: "max-h-56 max-w-full object-contain rounded-lg shadow-md",
                                            // Bring the finished picture into view.
                                            onload: move |_| {
                                                let _ = dioxus::document::eval(
                                                    "document.getElementById('hc-gif-preview')?.scrollIntoView({ block: 'end', behavior: 'smooth' });",
                                                );
                                            },
                                        }
                                    }

                                    if let Some(ref saved) = *saved_path.read() {
                                        div { class: "mx-4 mb-4 p-3 bg-[#101115] border border-zinc-800 rounded-md flex items-center justify-between text-xs",
                                            span { class: "text-emerald-300 truncate max-w-md",
                                                "Saved to: {saved}"
                                            }
                                            button {
                                                r#type: "button",
                                                onclick: {
                                                    let p = saved.clone();
                                                    move |_| handle_reveal_in_folder(p.clone())
                                                },
                                                class: "text-emerald-400 hover:text-white underline ml-2 shrink-0 cursor-pointer font-semibold",
                                                "Open Folder"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "px-6 py-4 border-t border-zinc-800 bg-[#141519] flex items-center justify-between shrink-0",
                    div {
                        if *is_generating.read() {
                            button {
                                r#type: "button",
                                onclick: handle_cancel,
                                class: "px-4 py-2 bg-zinc-800 border border-zinc-600 hover:bg-zinc-700 text-red-300 rounded-lg font-medium transition-colors text-xs flex items-center gap-1.5 cursor-pointer",
                                "Cancel Rendering"
                            }
                        } else if result.read().is_some() {
                            button {
                                r#type: "button",
                                onclick: handle_generate,
                                class: "px-3.5 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-lg text-sm font-semibold transition-colors flex items-center gap-1.5 cursor-pointer border border-zinc-700",
                                "Re-generate"
                            }
                        } else {
                            span { class: "text-sm text-zinc-400",
                                {if video_path.is_empty() {
                                    "No video file loaded".to_string()
                                } else if !has_active_clip {
                                    "No active clip selected".to_string()
                                } else {
                                    format!("Ready to export {}", format.read().to_uppercase())
                                }}
                            }
                        }
                    }

                    div { class: "flex items-center gap-2.5",
                        button {
                            r#type: "button",
                            onclick: move |_| on_close.call(()),
                            disabled: *is_generating.read(),
                            class: "px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-md font-semibold text-sm transition-colors disabled:opacity-50 cursor-pointer border border-zinc-700",
                            if result.read().is_some() { "Done" } else { "Close" }
                        }

                        if result.read().is_some() {
                            div { class: "flex items-center gap-2",
                                if default_export_dir.as_ref().map(|d| !d.is_empty()).unwrap_or(false) {
                                    button {
                                        r#type: "button",
                                        disabled: *is_saving.read(),
                                        onclick: handle_save_to_export_folder,
                                        class: "px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md font-semibold text-sm transition-colors flex items-center gap-1.5 border border-zinc-700 cursor-pointer",
                                        "Save to Output Folder"
                                    }
                                }

                                button {
                                    r#type: "button",
                                    disabled: *is_saving.read(),
                                    onclick: handle_save_as,
                                    class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black disabled:opacity-50 rounded-md font-bold text-sm shadow-xs transition-colors flex items-center gap-2 cursor-pointer",
                                    "Save As..."
                                }
                            }
                        } else {
                            button {
                                r#type: "button",
                                disabled: *is_generating.read() || video_path.is_empty() || !has_active_clip,
                                onclick: handle_generate,
                                class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black disabled:bg-zinc-800 disabled:text-zinc-600 disabled:border-zinc-700 disabled:opacity-40 disabled:cursor-not-allowed rounded-md font-bold text-sm transition-colors flex items-center gap-2 shadow-xs whitespace-nowrap cursor-pointer",
                                if *is_generating.read() {
                                    svg { class: "w-4 h-4 animate-spin text-black", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                        path { d: "M21 12a9 9 0 1 1-6.219-8.56" }
                                    }
                                    "Rendering {format.read().to_uppercase()}..."
                                } else {
                                    "Generate {format.read().to_uppercase()}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn VideoRotateModal(
    video_path: String,
    video_duration: f64,
    current_time: f64,
    #[props(default = 0)]
    existing_rotation: i32,
    #[props(default = 0)]
    current_rotate_deg: i32,
    #[props(default = "none".to_string())]
    current_flip: String,
    on_apply: EventHandler<(i32, String)>,
    on_close: EventHandler<()>,
) -> Element {
    let mut degrees = use_signal(|| current_rotate_deg);
    let mut flip = use_signal(|| current_flip.clone());

    let mut preview_image = use_signal(|| None::<String>);
    let mut is_loading_preview = use_signal(|| false);
    let mut captured_at_time = use_signal(|| current_time);

    let v_path_for_init = video_path.clone();
    use_effect(move || {
        if !v_path_for_init.is_empty() {
            let v = v_path_for_init.clone();
            is_loading_preview.set(true);
            spawn(async move {
                let res = tokio::task::spawn_blocking(move || {
                    crate::media::cutter::get_frame_at_time(&v, current_time)
                })
                .await;
                if let Ok(Some(data_url)) = res {
                    preview_image.set(Some(data_url));
                    captured_at_time.set(current_time);
                }
                is_loading_preview.set(false);
            });
        }
    });

    let handle_step_rotate_cw = move |_| {
        let cur = *degrees.read();
        let next = match cur {
            0 => 90,
            90 => 180,
            180 => 270,
            270 => 0,
            _ => 90,
        };
        degrees.set(next);
    };

    let handle_step_rotate_ccw = move |_| {
        let cur = *degrees.read();
        let prev = match cur {
            0 => 270,
            90 => 0,
            180 => 90,
            270 => 180,
            _ => 270,
        };
        degrees.set(prev);
    };

    let handle_reset = move |_| {
        degrees.set(0);
        flip.set("none".to_string());
    };

    let handle_apply = move |_| {
        on_apply.call((*degrees.read(), flip.read().clone()));
        on_close.call(());
    };

    let cur_deg = *degrees.read();
    let cur_flip = flip.read().clone();
    let has_orientation = cur_deg != 0 || cur_flip != "none";

    let mut transform_parts = Vec::new();
    if cur_flip == "horizontal" {
        transform_parts.push("scaleX(-1)".to_string());
    } else if cur_flip == "vertical" {
        transform_parts.push("scaleY(-1)".to_string());
    }
    if cur_deg != 0 {
        transform_parts.push(format!("rotate({}deg)", cur_deg));
    }
    let preview_transform = if !transform_parts.is_empty() {
        format!("transform: {};", transform_parts.join(" "))
    } else {
        String::new()
    };

    let orientation_text = format!(
        "{}{}",
        if cur_deg == 0 {
            "Original orientation".to_string()
        } else {
            format!("{}° rotation", cur_deg)
        },
        if cur_flip != "none" {
            format!(", {} flip", cur_flip)
        } else {
            String::new()
        }
    );

    let on_refresh_frame = {
        let v_path = video_path.clone();
        move |_| {
            if !v_path.is_empty() {
                let v = v_path.clone();
                is_loading_preview.set(true);
                spawn(async move {
                    let res = tokio::task::spawn_blocking(move || {
                        crate::media::cutter::get_frame_at_time(&v, current_time)
                    })
                    .await;
                    if let Ok(Some(data_url)) = res {
                        preview_image.set(Some(data_url));
                        captured_at_time.set(current_time);
                    }
                    is_loading_preview.set(false);
                });
            }
        }
    };

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 select-none",
            onclick: move |_| on_close.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-700/80 rounded-xl shadow-2xl w-full max-w-4xl overflow-hidden flex flex-col max-h-[90vh]",
                onclick: move |e| e.stop_propagation(),

                div { class: "flex items-center justify-between px-6 py-4 border-b border-zinc-800 shrink-0",
                    div {
                        h2 { class: "text-base font-semibold text-zinc-100", "Rotate & Flip Video" }
                        p { class: "text-xs text-zinc-400 mt-0.5", "Apply orientation to player and export settings" }
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| on_close.call(()),
                        class: "p-2 text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-lg transition-colors cursor-pointer",
                        title: "Close",
                        svg { class: "w-5 h-5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "grid grid-cols-1 lg:grid-cols-[1.1fr_0.9fr] overflow-y-auto flex-1 min-h-0",
                    section { class: "p-6 border-b lg:border-b-0 lg:border-r border-zinc-800 bg-[#15161a] flex flex-col min-h-[380px]",
                        div { class: "flex items-center justify-between mb-4",
                            div {
                                p { class: "text-xs font-semibold text-zinc-400", "Live Frame Preview" }
                                p { class: "mt-1 text-sm text-zinc-300 tabular-nums",
                                    "Frame at {crate::time_utils::format_timecode(*captured_at_time.read(), false)}"
                                }
                            }
                            button {
                                r#type: "button",
                                onclick: on_refresh_frame,
                                disabled: *is_loading_preview.read(),
                                class: "p-2 text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-lg transition disabled:opacity-40 cursor-pointer",
                                title: "Refresh frame from current playhead",
                                svg {
                                    class: if *is_loading_preview.read() { "w-4 h-4 animate-spin text-teal-300" } else { "w-4 h-4" },
                                    view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                    path { d: "M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8" }
                                    path { d: "M21 3v5h-5" }
                                    path { d: "M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16" }
                                    path { d: "M8 16H3v5" }
                                }
                            }
                        }

                        div { class: "relative flex-1 min-h-[260px] bg-[#0d0e10] border border-zinc-800/80 rounded-lg flex items-center justify-center overflow-hidden p-4",
                            if *is_loading_preview.read() {
                                div { class: "flex items-center gap-2 text-sm text-zinc-400",
                                    svg { class: "w-4 h-4 animate-spin text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                        path { d: "M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8" }
                                        path { d: "M21 3v5h-5" }
                                        path { d: "M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16" }
                                        path { d: "M8 16H3v5" }
                                    }
                                    span { "Loading frame..." }
                                }
                            } else if let Some(ref img_src) = *preview_image.read() {
                                img {
                                    src: "{img_src}",
                                    alt: "Orientation preview",
                                    class: "max-w-full max-h-[280px] object-contain shadow-2xl transition-transform duration-200 ease-out select-none",
                                    style: "{preview_transform}",
                                }
                            } else {
                                div { class: "text-center text-zinc-500",
                                    svg { class: "w-7 h-7 mx-auto mb-2 text-zinc-600", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                        rect { width: "18", height: "18", x: "3", y: "3", rx: "2" }
                                        path { d: "M7 3v18" }
                                        path { d: "M3 7.5h4" }
                                        path { d: "M3 12h18" }
                                        path { d: "M3 16.5h4" }
                                        path { d: "M17 3v18" }
                                        path { d: "M17 7.5h4" }
                                        path { d: "M17 16.5h4" }
                                    }
                                    span { class: "text-sm", "Preview unavailable" }
                                }
                            }
                        }

                        div { class: "mt-4 flex items-center justify-between text-sm text-zinc-300",
                            span { class: "font-semibold text-zinc-200", "{orientation_text}" }
                            if existing_rotation != 0 {
                                span { class: "text-xs text-zinc-400", "Source metadata: {existing_rotation}°" }
                            }
                        }
                    }

                    section { class: "p-6 space-y-6 flex flex-col justify-between",
                        div {
                            div { class: "flex items-baseline justify-between mb-3",
                                label { class: "text-base font-semibold text-zinc-100 flex items-center gap-2",
                                    svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                        path { d: "M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8" }
                                        polyline { points: "21 3 21 8 16 8" }
                                    }
                                    "Rotation Angle"
                                }
                                div { class: "flex items-center gap-1.5",
                                    button {
                                        r#type: "button",
                                        onclick: handle_step_rotate_ccw,
                                        class: "px-2.5 py-1 bg-zinc-800/80 hover:bg-zinc-700 text-zinc-300 hover:text-white rounded-md text-xs font-medium flex items-center gap-1 transition cursor-pointer",
                                        title: "Rotate -90° (Counter-clockwise)",
                                        "-90°"
                                    }
                                    button {
                                        r#type: "button",
                                        onclick: handle_step_rotate_cw,
                                        class: "px-2.5 py-1 bg-zinc-800/80 hover:bg-zinc-700 text-zinc-300 hover:text-white rounded-md text-xs font-medium flex items-center gap-1 transition cursor-pointer",
                                        title: "Rotate +90° (Clockwise)",
                                        "+90°"
                                    }
                                }
                            }

                            div { class: "grid grid-cols-4 border border-zinc-800 rounded-lg overflow-hidden",
                                button {
                                    r#type: "button",
                                    onclick: move |_| degrees.set(0),
                                    class: format!("min-h-[76px] border-r border-zinc-800 flex flex-col items-center justify-center gap-1.5 transition cursor-pointer {}",
                                        if cur_deg == 0 { "bg-zinc-800 text-zinc-100 font-bold" } else { "text-zinc-400 hover:bg-zinc-800/70 hover:text-zinc-200" }
                                    ),
                                    span { class: "text-xs font-semibold", "Original" }
                                }
                                button {
                                    r#type: "button",
                                    onclick: move |_| degrees.set(90),
                                    class: format!("min-h-[76px] border-r border-zinc-800 flex flex-col items-center justify-center gap-1.5 transition cursor-pointer {}",
                                        if cur_deg == 90 { "bg-zinc-800 text-zinc-100 font-bold" } else { "text-zinc-400 hover:bg-zinc-800/70 hover:text-zinc-200" }
                                    ),
                                    span { class: "text-xs font-semibold", "90° CW" }
                                }
                                button {
                                    r#type: "button",
                                    onclick: move |_| degrees.set(180),
                                    class: format!("min-h-[76px] border-r border-zinc-800 flex flex-col items-center justify-center gap-1.5 transition cursor-pointer {}",
                                        if cur_deg == 180 { "bg-zinc-800 text-zinc-100 font-bold" } else { "text-zinc-400 hover:bg-zinc-800/70 hover:text-zinc-200" }
                                    ),
                                    span { class: "text-xs font-semibold", "180°" }
                                }
                                button {
                                    r#type: "button",
                                    onclick: move |_| degrees.set(270),
                                    class: format!("min-h-[76px] flex flex-col items-center justify-center gap-1.5 transition cursor-pointer {}",
                                        if cur_deg == 270 { "bg-zinc-800 text-zinc-100 font-bold" } else { "text-zinc-400 hover:bg-zinc-800/70 hover:text-zinc-200" }
                                    ),
                                    span { class: "text-xs font-semibold", "270° CW" }
                                }
                            }
                        }

                        div {
                            div { class: "flex items-baseline justify-between mb-3",
                                label { class: "text-base font-semibold text-zinc-100 flex items-center gap-2",
                                    svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                        path { d: "M8 3H5a2 2 0 0 0-2 2v14c0 1.1.9 2 2 2h3" }
                                        path { d: "M16 3h3a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2h-3" }
                                        path { d: "M12 20v2" }
                                        path { d: "M12 14v2" }
                                        path { d: "M12 8v2" }
                                        path { d: "M12 2v2" }
                                    }
                                    "Mirror / Flip"
                                }
                                span { class: "text-xs text-zinc-400", "Optional" }
                            }
                            div { class: "grid grid-cols-3 gap-2.5",
                                button {
                                    r#type: "button",
                                    onclick: move |_| flip.set("none".to_string()),
                                    class: format!("h-11 rounded-lg border flex items-center justify-center gap-2 text-sm font-semibold transition cursor-pointer {}",
                                        if cur_flip == "none" { "border-zinc-600 bg-zinc-800 text-zinc-100" } else { "border-zinc-800 text-zinc-400 hover:border-zinc-700 hover:text-zinc-200 bg-[#101115]" }
                                    ),
                                    "Off"
                                }
                                button {
                                    r#type: "button",
                                    onclick: move |_| flip.set("horizontal".to_string()),
                                    class: format!("h-11 rounded-lg border flex items-center justify-center gap-2 text-sm font-semibold transition cursor-pointer {}",
                                        if cur_flip == "horizontal" { "border-zinc-600 bg-zinc-800 text-zinc-100" } else { "border-zinc-800 text-zinc-400 hover:border-zinc-700 hover:text-zinc-200 bg-[#101115]" }
                                    ),
                                    "Horizontal"
                                }
                                button {
                                    r#type: "button",
                                    onclick: move |_| flip.set("vertical".to_string()),
                                    class: format!("h-11 rounded-lg border flex items-center justify-center gap-2 text-sm font-semibold transition cursor-pointer {}",
                                        if cur_flip == "vertical" { "border-zinc-600 bg-zinc-800 text-zinc-100" } else { "border-zinc-800 text-zinc-400 hover:border-zinc-700 hover:text-zinc-200 bg-[#101115]" }
                                    ),
                                    "Vertical"
                                }
                            }
                        }

                        div { class: "p-4 bg-[#101115] border border-zinc-800 rounded-lg flex items-start gap-3 text-sm text-zinc-200 leading-relaxed",
                            svg { class: "w-4 h-4 text-teal-400 shrink-0 mt-0.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                circle { cx: "12", cy: "12", r: "10" }
                                path { d: "M12 16v-4" }
                                path { d: "M12 8h.01" }
                            }
                            div {
                                "Orientation applies directly to the video player. You can trim, cut, and edit further, then export everything together in the Export panel."
                            }
                        }
                    }
                }

                div { class: "px-6 py-4 border-t border-zinc-800 bg-[#141519] flex items-center justify-between shrink-0",
                    div {
                        if has_orientation {
                            button {
                                r#type: "button",
                                onclick: handle_reset,
                                class: "px-3.5 py-2 text-sm text-zinc-400 hover:text-zinc-200 rounded-md transition flex items-center gap-1.5 cursor-pointer",
                                span { "Reset to Original" }
                            }
                        }
                    }

                    div { class: "flex items-center gap-3",
                        button {
                            r#type: "button",
                            onclick: move |_| on_close.call(()),
                            class: "px-4 py-2 text-sm font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer",
                            "Cancel"
                        }
                        button {
                            r#type: "button",
                            onclick: handle_apply,
                            class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md text-sm font-bold transition active:scale-95 flex items-center gap-2 whitespace-nowrap cursor-pointer shadow-xs",
                            span { "Apply" }
                        }
                    }
                }
            }
        }
    }
}

/// Why a remux failed, for the user: what happened and what to do about it. `output` is what FFmpeg
/// printed, only for errors HybridCut can't explain itself. Command History always has it.
#[derive(Clone, Debug, Default, PartialEq)]
struct RemuxError {
    title: String,
    output: String,
    advice: Option<String>,
}

impl From<String> for RemuxError {
    fn from(title: String) -> Self {
        RemuxError { title, ..Default::default() }
    }
}

/// FFmpeg writes video and sound that TS can't hold as "private data" and reports success, but no
/// player can use that file.
fn is_unusable_ts(output: &str) -> bool {
    output.contains("is muxed as a private data stream")
}

/// The codec that does not fit, from FFmpeg's message, and whether it is the video.
fn codec_that_does_not_fit(output: &str) -> Option<(String, bool)> {
    for line in output.lines() {
        if let Some((_, rest)) = line.split_once("Could not find tag for codec ") {
            let codec = rest.split_whitespace().next()?;
            return Some((codec.to_string(), rest.contains("in stream #0")));
        }
        if is_unusable_ts(line) {
            let codec = line.split_once("codec ")?.1.split(',').next()?.trim();
            return Some((codec.to_string(), line.contains("Stream 0,")));
        }
    }
    None
}

fn codec_label(codec: &str) -> String {
    match codec {
        "prores" => "ProRes".to_string(),
        "dnxhd" => "DNxHD".to_string(),
        "mjpeg" => "Motion JPEG".to_string(),
        "cfhd" => "CineForm".to_string(),
        "rawvideo" => "Uncompressed".to_string(),
        "truehd" => "TrueHD".to_string(),
        "vorbis" | "theora" | "opus" => codec[..1].to_uppercase() + &codec[1..],
        c if c.starts_with("pcm_") => "PCM".to_string(),
        c if c.starts_with("wma") => "WMA".to_string(),
        c => c.to_uppercase(),
    }
}

/// `works`: the containers this file does fit in.
fn explain_remux_error(output: &str, fmt: &str, works: &[&str]) -> RemuxError {
    let container = fmt.to_uppercase();
    let codec = codec_that_does_not_fit(output);
    let picture_subs = output.contains("text to text or bitmap to bitmap");
    let title = match &codec {
        Some((codec, video)) => format!(
            "{} {} can't go into {} without re-encoding",
            codec_label(codec),
            if *video { "video" } else { "sound" },
            container
        ),
        None if picture_subs => format!("The subtitles are pictures (DVD or Blu-ray), and {} can't hold those", container),
        None => format!("FFmpeg couldn't save this video as {}", container),
    };
    let choose = match works {
        [] => None,
        _ => Some(format!(
            "Choose {} as the container.",
            works.iter().map(|w| format!(".{}", w)).collect::<Vec<_>>().join(" or ")
        )),
    };
    let export = codec.as_ref().map(|(_, video)| {
        if *video {
            format!("{} the video in the Export window with Full re-encode.", if choose.is_some() { format!("If you need {}, export", container) } else { "Export".to_string() })
        } else {
            format!("{} the video in the Export window with Lossless: only the sound is converted.", if choose.is_some() { format!("If you need {}, export", container) } else { "Export".to_string() })
        }
    });
    let advice: Vec<String> = choose.into_iter().chain(export).collect();
    RemuxError {
        title,
        output: if codec.is_some() || picture_subs { String::new() } else { output.to_string() },
        advice: if advice.is_empty() { None } else { Some(advice.join(" ")) },
    }
}

/// The clear message for a failed export, when HybridCut knows the reason.
pub fn explain_export_error(output: &str, container: &str) -> Option<String> {
    let (codec, video) = codec_that_does_not_fit(output)?;
    let what = if video { "video" } else { "sound" };
    let instead = if container.eq_ignore_ascii_case("mkv") { "another format" } else { "MKV" };
    Some(format!(
        "{} {} can't go into {} without re-encoding. Choose {} as the format, or export with Full re-encode.",
        codec_label(&codec),
        what,
        container.to_uppercase(),
        instead
    ))
}

/// Remux & Merge, without re-encoding. One file: re-saved into the chosen container
/// ("name_remux.ext"). Several files: joined ("name_merged.ext"); they must match (codec, size,
/// frame rate, tracks). Each file is first re-saved into the same container with the same time units (files can count
/// time differently, and the concat step copies timestamps without converting them, which stretched
/// audio), then the parts are joined with every track kept. Returns the output path.
/// `on_progress` gets percent.
fn remux_merge_files(files: &[String], fmt: &str, on_progress: &dyn Fn(f64)) -> Result<String, RemuxError> {
    let first = files.first().ok_or_else(|| "No files to merge.".to_string())?;
    if files.len() > 1 {
        match crate::media::cutter::check_append(first, &files[1..]) {
            Ok(None) => {}
            Ok(Some(why)) => {
                return Err(format!("These files can't be joined without re-encoding: {}. Use Append Video with re-encode instead.", why).into());
            }
            Err(e) => return Err(e.into()),
        }
    }
    let ffmpeg = crate::media::cutter::get_ffmpeg_path();
    let lengths: Vec<f64> = files
        .iter()
        .map(|f| crate::media::probe::probe_video(f).map(|p| p.duration).unwrap_or(0.0))
        .collect();
    let length: f64 = lengths.iter().sum();
    // Joining reads everything twice: once to prepare the parts, once to join them.
    let work = if files.len() > 1 { length * 2.0 } else { length };
    // `done`: seconds of video finished by the commands before this one.
    let run = |title: &str, args: &[String], out: Option<String>, done: f64| -> Result<(), String> {
        let mut args = args.to_vec();
        if let Some(o) = out.as_deref() {
            crate::media::cutter::prepare_output_args(&mut args, o);
        }
        let args = &args[..];
        let id = crate::media::command_log::start_command(title, &ffmpeg.to_string_lossy(), args, out);
        let mut cmd = std::process::Command::new(&ffmpeg);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd.args(["-nostdin", "-progress", "pipe:1"]).args(args);
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let result = cmd.spawn().and_then(|mut child| {
            // Read both at once: FFmpeg stops when one of them is full.
            let errors = child.stderr.take().map(|mut e| {
                std::thread::spawn(move || {
                    let mut text = Vec::new();
                    let _ = std::io::Read::read_to_end(&mut e, &mut text);
                    text
                })
            });
            if let Some(stdout) = child.stdout.take() {
                for line in std::io::BufRead::lines(std::io::BufReader::new(stdout)).map_while(Result::ok) {
                    if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) {
                        if work > 0.0 {
                            on_progress(((done + us / 1_000_000.0) / work * 100.0).clamp(0.0, 99.0));
                        }
                    }
                }
            }
            let status = child.wait()?;
            Ok((status, errors.and_then(|t| t.join().ok()).unwrap_or_default()))
        });
        match result {
            Ok((status, errors)) => {
                let err = String::from_utf8_lossy(&errors).trim().to_string();
                if status.success() && !is_unusable_ts(&err) {
                    crate::media::command_log::complete_command(&id, None);
                    return Ok(());
                }
                let err = if err.is_empty() { "FFmpeg failed".to_string() } else { err };
                crate::media::command_log::fail_command(&id, &err, None);
                Err(err)
            }
            Err(e) => {
                crate::media::command_log::fail_command(&id, &e.to_string(), None);
                Err(format!("Could not start FFmpeg: {}", e))
            }
        }
    };

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let tmp = std::env::temp_dir();
    let part_ext = match fmt {
        "mkv" => "mkv",
        "ts" => "ts",
        "mov" => "mov",
        _ => "mp4",
    };
    // Re-saves one file into a container with every track kept. TS problems are only a warning.
    let remux_args_for = |f: &str, out: &str, part_ext: &str| -> Vec<String> {
        let mut args: Vec<String> = vec![
            "-y".into(), "-hide_banner".into(), "-loglevel".into(), if part_ext == "ts" { "warning" } else { "error" }.into(),
            "-i".into(), f.to_string(),
            "-map".into(), "0:V".into(),
            "-map".into(), "0:a?".into(),
        ];
        match part_ext {
            // MP4/MOV only hold text subtitles as mov_text; TS holds none of the usual ones.
            "mp4" | "mov" => args.extend(["-map".into(), "0:s?".into(), "-c".into(), "copy".into(), "-c:s".into(), "mov_text".into(),
                "-video_track_timescale".into(), "90000".into()]),
            "ts" => args.extend(["-c".into(), "copy".into()]),
            _ => args.extend(["-map".into(), "0:s?".into(), "-map".into(), "0:t?".into(), "-c".into(), "copy".into()]),
        }
        args.push(out.to_string());
        args
    };
    let remux_args = |f: &str, out: &str| remux_args_for(f, out, part_ext);
    // After an error: try half a second in the other containers, so only one that works is suggested.
    let explain = |f: &str, output: String| -> RemuxError {
        let works: Vec<&str> = ["mp4", "mov", "mkv"]
            .into_iter()
            .filter(|ext| *ext != fmt)
            .filter(|ext| {
                let test = tmp.join(format!("hybridcut_try_{}_{}.{}", std::process::id(), stamp, ext));
                let test_str = test.to_string_lossy().to_string();
                let mut args = remux_args_for(f, &test_str, ext);
                args.splice(args.len() - 1.., ["-t".to_string(), "0.5".to_string(), test_str]);
                let mut cmd = std::process::Command::new(&ffmpeg);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000);
                }
                let ok = cmd.args(&args).output().map(|o| o.status.success()).unwrap_or(false);
                let _ = std::fs::remove_file(&test);
                ok
            })
            .collect();
        explain_remux_error(&output, fmt, &works)
    };

    let first_p = Path::new(first);
    let dir = first_p.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| ".".to_string());
    let stem = first_p.file_stem().and_then(|s| s.to_str()).unwrap_or("video").to_string();

    // One file: a plain remux, nothing to join.
    if files.len() == 1 {
        let out = crate::media::cutter::free_output_path(&dir, &format!("{}_remux", stem), fmt);
        let out_str = out.to_string_lossy().to_string();
        let args = remux_args(first, &out_str);
        return match run("Remux", &args, Some(out_str.clone()), 0.0) {
            Ok(()) => Ok(out_str),
            Err(e) => {
                // FFmpeg leaves an empty or unusable file behind.
                let _ = std::fs::remove_file(&out);
                Err(explain(first, e))
            }
        };
    }

    let mut parts: Vec<std::path::PathBuf> = Vec::new();
    let cleanup = |parts: &[std::path::PathBuf], list: Option<&std::path::Path>| {
        for p in parts {
            let _ = std::fs::remove_file(p);
        }
        if let Some(l) = list {
            let _ = std::fs::remove_file(l);
        }
    };
    for (i, f) in files.iter().enumerate() {
        let part = tmp.join(format!("hybridcut_merge_{}_{}_{}.{}", std::process::id(), stamp, i, part_ext));
        let args = remux_args(f, &part.to_string_lossy());
        parts.push(part.clone());
        if let Err(e) = run("Remux & Merge (Prepare Part)", &args, None, lengths[..i].iter().sum()) {
            cleanup(&parts, None);
            let mut error = explain(f, e);
            error.title = format!("{}: {}", std::path::Path::new(f).file_name().and_then(|n| n.to_str()).unwrap_or(f), error.title);
            return Err(error);
        }
    }

    let list = tmp.join(format!("hybridcut_merge_{}_{}.txt", std::process::id(), stamp));
    let mut content = String::new();
    for p in &parts {
        let clean = p.to_string_lossy().replace('\\', "/").replace('\'', "'\\''");
        content.push_str(&format!("file '{}'\n", clean));
    }
    if let Err(e) = std::fs::write(&list, content) {
        cleanup(&parts, None);
        return Err(e.to_string().into());
    }

    let out = crate::media::cutter::free_output_path(&dir, &format!("{}_merged", stem), fmt);
    let out_str = out.to_string_lossy().to_string();
    let args: Vec<String> = vec![
        "-y".into(), "-hide_banner".into(), "-loglevel".into(), "error".into(),
        "-f".into(), "concat".into(), "-safe".into(), "0".into(),
        "-i".into(), list.to_string_lossy().to_string(),
        "-map".into(), "0".into(),
        "-c".into(), "copy".into(),
        out_str.clone(),
    ];
    let res = run(&format!("Remux & Merge ({} files)", files.len()), &args, Some(out_str.clone()), length);
    cleanup(&parts, Some(&list));
    match res {
        Ok(()) => Ok(out_str),
        Err(e) => {
            let _ = std::fs::remove_file(&out);
            Err(explain_remux_error(&e, fmt, &[]))
        }
    }
}

/// Remuxes every file on its own; one that fails does not stop the others. Returns the saved files
/// and the errors. `on_progress` gets percent of the whole job and which file it is on (from 1).
fn remux_each_file(files: &[String], fmt: &str, on_progress: &dyn Fn(f64, usize)) -> (Vec<String>, Vec<RemuxError>) {
    // A file whose length is unknown still counts a little, so the bar can't divide by zero.
    let lengths: Vec<f64> = files
        .iter()
        .map(|f| crate::media::probe::probe_video(f).map(|p| p.duration).unwrap_or(0.0).max(1.0))
        .collect();
    let total: f64 = lengths.iter().sum();
    let mut saved = Vec::new();
    let mut errors = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let done: f64 = lengths[..i].iter().sum();
        on_progress(done / total * 100.0, i + 1);
        match remux_merge_files(std::slice::from_ref(f), fmt, &|p| on_progress((done + lengths[i] * p / 100.0) / total * 100.0, i + 1)) {
            Ok(out) => saved.push(out),
            Err(mut e) => {
                e.title = format!("{}: {}", Path::new(f).file_name().and_then(|n| n.to_str()).unwrap_or(f), e.title);
                errors.push(e);
            }
        }
    }
    (saved, errors)
}

#[component]
pub fn RemuxMergeModal(
    video_path: String,
    on_close: EventHandler<()>,
) -> Element {
    let mut files = use_signal(|| {
        if !video_path.is_empty() {
            vec![video_path.clone()]
        } else {
            Vec::new()
        }
    });
    let mut out_format = use_signal(|| "mp4".to_string());
    // Only asked with 2 or more videos: one video can only be remuxed.
    let mut merge = use_signal(|| false);
    let mut is_working = use_signal(|| false);
    let mut work_label = use_signal(|| "Remuxing".to_string());
    let mut saved_paths = use_signal(Vec::<String>::new);
    let mut success_label = use_signal(String::new);
    let mut progress = use_signal(|| 0.0f64);
    let mut errors = use_signal(Vec::<RemuxError>::new);

    let add_files = move |_| {
        spawn(async move {
            if let Some(picked) = rfd::AsyncFileDialog::new()
                .add_filter("Videos", &["mp4", "mkv", "mov", "ts", "webm", "avi"])
                .pick_files()
                .await
            {
                let mut list = files.read().clone();
                for p in picked {
                    list.push(p.path().to_string_lossy().to_string());
                }
                files.set(list);
            }
        });
    };

    // With several videos the progress and the result can be below the edge of the window.
    let show_result = || {
        let _ = dioxus::document::eval(
            "setTimeout(() => document.getElementById('hc-remux-result')?.scrollIntoView({ block: 'nearest', behavior: 'smooth' }), 100);",
        );
    };

    let start = move |_| {
        let file_list = files.read().clone();
        let fmt = out_format.read().clone();
        if file_list.is_empty() {
            return;
        }
        let count = file_list.len();
        let join = count > 1 && *merge.read();

        is_working.set(true);
        work_label.set(if join { "Merging" } else { "Remuxing" }.to_string());
        progress.set(0.0);
        saved_paths.set(Vec::new());
        errors.set(Vec::new());
        show_result();

        spawn(async move {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(f64, usize)>();
            let job = tokio::task::spawn_blocking(move || {
                let send = |p: f64, file: usize| {
                    let _ = tx.send((p, file));
                };
                if count > 1 && !join {
                    return remux_each_file(&file_list, &fmt, &send);
                }
                match remux_merge_files(&file_list, &fmt, &|p| send(p, 1)) {
                    Ok(out) => (vec![out], Vec::new()),
                    Err(e) => (Vec::new(), vec![e]),
                }
            });
            // Ends when the job is done and drops its sender.
            while let Some((p, file)) = rx.recv().await {
                progress.set(p);
                if count > 1 && !join {
                    work_label.set(format!("Remuxing {} of {}", file, count));
                }
            }
            let (saved, failed) = job.await.unwrap_or_else(|e| (Vec::new(), vec![e.to_string().into()]));
            success_label.set(match saved.len() {
                1 if join => "Merged into".to_string(),
                n if n == count => if n == 1 { "Saved as".to_string() } else { format!("Saved {} videos", n) },
                n => format!("Saved {} of {} videos", n, count),
            });
            saved_paths.set(saved);
            errors.set(failed);
            is_working.set(false);
            show_result();
        });
    };
    let single = files.read().len() <= 1;
    let joining = !single && *merge.read();
    let progress_label = if *progress.read() >= 99.0 { "Finishing".to_string() } else { work_label.read().clone() };
    rsx! {
        ToolModalShell {
            title: "Remux & Merge".to_string(),
            subtitle: "Change a video's container, or join several videos, without re-encoding".to_string(),
            on_close: on_close,
            body: rsx! {
                div { class: "space-y-2",
                    div { class: "flex items-center justify-between",
                        label { class: "text-sm font-semibold text-zinc-100", if single { "Video" } else { "Videos ({files.read().len()})" } }
                        button {
                            r#type: "button",
                            onclick: add_files,
                            class: "px-2.5 py-1 bg-zinc-800 hover:bg-zinc-700 text-teal-300 rounded-md text-xs font-semibold border border-zinc-700 cursor-pointer",
                            "+ Add Files"
                        }
                    }
                    div { class: "max-h-48 overflow-y-auto divide-y divide-zinc-800/80 border border-zinc-800 rounded-lg px-3 bg-[#101115]",
                        for (idx, f) in files.read().iter().enumerate() {
                            div { key: "{idx}", class: "flex items-center justify-between gap-2 py-2.5 text-sm text-zinc-200",
                                span { class: "truncate min-w-0 flex-1", title: "{f}",
                                    if !single { "{idx + 1}. " }
                                    {Path::new(f).file_name().and_then(|n| n.to_str()).unwrap_or(f).to_string()}
                                }
                                button {
                                    r#type: "button",
                                    title: "Remove",
                                    onclick: move |_| {
                                        let mut l = files.read().clone();
                                        if idx < l.len() {
                                            l.remove(idx);
                                            files.set(l);
                                        }
                                    },
                                    class: "text-zinc-500 hover:text-rose-300 p-1 cursor-pointer shrink-0",
                                    "\u{2715}"
                                }
                            }
                        }
                        if files.read().is_empty() {
                            p { class: "py-2.5 text-sm text-zinc-500", "No video added" }
                        }
                    }
                }

                div { class: "space-y-2",
                    label { class: "text-sm font-semibold text-zinc-100", "Container" }
                    div { class: "grid grid-cols-4 gap-2",
                        for fmt in ["mp4", "mkv", "mov", "ts"] {
                            button {
                                r#type: "button",
                                onclick: move |_| out_format.set(fmt.to_string()),
                                class: if *out_format.read() == fmt {
                                    "px-2.5 py-2 rounded-md border border-zinc-600 bg-zinc-800 text-zinc-100 text-sm font-semibold cursor-pointer"
                                } else {
                                    "px-2.5 py-2 rounded-md border border-zinc-800 text-zinc-400 bg-[#101115] text-sm cursor-pointer"
                                },
                                ".{fmt}"
                            }
                        }
                    }
                }

                if !single {
                    div { class: "space-y-2",
                        label { class: "text-sm font-semibold text-zinc-100", "Mode" }
                        div { class: "grid grid-cols-2 gap-2",
                            for (join, name) in [(false, "Remux each video"), (true, "Merge into one video")] {
                                button {
                                    r#type: "button",
                                    onclick: move |_| {
                                        merge.set(join);
                                        errors.set(Vec::new());
                                    },
                                    class: if *merge.read() == join {
                                        "px-2.5 py-2 rounded-md border border-zinc-600 bg-zinc-800 text-zinc-100 text-sm font-semibold cursor-pointer"
                                    } else {
                                        "px-2.5 py-2 rounded-md border border-zinc-800 text-zinc-400 bg-[#101115] text-sm cursor-pointer"
                                    },
                                    "{name}"
                                }
                            }
                        }
                    }
                }

                // Same height for the hint, the progress and the result, so the window does not jump.
                div { id: "hc-remux-result", class: "space-y-2", style: "min-height: 80px;",
                    if *is_working.read() {
                        ToolProgressBar {
                            progress: *progress.read(),
                            label: "{progress_label}",
                            detail: None,
                        }
                    } else if !saved_paths.read().is_empty() || !errors.read().is_empty() {
                        if let Some(saved) = saved_paths.read().first().cloned() {
                            div { class: "flex items-center justify-between gap-3 p-4 bg-[#101115] border border-zinc-800 rounded-lg",
                                div { class: "min-w-0",
                                    p { class: "text-xs font-semibold text-emerald-400", "{success_label}" }
                                    p { class: "text-sm text-zinc-200 truncate mt-0.5", title: saved_paths.read().join("\n"),
                                        {saved_paths.read().iter().map(|s| Path::new(s).file_name().and_then(|n| n.to_str()).unwrap_or(s).to_string()).collect::<Vec<_>>().join(", ")}
                                    }
                                }
                                button {
                                    r#type: "button",
                                    onclick: move |_| crate::state::show_item_in_folder(&saved),
                                    class: "px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-lg font-medium text-xs border border-zinc-700 cursor-pointer shrink-0",
                                    "Open Folder"
                                }
                            }
                        }
                        for (i, err) in errors.read().iter().enumerate() {
                            div { key: "{i}", class: "space-y-3 select-text p-4 bg-[#101115] border border-zinc-800 rounded-lg",
                                p { class: "text-sm font-semibold text-rose-300 break-words", "{err.title}" }
                                if let Some(advice) = err.advice.as_ref() {
                                    div { class: "space-y-1",
                                        p { class: "text-xs font-semibold text-zinc-400", "What to do" }
                                        p { class: "text-xs leading-relaxed text-zinc-200", "{advice}" }
                                    }
                                }
                                if !err.output.is_empty() {
                                    div { class: "space-y-1",
                                        p { class: "text-xs font-semibold text-zinc-400", "FFmpeg output" }
                                        div { class: "max-h-48 overflow-y-auto border border-zinc-800 rounded-md p-3 font-mono text-[11px] leading-relaxed text-zinc-300 whitespace-pre-wrap break-words", "{err.output}" }
                                    }
                                }
                            }
                        }
                    } else if single {
                        p { class: "text-xs leading-relaxed text-zinc-500", "Saves a copy next to the original. Add more files to remux or join them." }
                    } else if !joining {
                        p { class: "text-xs leading-relaxed text-zinc-500", "Saves a copy of each video next to its original. The videos don't have to match." }
                    } else {
                        p { class: "text-xs leading-relaxed text-zinc-500", "Joins the files into one video, in this order. They must have the same codec, size and frame rate." }
                    }
                }
            },
            footer: rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| on_close.call(()),
                    class: "px-4 py-2 text-sm font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer",
                    "Close"
                }
                button {
                    r#type: "button",
                    disabled: *is_working.read() || files.read().is_empty(),
                    onclick: start,
                    class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md text-sm font-bold transition cursor-pointer disabled:opacity-40",
                    if *is_working.read() {
                        if work_label.read().starts_with("Merging") { "Merging..." } else { "Remuxing..." }
                    } else if joining {
                        "Merge"
                    } else {
                        "Remux"
                    }
                }
            },
        }
    }
}

fn parse_timestamp_ms(s: &str) -> Option<u64> {
    let clean = s.trim().trim_matches(|c| c == '[' || c == ']' || c == '(' || c == ')' || c == '{' || c == '}').replace(',', ".");
    let parts: Vec<&str> = clean.split(':').collect();
    match parts.len() {
        3 => {
            let h: f64 = parts[0].parse().ok()?;
            let m: f64 = parts[1].parse().ok()?;
            let sec: f64 = parts[2].parse().ok()?;
            Some(((h * 3600.0 + m * 60.0 + sec) * 1000.0).round() as u64)
        }
        2 => {
            let m: f64 = parts[0].parse().ok()?;
            let sec: f64 = parts[1].parse().ok()?;
            Some(((m * 60.0 + sec) * 1000.0).round() as u64)
        }
        _ => None,
    }
}

pub fn parse_chapter_content(raw_content: &str) -> Option<(usize, String)> {
    let content = raw_content.trim_start_matches('\u{feff}');

    // 1. Check for FFmpeg metadata (;FFMETADATA1 or [CHAPTER])
    let ff_chap_count = content
        .lines()
        .filter(|l| l.trim().eq_ignore_ascii_case("[CHAPTER]"))
        .count();
    if ff_chap_count > 0 {
        // Clean out any [STREAM] blocks so audio/video stream tags are never mapped into chapters
        let mut clean = String::from(";FFMETADATA1\n\n");
        let mut in_chapter = false;
        for line in content.lines() {
            let t = line.trim();
            if t.eq_ignore_ascii_case("[CHAPTER]") {
                in_chapter = true;
                clean.push_str("[CHAPTER]\n");
            } else if t.starts_with('[') {
                in_chapter = false;
            } else if in_chapter {
                clean.push_str(line);
                clean.push('\n');
            }
        }
        return Some((ff_chap_count, clean));
    }

    // 2. Check for OGM format (CHAPTER01=... CHAPTER01NAME=...)
    let mut ogm_times: std::collections::BTreeMap<u32, u64> = std::collections::BTreeMap::new();
    let mut ogm_names: std::collections::BTreeMap<u32, String> = std::collections::BTreeMap::new();
    for line in content.lines() {
        let t = line.trim();
        if let Some((k, v)) = t.split_once('=') {
            let ku = k.trim().to_ascii_uppercase();
            if ku.starts_with("CHAPTER") {
                if ku.ends_with("NAME") {
                    let num_str = ku.trim_start_matches("CHAPTER").trim_end_matches("NAME").trim();
                    if let Ok(n) = num_str.parse::<u32>() {
                        ogm_names.insert(n, v.trim().to_string());
                    }
                } else {
                    let num_str = ku.trim_start_matches("CHAPTER").trim();
                    if let Ok(n) = num_str.parse::<u32>() {
                        if let Some(ms) = parse_timestamp_ms(v.trim()) {
                            ogm_times.insert(n, ms);
                        }
                    }
                }
            }
        }
    }
    if !ogm_times.is_empty() {
        let mut entries: Vec<(u64, String)> = Vec::new();
        for (num, ms) in &ogm_times {
            let name = ogm_names.get(num).cloned().unwrap_or_else(|| format!("Chapter {}", num));
            entries.push((*ms, name));
        }
        entries.sort_by_key(|e| e.0);
        let mut out = String::from(";FFMETADATA1\n\n");
        let count = entries.len();
        for (i, (start_ms, title)) in entries.iter().enumerate() {
            let end_ms = if i + 1 < count {
                entries[i + 1].0
            } else {
                start_ms + 10_000
            };
            out.push_str(&format!(
                "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n\n",
                start_ms, end_ms, title
            ));
        }
        return Some((count, out));
    }

    // 3. Matroska XML chapters format (<ChapterAtom>, <ChapterTimeStart>, <ChapterString>)
    if content.contains("<ChapterAtom>") || content.contains("<ChapterTimeStart>") {
        let mut entries: Vec<(u64, String)> = Vec::new();
        let mut cur_time: Option<u64> = None;
        let mut cur_name: Option<String> = None;
        for line in content.lines() {
            let t = line.trim();
            if let Some(s) = t.strip_prefix("<ChapterTimeStart>").and_then(|r| r.strip_suffix("</ChapterTimeStart>")) {
                cur_time = parse_timestamp_ms(s);
            } else if let Some(s) = t.strip_prefix("<ChapterString>").and_then(|r| r.strip_suffix("</ChapterString>")) {
                cur_name = Some(s.to_string());
            } else if t.contains("</ChapterAtom>") {
                if let Some(time) = cur_time.take() {
                    let name = cur_name.take().unwrap_or_else(|| format!("Chapter {}", entries.len() + 1));
                    entries.push((time, name));
                }
            }
        }
        if !entries.is_empty() {
            entries.sort_by_key(|e| e.0);
            let mut out = String::from(";FFMETADATA1\n\n");
            let count = entries.len();
            for (i, (start_ms, title)) in entries.iter().enumerate() {
                let end_ms = if i + 1 < count {
                    entries[i + 1].0
                } else {
                    start_ms + 10_000
                };
                out.push_str(&format!(
                    "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n\n",
                    start_ms, end_ms, title
                ));
            }
            return Some((count, out));
        }
    }

    // 4. CUE Sheet format (TRACK 01 AUDIO, TITLE "...", INDEX 01 mm:ss:ff)
    if content.contains("INDEX 01") {
        let mut entries: Vec<(u64, String)> = Vec::new();
        let mut cur_title = String::new();
        for line in content.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("TITLE ") {
                cur_title = rest.trim().trim_matches('"').to_string();
            } else if let Some(rest) = t.strip_prefix("INDEX 01 ") {
                let time_str = rest.trim();
                let parts: Vec<&str> = time_str.split(':').collect();
                if parts.len() == 3 {
                    if let (Ok(m), Ok(s), Ok(f)) = (parts[0].parse::<f64>(), parts[1].parse::<f64>(), parts[2].parse::<f64>()) {
                        let ms = ((m * 60.0 + s + f / 75.0) * 1000.0).round() as u64;
                        let title = if cur_title.is_empty() {
                            format!("Chapter {}", entries.len() + 1)
                        } else {
                            cur_title.clone()
                        };
                        entries.push((ms, title));
                        cur_title.clear();
                    }
                }
            }
        }
        if !entries.is_empty() {
            entries.sort_by_key(|e| e.0);
            let mut out = String::from(";FFMETADATA1\n\n");
            let count = entries.len();
            for (i, (start_ms, title)) in entries.iter().enumerate() {
                let end_ms = if i + 1 < count {
                    entries[i + 1].0
                } else {
                    start_ms + 10_000
                };
                out.push_str(&format!(
                    "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n\n",
                    start_ms, end_ms, title
                ));
            }
            return Some((count, out));
        }
    }

    // 5. Timestamp-based plain text lines (e.g. "00:00:00 Intro", "00:02:15 - Part 1", "0:00 Intro", "Intro - 00:00")
    let mut entries: Vec<(u64, String)> = Vec::new();
    for line in content.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("//") {
            continue;
        }
        let words: Vec<&str> = t.split_whitespace().collect();
        if words.is_empty() { continue; }

        // Check if first word is a timestamp (e.g. "00:00:00 Intro" or "[00:00:00] Intro")
        if let Some(ms) = parse_timestamp_ms(words[0]) {
            let title = words[1..].join(" ").trim_start_matches(['-', ':', ' ']).trim().to_string();
            let final_title = if title.is_empty() { format!("Chapter {}", entries.len() + 1) } else { title };
            entries.push((ms, final_title));
            continue;
        }

        // Check if second word is a timestamp (e.g. "1. 00:00:00 Intro" or "1 - 00:00 Intro")
        if words.len() >= 2 {
            if let Some(ms) = parse_timestamp_ms(words[1]) {
                let title = words[2..].join(" ").trim_start_matches(['-', ':', ' ']).trim().to_string();
                let final_title = if title.is_empty() { format!("Chapter {}", entries.len() + 1) } else { title };
                entries.push((ms, final_title));
                continue;
            }
        }

        // Check if last word is a timestamp (e.g. "Intro 00:00:00" or "Intro - [00:02:15]")
        if let Some(last) = words.last() {
            if let Some(ms) = parse_timestamp_ms(last) {
                let title = words[..words.len() - 1].join(" ").trim_end_matches(['-', ':', ' ']).trim().to_string();
                let final_title = if title.is_empty() { format!("Chapter {}", entries.len() + 1) } else { title };
                entries.push((ms, final_title));
                continue;
            }
        }
    }
    if !entries.is_empty() {
        entries.sort_by_key(|e| e.0);
        let mut out = String::from(";FFMETADATA1\n\n");
        let count = entries.len();
        for (i, (start_ms, title)) in entries.iter().enumerate() {
            let end_ms = if i + 1 < count {
                entries[i + 1].0
            } else {
                start_ms + 10_000
            };
            out.push_str(&format!(
                "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n\n",
                start_ms, end_ms, title
            ));
        }
        return Some((count, out));
    }

    None
}

pub fn parse_chapter_file(path: &std::path::Path) -> Option<(usize, String)> {
    let bytes = std::fs::read(path).ok()?;
    let content = if bytes.starts_with(&[0xFF, 0xFE]) {
        // UTF-16 LE
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        // UTF-16 BE
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(&bytes).to_string()
    };
    parse_chapter_content(&content)
}

pub const MUX_LANGUAGES: &[(&str, &str)] = &[
    ("und", "Undetermined"),
    ("ara", "Arabic"),
    ("zho", "Chinese"),
    ("ces", "Czech"),
    ("dan", "Danish"),
    ("nld", "Dutch"),
    ("eng", "English"),
    ("fin", "Finnish"),
    ("fra", "French"),
    ("deu", "German"),
    ("ell", "Greek"),
    ("heb", "Hebrew"),
    ("hin", "Hindi"),
    ("hun", "Hungarian"),
    ("ind", "Indonesian"),
    ("ita", "Italian"),
    ("jpn", "Japanese"),
    ("kor", "Korean"),
    ("lat", "Latin"),
    ("nor", "Norwegian"),
    ("pol", "Polish"),
    ("por", "Portuguese"),
    ("ron", "Romanian"),
    ("rus", "Russian"),
    ("spa", "Spanish"),
    ("swe", "Swedish"),
    ("tha", "Thai"),
    ("tur", "Turkish"),
    ("ukr", "Ukrainian"),
    ("vie", "Vietnamese"),
];

pub fn canonical_lang_code(code: &str) -> &'static str {
    let lower = code.trim().to_ascii_lowercase();
    match lower.as_str() {
        "fre" | "fra" | "fr" => "fra",
        "eng" | "en" => "eng",
        "jpn" | "ja" => "jpn",
        "spa" | "es" => "spa",
        "ger" | "deu" | "de" => "deu",
        "ita" | "it" => "ita",
        "por" | "pt" => "por",
        "rus" | "ru" => "rus",
        "chi" | "zho" | "zh" => "zho",
        "kor" | "ko" => "kor",
        "ara" | "ar" => "ara",
        "hin" | "hi" => "hin",
        "pol" | "pl" => "pol",
        "dut" | "nld" | "nl" => "nld",
        "tur" | "tr" => "tur",
        "swe" | "sv" => "swe",
        "nor" | "no" => "nor",
        "dan" | "da" => "dan",
        "fin" | "fi" => "fin",
        "gre" | "ell" | "el" => "ell",
        "cze" | "ces" | "cs" => "ces",
        "hun" | "hu" => "hun",
        "ron" | "rum" | "ro" => "ron",
        "ukr" | "uk" => "ukr",
        "vie" | "vi" => "vie",
        "tha" | "th" => "tha",
        "ind" | "id" => "ind",
        "heb" | "he" => "heb",
        "lat" | "la" => "lat",
        "und" => "und",
        _ => "",
    }
}

#[component]
pub fn MkvMultiplexerModal(
    video_path: String,
    metadata: Option<VideoMetadata>,
    #[props(default)] timeline_segments: Vec<crate::state::Segment>,
    on_close: EventHandler<()>,
) -> Element {
    let has_base_video = !video_path.is_empty() && metadata.is_some();
    let video_duration = metadata.as_ref().map(|m| m.duration).unwrap_or(0.0);
    let default_dir = if !video_path.is_empty() {
        std::path::Path::new(&video_path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    } else {
        std::env::var("USERPROFILE")
            .map(|p| format!("{}\\Videos", p))
            .or_else(|_| std::env::var("HOME").map(|p| format!("{}/{}", p, crate::state::videos_folder_name())))
            .unwrap_or_else(|_| ".".to_string())
    };
    let default_stem = if !video_path.is_empty() {
        std::path::Path::new(&video_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("output")
            .to_string()
    } else {
        "output".to_string()
    };
    let raw_filename = if !video_path.is_empty() {
        std::path::Path::new(&video_path)
            .file_name()
            .and_then(|f| f.to_str())
            .unwrap_or("video")
            .to_string()
    } else {
        String::new()
    };

    // Build initial track list from metadata video/audio/subtitle/attachment streams
    #[derive(Clone, PartialEq)]
    struct TrackItem {
        id: String,
        source_file: String,
        is_base_video: bool,
        enabled: bool,
        stream_index: Option<usize>,
        kind: String, // "video" | "audio" | "subtitle" | "chapters" | "attachment"
        title: String,
        language: String,
        is_custom_lang: bool,
        is_default: bool,
        is_forced: bool,
        format: String,
        details: String,
        file_path: Option<String>,
    }

    let (initial_tracks, initial_extras): (Vec<TrackItem>, Vec<String>) = {
        let mut v = Vec::new();
        let mut initial_extras = Vec::<String>::new();
        if let Some(meta) = metadata.as_ref() {
            for s in &meta.streams {
                match s.codec_type.as_str() {
                    "video" => {
                        let mut details_parts = Vec::new();
                        if let (Some(w), Some(h)) = (s.width, s.height) {
                            details_parts.push(format!("{}x{}", w, h));
                        }
                        if let Some(fps) = s.fps {
                            if fps > 0.0 {
                                details_parts.push(format!("{:.0}fps", fps.round()));
                            }
                        }
                        let raw_lang = s.language.clone().unwrap_or_else(|| "und".to_string());
                        let norm_code = canonical_lang_code(&raw_lang);
                        let lang = if !norm_code.is_empty() { norm_code.to_string() } else { raw_lang };
                        let is_cust = !MUX_LANGUAGES.iter().any(|(c, _)| *c == lang.as_str());
                        v.push(TrackItem {
                            id: format!("base_video_{}", s.index),
                            source_file: raw_filename.clone(),
                            is_base_video: true,
                            enabled: true,
                            stream_index: Some(s.index),
                            kind: "video".to_string(),
                            title: s.title.clone().unwrap_or_default(),
                            language: lang,
                            is_custom_lang: is_cust,
                            is_default: s.is_default,
                            is_forced: s.is_forced,
                            format: s.codec_name.to_uppercase(),
                            details: details_parts.join(" • "),
                            file_path: Some(video_path.clone()),
                        });
                    }
                    "audio" => {
                        let details = match s.channels {
                            Some(1) => "Mono".to_string(),
                            Some(2) => "Stereo".to_string(),
                            Some(c) => format!("{}ch", c),
                            None => String::new(),
                        };
                        let raw_lang = s.language.clone().unwrap_or_else(|| "und".to_string());
                        let norm_code = canonical_lang_code(&raw_lang);
                        let lang = if !norm_code.is_empty() { norm_code.to_string() } else { raw_lang };
                        let is_cust = !MUX_LANGUAGES.iter().any(|(c, _)| *c == lang.as_str());
                        v.push(TrackItem {
                            id: format!("base_audio_{}", s.index),
                            source_file: raw_filename.clone(),
                            is_base_video: true,
                            enabled: true,
                            stream_index: Some(s.index),
                            kind: "audio".to_string(),
                            title: s.title.clone().unwrap_or_default(),
                            language: lang,
                            is_custom_lang: is_cust,
                            is_default: s.is_default,
                            is_forced: s.is_forced,
                            format: s.codec_name.to_uppercase(),
                            details,
                            file_path: Some(video_path.clone()),
                        });
                    }
                    "subtitle" => {
                        let raw_lang = s.language.clone().unwrap_or_else(|| "und".to_string());
                        let norm_code = canonical_lang_code(&raw_lang);
                        let lang = if !norm_code.is_empty() { norm_code.to_string() } else { raw_lang };
                        let is_cust = !MUX_LANGUAGES.iter().any(|(c, _)| *c == lang.as_str());
                        v.push(TrackItem {
                            id: format!("base_sub_{}", s.index),
                            source_file: raw_filename.clone(),
                            is_base_video: true,
                            enabled: true,
                            stream_index: Some(s.index),
                            kind: "subtitle".to_string(),
                            title: s.title.clone().unwrap_or_default(),
                            language: lang,
                            is_custom_lang: is_cust,
                            is_default: s.is_default,
                            is_forced: s.is_forced,
                            format: s.codec_name.to_uppercase(),
                            details: String::new(),
                            file_path: Some(video_path.clone()),
                        });
                    }
                    "attachment" => {
                        v.push(TrackItem {
                            id: format!("base_attach_{}", s.index),
                            source_file: raw_filename.clone(),
                            is_base_video: true,
                            enabled: true,
                            stream_index: Some(s.index),
                            kind: "attachment".to_string(),
                            title: s.title.clone().unwrap_or_default(),
                            language: s.language.clone().unwrap_or_else(|| "und".to_string()),
                            is_custom_lang: false,
                            is_default: false,
                            is_forced: false,
                            format: s.codec_name.to_uppercase(),
                            details: "Embedded attachment".to_string(),
                            file_path: Some(video_path.clone()),
                        });
                    }
                    _ => {}
                }
            }
        }
        if !v.iter().any(|t| t.kind == "video") && !video_path.is_empty() {
            v.insert(0, TrackItem {
                id: "base_video_0".to_string(),
                source_file: raw_filename.clone(),
                is_base_video: true,
                enabled: true,
                stream_index: Some(0),
                kind: "video".to_string(),
                title: String::new(),
                language: "und".to_string(),
                is_custom_lang: false,
                is_default: true,
                is_forced: false,
                format: "VIDEO".to_string(),
                details: String::new(),
                file_path: Some(video_path.clone()),
            });
        }
        // 1. Embedded container chapters from probed VideoMetadata
        if let Some(meta) = metadata.as_ref() {
            if !meta.chapters.is_empty() {
                let d = if meta.chapters.len() == 1 {
                    "1 chapter (embedded)".to_string()
                } else {
                    format!("{} chapters (embedded)", meta.chapters.len())
                };
                v.push(TrackItem {
                    id: "base_embedded_chapters".to_string(),
                    source_file: raw_filename.clone(),
                    is_base_video: true,
                    enabled: true,
                    stream_index: None,
                    kind: "chapters".to_string(),
                    title: "Chapter Markers".to_string(),
                    language: "und".to_string(),
                    is_custom_lang: false,
                    is_default: false,
                    is_forced: false,
                    format: "CHAPTERS".to_string(),
                    details: d,
                    file_path: Some(video_path.clone()),
                });
            }
        }

        // 2. Auto-detect companion sidecar chapter files in the same directory (*-chapters.txt, .chapters.txt, .cue, .xml)
        let v_path = std::path::Path::new(&video_path);
        if let Some(parent) = v_path.parent() {
            let stem = v_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let base_stem = if let Some(idx) = stem.find("-stream-") {
                &stem[..idx]
            } else {
                stem
            };

            let candidates = [
                parent.join(format!("{}-chapters.txt", stem)),
                parent.join(format!("{}-chapters.txt", base_stem)),
                parent.join(format!("{}.chapters.txt", stem)),
                parent.join(format!("{}.chapters.txt", base_stem)),
                parent.join(format!("{}-chapters.xml", stem)),
                parent.join(format!("{}-chapters.xml", base_stem)),
                parent.join(format!("{}.chapters.xml", stem)),
                parent.join(format!("{}.chapters.xml", base_stem)),
                parent.join(format!("{}.cue", stem)),
                parent.join(format!("{}.cue", base_stem)),
            ];

            let mut detected_chap: Option<(std::path::PathBuf, usize)> = None;
            for cand in &candidates {
                if cand.exists() && cand.is_file() {
                    if let Some((cnt, _)) = parse_chapter_file(cand) {
                        if cnt > 0 {
                            detected_chap = Some((cand.clone(), cnt));
                            break;
                        }
                    }
                }
            }

            // Fallback: look for any *-chapters.txt in the same directory
            if detected_chap.is_none() {
                if let Ok(entries) = std::fs::read_dir(parent) {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        if path.is_file() {
                            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                            if name.ends_with("-chapters.txt") || name.ends_with(".chapters.txt") {
                                if let Some((cnt, _)) = parse_chapter_file(&path) {
                                    if cnt > 0 {
                                        detected_chap = Some((path, cnt));
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if let Some((chap_path, count)) = detected_chap {
                let chap_fname = chap_path.file_name().and_then(|n| n.to_str()).unwrap_or("chapters.txt").to_string();
                let chap_path_str = chap_path.to_string_lossy().to_string();
                let d = if count == 1 { "1 chapter".to_string() } else { format!("{} chapters", count) };
                v.push(TrackItem {
                    id: "sidecar_chapters".to_string(),
                    source_file: chap_fname,
                    is_base_video: false,
                    enabled: true,
                    stream_index: None,
                    kind: "chapters".to_string(),
                    title: "Chapter Markers".to_string(),
                    language: "und".to_string(),
                    is_custom_lang: false,
                    is_default: false,
                    is_forced: false,
                    format: "CHAPTERS".to_string(),
                    details: d,
                    file_path: Some(chap_path_str.clone()),
                });
                initial_extras.push(chap_path_str);
            }
        }

        // Add timeline chapters entry only when user has actually made multiple cuts (clip_count > 1)
        let clip_count = timeline_segments.len();
        if clip_count > 1 {
            v.push(TrackItem {
                id: "timeline_chapters".to_string(),
                source_file: "Timeline Segments".to_string(),
                is_base_video: true,
                enabled: false,
                stream_index: None,
                kind: "chapters".to_string(),
                title: "Timeline Chapter Markers".to_string(),
                language: "und".to_string(),
                is_custom_lang: false,
                is_default: false,
                is_forced: false,
                format: "TIMELINE".to_string(),
                details: format!("{} clips", clip_count),
                file_path: None,
            });
        }
        let kind_priority = |k: &str| match k {
            "video" => 0,
            "audio" => 1,
            "subtitle" => 2,
            "chapters" => 3,
            "attachment" => 4,
            _ => 5,
        };
        v.sort_by_key(|t| kind_priority(&t.kind));
        (v, initial_extras)
    };

    let mut tracks        = use_signal(|| initial_tracks);
    let mut extra_files   = use_signal(|| initial_extras);
    let mut output_dir    = use_signal(|| default_dir.clone());
    let mut custom_name   = use_signal(|| format!("{}_muxed", default_stem));
    let mut is_processing = use_signal(|| false);
    let mut progress      = use_signal(|| 0.0f64);
    let mut target_progress = use_signal(|| 0.0f64);
    let mut error_msg     = use_signal(|| None::<String>);
    let mut result_path   = use_signal(|| None::<String>);
    let mut result_size   = use_signal(|| 0u64);
    let mut thumbnail_path = use_signal(|| None::<String>);
    let mut thumbnail_data_url = use_signal(|| None::<String>);

    let pick_cover_action = move |_| {
        spawn(async move {
            if let Some(picked) = rfd::AsyncFileDialog::new()
                .add_filter("Cover Image (*.jpg, *.jpeg, *.png)", &["jpg", "jpeg", "png"])
                .pick_file()
                .await
            {
                let p_buf = picked.path().to_path_buf();
                let p_str = p_buf.to_string_lossy().to_string();
                let ext = p_buf.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
                let mime = if ext == "png" { "image/png" } else { "image/jpeg" };
                if let Ok(bytes) = std::fs::read(&p_buf) {
                    let b64 = crate::media::cutter::to_base64(&bytes);
                    thumbnail_data_url.set(Some(format!("data:{};base64,{}", mime, b64)));
                }
                thumbnail_path.set(Some(p_str));
            }
        });
    };

    let add_source_files = move |_| {
        spawn(async move {
            if let Some(picked) = rfd::AsyncFileDialog::new()
                .add_filter(
                    "All Supported Files",
                    &[
                        "mp4", "mkv", "mov", "webm", "avi", "ts", "m2ts", "flv", "wmv", "vob",
                        "mp3", "aac", "wav", "m4a", "flac", "ogg", "opus", "mka", "ac3", "eac3", "dts", "wma",
                        "srt", "ass", "ssa", "vtt", "sub", "sup", "mks",
                        "txt", "xml", "cue",
                        "ttf", "otf", "woff", "woff2", "png", "jpg", "jpeg",
                    ],
                )
                .add_filter("Chapters (*.txt, *.xml, *.cue)", &["txt", "xml", "cue"])
                .add_filter("Audio Files", &["mp3", "aac", "wav", "m4a", "flac", "ogg", "opus", "mka", "ac3", "eac3", "dts", "wma"])
                .add_filter("Subtitles", &["srt", "ass", "ssa", "vtt", "sub", "sup", "mks"])
                .add_filter("Video Files", &["mp4", "mkv", "mov", "webm", "avi", "ts", "m2ts", "flv", "wmv"])
                .add_filter("Fonts & Attachments", &["ttf", "otf", "woff", "woff2", "png", "jpg", "jpeg"])
                .add_filter("All Files (*.*)", &["*"])
                .pick_files()
                .await
            {
                let mut extras = extra_files.read().clone();
                let mut trks   = tracks.read().clone();
                for handle in picked {
                    let path = handle.path();
                    let p_str = path.to_string_lossy().to_string();
                    if output_dir.read().is_empty() {
                        if let Some(parent) = path.parent() {
                            output_dir.set(parent.to_string_lossy().to_string());
                        }
                    }
                    if *custom_name.read() == "output_muxed" {
                        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                            custom_name.set(format!("{}_muxed", stem));
                        }
                    }
                    let already_in_extras = extras.iter().any(|e| e.eq_ignore_ascii_case(&p_str));
                    let already_in_tracks = trks.iter().any(|t| {
                        t.file_path.as_deref().map(|fp| fp.eq_ignore_ascii_case(&p_str)).unwrap_or(false)
                    });
                    if already_in_extras || already_in_tracks {
                        continue;
                    }
                    let fname = path.file_name()
                        .and_then(|f| f.to_str())
                        .unwrap_or("")
                        .to_string();
                    let ext = path.extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_lowercase();

                    if ext == "txt" || ext == "xml" || ext == "cue" {
                        extras.push(p_str.clone());
                        let id = format!("ext_chap_{}", trks.len());
                        let (fmt, detail_str) = if let Some((count, _)) = parse_chapter_file(path) {
                            let d = if count == 1 { "1 chapter".to_string() } else { format!("{} chapters", count) };
                            ("CHAPTERS", d)
                        } else {
                            ("TXT", "Text chapter data".to_string())
                        };
                        // A container only supports one set of chapters: replace any prior chapter tracks
                        trks.retain(|t| t.kind != "chapters");
                        trks.push(TrackItem {
                            id,
                            source_file: fname,
                            is_base_video: false,
                            enabled: true,
                            stream_index: None,
                            kind: "chapters".to_string(),
                            title: "Chapter Markers".to_string(),
                            language: "und".to_string(),
                            is_custom_lang: false,
                            is_default: false,
                            is_forced: false,
                            format: fmt.to_string(),
                            details: detail_str,
                            file_path: Some(p_str.clone()),
                        });
                        continue;
                    }

                    if matches!(ext.as_str(), "ttf" | "otf" | "woff" | "woff2" | "png" | "jpg" | "jpeg") {
                        extras.push(p_str.clone());
                        let id = format!("ext_att_{}", trks.len());
                        let detail_str = if matches!(ext.as_str(), "ttf" | "otf" | "woff" | "woff2") {
                            "Font attachment".to_string()
                        } else {
                            "Image attachment".to_string()
                        };
                        trks.push(TrackItem {
                            id,
                            source_file: fname,
                            is_base_video: false,
                            enabled: true,
                            stream_index: None,
                            kind: "attachment".to_string(),
                            title: String::new(),
                            language: "und".to_string(),
                            is_custom_lang: false,
                            is_default: false,
                            is_forced: false,
                            format: ext.to_uppercase(),
                            details: detail_str,
                            file_path: Some(p_str.clone()),
                        });
                        continue;
                    }

                    // Probed streams for media files
                    let probed = crate::media::probe::probe_video(&p_str).ok();
                    if let Some(probe_res) = probed.filter(|p| !p.streams.is_empty()) {
                        extras.push(p_str.clone());
                        for s in probe_res.streams {
                            let kind = match s.codec_type.as_str() {
                                "video" => "video",
                                "audio" => "audio",
                                "subtitle" => "subtitle",
                                "attachment" => "attachment",
                                _ => continue,
                            };
                            let details = match kind {
                                "video" => {
                                    let mut parts = Vec::new();
                                    if let (Some(w), Some(h)) = (s.width, s.height) {
                                        parts.push(format!("{}x{}", w, h));
                                    }
                                    if let Some(fps) = s.fps {
                                        if fps > 0.0 {
                                            parts.push(format!("{:.0}fps", fps.round()));
                                        }
                                    }
                                    parts.join(" • ")
                                }
                                "audio" => {
                                    match s.channels {
                                        Some(1) => "Mono".to_string(),
                                        Some(2) => "Stereo".to_string(),
                                        Some(c) => format!("{}ch", c),
                                        None => "Audio stream".to_string(),
                                    }
                                }
                                "subtitle" => "Subtitle track".to_string(),
                                _ => "Attachment".to_string(),
                            };
                            let raw_lang = s.language.clone().unwrap_or_else(|| "und".to_string());
                            let norm_code = canonical_lang_code(&raw_lang);
                            let lang = if !norm_code.is_empty() { norm_code.to_string() } else { raw_lang };
                            let is_cust = !MUX_LANGUAGES.iter().any(|(c, _)| *c == lang.as_str());
                            let raw_title = s.title.clone().unwrap_or_default();
                            let clean_title = if raw_title.to_lowercase().contains("handler") {
                                String::new()
                            } else {
                                raw_title
                            };

                            trks.push(TrackItem {
                                id: format!("ext_{}_{}_{}", s.codec_type, s.index, trks.len()),
                                source_file: fname.clone(),
                                is_base_video: false,
                                enabled: true,
                                stream_index: Some(s.index),
                                kind: kind.to_string(),
                                title: clean_title,
                                language: lang,
                                is_custom_lang: is_cust,
                                is_default: s.is_default,
                                is_forced: s.is_forced,
                                format: s.codec_name.to_uppercase(),
                                details,
                                file_path: Some(p_str.clone()),
                            });
                        }
                        if !probe_res.chapters.is_empty() && !trks.iter().any(|t| t.kind == "chapters") {
                            let count = probe_res.chapters.len();
                            let d = if count == 1 { "1 chapter".to_string() } else { format!("{} chapters", count) };
                            trks.push(TrackItem {
                                id: format!("ext_chap_{}", trks.len()),
                                source_file: fname.clone(),
                                is_base_video: false,
                                enabled: true,
                                stream_index: None,
                                kind: "chapters".to_string(),
                                title: "Chapter Markers".to_string(),
                                language: "und".to_string(),
                                is_custom_lang: false,
                                is_default: false,
                                is_forced: false,
                                format: "CHAPTERS".to_string(),
                                details: d,
                                file_path: Some(p_str.clone()),
                            });
                        }
                        continue;
                    }

                    let (kind, format, detail_str) = match ext.as_str() {
                        "mp3" => ("audio", "MP3", "Audio file"),
                        "aac" => ("audio", "AAC", "Audio file"),
                        "wav" => ("audio", "WAV", "Audio file"),
                        "m4a" => ("audio", "AAC", "Audio file"),
                        "flac" => ("audio", "FLAC", "Audio file"),
                        "ogg" | "opus" => ("audio", "OPUS", "Audio file"),
                        "ac3" => ("audio", "AC3", "Audio file"),
                        "eac3" => ("audio", "EAC3", "Audio file"),
                        "dts" => ("audio", "DTS", "Audio file"),
                        "mka" => ("audio", "MKA", "Audio file"),
                        "srt" => ("subtitle", "SRT", "Subtitle file"),
                        "ass" | "ssa" => ("subtitle", "ASS", "Subtitle file"),
                        "vtt" => ("subtitle", "VTT", "Subtitle file"),
                        "sub" => ("subtitle", "SUB", "Subtitle file"),
                        "sup" => ("subtitle", "SUP", "Subtitle file"),
                        "mks" => ("subtitle", "MKS", "Subtitle file"),
                        _ => ("audio", "AUDIO", "Audio file"),
                    };
                    extras.push(p_str.clone());
                    let id = format!("ext_{}_{}", ext, trks.len());
                    trks.push(TrackItem {
                        id,
                        source_file: fname,
                        is_base_video: false,
                        enabled: true,
                        stream_index: None,
                        kind: kind.to_string(),
                        title: String::new(),
                        language: "und".to_string(),
                        is_custom_lang: false,
                        is_default: false,
                        is_forced: false,
                        format: format.to_string(),
                        details: detail_str.to_string(),
                        file_path: Some(p_str.clone()),
                    });
                }
                let kind_priority = |k: &str| match k {
                    "video" => 0,
                    "audio" => 1,
                    "subtitle" => 2,
                    "chapters" => 3,
                    "attachment" => 4,
                    _ => 5,
                };
                trks.sort_by_key(|t| kind_priority(&t.kind));
                extra_files.set(extras);
                tracks.set(trks);
            }
        });
    };

    let choose_output_dir = move |_| {
        spawn(async move {
            if let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await {
                output_dir.set(folder.path().to_string_lossy().to_string());
            }
        });
    };

    let vp = video_path.clone();
    let tl_segs = timeline_segments.clone();

    let start_mux = move |_| {
        let v_path  = vp.clone();
        let trks    = tracks.read().clone();
        let out_d   = output_dir.read().clone();
        let out_n   = custom_name.read().clone();
        let segments = tl_segs.clone();
        let thumb_path_val = thumbnail_path.read().clone();

        is_processing.set(true);
        error_msg.set(None);
        result_path.set(None);
        progress.set(0.0);
        target_progress.set(0.0);
        crate::media::taskbar::start_standalone("MKV Multiplexer");

        let mut ticker_prog = progress;
        let ticker_target = target_progress;
        let ticker_is_proc = is_processing;
        spawn(async move {
            while *ticker_is_proc.read() {
                let cur = *ticker_prog.read();
                let tgt = *ticker_target.read();
                if cur < tgt {
                    let diff = tgt - cur;
                    let step = if diff > 20.0 {
                        2.0
                    } else if diff > 10.0 {
                        1.5
                    } else if diff > 3.0 {
                        1.0
                    } else if diff > 0.8 {
                        0.5
                    } else {
                        diff
                    };
                    let next = (cur + step).min(tgt);
                    ticker_prog.set(next);
                    crate::media::taskbar::set_standalone_progress(next / 100.0);
                }
                tokio::time::sleep(tokio::time::Duration::from_millis(35)).await;
            }
        });

        spawn(async move {
            let has_base = !v_path.is_empty() && trks.iter().any(|t| t.is_base_video && t.enabled);
            let base_offset = if has_base { 1 } else { 0 };

            let mut video_tracks: Vec<_> = trks.iter().filter(|t| t.kind == "video" && t.enabled).cloned().collect();
            let mut audio_tracks: Vec<_> = trks.iter().filter(|t| t.kind == "audio" && t.enabled).cloned().collect();
            let mut subtitle_tracks: Vec<_> = trks.iter().filter(|t| t.kind == "subtitle" && t.enabled).cloned().collect();
            let chapter_tracks: Vec<_> = trks.iter().filter(|t| t.kind == "chapters" && t.enabled).cloned().collect();
            let attachment_tracks: Vec<_> = trks.iter().filter(|t| t.kind == "attachment" && t.enabled).cloned().collect();

            // The default track must always be placed first in stream order so all players and TVs select it by default
            video_tracks.sort_by_key(|t| if t.is_default { 0 } else { 1 });
            audio_tracks.sort_by_key(|t| if t.is_default { 0 } else { 1 });
            subtitle_tracks.sort_by_key(|t| if t.is_default { 0 } else { 1 });

            if video_tracks.is_empty() && audio_tracks.is_empty() && subtitle_tracks.is_empty() && chapter_tracks.is_empty() && attachment_tracks.is_empty() {
                error_msg.set(Some("Please add and enable at least one track to multiplex.".to_string()));
                is_processing.set(false);
                return;
            }

            let clean_dir = if out_d.trim().is_empty() {
                std::env::var("USERPROFILE")
                    .map(|p| format!("{}\\Videos", p))
                    .or_else(|_| std::env::var("HOME").map(|p| format!("{}/{}", p, crate::state::videos_folder_name())))
                    .unwrap_or_else(|_| ".".to_string())
            } else {
                out_d.clone()
            };
            let out_file = crate::media::cutter::free_output_path(
                clean_dir.trim_end_matches(['/', '\\']),
                &out_n,
                "mkv",
            )
            .to_string_lossy()
            .to_string();

            let ffmpeg = crate::media::cutter::get_ffmpeg_path();
            let mut cmd = tokio::process::Command::new(&ffmpeg);
            #[cfg(windows)]
            { cmd.creation_flags(0x08000000); }

            let mut args: Vec<String> = vec![
                "-y".to_string(), "-hide_banner".to_string(),
                "-progress".to_string(), "pipe:1".to_string(),
            ];
            if has_base {
                args.extend(["-i".to_string(), v_path.clone()]);
            }

            // Collect unique external media paths (video, audio, subtitle)
            let mut ext_media_paths: Vec<String> = Vec::new();
            for t in trks.iter().filter(|t| !t.is_base_video && t.enabled) {
                if t.kind == "video" || t.kind == "audio" || t.kind == "subtitle" {
                    if let Some(ref fp) = t.file_path {
                        if !ext_media_paths.contains(fp) {
                            ext_media_paths.push(fp.clone());
                        }
                    }
                }
            }

            for emp in &ext_media_paths {
                args.extend(["-i".to_string(), emp.clone()]);
            }

            let mut temp_chap_file: Option<std::path::PathBuf> = None;
            let mut chap_input_idx: Option<usize> = None;

            if let Some(chap_trk) = chapter_tracks.first() {
                if chap_trk.id == "base_embedded_chapters" && has_base {
                    chap_input_idx = Some(0);
                } else if let Some(ref fp) = chap_trk.file_path {
                    let p = std::path::Path::new(fp);
                    let meta_content = if let Some((_, ffmeta)) = parse_chapter_file(p) {
                        ffmeta
                    } else {
                        std::fs::read_to_string(p).unwrap_or_default()
                    };

                    if !meta_content.is_empty() {
                        let tmp = std::env::temp_dir().join(format!(
                            "hybridcut_mux_chap_{}.txt",
                            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis()
                        ));
                        if std::fs::write(&tmp, meta_content).is_ok() {
                            let idx = base_offset + ext_media_paths.len();
                            args.extend(["-i".to_string(), tmp.to_string_lossy().to_string()]);
                            chap_input_idx = Some(idx);
                            temp_chap_file = Some(tmp);
                        }
                    }
                } else if chap_trk.id == "timeline_chapters" && !segments.is_empty() {
                    let mut meta_txt = String::from(";FFMETADATA1\n\n");
                    for seg in &segments {
                        let start_ms = (seg.start * 1000.0) as u64;
                        let end_ms = (seg.end * 1000.0) as u64;
                        meta_txt.push_str(&format!(
                            "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n\n",
                            start_ms, end_ms, seg.name
                        ));
                    }
                    let tmp = std::env::temp_dir().join(format!(
                        "hybridcut_mux_chap_{}.txt",
                        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis()
                    ));
                    if std::fs::write(&tmp, meta_txt).is_ok() {
                        let idx = base_offset + ext_media_paths.len();
                        args.extend(["-i".to_string(), tmp.to_string_lossy().to_string()]);
                        chap_input_idx = Some(idx);
                        temp_chap_file = Some(tmp);
                    }
                }
            }

            // Stream order: Video always at top -> Audio -> Subtitle
            for t in &video_tracks {
                if t.is_base_video && has_base {
                    if let Some(idx) = t.stream_index {
                        args.extend(["-map".to_string(), format!("0:{}", idx)]);
                    } else {
                        args.extend(["-map".to_string(), "0:v:0".to_string()]);
                    }
                } else if let Some(ref fp) = t.file_path {
                    if let Some(pos) = ext_media_paths.iter().position(|p| p == fp) {
                        if let Some(s_idx) = t.stream_index {
                            args.extend(["-map".to_string(), format!("{}:{}", pos + base_offset, s_idx)]);
                        } else {
                            args.extend(["-map".to_string(), format!("{}:v:0?", pos + base_offset)]);
                        }
                    }
                }
            }

            for t in &audio_tracks {
                if t.is_base_video && has_base {
                    if let Some(idx) = t.stream_index {
                        args.extend(["-map".to_string(), format!("0:{}", idx)]);
                    } else {
                        args.extend(["-map".to_string(), "0:a:0".to_string()]);
                    }
                } else if let Some(ref fp) = t.file_path {
                    if let Some(pos) = ext_media_paths.iter().position(|p| p == fp) {
                        if let Some(s_idx) = t.stream_index {
                            args.extend(["-map".to_string(), format!("{}:{}", pos + base_offset, s_idx)]);
                        } else {
                            args.extend(["-map".to_string(), format!("{}:a:0?", pos + base_offset)]);
                        }
                    }
                }
            }

            for t in &subtitle_tracks {
                if t.is_base_video && has_base {
                    if let Some(idx) = t.stream_index {
                        args.extend(["-map".to_string(), format!("0:{}", idx)]);
                    } else {
                        args.extend(["-map".to_string(), "0:s:0".to_string()]);
                    }
                } else if let Some(ref fp) = t.file_path {
                    if let Some(pos) = ext_media_paths.iter().position(|p| p == fp) {
                        if let Some(s_idx) = t.stream_index {
                            args.extend(["-map".to_string(), format!("{}:{}", pos + base_offset, s_idx)]);
                        } else {
                            args.extend(["-map".to_string(), format!("{}:s:0?", pos + base_offset)]);
                        }
                    }
                }
            }

            // Attachments already inside the video (fonts for styled subtitles, cover images).
            let mut attach_count = 0usize;
            for t in &attachment_tracks {
                if t.is_base_video && has_base {
                    if let Some(idx) = t.stream_index {
                        args.extend(["-map".to_string(), format!("0:{}", idx)]);
                        attach_count += 1;
                    }
                }
            }

            if let Some(c_idx) = chap_input_idx {
                args.extend(["-map_chapters".to_string(), c_idx.to_string()]);
            } else if !trks.iter().any(|t| t.kind == "chapters" && t.enabled) && trks.iter().any(|t| t.kind == "chapters") {
                args.extend(["-map_chapters".to_string(), "-1".to_string()]);
            }

            args.extend(["-c".to_string(), "copy".to_string()]);

            // External attachments
            for t in &attachment_tracks {
                if !t.is_base_video {
                    if let Some(ref fp) = t.file_path {
                        let ext = std::path::Path::new(fp).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
                        let mime = match ext.as_str() {
                            "ttf" => "application/x-truetype-font",
                            "otf" => "application/vnd.ms-opentype",
                            "woff" => "application/font-woff",
                            "woff2" => "application/font-woff2",
                            "png" => "image/png",
                            "jpg" | "jpeg" => "image/jpeg",
                            _ => "application/octet-stream",
                        };
                        // Each added file is the next attachment stream; tag only that one.
                        args.extend([
                            "-attach".to_string(), fp.clone(),
                            format!("-metadata:s:t:{}", attach_count), format!("mimetype={}", mime),
                        ]);
                        attach_count += 1;
                    }
                }
            }

            if let Some(ref thumb) = thumb_path_val {
                let ext = std::path::Path::new(thumb).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
                let mime = if ext == "png" { "image/png" } else { "image/jpeg" };
                let fname = if ext == "png" { "cover.png" } else { "cover.jpg" };
                args.extend([
                    "-attach".to_string(), thumb.clone(),
                    format!("-metadata:s:t:{}", attach_count), format!("mimetype={}", mime),
                    format!("-metadata:s:t:{}", attach_count), format!("filename={}", fname),
                ]);
            }

            for (v_idx, t) in video_tracks.iter().enumerate() {
                if !t.title.is_empty() && !t.title.to_lowercase().contains("handler") {
                    args.extend([
                        format!("-metadata:s:v:{}", v_idx),
                        format!("title={}", t.title),
                    ]);
                }
                let clean_lang = t.language.trim();
                if clean_lang != "und" && !clean_lang.is_empty() && clean_lang != "custom" && clean_lang != "other" {
                    let code = canonical_lang_code(clean_lang);
                    let final_code = if !code.is_empty() { code } else { clean_lang };
                    args.extend([
                        format!("-metadata:s:v:{}", v_idx),
                        format!("language={}", final_code),
                    ]);
                }
                args.extend([
                    format!("-disposition:v:{}", v_idx),
                    if t.is_default { "default".to_string() } else { "0".to_string() },
                ]);
            }

            for (a_idx, t) in audio_tracks.iter().enumerate() {
                if !t.title.is_empty() && !t.title.to_lowercase().contains("handler") {
                    args.extend([
                        format!("-metadata:s:a:{}", a_idx),
                        format!("title={}", t.title),
                    ]);
                }
                let clean_lang = t.language.trim();
                if clean_lang != "und" && !clean_lang.is_empty() && clean_lang != "custom" && clean_lang != "other" {
                    let code = canonical_lang_code(clean_lang);
                    let final_code = if !code.is_empty() { code } else { clean_lang };
                    args.extend([
                        format!("-metadata:s:a:{}", a_idx),
                        format!("language={}", final_code),
                    ]);
                }
                args.extend([
                    format!("-disposition:a:{}", a_idx),
                    if t.is_default && t.is_forced { "default+forced".to_string() }
                    else if t.is_default { "default".to_string() }
                    else if t.is_forced { "forced".to_string() }
                    else { "0".to_string() },
                ]);
            }

            for (s_idx, t) in subtitle_tracks.iter().enumerate() {
                if !t.title.is_empty() && !t.title.to_lowercase().contains("handler") {
                    args.extend([
                        format!("-metadata:s:s:{}", s_idx),
                        format!("title={}", t.title),
                    ]);
                }
                let clean_lang = t.language.trim();
                if clean_lang != "und" && !clean_lang.is_empty() && clean_lang != "custom" && clean_lang != "other" {
                    let code = canonical_lang_code(clean_lang);
                    let final_code = if !code.is_empty() { code } else { clean_lang };
                    args.extend([
                        format!("-metadata:s:s:{}", s_idx),
                        format!("language={}", final_code),
                    ]);
                }
                args.extend([
                    format!("-disposition:s:{}", s_idx),
                    if t.is_default && t.is_forced { "default+forced".to_string() }
                    else if t.is_default { "default".to_string() }
                    else if t.is_forced { "forced".to_string() }
                    else { "0".to_string() },
                ]);
            }

            args.push(out_file.clone());

            let tracked_id = crate::media::command_log::start_command(
                "MKV Multiplexer",
                &ffmpeg.to_string_lossy(),
                &args,
                Some(out_file.clone()),
            );

            cmd.args(&args);
            cmd.stdout(std::process::Stdio::piped());
            cmd.stderr(std::process::Stdio::piped());

            use tokio::io::AsyncBufReadExt;

            match cmd.spawn() {
                Ok(mut child) => {
                    let stdout = child.stdout.take().unwrap();
                    let stderr = child.stderr.take();

                    let stderr_task = tokio::spawn(async move {
                        if let Some(pipe) = stderr {
                            let mut r = tokio::io::BufReader::new(pipe).lines();
                            let mut last_lines = Vec::new();
                            while let Ok(Some(line)) = r.next_line().await {
                                if last_lines.len() >= 10 { last_lines.remove(0); }
                                last_lines.push(line);
                            }
                            last_lines.join("\n")
                        } else {
                            String::new()
                        }
                    });

                    let mut max_dur = video_duration;
                    if max_dur <= 0.0 {
                        for emp in &ext_media_paths {
                            if let Ok(p) = crate::media::probe::probe_video(emp) {
                                if p.duration > max_dur {
                                    max_dur = p.duration;
                                }
                            }
                        }
                    }
                    let target_duration = if max_dur > 0.0 { max_dur } else { 1.0 };
                    let mut lines = tokio::io::BufReader::new(stdout).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        let trimmed = line.trim();
                        if let Some(val_str) = trimmed.strip_prefix("out_time_us=") {
                            if let Ok(us) = val_str.parse::<i64>() {
                                if us > 0 {
                                    let sec = us as f64 / 1_000_000.0;
                                    let pct = (sec / target_duration * 100.0).clamp(1.0, 99.0);
                                    target_progress.set(pct);
                                }
                            }
                        } else if let Some(val_str) = trimmed.strip_prefix("out_time=") {
                            if !val_str.starts_with('-') {
                                let parts: Vec<&str> = val_str.split(':').collect();
                                if parts.len() == 3 {
                                    if let (Ok(h), Ok(m), Ok(s)) = (
                                        parts[0].parse::<f64>(),
                                        parts[1].parse::<f64>(),
                                        parts[2].parse::<f64>(),
                                    ) {
                                        let sec = h * 3600.0 + m * 60.0 + s;
                                        if sec > 0.0 {
                                            let pct = (sec / target_duration * 100.0).clamp(1.0, 99.0);
                                            target_progress.set(pct);
                                        }
                                    }
                                }
                            }
                        } else if trimmed == "progress=end" {
                            target_progress.set(100.0);
                        }
                    }

                    let err_output = stderr_task.await.unwrap_or_default();
                    match child.wait().await {
                        Ok(st) if st.success() => {
                            target_progress.set(100.0);
                            while *progress.read() < 100.0 {
                                let cur = *progress.read();
                                let next = (cur + 3.0).min(100.0);
                                progress.set(next);
                                tokio::time::sleep(tokio::time::Duration::from_millis(15)).await;
                            }
                            let sz = std::fs::metadata(&out_file).map(|m| m.len()).unwrap_or(0);
                            crate::media::command_log::complete_command(&tracked_id, Some(format!("Saved to {}", out_file)));
                            progress.set(100.0);
                            crate::media::taskbar::complete();
                            result_path.set(Some(out_file));
                            result_size.set(sz);
                        }
                        _ => {
                            crate::media::command_log::fail_command(&tracked_id, "Multiplexing failed", if err_output.is_empty() { None } else { Some(err_output.clone()) });
                            crate::media::taskbar::set_error();
                            error_msg.set(Some(if !err_output.is_empty() {
                                format!("FFmpeg error: {}", err_output)
                            } else {
                                "FFmpeg exited with an error.".to_string()
                            }));
                        }
                    }
                }
                Err(e) => {
                    let msg = format!("Could not spawn FFmpeg: {}", e);
                    crate::media::command_log::fail_command(&tracked_id, &msg, None);
                    crate::media::taskbar::set_error();
                    error_msg.set(Some(msg));
                }
            }
            if let Some(tmp) = temp_chap_file {
                let _ = std::fs::remove_file(tmp);
            }
            is_processing.set(false);
        });
    };

    let format_size = |bytes: u64| -> String {
        if bytes < 1024 { format!("{} B", bytes) }
        else if bytes < 1_048_576 { format!("{:.1} KB", bytes as f64 / 1024.0) }
        else { format!("{:.2} MB", bytes as f64 / 1_048_576.0) }
    };

    let prog_pct = format!("{}%", progress.read().round() as u32);
    let extra_files_snap: Vec<String> = extra_files.read().clone();

    // Sort tracks: video -> audio -> subtitle -> chapters -> attachment
    let kind_priority = |k: &str| match k {
        "video" => 0,
        "audio" => 1,
        "subtitle" => 2,
        "chapters" => 3,
        "attachment" => 4,
        _ => 5,
    };
    let mut sorted_tracks = tracks.read().clone();
    sorted_tracks.sort_by_key(|t| kind_priority(t.kind.as_str()));

    let categories_data: Vec<(&str, &str, &str, Vec<TrackItem>)> = [
        ("video", "Video Tracks", "text-blue-400"),
        ("audio", "Audio Tracks", "text-teal-400"),
        ("subtitle", "Subtitles", "text-cyan-400"),
        ("chapters", "Chapters", "text-amber-400"),
        ("attachment", "Fonts & Attachments", "text-purple-400"),
    ].into_iter().filter_map(|(cat_kind, cat_label, cat_color)| {
        let cat_tracks: Vec<TrackItem> = sorted_tracks.iter().filter(|t| t.kind == cat_kind).cloned().collect();
        if cat_tracks.is_empty() {
            None
        } else {
            Some((cat_kind, cat_label, cat_color, cat_tracks))
        }
    }).collect();

    let thumb_name = thumbnail_path.read().as_ref()
        .and_then(|p| std::path::Path::new(p).file_name())
        .and_then(|f| f.to_str())
        .unwrap_or("")
        .to_string();

    rsx! {
        div { class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4",
            onclick: move |_| on_close.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-xl shadow-2xl w-full overflow-hidden",
                style: "max-width: 64rem; display: flex; flex-direction: column; height: min(740px, 92vh);",
                onclick: move |e| e.stop_propagation(),

                div { class: "flex items-center justify-between px-6 py-4 border-b border-zinc-800 shrink-0",
                    div {
                        h2 { class: "text-base font-semibold text-zinc-100", "Track Multiplexer" }
                        p { class: "text-xs text-zinc-400 mt-0.5", "Add audio tracks, subtitles, chapters, and fonts without re-encoding." }
                    }
                    button {
                        r#type: "button",
                        disabled: *is_processing.read(),
                        onclick: move |_| on_close.call(()),
                        class: "p-2 text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-lg transition-colors cursor-pointer disabled:opacity-40",
                        svg { class: "w-5 h-5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "grid grid-cols-1 md:grid-cols-[1.55fr_0.9fr] flex-1 min-h-0 overflow-hidden divide-x divide-zinc-800",

                    section { class: "p-6 flex flex-col space-y-4 min-h-0 overflow-y-auto",

                        div { class: "flex flex-col min-h-0 shrink-0 max-h-[190px]",
                            div { class: "flex items-center justify-between gap-4 mb-2 shrink-0",
                                div { class: "flex items-center gap-2",
                                    span { class: "text-xs font-semibold text-zinc-400", "Source files" }
                                    span { class: "text-xs tabular-nums text-zinc-300 bg-[#101115] border border-zinc-800 px-2 py-0.5 rounded-full font-bold",
                                        { (if has_base_video { 1 } else { 0 } + extra_files.read().len()).to_string() }
                                    }
                                }
                                button {
                                    r#type: "button",
                                    onclick: add_source_files,
                                    disabled: *is_processing.read(),
                                    class: "flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold bg-zinc-800 hover:bg-zinc-700 text-zinc-100 hover:text-zinc-100 border border-zinc-600 hover:border-zinc-600 transition cursor-pointer disabled:opacity-40 shadow-xs",
                                    "Add source files"
                                }
                            }

                            div { class: "flex-1 overflow-y-auto p-2 rounded-lg border border-zinc-800 bg-[#101115] space-y-1.5 min-h-0",
                                if has_base_video {
                                    div { class: "p-2 rounded-md bg-[#18191d] border border-zinc-800/80 flex items-center justify-between gap-2 text-xs",
                                        div { class: "flex items-center gap-2 min-w-0 flex-1",
                                            svg { class: "w-4 h-4 text-teal-400 shrink-0", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                rect { x: "2", y: "2", width: "20", height: "20", rx: "2.18" }
                                                line { x1: "7", y1: "2", x2: "7", y2: "22" }
                                                line { x1: "17", y1: "2", x2: "17", y2: "22" }
                                                line { x1: "2", y1: "12", x2: "22", y2: "12" }
                                                line { x1: "2", y1: "7", x2: "7", y2: "7" }
                                                line { x1: "2", y1: "17", x2: "7", y2: "17" }
                                                line { x1: "17", y1: "17", x2: "22", y2: "17" }
                                                line { x1: "17", y1: "7", x2: "22", y2: "7" }
                                            }
                                            span { class: "font-semibold text-zinc-200 truncate", "{raw_filename}" }
                                            if let Some(meta) = metadata.as_ref() {
                                                {
                                                    let fps_str = if meta.fps > 0.0 {
                                                        format!(" \u{2022} {}fps", meta.fps.round() as u32)
                                                    } else { String::new() };
                                                    rsx! {
                                                        span { class: "text-xs text-zinc-400 truncate shrink-0",
                                                            "{meta.video_codec.to_uppercase()} \u{2022} {meta.width}x{meta.height}{fps_str}"
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        span { class: "text-xs px-2 py-0.5 rounded bg-[#101115] text-zinc-200 font-bold shrink-0", "BASE VIDEO" }
                                    }
                                }

                                if !has_base_video && extra_files_snap.is_empty() {
                                    div { class: "p-4 text-center text-xs text-zinc-500",
                                        "No source files loaded."
                                    }
                                }

                                for (idx, ef) in extra_files_snap.iter().enumerate() {
                                    {
                                        let ef_clone = ef.clone();
                                        let ef_fname = ef.split(['/', '\\']).last().unwrap_or(ef.as_str()).to_string();
                                        rsx! {
                                            div { key: "{idx}", class: "p-2 rounded-md bg-[#18191d] border border-zinc-800/80 flex items-center justify-between gap-2 text-xs",
                                                div { class: "flex items-center gap-2 min-w-0 flex-1",
                                                    svg { class: "w-4 h-4 text-zinc-400 shrink-0", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                        path { d: "M9 18V5l12-2v13" }
                                                        circle { cx: "6", cy: "18", r: "3" }
                                                        circle { cx: "18", cy: "16", r: "3" }
                                                    }
                                                    span { class: "font-semibold text-zinc-200 truncate", "{ef_fname}" }
                                                }
                                                button {
                                                    r#type: "button",
                                                    onclick: {
                                                        let ef_c2 = ef_clone.clone();
                                                        let ef_fn2 = ef_fname.clone();
                                                        move |_| {
                                                            let mut ef_list = extra_files.read().clone();
                                                            ef_list.retain(|f| *f != ef_c2);
                                                            extra_files.set(ef_list);
                                                            let mut trks = tracks.read().clone();
                                                            trks.retain(|t| t.is_base_video || (t.file_path.as_deref() != Some(&ef_c2) && t.source_file != ef_fn2));
                                                            tracks.set(trks);
                                                        }
                                                    },
                                                    class: "text-rose-400 hover:text-rose-300 p-1 hover:bg-zinc-800 rounded transition cursor-pointer shrink-0",
                                                    svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                        polyline { points: "3 6 5 6 21 6" }
                                                        path { d: "M19 6l-1 14H6L5 6" }
                                                        path { d: "M10 11v6" }
                                                        path { d: "M14 11v6" }
                                                        path { d: "M9 6V4h6v2" }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        div { class: "flex flex-col flex-1 min-h-0",
                            div { class: "flex items-center justify-between gap-4 mb-2 shrink-0",
                                div { class: "flex items-center gap-2",
                                    span { class: "text-xs font-semibold text-zinc-400", "Tracks, chapters, tags" }
                                    span { class: "text-xs tabular-nums text-zinc-300 bg-[#101115] border border-zinc-800 px-2 py-0.5 rounded-full font-bold",
                                        { tracks.read().len().to_string() }
                                    }
                                }
                            }

                            div { class: "flex-1 overflow-y-auto p-2.5 rounded-lg border border-zinc-800 bg-[#101115] space-y-2 min-h-0",
                                if sorted_tracks.is_empty() {
                                    div { class: "flex items-center justify-center h-full text-xs text-zinc-500",
                                        "No tracks detected."
                                    }
                                }

                                for (cat_kind, cat_label, cat_icon_color, cat_tracks) in categories_data.iter() {
                                    div { key: "{cat_kind}_category_header", class: "flex items-center gap-2 pt-2.5 pb-1 px-1",
                                        svg { class: "w-3.5 h-3.5 {cat_icon_color} shrink-0", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                            if *cat_kind == "video" {
                                                rect { x: "2", y: "2", width: "20", height: "20", rx: "2.18" }
                                                line { x1: "7", y1: "2", x2: "7", y2: "22" }
                                                line { x1: "17", y1: "2", x2: "17", y2: "22" }
                                                line { x1: "2", y1: "12", x2: "22", y2: "12" }
                                                line { x1: "2", y1: "7", x2: "7", y2: "7" }
                                                line { x1: "2", y1: "17", x2: "7", y2: "17" }
                                                line { x1: "17", y1: "17", x2: "22", y2: "17" }
                                                line { x1: "17", y1: "7", x2: "22", y2: "7" }
                                            } else if *cat_kind == "audio" {
                                                path { d: "M9 18V5l12-2v13" }
                                                circle { cx: "6", cy: "18", r: "3" }
                                                circle { cx: "18", cy: "16", r: "3" }
                                            } else if *cat_kind == "subtitle" {
                                                path { d: "M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z" }
                                            } else if *cat_kind == "chapters" {
                                                circle { cx: "12", cy: "12", r: "10" }
                                                polyline { points: "12 6 12 12 16 14" }
                                            } else {
                                                path { d: "M21.44 11.05l-9.19 9.19a6 6 0 0 1-8.49-8.49l9.19-9.19a4 4 0 0 1 5.66 5.66l-9.2 9.19a2 2 0 0 1-2.83-2.83l8.49-8.48" }
                                            }
                                        }
                                        span { class: "text-[11px] font-bold text-zinc-400", "{cat_label}" }
                                        span { class: "text-[10px] text-zinc-500", "({cat_tracks.len()})" }
                                        div { class: "h-px bg-zinc-800/80 flex-1" }
                                    }

                                    for (t_idx, track) in cat_tracks.iter().enumerate() {
                                        {
                                            let is_first_in_cat = t_idx == 0;
                                            let is_last_in_cat = t_idx + 1 == cat_tracks.len();
                                            let is_video = track.kind == "video";
                                            let is_audio = track.kind == "audio";
                                            let is_sub   = track.kind == "subtitle";
                                            let is_chap  = track.kind == "chapters";
                                            let enabled  = track.enabled;
                                            let tid      = track.id.clone();
                                            let lang     = track.language.clone();
                                            let is_def   = track.is_default;
                                            let is_frc   = track.is_forced;
                                            let title_val = track.title.clone();
                                            let kind_badge_cls = match track.kind.as_str() {
                                                "video"    => "bg-zinc-800 border-zinc-600 text-zinc-100",
                                                "audio"    => "bg-zinc-800 border-zinc-600 text-zinc-100",
                                                "subtitle" => "bg-zinc-800 border-zinc-600 text-zinc-100",
                                                "chapters" => "bg-zinc-800 border-zinc-600 text-amber-300",
                                                _          => "bg-zinc-800 border-zinc-600 text-zinc-100",
                                            };
                                            let card_cls = if enabled {
                                                "p-3 rounded-lg border text-xs transition bg-[#18191e] border-zinc-800 text-zinc-200"
                                            } else {
                                                "p-3 rounded-lg border text-xs transition bg-zinc-950/40 border-zinc-800/40 text-zinc-500 opacity-60"
                                            };
                                            let track_label = if is_video {
                                                if let Some(idx) = track.stream_index {
                                                    format!("Video track #{}", idx + 1)
                                                } else { "Video track".to_string() }
                                            } else if !title_val.is_empty() && !title_val.to_lowercase().contains("handler") {
                                                title_val.clone()
                                            } else if is_audio {
                                                if let Some(idx) = track.stream_index {
                                                    format!("Audio track #{}", idx + 1)
                                                } else { "Audio track".to_string() }
                                            } else if is_sub {
                                                if let Some(idx) = track.stream_index {
                                                    format!("Subtitle track #{}", idx + 1)
                                                } else { "Subtitle track".to_string() }
                                            } else if is_chap {
                                                "Chapter Markers".to_string()
                                            } else {
                                                track.source_file.clone()
                                            };
                                            let fmt = track.format.clone();
                                            let details = track.details.clone();

                                            rsx! {
                                                div { key: "{tid}", class: "{card_cls}",
                                                    div { class: "flex items-center justify-between gap-2",
                                                        div { class: "flex items-center gap-2.5 min-w-0 flex-1",
                                                            input {
                                                                r#type: "checkbox",
                                                                value: "true",
                                                                checked: enabled,
                                                                onchange: {
                                                                    let tid2 = tid.clone();
                                                                    move |e: Event<FormData>| {
                                                                        let checked = e.checked() || e.value() == "true";
                                                                        let mut trks = tracks.read().clone();
                                                                        if let Some(t) = trks.iter_mut().find(|t| t.id == tid2) {
                                                                            t.enabled = checked;
                                                                        }
                                                                        tracks.set(trks);
                                                                    }
                                                                },
                                                                class: "rounded accent-teal-500 w-3.5 h-3.5 cursor-pointer shrink-0",
                                                            }
                                                            span { class: "text-xs font-semibold px-2 py-0.5 rounded border shrink-0 {kind_badge_cls}",
                                                                { track.kind.to_uppercase() }
                                                            }
                                                            span { class: "font-semibold text-zinc-200 truncate", "{track_label}" }
                                                            if !fmt.is_empty() && fmt.to_lowercase() != track.kind {
                                                                span { class: "text-xs px-2 py-0.5 rounded bg-zinc-800 text-zinc-400 shrink-0", "{fmt}" }
                                                            }
                                                            if !details.is_empty() {
                                                                span { class: "text-xs text-zinc-400 shrink-0", "{details}" }
                                                            }
                                                        }
                                                        div { class: "flex items-center gap-1 shrink-0",
                                                            if cat_tracks.len() > 1 {
                                                                button {
                                                                    r#type: "button",
                                                                    title: "Move track up",
                                                                    disabled: is_first_in_cat,
                                                                    onclick: {
                                                                        let tid_up = tid.clone();
                                                                        let kind_up = track.kind.clone();
                                                                        move |_| {
                                                                            let mut trks = tracks.read().clone();
                                                                            if let Some(pos) = trks.iter().position(|t| t.id == tid_up) {
                                                                                if let Some(prev_pos) = trks[..pos].iter().rposition(|t| t.kind == kind_up) {
                                                                                    trks.swap(pos, prev_pos);
                                                                                    tracks.set(trks);
                                                                                }
                                                                            }
                                                                        }
                                                                    },
                                                                    class: "p-1 text-zinc-400 hover:text-white hover:bg-zinc-800 rounded disabled:opacity-20 cursor-pointer disabled:cursor-not-allowed transition",
                                                                    svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.5",
                                                                        polyline { points: "18 15 12 9 6 15" }
                                                                    }
                                                                }
                                                            }
                                                            if cat_tracks.len() > 1 {
                                                                button {
                                                                    r#type: "button",
                                                                    title: "Move track down",
                                                                    disabled: is_last_in_cat,
                                                                    onclick: {
                                                                        let tid_dn = tid.clone();
                                                                        let kind_dn = track.kind.clone();
                                                                        move |_| {
                                                                            let mut trks = tracks.read().clone();
                                                                            if let Some(pos) = trks.iter().position(|t| t.id == tid_dn) {
                                                                                if let Some(offset) = trks[pos + 1..].iter().position(|t| t.kind == kind_dn) {
                                                                                    let next_pos = pos + 1 + offset;
                                                                                    trks.swap(pos, next_pos);
                                                                                    tracks.set(trks);
                                                                                }
                                                                            }
                                                                        }
                                                                    },
                                                                    class: "p-1 text-zinc-400 hover:text-white hover:bg-zinc-800 rounded disabled:opacity-20 cursor-pointer disabled:cursor-not-allowed transition",
                                                                    svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.5",
                                                                        polyline { points: "6 9 12 15 18 9" }
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }

                                                    if (is_video || is_audio || is_sub) && enabled {
                                                        div { class: "flex flex-wrap items-center justify-between gap-3 pt-2 pl-6 text-xs",
                                                            div { class: "flex items-center gap-2 flex-wrap",
                                                                span { class: "text-zinc-400 font-medium", "Language:" }
                                                                select {
                                                                    oninput: {
                                                                        let tid4 = tid.clone();
                                                                        move |e: Event<FormData>| {
                                                                            let val = e.value();
                                                                            let mut trks = tracks.read().clone();
                                                                            if let Some(t) = trks.iter_mut().find(|t| t.id == tid4) {
                                                                                if val == "other" || val == "custom" {
                                                                                    t.is_custom_lang = true;
                                                                                    if MUX_LANGUAGES.iter().any(|(c, _)| *c == t.language.as_str()) || !canonical_lang_code(&t.language).is_empty() {
                                                                                        t.language = String::new();
                                                                                    }
                                                                                } else {
                                                                                    t.is_custom_lang = false;
                                                                                    t.language = val;
                                                                                }
                                                                            }
                                                                            tracks.set(trks);
                                                                        }
                                                                    },
                                                                    class: "bg-zinc-950 border border-zinc-800 rounded px-2.5 py-1 text-xs text-zinc-300 focus:border-teal-500 focus:outline-none min-w-[130px]",
                                                                    for (code, lbl) in MUX_LANGUAGES.iter() {
                                                                        option {
                                                                            value: "{code}",
                                                                            selected: !track.is_custom_lang && (*code == lang.as_str() || *code == canonical_lang_code(&lang)),
                                                                            "{lbl}"
                                                                        }
                                                                    }
                                                                    option {
                                                                        value: "other",
                                                                        selected: track.is_custom_lang,
                                                                        "Other"
                                                                    }
                                                                }
                                                                if track.is_custom_lang {
                                                                    input {
                                                                        r#type: "text",
                                                                        value: "{lang}",
                                                                        placeholder: "Language (e.g. Hebrew or heb)",
                                                                        oninput: {
                                                                            let tid_c = tid.clone();
                                                                            move |e: Event<FormData>| {
                                                                                let val = e.value();
                                                                                let mut trks = tracks.read().clone();
                                                                                if let Some(t) = trks.iter_mut().find(|t| t.id == tid_c) {
                                                                                    t.language = val;
                                                                                }
                                                                                tracks.set(trks);
                                                                            }
                                                                        },
                                                                        class: "w-48 bg-zinc-950 border border-teal-500/60 rounded px-2.5 py-1 text-xs text-zinc-200 placeholder:text-zinc-600 focus:border-teal-400 focus:outline-none",
                                                                    }
                                                                }
                                                            }
                                                            div { class: "flex items-center gap-3",
                                                                label { class: "flex items-center gap-1.5 text-zinc-300 text-xs cursor-pointer",
                                                                    input {
                                                                        r#type: "checkbox",
                                                                        value: "true",
                                                                        checked: is_def,
                                                                        onchange: {
                                                                            let tid5 = tid.clone();
                                                                            let kind5 = track.kind.clone();
                                                                            move |e: Event<FormData>| {
                                                                                let checked = e.checked() || e.value() == "true";
                                                                                let mut trks = tracks.read().clone();
                                                                                for t in trks.iter_mut() {
                                                                                    if t.kind == kind5 { t.is_default = false; }
                                                                                }
                                                                                if let Some(t) = trks.iter_mut().find(|t| t.id == tid5) {
                                                                                    t.is_default = checked;
                                                                                }
                                                                                if checked {
                                                                                    if let Some(pos) = trks.iter().position(|t| t.id == tid5) {
                                                                                        let item = trks.remove(pos);
                                                                                        let first_kind_pos = trks.iter().position(|t| t.kind == kind5).unwrap_or(0);
                                                                                        trks.insert(first_kind_pos, item);
                                                                                    }
                                                                                }
                                                                                tracks.set(trks);
                                                                            }
                                                                        },
                                                                        class: "rounded accent-teal-500 w-3.5 h-3.5 cursor-pointer",
                                                                    }
                                                                    "Default"
                                                                }
                                                                if is_sub {
                                                                    label { class: "flex items-center gap-1.5 text-zinc-300 text-xs cursor-pointer",
                                                                        input {
                                                                            r#type: "checkbox",
                                                                            value: "true",
                                                                            checked: is_frc,
                                                                            onchange: {
                                                                                let tid6 = tid.clone();
                                                                                move |e: Event<FormData>| {
                                                                                    let checked = e.checked() || e.value() == "true";
                                                                                    let mut trks = tracks.read().clone();
                                                                                    if let Some(t) = trks.iter_mut().find(|t| t.id == tid6) {
                                                                                        t.is_forced = checked;
                                                                                    }
                                                                                    tracks.set(trks);
                                                                                }
                                                                            },
                                                                            class: "rounded accent-purple-500 w-3.5 h-3.5 cursor-pointer",
                                                                        }
                                                                        "Forced"
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    section { class: "p-6 bg-[#18191d] flex flex-col justify-between overflow-y-auto min-h-0 space-y-6 md:border-l border-zinc-800",
                        div { class: "space-y-4",
                            div {
                                h3 { class: "text-base font-semibold text-zinc-100", "Export Destination" }
                                p { class: "text-xs text-zinc-400 mt-0.5", "The output will be saved losslessly into a Matroska container." }
                            }

                            div { class: "space-y-3",
                                div {
                                    label { class: "text-xs text-zinc-400 mb-1 block", "Output Filename" }
                                    div { class: "flex items-center",
                                        input {
                                            r#type: "text",
                                            value: "{custom_name}",
                                            oninput: move |e| custom_name.set(e.value()),
                                            disabled: *is_processing.read(),
                                            placeholder: "output_file_name",
                                            class: "flex-1 bg-zinc-950 border border-zinc-800 rounded-l-lg px-3 py-2 text-xs text-zinc-200 focus:border-teal-500 focus:outline-none disabled:opacity-40",
                                        }
                                        span { class: "bg-zinc-800 border border-l-0 border-zinc-700 px-3 py-2 rounded-r-lg text-xs font-semibold text-zinc-100", ".mkv" }
                                    }
                                }
                                div {
                                    label { class: "text-xs text-zinc-400 mb-1 block", "Destination Folder" }
                                    div { class: "flex items-center gap-2",
                                        input {
                                            r#type: "text",
                                            readonly: true,
                                            value: "{output_dir}",
                                            placeholder: "Select output folder...",
                                            class: "flex-1 bg-zinc-950 border border-zinc-800 rounded-lg px-3 py-2 text-xs text-zinc-400 truncate focus:outline-none",
                                        }
                                        button {
                                            r#type: "button",
                                            onclick: choose_output_dir,
                                            disabled: *is_processing.read(),
                                            class: "px-3 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-lg text-xs font-semibold transition cursor-pointer shrink-0 disabled:opacity-40",
                                            svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                path { d: "M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z" }
                                            }
                                        }
                                    }
                                }
                            }

                            div { class: "pt-3 border-t border-zinc-800/80 space-y-2",
                                div { class: "flex items-center justify-between gap-2",
                                    div {
                                        label { class: "text-xs font-semibold text-zinc-200 block", "Thumbnail / Cover Art" }
                                        p { class: "text-xs text-zinc-400", "Embed an image as the video thumbnail." }
                                    }
                                    button {
                                        r#type: "button",
                                        onclick: pick_cover_action,
                                        disabled: *is_processing.read(),
                                        class: "flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-semibold bg-zinc-800 hover:bg-zinc-700 text-zinc-100 hover:text-zinc-100 border border-zinc-600 hover:border-zinc-600 transition cursor-pointer disabled:opacity-40 shadow-xs shrink-0",
                                        if thumbnail_path.read().is_some() { "Change Cover" } else { "Select Cover" }
                                    }
                                }
                                if thumbnail_path.read().is_some() {
                                    div { class: "p-2.5 rounded-lg bg-[#101115] border border-zinc-800 flex items-center gap-3",
                                        div { class: "w-16 h-16 rounded-md border border-zinc-700/60 bg-zinc-900 flex items-center justify-center shrink-0 overflow-hidden shadow-xs relative",
                                            if let Some(ref d_url) = *thumbnail_data_url.read() {
                                                img {
                                                    src: "{d_url}",
                                                    class: "w-full h-full object-cover rounded-md",
                                                    alt: "Cover Preview",
                                                }
                                            } else {
                                                svg { class: "w-6 h-6 text-zinc-500", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                    rect { x: "3", y: "3", width: "18", height: "18", rx: "2", ry: "2" }
                                                    circle { cx: "8.5", cy: "8.5", r: "1.5" }
                                                    polyline { points: "21 15 16 10 5 21" }
                                                }
                                            }
                                        }
                                        div { class: "flex-1 min-w-0",
                                            p { class: "text-xs font-semibold text-zinc-200 truncate", "{thumb_name}" }
                                            p { class: "text-xs text-zinc-400 mt-0.5", "Cover image" }
                                            span { class: "inline-block mt-1 text-[11px] text-zinc-200 bg-[#101115] border border-zinc-800 px-1.5 py-0.5 rounded font-medium", "cover.jpg" }
                                        }
                                        button {
                                            r#type: "button",
                                            onclick: move |_| {
                                                thumbnail_path.set(None);
                                                thumbnail_data_url.set(None);
                                            },
                                            disabled: *is_processing.read(),
                                            class: "p-1.5 text-rose-400 hover:text-rose-300 hover:bg-zinc-800 rounded transition cursor-pointer disabled:opacity-40 shrink-0",
                                            svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                polyline { points: "3 6 5 6 21 6" }
                                                path { d: "M19 6l-1 14H6L5 6" }
                                                path { d: "M9 6V4h6v2" }
                                            }
                                        }
                                    }
                                } else {
                                    div {
                                        onclick: pick_cover_action,
                                        class: "p-3 rounded-lg border border-dashed border-zinc-800 hover:border-zinc-700 bg-zinc-950/40 hover:bg-zinc-900/30 flex items-center justify-center gap-2 text-xs text-zinc-400 cursor-pointer transition",
                                        svg { class: "w-4 h-4 text-zinc-500", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                            rect { x: "3", y: "3", width: "18", height: "18", rx: "2", ry: "2" }
                                            circle { cx: "8.5", cy: "8.5", r: "1.5" }
                                            polyline { points: "21 15 16 10 5 21" }
                                        }
                                        "No cover image selected."
                                    }
                                }
                            }

                            if *is_processing.read() {
                                div { class: "space-y-2 pt-2",
                                    div { class: "flex items-center justify-between text-xs",
                                        span { class: "text-teal-300 font-medium animate-pulse", "Multiplexing tracks..." }
                                        span { class: "text-zinc-400", "{prog_pct}" }
                                    }
                                    div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                                        div {
                                            class: "h-full rounded-full bg-teal-500 transition-all duration-300",
                                            style: "width: {prog_pct}",
                                        }
                                    }
                                }
                            }

                            if let Some(err) = error_msg.read().as_ref() {
                                div { class: "p-3 bg-[#101115] border border-zinc-800 rounded-lg text-xs text-rose-300 flex items-start gap-2",
                                    svg { class: "w-4 h-4 shrink-0 mt-0.5 text-rose-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                        circle { cx: "12", cy: "12", r: "10" }
                                        line { x1: "12", y1: "8", x2: "12", y2: "12" }
                                        line { x1: "12", y1: "16", x2: "12.01", y2: "16" }
                                    }
                                    span { class: "break-all", "{err}" }
                                }
                            }

                            if let Some(rp) = result_path.read().clone() {
                                if !*is_processing.read() {
                                    div { class: "p-3 bg-[#101115] border border-zinc-800 rounded-lg text-xs text-zinc-200 flex items-start justify-between gap-2",
                                        div { class: "flex items-start gap-2",
                                            svg { class: "w-4 h-4 shrink-0 mt-0.5 text-emerald-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.5",
                                                path { d: "M22 11.08V12a10 10 0 1 1-5.93-9.14" }
                                                polyline { points: "22 4 12 14.01 9 11.01" }
                                            }
                                            div {
                                                p { class: "font-semibold text-xs", "Successfully multiplexed into MKV!" }
                                                p { class: "text-xs text-zinc-400 mt-0.5", "Size: {format_size(*result_size.read())}" }
                                            }
                                        }
                                        button {
                                            r#type: "button",
                                            onclick: {
                                                let rp2 = rp.clone();
                                                move |_| {
                                                    crate::state::show_item_in_folder(&rp2);
                                                }
                                            },
                                            class: "px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-100 border border-zinc-600 rounded-lg font-semibold text-xs transition cursor-pointer shrink-0 flex items-center gap-1.5",
                                            "Open Folder"
                                        }
                                    }
                                }
                            }
                        }

                        div { class: "pt-4 border-t border-zinc-800 flex items-center justify-between gap-3 shrink-0",
                            if *is_processing.read() {
                                div { class: "flex-1" }
                                button {
                                    r#type: "button",
                                    onclick: move |_| {
                                        is_processing.set(false);
                                        error_msg.set(Some("Multiplexing was cancelled.".to_string()));
                                    },
                                    class: "px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-rose-300 border border-zinc-600 rounded-lg text-xs font-semibold transition cursor-pointer shrink-0",
                                    "Cancel"
                                }
                            } else {
                                div { class: "flex-1" }
                                button {
                                    r#type: "button",
                                    onclick: move |_| on_close.call(()),
                                    class: "px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-lg text-xs font-semibold transition cursor-pointer",
                                    "Close"
                                }
                                button {
                                    r#type: "button",
                                    onclick: start_mux,
                                    disabled: *is_processing.read() || tracks.read().iter().all(|t| !t.enabled) || output_dir.read().trim().is_empty() || custom_name.read().trim().is_empty(),
                                    class: "px-5 py-2 bg-teal-500 hover:bg-teal-400 text-zinc-950 font-bold rounded-lg text-xs transition cursor-pointer shadow-lg disabled:opacity-40",
                                    "Start Multiplexing"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn TrackExtractorModal(
    video_path: String,
    metadata: Option<VideoMetadata>,
    on_close: EventHandler<()>,
) -> Element {
    // status: "confirm" | "processing" | "done" | "error"
    let mut status = use_signal(|| "confirm".to_string());
    let mut progress = use_signal(|| 0.0f64);
    let mut progress_label = use_signal(|| "Separating media streams...".to_string());
    let mut error_msg = use_signal(|| None::<String>);
    let mut output_dir_result = use_signal(|| None::<String>);

    let v_path = video_path.clone();
    let has_video = !video_path.is_empty();
    let meta_clone = metadata.clone();

    let raw_name = video_path.split(['/', '\\']).last().unwrap_or("Video").to_string();
    let _base_name = if let Some(dot) = raw_name.rfind('.') {
        raw_name[..dot].to_string()
    } else {
        raw_name.clone()
    };

    let start_extract_all = move |_| {
        let v = v_path.clone();
        let meta_for_task = meta_clone.clone();
        status.set("processing".to_string());
        progress.set(0.0);
        progress_label.set("Probing streams...".to_string());
        error_msg.set(None);
        crate::media::taskbar::start_standalone("Track Extractor");

        spawn(async move {
            let p = Path::new(&v);
            let video_dir = p.parent().unwrap_or(Path::new("."));
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("track");

            // 1. Create output subfolder named after video stem
            // A new folder each time: "name", else "name (2)"...
            let out_dir = crate::media::cutter::free_dir_path(video_dir, stem);
            if let Err(e) = std::fs::create_dir_all(&out_dir) {
                error_msg.set(Some(format!("Could not create output folder: {}", e)));
                status.set("error".to_string());
                return;
            }
            let out_dir_str = out_dir.to_string_lossy().to_string();

            // 2. Probe all streams with ffprobe
            let ffprobe = crate::media::bin_resolver::resolve_binary("ffprobe");

            let probe_out = tokio::process::Command::new(&ffprobe)
                .args([
                    "-hide_banner",
                    "-v", "error",
                    "-show_format",
                    "-show_streams",
                    "-show_chapters",
                    "-of", "json",
                    &v,
                ])
                .output()
                .await;

            // Attachments (fonts, cover images): (stream index, file name from the file's tags)
            let mut attachments: Vec<(usize, String)> = Vec::new();

            let (streams, chapters, total_duration) = match probe_out {
                Ok(out) => {
                    let text = String::from_utf8_lossy(&out.stdout).to_string();
                    let mut parsed_streams: Vec<(usize, String, String)> = Vec::new(); // (index, codec_type, codec_name)
                    let mut parsed_chapters_count = 0usize;
                    let mut dur = 0.0f64;

                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&text) {
                        if let Some(arr) = val["streams"].as_array() {
                            for s in arr {
                                let idx = s["index"].as_u64().unwrap_or(0) as usize;
                                let ctype = s["codec_type"].as_str().unwrap_or("unknown").to_string();
                                let cname = s["codec_name"].as_str().unwrap_or("unknown").to_lowercase();
                                if ctype == "attachment" {
                                    let fname = s["tags"]["filename"].as_str().unwrap_or("").to_string();
                                    attachments.push((idx, fname));
                                }
                                parsed_streams.push((idx, ctype, cname));
                            }
                        }
                        if let Some(arr) = val["chapters"].as_array() {
                            parsed_chapters_count = arr.len();
                        }
                        if let Some(d) = val["format"]["duration"].as_str() {
                            dur = d.parse().unwrap_or(0.0);
                        }
                    }

                    if dur <= 0.0 {
                        if let Some(m) = &meta_for_task {
                            dur = m.duration;
                        }
                    }
                    if parsed_streams.is_empty() {
                        if let Some(m) = &meta_for_task {
                            for s in &m.streams {
                                parsed_streams.push((s.index, s.codec_type.clone(), s.codec_name.to_lowercase()));
                            }
                        }
                    }
                    if parsed_streams.is_empty() {
                        parsed_streams.push((0, "video".to_string(), "h264".to_string()));
                        parsed_streams.push((1, "audio".to_string(), "aac".to_string()));
                    }

                    (parsed_streams, parsed_chapters_count, dur)
                }
                Err(_) => {
                    let mut parsed_streams = Vec::new();
                    let mut dur = 0.0f64;
                    if let Some(m) = &meta_for_task {
                        dur = m.duration;
                        for s in &m.streams {
                            parsed_streams.push((s.index, s.codec_type.clone(), s.codec_name.to_lowercase()));
                        }
                    }
                    if parsed_streams.is_empty() {
                        parsed_streams.push((0, "video".to_string(), "h264".to_string()));
                        parsed_streams.push((1, "audio".to_string(), "aac".to_string()));
                    }
                    (parsed_streams, 0usize, dur)
                }
            };

            // 3. Build unified FFmpeg command
            let ffmpeg = crate::media::cutter::get_ffmpeg_path();
            let mut cmd = Command::new(&ffmpeg);
            #[cfg(windows)]
            { cmd.creation_flags(0x08000000); }

            let mut args: Vec<String> = vec![
                "-hide_banner".to_string(),
                "-y".to_string(),
                "-progress".to_string(), "pipe:1".to_string(),
                "-i".to_string(), v.clone(),
            ];

            let mut track_labels: Vec<String> = Vec::new();

            for (idx, ctype, cname) in &streams {
                let (ext, fmt) = match ctype.as_str() {
                    "video" => match cname.as_str() {
                        "h264" | "hevc" | "h265" | "mpeg4" | "av1" => (".mp4", "mp4"),
                        _ => (".mkv", "matroska"),
                    },
                    "audio" => {
                        let (ext, fmt) = if cname == "mp3" { (".mp3", "mp3") }
                        else if cname == "flac" { (".flac", "flac") }
                        else if cname == "wav" || cname.starts_with("pcm_") { (".wav", "wav") }
                        else if cname == "aac" { (".m4a", "ipod") }
                        else { (".mka", "matroska") };
                        (ext, fmt)
                    },
                    "subtitle" => match cname.as_str() {
                        "subrip" | "srt" => (".srt", "srt"),
                        "ass" | "ssa" => (".ass", "ass"),
                        "webvtt" => (".vtt", "webvtt"),
                        _ => (".mks", "matroska"),
                    },
                    _ => continue,
                };

                let out_name = format!("{}-stream-{}-{}-{}{}", stem, idx, ctype, cname, ext);
                let out_path = out_dir.join(&out_name);

                args.extend([
                    "-map".to_string(), format!("0:{}", idx),
                    "-c".to_string(), "copy".to_string(),
                    "-map_chapters".to_string(), "-1".to_string(),
                    "-f".to_string(), fmt.to_string(),
                    out_path.to_string_lossy().to_string(),
                ]);
                track_labels.push(format!("Stream {} ({} / {})", idx, ctype, cname));
            }

            // Chapters (saved cleanly as dedicated metadata file)
            if chapters > 0 {
                let chap_path = out_dir.join(format!("{}-chapters.txt", stem));
                args.extend([
                    "-map_chapters".to_string(), "0".to_string(),
                    "-map_metadata".to_string(), "-1".to_string(),
                    "-vn".to_string(), "-an".to_string(), "-sn".to_string(),
                    "-f".to_string(), "ffmetadata".to_string(),
                    "-y".to_string(),
                    chap_path.to_string_lossy().to_string(),
                ]);
                track_labels.push(format!("Chapters ({})", chapters));
            }

            // Attachments: -dump_attachment is an input option, so it goes before -i.
            // Only the bare file name is used, so a crafted name cannot write outside the folder.
            if !attachments.is_empty() {
                let input_pos = args.iter().position(|a| a == "-i").unwrap_or(args.len());
                let mut dump_args: Vec<String> = Vec::new();
                for (a_idx, fname) in &attachments {
                    let safe = Path::new(fname)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .filter(|n| !n.is_empty() && *n != "." && *n != "..")
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| format!("{}-attachment-{}.bin", stem, a_idx));
                    dump_args.push(format!("-dump_attachment:{}", a_idx));
                    dump_args.push(out_dir.join(safe).to_string_lossy().to_string());
                }
                for (offset, a) in dump_args.into_iter().enumerate() {
                    args.insert(input_pos + offset, a);
                }
            }

            if track_labels.is_empty() {
                error_msg.set(Some("No extractable streams found in this file.".to_string()));
                status.set("error".to_string());
                return;
            }

            if !attachments.is_empty() {
                track_labels.push(format!("Attachments ({})", attachments.len()));
            }

            let tracked_id = crate::media::command_log::start_command(
                "Extract All Tracks",
                &ffmpeg.to_string_lossy(),
                &args,
                Some(out_dir_str.clone()),
            );

            cmd.args(&args);
            cmd.stdout(std::process::Stdio::piped());
            cmd.stderr(std::process::Stdio::piped());

            match cmd.spawn() {
                Ok(mut child) => {
                    progress_label.set("Demuxing streams...".to_string());
                    progress.set(0.0);

                    let stdout = child.stdout.take().unwrap();
                    let stderr = child.stderr.take().unwrap();

                    // Drain stderr in background to prevent Windows pipe buffer deadlock and capture error lines
                    let stderr_task = tokio::spawn(async move {
                        let mut reader = tokio::io::BufReader::new(stderr);
                        let mut last_err = String::new();
                        let mut line = String::new();
                        while let Ok(n) = tokio::io::AsyncBufReadExt::read_line(&mut reader, &mut line).await {
                            if n == 0 { break; }
                            let trimmed = line.trim();
                            if !trimmed.is_empty() && !trimmed.starts_with("frame=") && !trimmed.starts_with("size=") {
                                last_err = trimmed.to_string();
                            }
                            line.clear();
                        }
                        last_err
                    });

                    // Read progress updates from stdout (produced line-by-line via -progress pipe:1)
                    let reader = tokio::io::BufReader::new(stdout);
                    let mut lines = reader.lines();

                    while let Ok(Some(line)) = lines.next_line().await {
                        let trimmed = line.trim();
                        if let Some(val_str) = trimmed.strip_prefix("out_time_us=") {
                            if let Ok(us) = val_str.parse::<i64>() {
                                if us > 0 {
                                    let secs = us as f64 / 1_000_000.0;
                                    if total_duration > 0.0 {
                                        let pct = (secs / total_duration * 100.0).clamp(0.0, 99.0);
                                        progress.set(pct);
                                        crate::media::taskbar::set_standalone_progress(pct / 100.0);
                                    }
                                }
                            }
                        } else if let Some(val_str) = trimmed.strip_prefix("out_time=") {
                            if !val_str.starts_with('-') {
                                let parts: Vec<&str> = val_str.split(':').collect();
                                if parts.len() == 3 {
                                    if let (Ok(h), Ok(m), Ok(s)) = (
                                        parts[0].parse::<f64>(),
                                        parts[1].parse::<f64>(),
                                        parts[2].parse::<f64>(),
                                    ) {
                                        let secs = h * 3600.0 + m * 60.0 + s;
                                        if total_duration > 0.0 {
                                            let pct = (secs / total_duration * 100.0).clamp(0.0, 99.0);
                                            progress.set(pct);
                                            crate::media::taskbar::set_standalone_progress(pct / 100.0);
                                        }
                                    }
                                }
                            }
                        }
                    }

                    let last_stderr = stderr_task.await.unwrap_or_default();

                    match child.wait().await {
                        Ok(st) if st.success() => {
                            crate::media::command_log::complete_command(
                                &tracked_id,
                                Some(format!("Extracted {} tracks into {}", track_labels.len(), out_dir_str)),
                            );
                            output_dir_result.set(Some(out_dir_str));
                            progress.set(100.0);
                            crate::media::taskbar::complete();
                            progress_label.set("Extraction complete".to_string());
                            status.set("done".to_string());
                        }
                        _ => {
                            let msg = if !last_stderr.is_empty() {
                                format!("FFmpeg error: {}", last_stderr)
                            } else {
                                "FFmpeg exited with an error while separating tracks.".to_string()
                            };
                            crate::media::command_log::fail_command(&tracked_id, &msg, None);
                            crate::media::taskbar::set_error();
                            error_msg.set(Some(msg));
                            status.set("error".to_string());
                        }
                    }
                }
                Err(e) => {
                    let msg = format!("Could not spawn FFmpeg: {}", e);
                    crate::media::command_log::fail_command(&tracked_id, &msg, None);
                    crate::media::taskbar::set_error();
                    error_msg.set(Some(msg));
                    status.set("error".to_string());
                }
            }
        });
    };

    rsx! {
        div { class: "fixed inset-0 z-[100] flex items-center justify-center bg-black/80 p-4 select-none",
            div { class: "bg-[#18191d] border border-zinc-700/80 rounded-xl max-w-xl w-full shadow-2xl overflow-hidden",
                onclick: move |e| e.stop_propagation(),

                if *status.read() == "confirm" {
                    div { class: "p-6 flex flex-col gap-5",
                        div { class: "flex items-start",
                            div { class: "flex-1 min-w-0",
                                h2 { class: "text-base font-semibold text-zinc-100", "Extract All Tracks" }
                                p { class: "text-sm text-zinc-400 mt-1 leading-relaxed",
                                    "Save every stream, chapter, and attachment as a separate file."
                                }
                            }
                        }
                        div { class: "flex justify-end gap-2.5 pt-4 border-t border-zinc-800",
                            button {
                                r#type: "button",
                                onclick: move |_| on_close.call(()),
                                class: "px-4 py-2 text-xs font-semibold text-zinc-300 hover:text-white bg-zinc-800 hover:bg-zinc-700 rounded-md border border-zinc-700 transition-colors cursor-pointer",
                                "Cancel"
                            }
                            button {
                                r#type: "button",
                                disabled: !has_video,
                                onclick: start_extract_all,
                                class: "px-5 py-2 text-xs font-bold text-black bg-[#e2ff22] hover:bg-[#a7cb12] rounded-md transition-colors cursor-pointer shadow-sm disabled:opacity-40 disabled:cursor-not-allowed",
                                "Extract"
                            }
                        }
                    }
                }

                if *status.read() == "processing" {
                    div { class: "p-6 flex flex-col gap-4",
                        div {
                            h2 { class: "text-base font-semibold text-zinc-100", "Extracting tracks" }
                            p { class: "text-xs text-zinc-400 mt-0.5", "Demuxing all streams to destination folder..." }
                        }
                        div { class: "mt-2 space-y-1.5",
                            div { class: "flex justify-between text-xs text-zinc-400 mb-1",
                                span { "{progress_label}" }
                                span { "{progress.read().round() as u32}%" }
                            }
                            div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                                div {
                                    class: "h-full rounded-full bg-teal-500 transition-all duration-300",
                                    style: "width: {progress.read():.1}%",
                                }
                            }
                        }
                    }
                }

                if *status.read() == "done" {
                    div { class: "p-6 flex flex-col gap-5",
                        div { class: "space-y-1.5",
                            div { class: "flex justify-between text-xs mb-1",
                                span { class: "text-emerald-400 font-semibold", "Extraction complete" }
                                span { class: "text-emerald-400", "100%" }
                            }
                            div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                                div { class: "h-full rounded-full bg-teal-500 w-full" }
                            }
                        }
                        p { class: "text-sm text-zinc-400 leading-relaxed",
                            "All tracks have been separated and saved to your destination folder."
                        }
                        div { class: "flex justify-end gap-2.5 pt-4 border-t border-zinc-800",
                            button {
                                r#type: "button",
                                onclick: move |_| on_close.call(()),
                                class: "px-4 py-2 text-xs font-semibold text-zinc-300 hover:text-white bg-zinc-800 hover:bg-zinc-700 rounded-md border border-zinc-700 transition-colors cursor-pointer",
                                "Close"
                            }
                            button {
                                r#type: "button",
                                onclick: {
                                    let dir = output_dir_result.read().clone();
                                    move |_| {
                                        if let Some(d) = &dir {
                                            crate::state::show_item_in_folder(d);
                                        }
                                    }
                                },
                                class: "flex items-center gap-2 px-5 py-2 text-xs font-bold text-black bg-[#e2ff22] hover:bg-[#a7cb12] rounded-md transition-colors cursor-pointer shadow-sm",
                                "Open Folder"
                            }
                        }
                    }
                }

                if *status.read() == "error" {
                    div { class: "p-6 flex flex-col gap-5",
                        div { class: "flex items-start gap-4",
                            div { class: "w-11 h-11 rounded-lg bg-[#101115] border border-zinc-800 flex items-center justify-center shrink-0",
                                svg { class: "w-5 h-5 text-rose-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    circle { cx: "12", cy: "12", r: "10" }
                                    line { x1: "12", y1: "8", x2: "12", y2: "12" }
                                    line { x1: "12", y1: "16", x2: "12.01", y2: "16" }
                                }
                            }
                            div { class: "flex-1 min-w-0",
                                h2 { class: "text-base font-semibold text-rose-300", "Extraction Failed" }
                                p { class: "text-sm text-zinc-400 mt-1 break-words",
                                    {error_msg.read().clone().unwrap_or_else(|| "An error occurred while separating tracks.".to_string())}
                                }
                            }
                        }
                        div { class: "flex justify-end pt-4 border-t border-zinc-800",
                            button {
                                r#type: "button",
                                onclick: move |_| on_close.call(()),
                                class: "px-4 py-2 text-xs font-semibold text-zinc-300 hover:text-white bg-zinc-800 hover:bg-zinc-700 rounded-md border border-zinc-700 transition-colors cursor-pointer",
                                "Close"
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
    fn test_parse_chapter_ffmetadata() {
        let sample = ";FFMETADATA1\ntitle=Test Video\n\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=10000\ntitle=Intro\n\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=10000\nEND=25000\ntitle=Outro\n";
        let res = parse_chapter_content(sample);
        assert!(res.is_some());
        let (count, meta) = res.unwrap();
        assert_eq!(count, 2);
        assert!(meta.contains("[CHAPTER]"));
        assert!(meta.contains("title=Intro"));
    }

    #[test]
    fn test_parse_chapter_ogm() {
        let sample = "CHAPTER01=00:00:00.000\nCHAPTER01NAME=Opening\nCHAPTER02=00:01:30.500\nCHAPTER02NAME=Episode\n";
        let res = parse_chapter_content(sample);
        assert!(res.is_some());
        let (count, meta) = res.unwrap();
        assert_eq!(count, 2);
        assert!(meta.contains(";FFMETADATA1"));
        assert!(meta.contains("START=0"));
        assert!(meta.contains("title=Opening"));
        assert!(meta.contains("START=90500"));
        assert!(meta.contains("title=Episode"));
    }

    #[test]
    fn test_parse_chapter_timestamps() {
        let sample = "00:00:00 Intro\n01:15 - Main Feature\n02:30:10 Credits\n";
        let res = parse_chapter_content(sample);
        assert!(res.is_some());
        let (count, meta) = res.unwrap();
        assert_eq!(count, 3);
        assert!(meta.contains("title=Intro"));
        assert!(meta.contains("title=Main Feature"));
        assert!(meta.contains("title=Credits"));
    }

    #[test]
    fn test_parse_chapter_xml() {
        let sample = r#"
        <Chapters>
          <EditionEntry>
            <ChapterAtom>
              <ChapterTimeStart>00:00:00.000000000</ChapterTimeStart>
              <ChapterDisplay>
                <ChapterString>Part 1</ChapterString>
              </ChapterDisplay>
            </ChapterAtom>
            <ChapterAtom>
              <ChapterTimeStart>00:05:00.000000000</ChapterTimeStart>
              <ChapterDisplay>
                <ChapterString>Part 2</ChapterString>
              </ChapterDisplay>
            </ChapterAtom>
          </EditionEntry>
        </Chapters>
        "#;
        let res = parse_chapter_content(sample);
        assert!(res.is_some());
        let (count, meta) = res.unwrap();
        assert_eq!(count, 2);
        assert!(meta.contains("title=Part 1"));
        assert!(meta.contains("title=Part 2"));
    }
}

#[cfg(test)]
mod remux_tests {
    use super::*;

    #[test]
    fn test_remux_error_says_what_to_do() {
        let output = "[mp4 @ 0x1] Could not find tag for codec prores in stream #0, codec not currently supported in container\nError opening output files: Invalid argument";
        let e = explain_remux_error(output, "mp4", &["mov", "mkv"]);
        assert_eq!(e.title, "ProRes video can't go into MP4 without re-encoding");
        assert_eq!(e.advice.unwrap(), "Choose .mov or .mkv as the container. If you need MP4, export the video in the Export window with Full re-encode.");
        assert_eq!(e.output, ""); // explained, so no FFmpeg text

        let e = explain_remux_error("Could not find tag for codec wmav2 in stream #1, codec not", "mp4", &["mkv"]);
        assert_eq!(e.title, "WMA sound can't go into MP4 without re-encoding");
        assert!(e.advice.unwrap().contains("only the sound is converted"));

        let e = explain_remux_error("No space left on device", "mp4", &[]);
        assert_eq!(e.title, "FFmpeg couldn't save this video as MP4");
        assert_eq!(e.advice, None);
        assert_eq!(e.output, "No space left on device");
    }

    #[test]
    fn test_remux_catches_unusable_ts() {
        let output = "[mpegts @ 0x1] Stream 0, codec prores, is muxed as a private data stream and may not be recognized upon reading.";
        assert!(is_unusable_ts(output));
        assert_eq!(codec_that_does_not_fit(output), Some(("prores".to_string(), true)));
    }
}

#[cfg(test)]
mod export_error_tests {
    use super::explain_export_error;

    #[test]
    fn known_reasons_get_a_clear_message() {
        let log = "[mp4 @ 0x1] Could not find tag for codec prores in stream #0, codec not currently supported in container";
        let text = explain_export_error(log, "mp4").unwrap();
        assert!(text.starts_with("ProRes video can't go into MP4"), "{}", text);
        assert!(text.contains("Choose MKV"), "{}", text);
        assert_eq!(explain_export_error("No space left on device", "mp4"), None);
    }
}
