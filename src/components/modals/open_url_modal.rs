use dioxus::prelude::*;
use std::path::Path;

use crate::media::downloader::{
    cancel_current_download, clean_stream_title, download_stream, DownloadProgress,
};

fn get_default_download_dir(preferred: Option<&str>) -> String {
    if let Some(p) = preferred {
        let trimmed = p.trim();
        if !trimmed.is_empty() && Path::new(trimmed).is_dir() {
            return trimmed.to_string();
        }
    }
    #[cfg(windows)]
    {
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let videos = Path::new(&profile).join("Videos");
            if videos.is_dir() {
                return videos.to_string_lossy().to_string();
            }
            let downloads = Path::new(&profile).join("Downloads");
            if downloads.is_dir() {
                return downloads.to_string_lossy().to_string();
            }
            return profile;
        }
    }
    #[cfg(not(windows))]
    {
        if let Ok(home) = std::env::var("HOME") {
            let videos = Path::new(&home).join(crate::state::videos_folder_name());
            if videos.is_dir() {
                return videos.to_string_lossy().to_string();
            }
            let downloads = Path::new(&home).join("Downloads");
            if downloads.is_dir() {
                return downloads.to_string_lossy().to_string();
            }
            return home;
        }
    }
    ".".to_string()
}

fn resolve_unique_path(dir: &str, title: &str, ext: &str) -> String {
    let base = format!("Downloaded - {}", title);
    crate::media::cutter::free_output_path(dir, &base, ext)
        .to_string_lossy()
        .to_string()
}

fn format_duration(seconds: f64) -> String {
    if seconds <= 0.0 || seconds.is_nan() {
        return "00:00:00".to_string();
    }
    let total_secs = seconds.floor() as u64;
    let s = total_secs % 60;
    let m = (total_secs / 60) % 60;
    let h = total_secs / 3600;
    format!("{:02}:{:02}:{:02}", h, m, s)
}

fn format_file_size(bytes: u64) -> String {
    if bytes == 0 {
        return "0 MB".to_string();
    }
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{} B", bytes)
    }
}

