use dioxus::prelude::*;

#[component]
pub fn Toggle(on: bool, on_change: EventHandler<bool>) -> Element {
    rsx! {
        label { class: "relative inline-flex items-center cursor-pointer shrink-0",
            input {
                r#type: "checkbox",
                checked: on,
                onchange: move |_| on_change.call(!on),
                class: "sr-only peer",
            }
            div {
                class: "w-9 h-5 bg-zinc-700 peer-focus:outline-hidden rounded-full peer peer-checked:after:translate-x-full peer-checked:after:border-white after:content-[''] after:absolute after:top-[2px] after:left-[2px] after:bg-white after:border-zinc-300 after:border after:rounded-full after:h-4 after:w-4 after:transition-all peer-checked:bg-[#a4cb1a]",
            }
        }
    }
}

/// Small segmented choice (2-3 options).
#[component]
pub fn Choice(options: Vec<(String, String)>, value: String, on_change: EventHandler<String>) -> Element {
    rsx! {
        div { class: "inline-flex shrink-0 rounded-md border border-zinc-700 p-0.5",
            for (val, label) in options.into_iter() {
                {
                    let selected = val == value;
                    let v = val.clone();
                    rsx! {
                        button {
                            key: "{val}",
                            r#type: "button",
                            onclick: move |_| on_change.call(v.clone()),
                            class: if selected {
                                "px-3 py-1 rounded text-[11px] font-medium bg-zinc-700 text-zinc-100 cursor-pointer"
                            } else {
                                "px-3 py-1 rounded text-[11px] text-zinc-400 hover:text-zinc-200 transition cursor-pointer"
                            },
                            "{label}"
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn GeneralTab(
    default_export_dir: String,
    on_change_default_export_dir: EventHandler<String>,
    autosave_enabled: bool,
    on_change_autosave_enabled: EventHandler<bool>,
    taskbar_progress_enabled: bool,
    on_change_taskbar_progress_enabled: EventHandler<bool>,
    notifications_enabled: bool,
    on_change_notifications_enabled: EventHandler<bool>,
    custom_ffmpeg_path: String,
    on_change_custom_ffmpeg_path: EventHandler<String>,
    custom_ffprobe_path: String,
    on_change_custom_ffprobe_path: EventHandler<String>,
    keep_source_file_date: bool,
    on_change_keep_source_file_date: EventHandler<bool>,
    confirm_close_unsaved: bool,
    on_change_confirm_close_unsaved: EventHandler<bool>,
    chapter_import: String,
    on_change_chapter_import: EventHandler<String>,
    auto_update: bool,
    on_change_auto_update: EventHandler<bool>,
    hevc_system_decoder: bool,
    on_change_hevc_system_decoder: EventHandler<bool>,
    hcut_save_location: String,
    on_change_hcut_save_location: EventHandler<String>,
    hcut_custom_dir: String,
    on_change_hcut_custom_dir: EventHandler<String>,
    snapshot_format: String,
    on_change_snapshot_format: EventHandler<String>,
    snapshot_jpeg_quality: u32,
    on_change_snapshot_jpeg_quality: EventHandler<u32>,
) -> Element {
    let on_browse_export = move |_| {
        let cb = on_change_default_export_dir;
        spawn(async move {
            if let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await {
                let path = folder.path().to_string_lossy().to_string();
                cb.call(path);
            }
        });
    };

    let on_browse_project_dir = move |_| {
        let cb = on_change_hcut_custom_dir;
        spawn(async move {
            if let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await {
                cb.call(folder.path().to_string_lossy().to_string());
            }
        });
    };
    let project_location = if hcut_save_location == "custom" { "custom" } else { "video" };

    let on_browse_ffmpeg = move |_| {
        let cb = on_change_custom_ffmpeg_path;
        spawn(async move {
            let mut dialog = rfd::AsyncFileDialog::new()
                .set_title("Select Custom FFmpeg Executable");
            #[cfg(windows)]
            {
                dialog = dialog.add_filter("FFmpeg Binary (*.exe)", &["exe"]);
            }
            dialog = dialog.add_filter("All Files (*.*)", &["*"]);

            if let Some(file) = dialog.pick_file().await {
                let path = file.path().to_string_lossy().to_string();
                cb.call(path);
            }
        });
    };

    let on_browse_ffprobe = move |_| {
        let cb = on_change_custom_ffprobe_path;
        spawn(async move {
            let mut dialog = rfd::AsyncFileDialog::new()
                .set_title("Select Custom FFprobe Executable");
            #[cfg(windows)]
            {
                dialog = dialog.add_filter("FFprobe Binary (*.exe)", &["exe"]);
            }
            dialog = dialog.add_filter("All Files (*.*)", &["*"]);

            if let Some(file) = dialog.pick_file().await {
                let path = file.path().to_string_lossy().to_string();
                cb.call(path);
            }
        });
    };

    rsx! {
        div { class: "space-y-6 text-xs",
            section {
                p { class: "block text-[12px] font-semibold text-zinc-100 mb-2.5", "Export" }
                div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                    div { class: "px-4 py-3 space-y-2",
                        p { class: "text-[12px] text-zinc-100", "Default export folder" }
                        div { class: "flex gap-2",
                            input {
                                r#type: "text",
                                value: "{default_export_dir}",
                                placeholder: "Videos folder",
                                oninput: move |e| on_change_default_export_dir.call(e.value()),
                                class: "min-w-0 flex-1 bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500",
                            }
                            button { r#type: "button", onclick: on_browse_export, class: "shrink-0 px-3 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer", "Browse" }
                        }
                        p { class: "text-[11px] text-zinc-500", "Used when no folder is chosen in the export panel." }
                    }
                    div { class: "px-4 py-3 flex items-center justify-between gap-4",
                        div {
                            p { class: "text-[12px] text-zinc-100", "Keep the source file's date" }
                            p { class: "text-[11px] text-zinc-500 mt-0.5", "Exported files get the source video's modified date instead of the export time." }
                        }
                        Toggle { on: keep_source_file_date, on_change: move |val| on_change_keep_source_file_date.call(val) }
                    }
                }
            }

            section {
                p { class: "block text-[12px] font-semibold text-zinc-100 mb-2.5", "Editing" }
                div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                    div { class: "px-4 py-3 flex items-center justify-between gap-4",
                        div {
                            p { class: "text-[12px] text-zinc-100", "Autosave" }
                            p { class: "text-[11px] text-zinc-500 mt-0.5", "Saves each video's project 1 second after every change and opens it again with the video." }
                        }
                        Toggle { on: autosave_enabled, on_change: move |val| on_change_autosave_enabled.call(val) }
                    }
                    div { class: "px-4 py-3 space-y-2",
                        div { class: "flex items-center justify-between gap-4",
                            div {
                                p { class: "text-[12px] text-zinc-100", "Project files" }
                                p { class: "text-[11px] text-zinc-500 mt-0.5", "Where each video's project file (.hcut) is kept." }
                            }
                            Choice {
                                options: vec![
                                    ("video".to_string(), "Next to the video".to_string()),
                                    ("custom".to_string(), "Custom folder".to_string()),
                                ],
                                value: project_location.to_string(),
                                on_change: move |val| on_change_hcut_save_location.call(val),
                            }
                        }
                        if project_location == "custom" {
                            div { class: "flex gap-2",
                                input {
                                    r#type: "text",
                                    value: "{hcut_custom_dir}",
                                    placeholder: "Choose a folder",
                                    oninput: move |e| on_change_hcut_custom_dir.call(e.value()),
                                    class: "min-w-0 flex-1 bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500",
                                }
                                button { r#type: "button", onclick: on_browse_project_dir, class: "shrink-0 px-3 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer", "Browse" }
                            }
                        }
                    }
                    div { class: "px-4 py-3 flex items-center justify-between gap-4",
                        div {
                            p { class: "text-[12px] text-zinc-100", "Ask before closing" }
                            p { class: "text-[11px] text-zinc-500 mt-0.5", "Confirm before HybridCut closes with unsaved project changes." }
                        }
                        Toggle { on: confirm_close_unsaved, on_change: move |val| on_change_confirm_close_unsaved.call(val) }
                    }
                    div { class: "px-4 py-3 flex items-center justify-between gap-4",
                        div {
                            p { class: "text-[12px] text-zinc-100", "Chapters as clips" }
                            p { class: "text-[11px] text-zinc-500 mt-0.5", "When a video with chapters is opened." }
                        }
                        Choice {
                            options: vec![
                                ("ask".to_string(), "Ask".to_string()),
                                ("always".to_string(), "Always".to_string()),
                                ("never".to_string(), "Never".to_string()),
                            ],
                            value: chapter_import.clone(),
                            on_change: move |val| on_change_chapter_import.call(val),
                        }
                    }
                }
            }

            section {
                p { class: "block text-[12px] font-semibold text-zinc-100 mb-2.5", "Snapshots" }
                div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                    div { class: "px-4 py-3 flex items-center justify-between gap-4",
                        div {
                            p { class: "text-[12px] text-zinc-100", "Format" }
                            p { class: "text-[11px] text-zinc-500 mt-0.5", "PNG is lossless. JPEG files are much smaller." }
                        }
                        Choice {
                            options: vec![
                                ("png".to_string(), "PNG".to_string()),
                                ("jpg".to_string(), "JPEG".to_string()),
                            ],
                            value: snapshot_format.clone(),
                            on_change: move |val| on_change_snapshot_format.call(val),
                        }
                    }
                    if snapshot_format == "jpg" {
                        div { class: "px-4 py-3 flex items-center justify-between gap-4",
                            div {
                                p { class: "text-[12px] text-zinc-100", "JPEG quality" }
                                p { class: "text-[11px] text-zinc-500 mt-0.5", "50 to 100%." }
                            }
                            div { class: "flex items-center gap-1.5 shrink-0",
                                input {
                                    r#type: "number",
                                    min: "50",
                                    max: "100",
                                    value: "{snapshot_jpeg_quality}",
                                    oninput: move |e| {
                                        if let Ok(v) = e.value().trim().parse::<u32>() {
                                            on_change_snapshot_jpeg_quality.call(v.min(100));
                                        }
                                    },
                                    class: "w-16 bg-zinc-900 border border-zinc-700 rounded-md px-2 py-1 text-zinc-200 text-xs focus:outline-none focus:border-teal-500",
                                }
                                span { class: "text-[11px] text-zinc-500", "%" }
                            }
                        }
                    }
                }
            }

            section {
                p { class: "block text-[12px] font-semibold text-zinc-100 mb-2.5", "Notifications" }
                div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                    if cfg!(windows) {
                        div { class: "px-4 py-3 flex items-center justify-between gap-4",
                            div {
                                p { class: "text-[12px] text-zinc-100", "Taskbar progress" }
                                p { class: "text-[11px] text-zinc-500 mt-0.5", "Show export progress on the taskbar icon." }
                            }
                            Toggle { on: taskbar_progress_enabled, on_change: move |val| on_change_taskbar_progress_enabled.call(val) }
                        }
                    }
                    div { class: "px-4 py-3 flex items-center justify-between gap-4",
                        div {
                            p { class: "text-[12px] text-zinc-100", if cfg!(windows) { "Windows notification" } else { "Notification" } }
                            p { class: "text-[11px] text-zinc-500 mt-0.5", "Notify when an export finishes while another window is active." }
                        }
                        Toggle { on: notifications_enabled, on_change: move |val| on_change_notifications_enabled.call(val) }
                    }
                }
            }

            section {
                p { class: "block text-[12px] font-semibold text-zinc-100 mb-2.5", "Playback" }
                div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                    div { class: "px-4 py-3 flex items-center justify-between gap-4",
                        div {
                            p { class: "text-[12px] text-zinc-100", "Play HEVC (H.265) with the system decoder" }
                            p { class: "text-[11px] text-zinc-500 mt-0.5", "Uses your graphics card. Turn off if HEVC videos stay black, show green frames or don't play: HybridCut then plays them itself. Applies to videos opened after the change." }
                        }
                        Toggle { on: hevc_system_decoder, on_change: move |val| on_change_hevc_system_decoder.call(val) }
                    }
                }
            }

            if crate::updater::CAN_INSTALL {
                section {
                    p { class: "block text-[12px] font-semibold text-zinc-100 mb-2.5", "Updates" }
                    div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                        div { class: "px-4 py-3 flex items-center justify-between gap-4",
                            div {
                                p { class: "text-[12px] text-zinc-100", "Install updates automatically" }
                                p { class: "text-[11px] text-zinc-500 mt-0.5", "New versions download in the background and are installed the next time HybridCut starts. When off, HybridCut asks first." }
                            }
                            Toggle { on: auto_update, on_change: move |val| on_change_auto_update.call(val) }
                        }
                    }
                }
            }

            section {
                p { class: "block text-[12px] font-semibold text-zinc-100 mb-2.5", "FFmpeg" }
                div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                    div { class: "px-4 py-3 space-y-2",
                        div { class: "flex items-center justify-between",
                            p { class: "text-[12px] text-zinc-100", "FFmpeg location" }
                            if !custom_ffmpeg_path.is_empty() {
                                {
                                    let cb = on_change_custom_ffmpeg_path;
                                    rsx! {
                                        button {
                                            r#type: "button",
                                            onclick: move |_| cb.call(String::new()),
                                            class: "text-[11px] text-zinc-400 hover:text-zinc-100 cursor-pointer transition",
                                            "Use bundled"
                                        }
                                    }
                                }
                            }
                        }
                        div { class: "flex gap-2",
                            input {
                                r#type: "text",
                                value: "{custom_ffmpeg_path}",
                                placeholder: if cfg!(windows) { "Bundled ffmpeg.exe" } else { "Bundled ffmpeg" },
                                oninput: move |e| on_change_custom_ffmpeg_path.call(e.value()),
                                class: "min-w-0 flex-1 bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500",
                            }
                            button { r#type: "button", onclick: on_browse_ffmpeg, class: "shrink-0 px-3 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer", "Browse" }
                        }
                    }
                    div { class: "px-4 py-3 space-y-2",
                        div { class: "flex items-center justify-between",
                            p { class: "text-[12px] text-zinc-100", "FFprobe location" }
                            if !custom_ffprobe_path.is_empty() {
                                {
                                    let cb = on_change_custom_ffprobe_path;
                                    rsx! {
                                        button {
                                            r#type: "button",
                                            onclick: move |_| cb.call(String::new()),
                                            class: "text-[11px] text-zinc-400 hover:text-zinc-100 cursor-pointer transition",
                                            "Use bundled"
                                        }
                                    }
                                }
                            }
                        }
                        div { class: "flex gap-2",
                            input {
                                r#type: "text",
                                value: "{custom_ffprobe_path}",
                                placeholder: if cfg!(windows) { "Bundled ffprobe.exe" } else { "Bundled ffprobe" },
                                oninput: move |e| on_change_custom_ffprobe_path.call(e.value()),
                                class: "min-w-0 flex-1 bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-zinc-200 text-xs focus:outline-none focus:border-teal-500",
                            }
                            button { r#type: "button", onclick: on_browse_ffprobe, class: "shrink-0 px-3 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer", "Browse" }
                        }
                    }
                }
                p { class: "text-[11px] text-zinc-500 mt-2", "Leave empty to use the bundled version. FFprobe is found automatically when it is next to FFmpeg." }
            }
        }
    }
}
