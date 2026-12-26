use dioxus::prelude::*;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use crate::components::export_panel::sanitize_filename;
use crate::components::modals::clips_modal::NumberField;
use crate::state::VideoMetadata;
use crate::tools::detection::scene::stop_scan;
use crate::tools::extract_audio::run_step;
use crate::tools::gif::delete_soon;
use crate::tools::loudness::{encoder, Track};
use crate::tools::modal::{Row, ToolProgressBar};

const PLAYER: &str = r#"
(function() {
    var box = document.getElementById('hc-sync-box');
    if (!box || box._ready) return;
    box._ready = true;
    var players = box.querySelectorAll('video');
    var active = players[0], next = players[1];
    var button = document.getElementById('hc-sync-play');
    var bar = document.getElementById('hc-sync-bar');
    var clock = document.getElementById('hc-sync-time');
    var main = document.getElementById('hybridcut-video');
    var timeline = window.__hybridcutTimeline;
    var base = box.dataset.base, length = parseFloat(box.dataset.length) || 0;
    var shift = 0, playing = false, dragging = false, changed = false, pending = null, timer = null;
    active._from = 0;
    try { active._from = timeline ? timeline.getCurrentTime() || 0 : 0; } catch (e) {}
    if (active._from >= length - 0.5) active._from = 0;
    if (main) {
        if (!main.paused) main.pause();
        players.forEach(function(p) {
            p.volume = typeof main._sidecarVolume === 'number' ? main._sidecarVolume : main.volume;
        });
    }
    function now() {
        var t = pending && !pending.smooth ? pending.at : active._from + (active.currentTime || 0);
        return Math.min(length, t);
    }
    function show() {
        var t = now(), s = Math.floor(t);
        var two = function(n) { return (n < 10 ? '0' : '') + n; };
        clock.textContent = two(Math.floor(s / 3600)) + ':' + two(Math.floor(s / 60) % 60) + ':' + two(s % 60);
        if (!dragging) bar.value = t;
        button.textContent = playing ? 'Pause' : 'Play';
    }
    function load(at, smooth) {
        clearTimeout(timer);
        changed = false;
        var job = pending = { at: at, smooth: smooth };
        next.pause();
        next.muted = true;
        next._from = at;
        next.oncanplay = function() {
            next.oncanplay = null;
            if (pending !== job) return;
            if (!playing) return swap();
            var early = smooth ? at - now() : 0;
            if (early > 0) timer = setTimeout(start, early * 1000);
            else start();
        };
        function start() {
            if (pending !== job) return;
            if (!playing) return swap();
            var late = smooth ? now() - at : 0;
            if (late > 0.04) next.currentTime = late;
            next.play().then(function() {
                if (pending === job) swap();
            }).catch(function() {});
        }
        next.src = base + '&start=' + at.toFixed(3) + '&shift=' + shift.toFixed(3) + '&_t=' + Date.now();
        next.load();
        show();
    }
    function swap() {
        var old = active;
        pending = null;
        active = next;
        next = old;
        active.style.zIndex = 2;
        next.style.zIndex = 1;
        active.muted = false;
        next.muted = true;
        next.pause();
        if (!playing) active.pause();
        show();
    }
    function toggle() {
        playing = !playing;
        if (!playing) active.pause();
        else if (changed) load(now(), false);
        else if (!pending) active.play().catch(function() {});
        else if (pending.smooth) load(now(), false);
        else load(pending.at, false);
        show();
    }
    box.addEventListener('click', toggle);
    button.addEventListener('click', toggle);
    players.forEach(function(p) {
        p.addEventListener('timeupdate', function() { if (p === active) show(); });
        p.addEventListener('ended', function() {
            if (p !== active || pending) return;
            playing = false;
            load(0, false);
        });
    });
    bar.addEventListener('input', function() { dragging = true; });
    bar.addEventListener('change', function() { dragging = false; load(parseFloat(bar.value) || 0, false); });
    window.__hcSyncShift = function(value) {
        if (value === shift) return;
        shift = value;
        changed = true;
        clearTimeout(timer);
        timer = setTimeout(function() {
            if (playing) load(Math.min(now() + 1.2, Math.max(0, length - 0.5)), true);
        }, 300);
    };
    load(active._from, false);
    var watch = setInterval(function() {
        if (document.getElementById('hc-sync-box') === box) return;
        clearInterval(watch);
        clearTimeout(timer);
        pending = null;
        players.forEach(function(p) {
            p.pause();
            p.removeAttribute('src');
            p.load();
        });
        window.__hcSyncShift = null;
        if (timeline && main && (main.currentSrc || main.src || '').indexOf('/stream?') !== -1) {
            timeline.reloadStreamAt(timeline.getCurrentTime() || 0, true);
        }
    }, 200);
})();
"#;

