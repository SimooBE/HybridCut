use std::collections::HashMap;
use dioxus::prelude::*;
use crate::components::modals::settings_modal::types::{get_active_shortcut, format_shortcut_display};
use crate::state::HelpModalType;

#[component]
pub fn HelpModal(
    r#type: HelpModalType,
    #[props(default)]
    shortcuts: HashMap<String, String>,
    on_configure_shortcuts: Option<EventHandler<()>>,
    on_close: EventHandler<()>,
) -> Element {
    let get_display = |action_id: &str, _default: &str| -> String {
        let key = get_active_shortcut(action_id, &shortcuts);
        if !key.is_empty() {
            format_shortcut_display(&key)
        } else {
            "None".to_string()
        }
    };

    let server_port = crate::media::server::SERVER_PORT.load(std::sync::atomic::Ordering::SeqCst);
    let icon_url = format!("http://127.0.0.1:{}/icon.png", server_port);
    let app_version = env!("CARGO_PKG_VERSION");

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 select-none",
            onclick: move |_| on_close.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-700/80 rounded-lg max-w-2xl w-full shadow-2xl shadow-black/50 overflow-hidden flex flex-col max-h-[85vh]",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-5 py-3.5 border-b border-zinc-800 flex items-center justify-between bg-[#15161a]",
                    div {
                        if r#type == HelpModalType::Shortcuts {
                            h2 { class: "text-sm font-semibold text-zinc-100", "Keyboard Shortcuts" }
                            p { class: "mt-0.5 text-[11px] text-zinc-500", "Playback, editing, and workspace controls" }
                        } else {
                            h2 { class: "text-sm font-semibold text-zinc-100", "About" }
                        }
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| on_close.call(()),
                        class: "w-7 h-7 flex items-center justify-center text-zinc-500 hover:text-zinc-200 hover:bg-zinc-800 rounded-md transition cursor-pointer",
                        title: "Close",
                        svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "p-4 flex-1 overflow-y-auto text-xs space-y-4 bg-[#18191d]",
                    if r#type == HelpModalType::Shortcuts {
                        div { class: "space-y-3",
                            div { class: "grid grid-cols-2 gap-3 text-zinc-300",
                                div { class: "p-3 bg-[#101115] rounded-md border border-zinc-800 space-y-2",
                                    span { class: "font-semibold text-zinc-400 text-[10px] block pb-2 border-b border-zinc-800",
                                        "Playback & scrubbing"
                                    }
                                    div { class: "flex justify-between items-center",
                                        span { "Play / Pause" }
                                        kbd { class: "px-1.5 py-0.5 bg-[#1d1f24] border border-zinc-700 rounded-sm text-[10px] text-zinc-200",
                                            "{get_display(\"play_pause\", \"Space\")}"
                                        }
                                    }
                                    div { class: "flex justify-between items-center",
                                        span { "Seek Back / Forward" }
                                        kbd { class: "px-1.5 py-0.5 bg-[#1d1f24] border border-zinc-700 rounded-sm text-[10px] text-zinc-200",
                                            "{get_display(\"seek_backward\", \"←\")} / {get_display(\"seek_forward\", \"→\")}"
                                        }
                                    }
                                    div { class: "flex justify-between items-center",
                                        span { "Fast Seek 10s" }
                                        kbd { class: "px-1.5 py-0.5 bg-[#1d1f24] border border-zinc-700 rounded-sm text-[10px] text-zinc-200",
                                            "{get_display(\"fast_seek_backward\", \"Shift + ←\")}"
                                        }
                                    }
                                    div { class: "flex justify-between items-center",
                                        span { "Step 1 Frame Back" }
                                        kbd { class: "px-1.5 py-0.5 bg-[#1d1f24] border border-zinc-700 rounded-sm text-[10px] text-zinc-200",
                                            "{get_display(\"step_frame_backward\", \",\")}"
                                        }
                                    }
                                    div { class: "flex justify-between items-center",
                                        span { "Step 1 Frame Forward" }
                                        kbd { class: "px-1.5 py-0.5 bg-[#1d1f24] border border-zinc-700 rounded-sm text-[10px] text-zinc-200",
                                            "{get_display(\"step_frame_forward\", \".\")}"
                                        }
                                    }
                                }

                                div { class: "p-3 bg-[#101115] rounded-md border border-zinc-800 space-y-2",
                                    span { class: "font-semibold text-zinc-400 text-[10px] block pb-2 border-b border-zinc-800",
                                        "Marking & editing"
                                    }
                                    div { class: "flex justify-between items-center",
                                        span { "Set In / Out Point" }
                                        kbd { class: "px-1.5 py-0.5 bg-zinc-800 rounded text-[10px] text-zinc-200",
                                            "{get_display(\"set_in_point\", \"I\")} / {get_display(\"set_out_point\", \"O\")}"
                                        }
                                    }
                                    div { class: "flex justify-between items-center",
                                        span { "Jump to In / Out" }
                                        kbd { class: "px-1.5 py-0.5 bg-zinc-800 rounded text-[10px] text-zinc-200",
                                            "{get_display(\"jump_in_point\", \"Shift + I\")} / {get_display(\"jump_out_point\", \"Shift + O\")}"
                                        }
                                    }
                                    div { class: "flex justify-between items-center",
                                        span { "Undo" }
                                        kbd { class: "px-1.5 py-0.5 bg-zinc-800 rounded text-[10px] text-zinc-200",
                                            "{get_display(\"undo\", \"Ctrl + Z\")}"
                                        }
                                    }
                                    div { class: "flex justify-between items-center",
                                        span { "Redo" }
                                        kbd { class: "px-1.5 py-0.5 bg-zinc-800 rounded text-[10px] text-zinc-200",
                                            "{get_display(\"redo\", \"Ctrl + Y\")}"
                                        }
                                    }
                                    div { class: "flex justify-between items-center",
                                        span { "Snapshot" }
                                        kbd { class: "px-1.5 py-0.5 bg-zinc-800 rounded text-[10px] text-zinc-200",
                                            "{get_display(\"capture_snapshot\", \"Ctrl + Shift + S\")}"
                                        }
                                    }
                                }

                                div { class: "p-3 bg-[#101115] rounded-md border border-zinc-800 space-y-2 col-span-2",
                                    span { class: "font-semibold text-zinc-400 text-[10px] block pb-2 border-b border-zinc-800",
                                        "Files, projects & export"
                                    }
                                    div { class: "grid grid-cols-2 gap-x-4 gap-y-2",
                                        div { class: "flex justify-between items-center",
                                            span { "Open Video File" }
                                            kbd { class: "px-1.5 py-0.5 bg-zinc-800 rounded text-[10px] text-zinc-200",
                                                "{get_display(\"open_file\", \"Ctrl + O\")}"
                                            }
                                        }
                                        div { class: "flex justify-between items-center",
                                            span { "Open URL" }
                                            kbd { class: "px-1.5 py-0.5 bg-zinc-800 rounded text-[10px] text-zinc-200",
                                                "{get_display(\"open_url\", \"Ctrl + U\")}"
                                            }
                                        }
                                        div { class: "flex justify-between items-center",
                                            span { "Save Project" }
                                            kbd { class: "px-1.5 py-0.5 bg-zinc-800 rounded text-[10px] text-zinc-200",
                                                "{get_display(\"save_project\", \"Ctrl + S\")}"
                                            }
                                        }
                                        div { class: "flex justify-between items-center",
                                            span { "Save Project As..." }
                                            kbd { class: "px-1.5 py-0.5 bg-zinc-800 rounded text-[10px] text-zinc-200",
                                                "{get_display(\"save_project_as\", \"Ctrl + Alt + S\")}"
                                            }
                                        }
                                        div { class: "flex justify-between items-center",
                                            span { "Open Project (.hcut)" }
                                            kbd { class: "px-1.5 py-0.5 bg-zinc-800 rounded text-[10px] text-zinc-200",
                                                "{get_display(\"open_project\", \"Ctrl + Shift + O\")}"
                                            }
                                        }
                                        div { class: "flex justify-between items-center",
                                            span { "Export Settings & Options" }
                                            kbd { class: "px-1.5 py-0.5 bg-zinc-800 rounded text-[10px] text-zinc-200",
                                                "{get_display(\"export_modal\", \"Ctrl + E\")}"
                                            }
                                        }
                                    }
                                }
                            }

                            div { class: "px-3 py-2.5 border-l-2 border-zinc-800 bg-[#101115] text-[11px] text-zinc-400 leading-relaxed",
                                "Shortcuts can be reassigned or switched to a familiar editing preset in Settings."
                            }
                        }
                    } else {
                        div { class: "space-y-5 leading-relaxed text-zinc-300",
                            div { class: "flex items-center gap-3",
                                img {
                                    src: "{icon_url}",
                                    alt: "HybridCut",
                                    class: "w-10 h-10 object-contain select-none shrink-0",
                                }
                                div {
                                    p { class: "text-sm font-semibold text-zinc-100", "HybridCut" }
                                    p { class: "text-[12px] text-zinc-400", "Version {app_version}" }
                                }
                            }

                            p { class: "text-[12px] text-zinc-400",
                                "Cut, trim and export video with FFmpeg. Everything runs on your computer."
                            }

                            div { class: "border-t border-zinc-800 pt-4 space-y-3 text-[12px]",
                                p { class: "text-zinc-100 font-medium", "Export modes" }
                                div {
                                    p { class: "text-zinc-200", "Lossless" }
                                    p { class: "text-zinc-400 mt-0.5", "Copies video and audio as they are. Fast and without quality loss; cuts land on keyframes." }
                                }
                                div {
                                    p { class: "text-zinc-200", "Smart" }
                                    p { class: "text-zinc-400 mt-0.5", "Re-encodes only the frames around each cut and copies the rest. Exact cuts with almost no quality loss." }
                                }
                                div {
                                    p { class: "text-zinc-200", "Full re-encode" }
                                    p { class: "text-zinc-400 mt-0.5", "Re-encodes the whole clip. Used for crop, flip, colour correction, rotation into MKV and variable frame rate files." }
                                }
                            }
                        }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-between",
                    if r#type == HelpModalType::Shortcuts {
                        if let Some(on_config) = on_configure_shortcuts {
                            button {
                                r#type: "button",
                                onclick: move |_| on_config.call(()),
                                class: "flex items-center gap-1.5 px-3 py-1.5 bg-[#1d1f24] hover:bg-zinc-800 text-zinc-200 rounded-md text-xs font-medium transition border border-zinc-700 cursor-pointer",
                                svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                    line { x1: "4", y1: "21", x2: "4", y2: "14" }
                                    line { x1: "4", y1: "10", x2: "4", y2: "3" }
                                    line { x1: "12", y1: "21", x2: "12", y2: "12" }
                                    line { x1: "12", y1: "8", x2: "12", y2: "3" }
                                    line { x1: "20", y1: "21", x2: "20", y2: "16" }
                                    line { x1: "20", y1: "12", x2: "20", y2: "3" }
                                    line { x1: "1", y1: "14", x2: "7", y2: "14" }
                                    line { x1: "9", y1: "8", x2: "15", y2: "8" }
                                    line { x1: "17", y1: "16", x2: "23", y2: "16" }
                                }
                                span { "Customize in Settings" }
                            }
                        } else {
                            div {}
                        }
                    } else {
                        div {}
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| on_close.call(()),
                        class: "px-3.5 py-1.5 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md text-xs font-bold transition cursor-pointer",
                        "Close"
                    }
                }
            }
        }
    }
}
