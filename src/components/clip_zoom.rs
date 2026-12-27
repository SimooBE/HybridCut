use dioxus::prelude::*;

use crate::state::{ClipZoom, Segment, MOST_ZOOM};

const OPEN: &str = r#"
    if (window.__hybridcutZoom) window.__hybridcutZoom.open(CLIP, AREA, (area) => dioxus.send(area));
    if (window.__hybridcutTimeline) dioxus.send(window.__hybridcutTimeline.getCurrentTime());
"#;

const SHOW_LIST: &str = r#"
    requestAnimationFrame(() => requestAnimationFrame(() => {
        document.getElementById('clip-zoom-list')?.scrollIntoView({ block: 'nearest' });
    }));
"#;

#[derive(Clone, PartialEq)]
pub struct OtherClip {
    pub id: String,
    pub name: String,
    pub color: String,
}

#[component]
pub fn ClipZoomBox(
    seg: Segment,
    other_clips: Vec<OtherClip>,
    on_apply: EventHandler<(Vec<String>, Option<ClipZoom>)>,
    on_show_clip: EventHandler<bool>,
    on_close: EventHandler<()>,
) -> Element {
    let mut chosen = use_signal(Vec::<String>::new);
    let mut list_open = use_signal(|| false);
    let before = use_hook(|| seg.zoom);
    let clip_id = use_signal(|| seg.id.clone());
    let mut zoom = use_signal(|| seg.zoomed().unwrap_or_default().shown());
    let (start, end) = (seg.start, seg.end);

    let wanted = move || Some(*zoom.peek()).filter(|z| z.is_on());
    let save = move || on_apply.call((vec![clip_id.peek().clone()], wanted()));
    let show = move |next: ClipZoom| {
        let area = serde_json::to_string(&next).unwrap_or_default();
        let _ = dioxus::document::eval(&format!("if (window.__hybridcutZoom) window.__hybridcutZoom.setArea({area});"));
    };

    use_future(move || async move {
        let area = serde_json::to_string(&*zoom.peek()).unwrap_or_default();
        let clip = serde_json::json!({ "id": &*clip_id.peek(), "start": start, "end": end }).to_string();
        let mut page = dioxus::document::eval(&OPEN.replace("CLIP", &clip).replace("AREA", &area));
        while let Ok(msg) = page.recv::<serde_json::Value>().await {
            if let Some(time) = msg.as_f64() {
                on_show_clip.call(time < start - 0.001 || time >= end - 0.001);
            } else {
                let done = msg["done"].as_bool().unwrap_or(false);
                if let Ok(area) = serde_json::from_value::<ClipZoom>(msg) {
                    zoom.set(area.shown());
                    if done {
                        save();
                    }
                }
            }
        }
    });

    let can_zoom = zoom.read().is_on();
    let all_ids: Vec<String> = other_clips.iter().map(|c| c.id.clone()).collect();
    let all_chosen = all_ids.iter().all(|id| chosen.read().contains(id));
    let chosen_names: Vec<&str> =
        other_clips.iter().filter(|c| chosen.read().contains(&c.id)).map(|c| c.name.as_str()).collect();
    let chosen_text = match chosen_names.len() {
        0 => "Choose clips".to_string(),
        _ if all_chosen => "All clips".to_string(),
        _ => chosen_names.join(", "),
    };
    let is_list_open = *list_open.read();
    let slider = (zoom.read().scale().ln() / MOST_ZOOM.ln() * 100.0).round();
    let percent = zoom.read().percent();

    rsx! {
        form {
            id: "clip-zoom-box",
            class: "mt-2.5 rounded-lg border border-teal-500/25 bg-teal-500/5 p-2.5 space-y-2",
            onsubmit: move |e: FormEvent| {
                e.stop_propagation();
                let mut ids = chosen.peek().clone();
                ids.push(clip_id.peek().clone());
                on_apply.call((ids, wanted()));
                on_close.call(());
            },
            onclick: move |e: MouseEvent| e.stop_propagation(),
            ondoubleclick: move |e: MouseEvent| e.stop_propagation(),

            div { class: "flex items-center justify-between",
                span { class: "text-[11px] font-semibold text-zinc-200",
                    "Zoom {percent}%"
                }
                button {
                    r#type: "button",
                    title: "Cancel",
                    class: "p-0.5 text-zinc-500 hover:text-zinc-200 rounded transition cursor-pointer",
                    onclick: move |_| {
                        on_apply.call((vec![clip_id.peek().clone()], before));
                        on_close.call(());
                    },
                    svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                        line { x1: "18", y1: "6", x2: "6", y2: "18" }
                        line { x1: "6", y1: "6", x2: "18", y2: "18" }
                    }
                }
            }

            input {
                r#type: "range",
                min: "0",
                max: "100",
                step: "1",
                value: "{slider}",
                class: "w-full accent-teal-500 cursor-pointer",
                oninput: move |e| {
                    if let Ok(value) = e.value().parse::<f64>() {
                        let next = zoom.peek().to_scale(MOST_ZOOM.powf(value / 100.0));
                        zoom.set(next);
                        show(next);
                    }
                },
                onchange: move |_| save(),
            }

            p { class: "text-[11px] text-zinc-400",
                if can_zoom { "Drag the video to move it." } else { "Move the slider, or scroll on the video." }
            }

            if !other_clips.is_empty() {
                div { class: "flex items-center gap-1.5",
                    span { class: "text-[11px] text-zinc-200 shrink-0", "Same zoom for" }
                    div { class: "relative flex-1 min-w-0",
                        if is_list_open {
                            div {
                                class: "fixed inset-0 z-40 bg-transparent",
                                style: "cursor: default;",
                                onmousedown: move |e| {
                                    e.stop_propagation();
                                    list_open.set(false);
                                },
                            }
                        }
                        button {
                            r#type: "button",
                            class: "relative z-50 w-full h-7 px-2 flex items-center justify-between gap-1.5 rounded-md text-xs bg-zinc-950 border border-zinc-700 text-zinc-200 transition cursor-pointer",
                            onclick: move |_| {
                                list_open.set(!is_list_open);
                                if !is_list_open {
                                    let _ = dioxus::document::eval(SHOW_LIST);
                                }
                            },
                            span { class: "truncate", "{chosen_text}" }
                            svg { class: "w-3.5 h-3.5 shrink-0 text-zinc-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                polyline { points: "6 9 12 15 18 9" }
                            }
                        }
                        if is_list_open {
                            div {
                                id: "clip-zoom-list",
                                class: "absolute left-0 right-0 z-50 overflow-y-auto rounded-md border border-zinc-700 bg-zinc-900 p-1",
                                style: "top: 32px; max-height: 190px;",
                                label { class: "flex items-center gap-1.5 px-1.5 py-1 rounded cursor-pointer text-xs text-zinc-200 hover:bg-zinc-800",
                                    input {
                                        r#type: "checkbox",
                                        class: "accent-teal-500 cursor-pointer shrink-0",
                                        checked: all_chosen,
                                        onchange: move |_| chosen.set(if all_chosen { Vec::new() } else { all_ids.clone() }),
                                    }
                                    span { "All clips" }
                                }
                                for clip in other_clips {
                                    label {
                                        key: "{clip.id}",
                                        class: "flex items-center gap-1.5 px-1.5 py-1 rounded cursor-pointer text-xs text-zinc-200 hover:bg-zinc-800",
                                        input {
                                            r#type: "checkbox",
                                            class: "accent-teal-500 cursor-pointer shrink-0",
                                            checked: chosen.read().contains(&clip.id),
                                            onchange: {
                                                let id = clip.id.clone();
                                                move |_| {
                                                    let mut ids = chosen.write();
                                                    match ids.iter().position(|c| *c == id) {
                                                        Some(at) => {
                                                            ids.remove(at);
                                                        }
                                                        None => ids.push(id.clone()),
                                                    }
                                                }
                                            },
                                        }
                                        span { style: "width: 8px; height: 8px; border-radius: 50%; flex-shrink: 0; background-color: {clip.color};" }
                                        span { class: "truncate", "{clip.name}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            div { class: "flex items-center gap-1.5",
                if can_zoom {
                    button {
                        r#type: "button",
                        class: "flex-1 h-7 rounded-md text-xs font-medium bg-zinc-900 border border-zinc-700 text-zinc-400 hover:text-zinc-200 transition cursor-pointer",
                        onclick: move |_| {
                            zoom.set(ClipZoom::default());
                            show(ClipZoom::default());
                            save();
                        },
                        "Remove zoom"
                    }
                }
                button {
                    r#type: "submit",
                    class: "flex-1 h-7 rounded-md bg-[#e2ff22] hover:bg-[#a7cb12] text-black text-xs font-bold transition cursor-pointer",
                    "OK"
                }
            }
        }
    }
}