struct Job {
    source: String,
    ext: String,
    tracks: Vec<Track>,
    shift: f64,
    out_file: PathBuf,
}

fn build_args(job: &Job) -> Vec<String> {
    let mut args: Vec<String> = ["-y", "-hide_banner", "-nostats", "-progress", "pipe:2"].map(String::from).to_vec();
    args.extend(crate::media::cutter::copy_input_fixes(&job.source));
    args.extend(["-i".to_string(), job.source.clone()]);
    let mut maps = vec![if matches!(job.ext.as_str(), "mkv" | "webm") { "0:V" } else { "0:v" }, "0:a", "0:s?"];
    if job.ext == "mkv" {
        maps.push("0:t?");
    }
    for map in maps {
        args.extend(["-map".to_string(), map.to_string()]);
    }
    args.extend(["-c", "copy"].map(String::from));
    if job.shift > 0.0 && matches!(job.ext.as_str(), "avi" | "divx") {
        args.extend(["-af".to_string(), format!("adelay={:.0}:all=1", job.shift * 1000.0)]);
        for (i, track) in job.tracks.iter().enumerate() {
            let (name, bitrate) = encoder(&job.ext, track);
            args.extend([format!("-c:a:{i}"), name]);
            if !bitrate.is_empty() {
                args.extend([format!("-b:a:{i}"), bitrate]);
            }
        }
    } else if job.shift > 0.0 {
        args.extend(["-bsf:a".to_string(), format!("setts=ts=TS+{:.3}/TB", job.shift)]);
    } else {
        let early = -job.shift;
        args.extend(["-bsf:a".to_string(), format!("noise=drop='lt(pts*tb\\,{early:.3})',setts=ts=TS-{early:.3}/TB")]);
    }
    args.push(job.out_file.to_string_lossy().to_string());
    args
}

fn explain(output: &str, source_exists: bool) -> &'static str {
    if !source_exists {
        "The video was moved or deleted. Open it again from its new place."
    } else if output.contains("No space left") {
        "The disk is full."
    } else if output.contains("Permission denied") || output.contains("Read-only file system") {
        "HybridCut can't save in this folder. Choose another one."
    } else if output.contains("Invalid data found") || output.contains("moov atom not found") {
        "This video is damaged or incomplete. Copy or download it again."
    } else {
        "The video could not be saved. Command History has the details."
    }
}

async fn save(
    job: Job,
    duration: f64,
    cancelled: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
    unfinished: Rc<RefCell<Vec<PathBuf>>>,
    progress: Signal<f64>,
) -> Result<bool, String> {
    unfinished.borrow_mut().push(job.out_file.clone());
    let args = build_args(&job);
    let log_id = crate::media::command_log::start_command(
        "Fix Audio / Video Sync",
        &crate::media::cutter::get_ffmpeg_path().to_string_lossy(),
        &args,
        args.last().cloned(),
    );
    let result = run_step(&args, duration, (0.0, 1.0), &child_pid, progress).await;
    if cancelled.load(Ordering::Relaxed) {
        crate::media::command_log::fail_command(&log_id, "Cancelled", None);
        return Ok(false);
    }
    if let Err(output) = result {
        let message = explain(&output, Path::new(&job.source).exists());
        crate::media::command_log::fail_command(&log_id, message, Some(output));
        return Err(message.to_string());
    }
    crate::media::command_log::complete_command(&log_id, Some(format!("Saved to {}", job.out_file.display())));
    unfinished.borrow_mut().clear();
    Ok(true)
}

