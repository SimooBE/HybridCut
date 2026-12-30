use dioxus::prelude::*;

use crate::components::same_for::{OtherClip, SameFor};
use crate::state::{BlurArea, ClipBlur, Segment};

const OPEN: &str = r#"
    if (window.__hybridcutBlur) window.__hybridcutBlur.open(CLIP, BLUR, (areas) => dioxus.send(areas));
    if (window.__hybridcutTimeline) dioxus.send(window.__hybridcutTimeline.getCurrentTime());
"#;

fn show(blur: &ClipBlur) {
    let value = serde_json::to_string(blur).unwrap_or_default();
    let _ = dioxus::document::eval(&format!("if (window.__hybridcutBlur) window.__hybridcutBlur.setValue({value});"));
}

#[component]
pub fn ClipBlurBar(
    seg: Segment,
    other_clips: Vec<OtherClip>,
    on_apply: EventHandler<(Vec<String>, Option<ClipBlur>)>,
    on_show_clip: EventHandler<bool>,
    on_close: EventHandler<()>,
) -> Element {
    let chosen = use_signal(Vec::<String>::new);
    let before = use_hook(|| seg.blur.clone());
    let clip_id = use_signal(|| seg.id.clone());
    let mut blur = use_signal(|| seg.blurred().unwrap_or_default());
    let (start, end) = (seg.start, seg.end);

    let wanted = move || Some(blur.peek().clone()).filter(ClipBlur::is_on);
    let save = move || on_apply.call((vec![clip_id.peek().clone()], wanted()));

    use_future(move || async move {
        let value = serde_json::to_string(&*blur.peek()).unwrap_or_default();
        let clip = serde_json::json!({ "id": &*clip_id.peek(), "start": start, "end": end }).to_string();
        let mut page = dioxus::document::eval(&OPEN.replace("CLIP", &clip).replace("BLUR", &value));
        while let Ok(msg) = page.recv::<serde_json::Value>().await {
            if let Some(time) = msg.as_f64() {
                on_show_clip.call(time < start - 0.001 || time >= end - 0.001);
            } else if let Ok(areas) = serde_json::from_value::<Vec<BlurArea>>(msg) {
                blur.write().areas = areas;
                save();
            }
        }
    });

    use_effect(use_reactive((&seg.blur,), move |(saved,)| {
        if saved != wanted() {
            let strength = blur.peek().strength;
            blur.set(saved.unwrap_or(ClipBlur { strength, areas: Vec::new() }).checked());
            show(&blur.peek());
        }
    }));

    let is_on = blur.read().is_on();
    let strength = blur.read().strength.round();

    rsx! {
        form {
            id: "clip-blur-bar",
            class: "relative z-30 w-full px-4 py-2 flex flex-wrap items-center gap-4 bg-zinc-900 border-t border-zinc-800 shrink-0 select-none",
            onsubmit: move |e: FormEvent| {
                e.stop_propagation();
                let mut ids = chosen.peek().clone();
                ids.push(clip_id.peek().clone());
                on_apply.call((ids, wanted()));
                on_close.call(());
            },

            div { class: "flex items-center gap-2 min-w-0",
                span { class: "text-xs font-semibold text-zinc-200 shrink-0", "Blur" }
                span { style: "width: 8px; height: 8px; border-radius: 50%; flex-shrink: 0; background-color: {seg.color};" }
                span { class: "text-xs text-zinc-400 truncate", style: "max-width: 140px;", "{seg.name}" }
            }

            if is_on {
                div { class: "flex items-center gap-2",
                    span { class: "text-[11px] text-zinc-200 shrink-0", "Strength" }
                    input {
                        r#type: "range",
                        min: "5",
                        max: "100",
                        step: "1",
                        value: "{strength}",
                        class: "accent-teal-500 cursor-pointer",
                        style: "width: 130px;",
                        oninput: move |e| {
                            if let Ok(value) = e.value().parse::<f64>() {
                                blur.write().strength = value;
                                show(&blur.peek());
                            }
                        },
                        onchange: move |_| save(),
                    }
                    span { class: "text-[11px] text-zinc-400 tabular-nums", style: "width: 34px;", "{strength}%" }
                }
            } else {
                span { class: "text-[11px] text-zinc-400", "Draw a box on the video." }
            }

            if is_on && !other_clips.is_empty() {
                div { style: "width: 230px;",
                    SameFor { label: "Same blur for", other_clips, chosen, opens_up: true }
                }
            }

            div { class: "flex items-center gap-1.5 ml-auto",
                if is_on {
                    button {
                        r#type: "button",
                        class: "h-7 px-3 rounded-md text-xs font-medium bg-zinc-900 border border-zinc-700 text-zinc-400 hover:text-zinc-200 transition cursor-pointer",
                        onclick: move |_| {
                            blur.write().areas.clear();
                            show(&blur.peek());
                            save();
                        },
                        "Remove blur"
                    }
                }
                button {
                    r#type: "submit",
                    class: "h-7 px-5 rounded-md bg-[#e2ff22] hover:bg-[#a7cb12] text-black text-xs font-bold transition cursor-pointer",
                    "Apply"
                }
                button {
                    r#type: "button",
                    title: "Cancel",
                    class: "p-1 text-zinc-500 hover:text-zinc-200 rounded transition cursor-pointer",
                    onclick: move |_| {
                        on_apply.call((vec![clip_id.peek().clone()], before.clone()));
                        on_close.call(());
                    },
                    svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                        line { x1: "18", y1: "6", x2: "6", y2: "18" }
                        line { x1: "6", y1: "6", x2: "18", y2: "18" }
                    }
                }
            }
        }
    }
}
