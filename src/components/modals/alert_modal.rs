use dioxus::prelude::*;

#[component]
pub fn ThemedAlertModal(
    title: String,
    message: String,
    details: Option<String>,
    on_close: EventHandler<()>,
) -> Element {
    rsx! {
        div {
            class: "fixed inset-0 z-[100] flex items-center justify-center bg-black/70 p-4 select-none",
            onclick: move |_| on_close.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden",
                style: "max-width: 440px;",
                onclick: move |e| e.stop_propagation(),
                div { class: "px-6 py-5",
                    h2 { class: "text-sm font-semibold text-zinc-100", "{title}" }
                    p { class: "text-[12px] leading-relaxed text-zinc-400 mt-1.5", "{message}" }
                    if let Some(ref d) = details {
                        p { class: "text-[12px] leading-relaxed text-zinc-400 mt-3", "{d}" }
                    }
                }
                footer { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex justify-end gap-2",
                    button {
                        r#type: "button",
                        onclick: move |_| on_close.call(()),
                        class: "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-[#e2ff22] hover:bg-[#a7cb12] text-black cursor-pointer",
                        "OK"
                    }
                }
            }
        }
    }
}

#[component]
pub fn ChapterImportModal(
    chapter_count: usize,
    on_import: EventHandler<()>,
    on_skip: EventHandler<()>,
) -> Element {
    let noun = if chapter_count == 1 { "chapter" } else { "chapters" };
    rsx! {
        div {
            class: "fixed inset-0 z-[100] flex items-center justify-center bg-black/70 p-4 select-none",
            onclick: move |_| on_skip.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden",
                style: "max-width: 400px;",
                onclick: move |e| e.stop_propagation(),
                div { class: "px-6 py-5",
                    h2 { class: "text-sm font-semibold text-zinc-100", "Create clips from chapters?" }
                    p { class: "text-[12px] leading-relaxed text-zinc-400 mt-1.5",
                        "This file has {chapter_count} {noun}. Each one becomes a clip you can trim, rename or delete."
                    }
                }
                footer { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex justify-end gap-2",
                    button {
                        r#type: "button",
                        onclick: move |_| on_skip.call(()),
                        class: "px-4 py-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                        "Keep single clip"
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| on_import.call(()),
                        class: "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-[#e2ff22] hover:bg-[#a7cb12] text-black cursor-pointer",
                        "Create clips"
                    }
                }
            }
        }
    }
}

#[component]
pub fn MissingMediaModal(
    project_name: String,
    missing_media_path: String,
    on_locate: EventHandler<()>,
    on_cancel: EventHandler<()>,
) -> Element {
    rsx! {
        div {
            class: "fixed inset-0 z-[100] flex items-center justify-center bg-black/70 p-4 select-none",
            onclick: move |_| on_cancel.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden",
                style: "max-width: 440px;",
                onclick: move |e| e.stop_propagation(),
                div { class: "px-6 py-5",
                    h2 { class: "text-sm font-semibold text-zinc-100", "Video not found" }
                    p { class: "text-[12px] leading-relaxed text-zinc-400 mt-1.5",
                        "The video used by \"{project_name}\" is no longer at:"
                    }
                    p { class: "text-[12px] leading-relaxed text-zinc-200 mt-1 break-all select-text", "{missing_media_path}" }
                    p { class: "text-[12px] leading-relaxed text-zinc-400 mt-3",
                        "Locate the file to relink it. The project will be updated with the new location."
                    }
                }
                footer { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex justify-end gap-2",
                    button {
                        r#type: "button",
                        onclick: move |_| on_cancel.call(()),
                        class: "px-4 py-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                        "Cancel"
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| on_locate.call(()),
                        class: "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-[#e2ff22] hover:bg-[#a7cb12] text-black cursor-pointer",
                        "Locate video"
                    }
                }
            }
        }
    }
}

#[component]
pub fn CloseConfirmModal(
    on_confirm: EventHandler<()>,
    on_cancel: EventHandler<()>,
    /// Closing only the open video (File > Close Video), not HybridCut.
    #[props(default)]
    closing_video: bool,
) -> Element {
    let title = if closing_video { "Close this video?" } else { "Close HybridCut?" };
    rsx! {
        div {
            class: "fixed inset-0 z-[100] flex items-center justify-center bg-black/70 p-4 select-none",
            onclick: move |_| on_cancel.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden",
                style: "max-width: 400px;",
                onclick: move |e| e.stop_propagation(),
                div { class: "px-6 py-5",
                    h2 { class: "text-sm font-semibold text-zinc-100", "{title}" }
                    p { class: "text-[12px] leading-relaxed text-zinc-400 mt-1.5",
                        "This project has unsaved changes. They will be lost."
                    }
                }
                footer { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex justify-end gap-2",
                    button {
                        r#type: "button",
                        onclick: move |_| on_cancel.call(()),
                        class: "px-4 py-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                        "Cancel"
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| on_confirm.call(()),
                        class: "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-rose-600 hover:bg-rose-500 text-white cursor-pointer",
                        "Close"
                    }
                }
            }
        }
    }
}

#[component]
pub fn AppendProgressModal(progress: f64, note: String, on_cancel: EventHandler<()>) -> Element {
    let pct = progress.clamp(0.0, 100.0);
    let pct_label = pct.round() as u32;
    rsx! {
        div {
            class: "fixed inset-0 z-[100] flex items-center justify-center bg-black/70 p-4 select-none",
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden",
                style: "max-width: 440px;",
                div { class: "px-6 py-5",
                    h2 { class: "text-sm font-semibold text-zinc-100", "Appending video" }
                    p { class: "text-[12px] leading-relaxed text-zinc-400 mt-1.5", "{note}" }
                    div { class: "flex items-center gap-3 mt-4",
                        div { class: "flex-1 h-3 bg-zinc-800 rounded-full overflow-hidden",
                            div {
                                class: "h-full rounded-full bg-teal-500 transition-all duration-300",
                                style: "width: {pct}%;",
                            }
                        }
                        span { class: "text-[11px] text-zinc-400 tabular-nums shrink-0", "{pct_label}%" }
                    }
                }
                footer { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex justify-end",
                    button {
                        r#type: "button",
                        onclick: move |_| on_cancel.call(()),
                        class: "px-4 py-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                        "Cancel"
                    }
                }
            }
        }
    }
}