#[component]
pub fn SyncModal(video: VideoMetadata, on_close: EventHandler<()>) -> Element {
    let source = Path::new(&video.file_path);
    let ext = source.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_else(|| "mkv".to_string());
    let default_name =
        format!("{}_synced", source.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
    let tracks: Vec<Track> = Track::all(&video);
    let has_audio = !tracks.is_empty();

    let shift = use_signal(|| "0".to_string());
    let mut name = use_signal(|| default_name.clone());
    let mut folder = use_signal(|| source.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default());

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

    let read_shift = move || {
        shift.read().trim().replace(',', ".").parse::<f64>().ok().filter(|s| s.is_finite() && s.abs() <= 600.0)
    };
    use_effect(move || {
        if let Some(value) = read_shift() {
            let _ = dioxus::document::eval(&format!("if (window.__hcSyncShift) window.__hcSyncShift({value:.3});"));
        }
    });
    let value = read_shift();
    let working = *is_working.read();
    let hint = match value {
        None => "Type a number, for example 0.3 or -0.3".to_string(),
        Some(v) if v > 0.0 => format!("The sound comes {v} seconds later"),
        Some(v) if v < 0.0 => format!("The sound comes {} seconds earlier", -v),
        _ => "Sound before the picture? Go up. Sound after the picture? Go down".to_string(),
    };

    let start = {
        let (cancelled, child_pid, unfinished) = (cancelled.clone(), child_pid.clone(), unfinished.clone());
        let (video, ext) = (video.clone(), ext.clone());
        move |_| {
            let Some(shift) = value.filter(|v| *v != 0.0) else { return };
            if name.peek().trim().is_empty() {
                name.set(default_name.clone());
            }
            let out_file = crate::media::cutter::free_output_path(&folder.peek(), &sanitize_filename(&name.peek()), &ext);
            let job = Job {
                source: video.file_path.clone(),
                ext: ext.clone(),
                tracks: tracks.clone(),
                shift,
                out_file: out_file.clone(),
            };
            cancelled.store(false, Ordering::Relaxed);
            is_working.set(true);
            progress.set(0.0);
            error_msg.set(None);
            saved_path.set(None);
            crate::media::taskbar::start_standalone("Fix Audio / Video Sync");
            let duration = video.duration;
            let (cancelled, child_pid, unfinished) = (cancelled.clone(), child_pid.clone(), unfinished.clone());
            spawn(async move {
                match save(job, duration, cancelled, child_pid, unfinished.clone(), progress).await {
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

    let port = crate::media::server::SERVER_PORT.load(Ordering::Relaxed);
    let has_video = if video.video_codec.is_empty() || video.video_codec == "none" { 0 } else { 1 };
    let base = format!(
        "http://127.0.0.1:{port}/stream?path={}&video={has_video}&audio=1",
        urlencoding::encode(&video.file_path)
    );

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
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Fix Audio / Video Sync" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Moves the sound until it matches the picture. The picture is not re-encoded" }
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
                    if has_audio {
                        div { class: "space-y-2",
                            div {
                                id: "hc-sync-box",
                                class: "relative w-full bg-black rounded-md overflow-hidden cursor-pointer",
                                style: "height: min(300px, 38vh);",
                                "data-base": "{base}",
                                "data-length": "{video.duration}",
                                onmounted: move |_| {
                                    let _ = dioxus::document::eval(PLAYER);
                                },
                                for layer in [2, 1] {
                                    video {
                                        key: "{layer}",
                                        class: "absolute inset-0 w-full h-full object-contain bg-black",
                                        style: "z-index: {layer};",
                                        playsinline: true,
                                    }
                                }
                            }
                            div { class: "flex items-center gap-3",
                                button { id: "hc-sync-play", r#type: "button", class: "{small_button}", style: "width: 64px;", "Play" }
                                input {
                                    id: "hc-sync-bar",
                                    r#type: "range",
                                    min: "0",
                                    max: "{video.duration}",
                                    step: "0.1",
                                    class: "flex-1 accent-teal-500 cursor-pointer",
                                }
                                span { id: "hc-sync-time", class: "text-xs text-zinc-400 tabular-nums shrink-0", "00:00:00" }
                            }
                        }
                    }
                    div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                        Row { label: "Move the sound", hint: "{hint}",
                            NumberField { value: shift, step: 0.05, min: -600.0 }
                            span { class: "text-xs text-zinc-400", "seconds" }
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
                        ToolProgressBar { label: "Saving the video", progress: *progress.read(), detail: None }
                    } else if let Some(err) = error_msg.read().as_ref() {
                        p { class: "text-xs text-rose-300 select-text", "{err}" }
                    } else if !has_audio {
                        p { class: "text-xs text-zinc-400", "This video has no audio." }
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
                            disabled: working || !has_audio || value.is_none_or(|v| v == 0.0),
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

    fn args(ext: &str, shift: f64) -> String {
        build_args(&Job {
            source: format!("in.{ext}"),
            ext: ext.to_string(),
            tracks: vec![Track { codec: "mp3".into(), channels: 2, rate: 48000 }],
            shift,
            out_file: format!("out.{ext}").into(),
        })
        .join(" ")
    }

    #[test]
    fn moves_the_sound_without_encoding_it() {
        assert!(args("mp4", 0.3).ends_with("-map 0:v -map 0:a -map 0:s? -c copy -bsf:a setts=ts=TS+0.300/TB out.mp4"));
        assert!(args("mkv", -0.3).contains("-map 0:t? -c copy -bsf:a noise=drop='lt(pts*tb\\,0.300)',setts=ts=TS-0.300/TB"));
        assert!(args("avi", -0.3).contains("-bsf:a noise="));
        assert!(args("avi", 0.3).contains("-af adelay=300:all=1 -c:a:0 libmp3lame -b:a:0 256k"));
    }

    #[test]
    fn errors_say_what_happened() {
        assert_eq!(explain("No space left on device", true), "The disk is full.");
        assert!(explain("anything", false).contains("moved or deleted"));
        assert!(explain("Permission denied", true).contains("another one"));
    }
}
