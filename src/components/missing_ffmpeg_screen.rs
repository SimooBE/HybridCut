use dioxus::prelude::*;
use crate::media::bin_resolver::FfmpegDetectionResult;

#[component]
pub fn MissingFfmpegScreen(
    detection: FfmpegDetectionResult,
    on_refresh: EventHandler<()>,
    on_open_settings: EventHandler<()>,
    on_apply_custom_paths: EventHandler<(String, String)>,
) -> Element {
    let mut custom_ffmpeg = use_signal(|| crate::media::bin_resolver::get_custom_ffmpeg_path().unwrap_or_default());
    let mut custom_ffprobe = use_signal(|| crate::media::bin_resolver::get_custom_ffprobe_path().unwrap_or_default());
    let is_checking = use_signal(|| false);

    let on_browse_ffmpeg = {
        let mut custom_ffmpeg = custom_ffmpeg.clone();
        move |_| {
            spawn(async move {
                let mut dialog = rfd::AsyncFileDialog::new().set_title("Locate custom FFmpeg binary");
                #[cfg(windows)]
                {
                    dialog = dialog.add_filter("FFmpeg Binary (*.exe)", &["exe"]);
                }
                dialog = dialog.add_filter("All Files (*.*)", &["*"]);

                if let Some(file) = dialog.pick_file().await {
                    let path = file.path().to_string_lossy().to_string();
                    custom_ffmpeg.set(path);
                }
            });
        }
    };

    let on_browse_ffprobe = {
        let mut custom_ffprobe = custom_ffprobe.clone();
        move |_| {
            spawn(async move {
                let mut dialog = rfd::AsyncFileDialog::new().set_title("Locate custom FFprobe binary");
                #[cfg(windows)]
                {
                    dialog = dialog.add_filter("FFprobe Binary (*.exe)", &["exe"]);
                }
                dialog = dialog.add_filter("All Files (*.*)", &["*"]);

                if let Some(file) = dialog.pick_file().await {
                    let path = file.path().to_string_lossy().to_string();
                    custom_ffprobe.set(path);
                }
            });
        }
    };

    let on_click_apply = {
        let on_apply_custom_paths = on_apply_custom_paths.clone();
        let custom_ffmpeg = custom_ffmpeg.clone();
        let custom_ffprobe = custom_ffprobe.clone();
        move |_| {
            on_apply_custom_paths.call((custom_ffmpeg.read().clone(), custom_ffprobe.read().clone()));
        }
    };

    let on_click_refresh = {
        let on_refresh = on_refresh.clone();
        let mut is_checking = is_checking.clone();
        move |_| {
            is_checking.set(true);
            on_refresh.call(());
            spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                is_checking.set(false);
            });
        }
    };

    rsx! {
        div { class: "flex flex-col items-center justify-center min-h-screen w-screen p-6 bg-zinc-950 text-zinc-100 font-sans select-none overflow-y-auto",
            div {
                class: "w-full bg-[#18191d] border border-zinc-800 rounded-lg shadow-2xl overflow-hidden flex flex-col my-auto",
                style: "max-width: 560px;",

                div { class: "p-6 space-y-5 text-xs",
                    div {
                        h1 { class: "text-base font-semibold text-zinc-100", "FFmpeg not found" }
                        p { class: "text-zinc-400 leading-relaxed mt-1.5",
                            "HybridCut needs ffmpeg.exe and ffprobe.exe to open, cut and export videos. Put both in the app's resources folder or on your system PATH, or choose them below."
                        }
                    }

                    div { class: "space-y-3",
                        div {
                            div { class: "flex justify-between items-center gap-3",
                                span { class: "font-medium text-zinc-200", "FFmpeg" }
                                if detection.has_ffmpeg {
                                    span { class: "text-zinc-300", "Found ({detection.version})" }
                                } else {
                                    span { class: "text-rose-400", "Not found" }
                                }
                            }
                            p { class: "text-zinc-500 mt-0.5 break-all select-text", "{detection.ffmpeg_path}" }
                        }
                        div {
                            div { class: "flex justify-between items-center gap-3",
                                span { class: "font-medium text-zinc-200", "FFprobe" }
                                if detection.has_ffprobe {
                                    span { class: "text-zinc-300", "Found" }
                                } else {
                                    span { class: "text-rose-400", "Not found" }
                                }
                            }
                            p { class: "text-zinc-500 mt-0.5 break-all select-text", "{detection.ffprobe_path}" }
                        }
                    }

                    div { class: "pt-4 border-t border-zinc-800 space-y-3",
                        div {
                            p { class: "font-medium text-zinc-200", "Custom paths" }
                            p { class: "text-zinc-500 mt-0.5", "Leave empty to use the bundled files." }
                        }
                        div { class: "flex gap-2",
                            input {
                                r#type: "text",
                                value: "{custom_ffmpeg}",
                                placeholder: if cfg!(windows) { "FFmpeg, e.g. C:\\ffmpeg\\bin\\ffmpeg.exe" } else { "FFmpeg, e.g. /usr/bin/ffmpeg" },
                                oninput: move |e| custom_ffmpeg.set(e.value()),
                                class: "min-w-0 flex-1 bg-zinc-950 border border-zinc-700 rounded-md px-3 py-1.5 text-xs text-zinc-200 focus:outline-none focus:border-teal-500",
                            }
                            button {
                                r#type: "button",
                                onclick: on_browse_ffmpeg,
                                class: "px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium cursor-pointer transition-colors shrink-0",
                                "Browse"
                            }
                        }
                        div { class: "flex gap-2",
                            input {
                                r#type: "text",
                                value: "{custom_ffprobe}",
                                placeholder: if cfg!(windows) { "FFprobe (optional), e.g. C:\\ffmpeg\\bin\\ffprobe.exe" } else { "FFprobe (optional), e.g. /usr/bin/ffprobe" },
                                oninput: move |e| custom_ffprobe.set(e.value()),
                                class: "min-w-0 flex-1 bg-zinc-950 border border-zinc-700 rounded-md px-3 py-1.5 text-xs text-zinc-200 focus:outline-none focus:border-teal-500",
                            }
                            button {
                                r#type: "button",
                                onclick: on_browse_ffprobe,
                                class: "px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium cursor-pointer transition-colors shrink-0",
                                "Browse"
                            }
                        }
                        div { class: "flex justify-end",
                            button {
                                r#type: "button",
                                onclick: on_click_apply,
                                class: "px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium cursor-pointer transition-colors",
                                "Save and test"
                            }
                        }
                    }
                }

                div { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex items-center justify-between",
                    button {
                        r#type: "button",
                        onclick: move |_| on_open_settings.call(()),
                        class: "px-3 py-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                        "Open settings"
                    }
                    button {
                        r#type: "button",
                        onclick: on_click_refresh,
                        class: "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-[#e2ff22] hover:bg-[#a7cb12] text-black cursor-pointer",
                        if *is_checking.read() {
                            "Checking..."
                        } else {
                            "Check again"
                        }
                    }
                }
            }
        }
    }
}
