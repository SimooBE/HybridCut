use dioxus::prelude::*;

use crate::components::modals::settings_modal::general_tab::Choice;
use crate::tools::modal::{options, Row};

/// Turns and flips the video in the player and in the next export.
#[component]
pub fn VideoRotateModal(
    video_path: String,
    current_time: f64,
    rotate_deg: i32,
    flip: String,
    on_apply: EventHandler<(i32, String)>,
    on_close: EventHandler<()>,
) -> Element {
    let mut degrees = use_signal(|| rotate_deg);
    let mut flip = use_signal(|| if flip.is_empty() { "none".to_string() } else { flip.clone() });
    // The frame at the playhead. None: still loading. Some(None): there is no picture.
    let mut frame = use_signal(|| None::<Option<String>>);
    use_hook(move || {
        spawn(async move {
            let picture = tokio::task::spawn_blocking(move || {
                crate::media::cutter::get_frame_at_time(&video_path, current_time)
            })
            .await;
            frame.set(Some(picture.ok().flatten()));
        });
    });

    let sideways = degrees.read().rem_euclid(180) == 90;
    let mirror = match flip.read().as_str() {
        "horizontal" => "scaleX(-1) ",
        "vertical" => "scaleY(-1) ",
        _ => "",
    };
    // Turned sideways, the picture's width becomes its height: it must fit the box that way.
    let limits = if sideways { "max-width: 240px; max-height: 560px;" } else { "max-width: 100%; max-height: 240px;" };

    let quiet_button = "px-4 py-2 text-xs font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer";
    let main_button = "px-4 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black disabled:opacity-40 disabled:cursor-not-allowed rounded-md text-xs font-bold transition cursor-pointer";

    rsx! {
        div {
            class: "fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4 select-none",
            onclick: move |_| on_close.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-700/80 shadow-2xl overflow-hidden flex flex-col w-full max-w-2xl max-h-[90vh] rounded-xl",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-5 py-3.5 border-b border-zinc-800 bg-[#15161a] flex items-center justify-between shrink-0",
                    div {
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Rotate & Flip Video" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "Changes the video in the player now, and in your next export" }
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
                    div {
                        class: "bg-black border border-zinc-800 rounded-md flex items-center justify-center overflow-hidden",
                        style: "height: 260px;",
                        match frame.read().as_ref() {
                            Some(Some(src)) => rsx! {
                                img { src: "{src}", style: "{limits} transform: {mirror}rotate({degrees}deg);" }
                            },
                            Some(None) => rsx! { p { class: "text-xs text-zinc-400", "No preview for this video" } },
                            None => rsx! { p { class: "text-xs text-zinc-400", "Loading the preview..." } },
                        }
                    }
                    div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                        Row { label: "Rotate",
                            Choice {
                                options: options(&[("0", "Off"), ("270", "90° left"), ("90", "90° right"), ("180", "180°")]),
                                value: "{degrees}",
                                on_change: move |v: String| degrees.set(v.parse().unwrap_or(0)),
                            }
                        }
                        Row { label: "Flip", hint: if *flip.read() == "none" { "Like a mirror" } else { "Needs Full re-encode when you export" },
                            Choice {
                                options: options(&[("none", "Off"), ("horizontal", "Horizontal"), ("vertical", "Vertical")]),
                                value: "{flip}",
                                on_change: move |v| flip.set(v),
                            }
                        }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-end gap-2 shrink-0",
                    button { r#type: "button", onclick: move |_| on_close.call(()), class: "{quiet_button}", "Cancel" }
                    button {
                        r#type: "button",
                        onclick: move |_| {
                            on_apply.call((*degrees.peek(), flip.peek().clone()));
                            on_close.call(());
                        },
                        class: "{main_button}",
                        "Apply"
                    }
                }
            }
        }
    }
}