#[component]
pub fn OpenUrlModal(
    #[props(default)] default_dir: Option<String>,
    on_submit: EventHandler<String>,
    on_close: EventHandler<()>,
) -> Element {
    let mut url_input = use_signal(String::new);
    let mut output_dir = use_signal(|| get_default_download_dir(default_dir.as_deref()));
    let mut is_downloading = use_signal(|| false);
    let mut progress = use_signal(|| None::<DownloadProgress>);
    let mut error_msg = use_signal(|| None::<String>);

    let handle_close = {
        let on_close = on_close.clone();
        move || {
            if *is_downloading.read() {
                cancel_current_download();
                is_downloading.set(false);
            }
            on_close.call(());
        }
    };

    let handle_paste = move |_| {
        if *is_downloading.read() {
            return;
        }
        if let Ok(mut cb) = arboard::Clipboard::new() {
            if let Ok(text) = cb.get_text() {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    url_input.set(trimmed.to_string());
                    error_msg.set(None);
                }
            }
        }
    };

    let handle_clear = move |_| {
        if *is_downloading.read() {
            return;
        }
        url_input.set(String::new());
        error_msg.set(None);
    };

    let handle_browse = move |_| {
        if *is_downloading.read() {
            return;
        }
        spawn(async move {
            if let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await {
                output_dir.set(folder.path().to_string_lossy().to_string());
            }
        });
    };

    let start_download = {
        let on_submit = on_submit.clone();
        move || {
            let url = url_input.read().trim().to_string();
            if url.is_empty() {
                error_msg.set(Some("Please enter a video or stream URL.".to_string()));
                return;
            }
            if !url.starts_with("http://")
                && !url.starts_with("https://")
                && !url.starts_with("rtsp://")
            {
                error_msg.set(Some(
                    "URL must start with http://, https://, or rtsp://".to_string(),
                ));
                return;
            }

            let dir = if output_dir.read().trim().is_empty() {
                get_default_download_dir(None)
            } else {
                output_dir.read().trim().to_string()
            };

            let title = clean_stream_title(&url);
            let out_file = resolve_unique_path(&dir, &title, "mkv");

            is_downloading.set(true);
            error_msg.set(None);
            crate::media::taskbar::start_standalone("Stream Downloader");
            progress.set(Some(DownloadProgress {
                progress: 0.0,
                current_time: 0.0,
                total_duration: 0.0,
                speed: String::new(),
                file_size: 0,
                status_text: "Downloading".to_string(),
            }));

            let (prog_tx, mut prog_rx) = tokio::sync::mpsc::unbounded_channel::<DownloadProgress>();
            let (res_tx, mut res_rx) =
                tokio::sync::mpsc::unbounded_channel::<Result<crate::media::downloader::DownloadResult, String>>();

            // Spawn listener for live progress updates
            spawn(async move {
                while let Some(p) = prog_rx.recv().await {
                    crate::media::taskbar::set_standalone_progress(p.progress / 100.0);
                    progress.set(Some(p));
                }
            });

            // Spawn listener for download completion result
            let on_submit = on_submit.clone();
            spawn(async move {
                if let Some(res) = res_rx.recv().await {
                    is_downloading.set(false);
                    match res {
                        Ok(result) => {
                            crate::media::taskbar::complete();
                            on_submit.call(result.output_path);
                        }
                        Err(err) => {
                            crate::media::taskbar::set_error();
                            error_msg.set(Some(err));
                        }
                    }
                }
            });

            // Run download asynchronously on Tokio thread pool
            tokio::spawn(async move {
                let res = download_stream(&url, &out_file, move |p| {
                    let _ = prog_tx.send(p);
                })
                .await;
                let _ = res_tx.send(res);
            });
        }
    };

    let handle_cancel_download = move |_| {
        cancel_current_download();
        crate::media::taskbar::clear();
        is_downloading.set(false);
        error_msg.set(Some("Download cancelled by user.".to_string()));
    };

    let cur_prog = progress.read().clone();
    let is_dl = *is_downloading.read();

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 select-none",
            onclick: {
                let mut hc = handle_close.clone();
                move |_| hc()
            },
            div {
                class: "bg-[#18191d] border border-zinc-700/80 rounded-xl max-w-2xl w-full shadow-2xl overflow-hidden flex flex-col max-h-[90vh]",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-6 py-4 border-b border-zinc-800 flex items-center justify-between shrink-0",
                    div {
                        h2 { class: "text-base font-semibold text-zinc-100", "Open URL" }
                        p { class: "text-xs text-zinc-400 mt-0.5",
                            "Download and open stream or direct video URL directly in HybridCut."
                        }
                    }
                    button {
                        r#type: "button",
                        class: "p-1.5 text-zinc-400 hover:text-zinc-200 hover:bg-zinc-800 rounded-lg transition cursor-pointer",
                        onclick: {
                            let mut hc = handle_close.clone();
                            move |_| hc()
                        },
                        title: "Close",
                        svg { class: "w-5 h-5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "p-6 space-y-5 text-sm text-zinc-300 overflow-y-auto flex-1",

                    div { class: "space-y-2",
                        div { class: "flex items-center justify-between",
                            label { class: "text-sm font-semibold text-zinc-100", "Video or Stream URL" }
                            div { class: "flex items-center gap-1.5",
                                button {
                                    r#type: "button",
                                    disabled: is_dl,
                                    onclick: handle_paste,
                                    class: "px-2.5 py-1 rounded-md text-xs font-semibold bg-zinc-800 hover:bg-zinc-700 text-zinc-300 flex items-center gap-1.5 transition disabled:opacity-40 cursor-pointer border border-zinc-700/60",
                                    svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                        rect { width: "8", height: "4", x: "8", y: "2", rx: "1", ry: "1" }
                                        path { d: "M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2" }
                                    }
                                    span { "Paste" }
                                }
                                if !url_input.read().is_empty() {
                                    button {
                                        r#type: "button",
                                        disabled: is_dl,
                                        onclick: handle_clear,
                                        class: "px-2.5 py-1 rounded-md text-xs font-semibold bg-zinc-800 hover:bg-zinc-700 text-zinc-300 flex items-center gap-1.5 transition disabled:opacity-40 cursor-pointer border border-zinc-700/60",
                                        svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                                        }
                                        span { "Clear" }
                                    }
                                }
                            }
                        }

                        input {
                            r#type: "text",
                            placeholder: "Paste video or stream URL here (e.g. https://.../playlist.m3u8)",
                            value: "{url_input}",
                            disabled: is_dl,
                            oninput: move |e| {
                                error_msg.set(None);
                                url_input.set(e.value());
                            },
                            onkeydown: {
                                let mut start_dl = start_download.clone();
                                move |e: KeyboardEvent| {
                                    if e.key() == Key::Enter && !is_dl {
                                        start_dl();
                                    }
                                }
                            },
                            class: "w-full bg-[#101115] border border-zinc-700/80 rounded-lg px-3.5 py-2.5 text-zinc-100 text-xs focus:outline-none focus:border-teal-500 disabled:opacity-50 transition",
                        }
                        p { class: "text-[11px] text-zinc-500",
                            "Supports HLS (.m3u8), DASH (.mpd), MP4, MKV, WebM, and RTSP streams via lossless stream-copy."
                        }
                    }

                    div { class: "space-y-2",
                        div { class: "flex items-center justify-between",
                            label { class: "text-sm font-semibold text-zinc-100", "Save to Folder" }
                            span { class: "text-xs text-zinc-400", "Saved as: Downloaded - [Name].mkv" }
                        }
                        div { class: "flex gap-2",
                            input {
                                r#type: "text",
                                value: "{output_dir}",
                                disabled: is_dl,
                                oninput: move |e| output_dir.set(e.value()),
                                placeholder: "Destination download folder",
                                class: "min-w-0 flex-1 bg-[#101115] border border-zinc-700/80 rounded-lg px-3.5 py-2 text-zinc-100 text-xs focus:outline-none focus:border-teal-500 disabled:opacity-50 transition",
                            }
                            button {
                                r#type: "button",
                                disabled: is_dl,
                                onclick: handle_browse,
                                class: "px-3.5 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-lg transition flex items-center gap-1.5 text-xs font-semibold disabled:opacity-50 cursor-pointer border border-zinc-700/60 shrink-0",
                                svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    path { d: "m6 14 1.45-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.55 6a2 2 0 0 1-1.94 1.5H4a2 2 0 0 1-2-2V5c0-1.1.9-2 2-2h3.93a2 2 0 0 1 1.66.9l.82 1.2a2 2 0 0 0 1.66.9H18a2 2 0 0 1 2 2v2" }
                                }
                                span { "Browse" }
                            }
                        }
                    }

                    if is_dl {
                        if let Some(prog) = cur_prog.as_ref() {
                            div { class: "bg-zinc-950/90 border border-teal-500/40 rounded-lg p-4 space-y-3",
                                div { class: "flex items-center justify-between text-xs",
                                    div { class: "flex items-center gap-2",
                                        div { class: "w-2 h-2 rounded-full bg-teal-400 animate-pulse" }
                                        span { class: "font-semibold text-zinc-200", "{prog.status_text}..." }
                                    }
                                    span { class: "font-semibold text-zinc-100", "{prog.progress:.1}%" }
                                }

                                div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                                    div {
                                        class: "h-full rounded-full bg-teal-500 transition-all duration-300",
                                        style: "width: {prog.progress.clamp(0.0, 100.0)}%",
                                    }
                                }

                                div { class: "flex items-center justify-between text-xs text-zinc-400 pt-0.5",
                                    span {
                                        "{format_duration(prog.current_time)}"
                                        if prog.total_duration > 0.0 {
                                            " / {format_duration(prog.total_duration)}"
                                        }
                                    }
                                    span {
                                        title: "Downloaded file size",
                                        "{format_file_size(prog.file_size)}"
                                    }
                                }
                            }
                        }
                    }

                    if let Some(err) = error_msg.read().as_ref() {
                        div { class: "bg-[#101115] border border-zinc-800 rounded-lg p-3.5 text-rose-300 text-xs flex items-start gap-2.5",
                            svg { class: "w-4 h-4 shrink-0 mt-0.5 text-rose-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                circle { cx: "12", cy: "12", r: "10" }
                                line { x1: "12", y1: "8", x2: "12", y2: "12" }
                                line { x1: "12", y1: "16", x2: "12.01", y2: "16" }
                            }
                            div { class: "space-y-1 overflow-hidden",
                                span { class: "font-semibold block text-rose-200", "Unable to download stream" }
                                p { class: "text-xs text-rose-300/90 leading-relaxed whitespace-pre-wrap break-all", "{err}" }
                            }
                        }
                    }
                }

                div { class: "px-6 py-4 border-t border-zinc-800 bg-[#141519] flex items-center justify-between shrink-0",
                    span { class: "text-xs text-zinc-400 font-medium",
                        "Format: MKV • Lossless Stream-Copy"
                    }

                    div { class: "flex items-center gap-2",
                        if is_dl {
                            button {
                                r#type: "button",
                                onclick: handle_cancel_download,
                                class: "px-5 py-2 bg-rose-600 hover:bg-rose-500 text-white rounded-md text-xs font-bold transition shadow-sm cursor-pointer",
                                "Cancel Download"
                            }
                        } else {
                            button {
                                r#type: "button",
                                onclick: {
                                    let mut hc = handle_close.clone();
                                    move |_| hc()
                                },
                                class: "px-4 py-2 text-zinc-400 hover:text-zinc-200 text-xs font-semibold transition cursor-pointer",
                                "Cancel"
                            }

                            button {
                                r#type: "button",
                                disabled: url_input.read().trim().is_empty(),
                                onclick: {
                                    let mut start_dl = start_download.clone();
                                    move |_| start_dl()
                                },
                                class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black disabled:bg-zinc-800 disabled:text-zinc-500 disabled:border-zinc-700 disabled:opacity-40 disabled:cursor-not-allowed rounded-md text-xs font-bold transition cursor-pointer shadow-sm",
                                "Import"
                            }
                        }
                    }
                }
            }
        }
    }
}
