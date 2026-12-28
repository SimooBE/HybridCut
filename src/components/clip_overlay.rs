use std::path::Path;

use dioxus::prelude::*;

use crate::components::same_for::{OtherClip, SameFor};
use crate::state::{OverlayItem, OverlayKind, Segment};

const OPEN: &str = r#"
    if (window.__hybridcutOverlay) window.__hybridcutOverlay.open(CLIP, ITEMS, (change) => dioxus.send(change));
    if (window.__hybridcutTimeline) dioxus.send(window.__hybridcutTimeline.getCurrentTime());
"#;

const TYPE_TEXT: &str = r#"
    requestAnimationFrame(() => requestAnimationFrame(() => {
        const field = document.getElementById('overlay-text');
        if (field) { field.focus(); field.select(); }
    }));
"#;

#[derive(serde::Deserialize)]
struct Change {
    items: Vec<OverlayItem>,
    picked: i64,
}

fn show(items: &[OverlayItem], picked: Option<usize>) {
    let items = serde_json::to_string(items).unwrap_or_default();
    let picked = picked.map_or(-1, |p| p as i64);
    let _ = dioxus::document::eval(&format!("if (window.__hybridcutOverlay) window.__hybridcutOverlay.setItems({items}, {picked});"));
}

#[component]
pub fn ClipOverlayBar(
    seg: Segment,
    other_clips: Vec<OtherClip>,
    on_apply: EventHandler<(Vec<String>, Vec<OverlayItem>)>,
    on_show_clip: EventHandler<bool>,
    on_close: EventHandler<()>,
) -> Element {
    let chosen = use_signal(Vec::<String>::new);
    let before = use_hook(|| seg.overlay.clone());
    let clip_id = use_signal(|| seg.id.clone());
    let mut items = use_signal(|| seg.overlay.clone());
    let mut picked = use_signal(|| seg.overlay.len().checked_sub(1));
    let (start, end) = (seg.start, seg.end);
    let fonts = use_resource(|| async {
        tokio::task::spawn_blocking(crate::media::overlay::installed_fonts).await.unwrap_or_default()
    });

    let save = move || on_apply.call((vec![clip_id.peek().clone()], items.peek().clone()));
    let mut change = move |edit: &dyn Fn(&mut OverlayItem)| {
        let at = *picked.peek();
        if at.and_then(|at| items.write().get_mut(at).map(edit)).is_some() {
            show(&items.peek(), at);
        }
    };
    let mut add = move |item: OverlayItem| {
        items.write().push(item);
        let last = items.peek().len() - 1;
        picked.set(Some(last));
        show(&items.peek(), Some(last));
        save();
    };

    use_future(move || async move {
        let value = serde_json::to_string(&*items.peek()).unwrap_or_default();
        let clip = serde_json::json!({ "id": &*clip_id.peek(), "start": start, "end": end }).to_string();
        let mut page = dioxus::document::eval(&OPEN.replace("CLIP", &clip).replace("ITEMS", &value));
        while let Ok(msg) = page.recv::<serde_json::Value>().await {
            if let Some(time) = msg.as_f64() {
                on_show_clip.call(time < start - 0.001 || time >= end - 0.001);
            } else if let Ok(now) = serde_json::from_value::<Change>(msg) {
                picked.set(usize::try_from(now.picked).ok());
                if now.items != *items.peek() {
                    items.set(now.items);
                    save();
                }
            }
        }
    });

    use_effect(use_reactive((&seg.overlay,), move |(saved,)| {
        if saved != *items.peek() {
            let last = saved.len().checked_sub(1);
            picked.set(last);
            show(&saved, last);
            items.set(saved);
        }
    }));

    let item = picked.read().and_then(|at| items.read().get(at).cloned());
    let is_text = item.as_ref().is_some_and(|i| i.kind == OverlayKind::Text);
    let has_items = !items.read().is_empty();
    let mut font_names: Vec<String> = fonts.read().as_ref().map(|names| names.to_vec()).unwrap_or_default();
    if let Some(font) = item.as_ref().map(|i| i.font.clone()).filter(|f| is_text && !font_names.contains(f)) {
        font_names.insert(0, font);
    }
    let add_button = "h-7 px-3 flex items-center gap-1.5 rounded-md text-xs font-medium bg-zinc-950 border border-zinc-700 text-zinc-200 hover:bg-zinc-800 transition cursor-pointer shrink-0";
    let field = "h-7 px-2 rounded-md text-xs bg-zinc-950 border border-zinc-700 text-zinc-200";

    rsx! {
        form {
            id: "clip-overlay-bar",
            class: "relative z-30 w-full px-4 py-2 flex flex-wrap items-center gap-3 bg-zinc-900 border-t border-zinc-800 shrink-0 select-none",
            onsubmit: move |e: FormEvent| {
                e.stop_propagation();
                let mut ids = chosen.peek().clone();
                ids.push(clip_id.peek().clone());
                on_apply.call((ids, items.peek().clone()));
                on_close.call(());
            },

            div { class: "flex items-center gap-2 min-w-0",
                span { class: "text-xs font-semibold text-zinc-200 shrink-0", "Overlay" }
                span { style: "width: 8px; height: 8px; border-radius: 50%; flex-shrink: 0; background-color: {seg.color};" }
                span { class: "text-xs text-zinc-400 truncate", style: "max-width: 140px;", "{seg.name}" }
            }

            div { class: "flex items-center gap-1.5",
                button {
                    r#type: "button",
                    class: add_button,
                    onclick: move |_| {
                        let down = 0.8 - 0.12 * (items.peek().len() % 6) as f64;
                        add(OverlayItem { text: "Your text".to_string(), y: down, ..Default::default() });
                        let _ = dioxus::document::eval(TYPE_TEXT);
                    },
                    "Add text"
                }
                button {
                    r#type: "button",
                    class: add_button,
                    onclick: move |_| {
                        spawn(async move {
                            let file = rfd::AsyncFileDialog::new()
                                .set_title("Choose an image")
                                .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                                .pick_file()
                                .await;
                            if let Some(file) = file {
                                add(OverlayItem {
                                    kind: OverlayKind::Image,
                                    path: file.path().to_string_lossy().to_string(),
                                    size: 0.25,
                                    y: 0.5,
                                    ..Default::default()
                                });
                            }
                        });
                    },
                    "Add image"
                }
            }

            if let Some(item) = item {
                if is_text {
                    textarea {
                        id: "overlay-text",
                        class: "px-2 rounded-md text-xs bg-zinc-950 border border-zinc-700 text-zinc-200 select-text",
                        style: "width: 190px; resize: none; padding-top: 5px; padding-bottom: 5px; line-height: 16px;",
                        rows: "2",
                        placeholder: "Your text",
                        title: "Press Enter for a new line",
                        value: "{item.text}",
                        onkeydown: move |e| e.stop_propagation(),
                        oninput: move |e| {
                            let text = e.value();
                            change(&move |item| item.text = text.clone());
                        },
                        onchange: move |_| save(),
                    }
                    select {
                        class: "{field} cursor-pointer",
                        style: "width: 140px;",
                        title: "Font",
                        value: "{item.font}",
                        onchange: move |e| {
                            let font = e.value();
                            change(&move |item| item.font = font.clone());
                            save();
                        },
                        for name in font_names {
                            option { key: "{name}", value: "{name}", selected: name == item.font, style: "font-family: '{name}';", "{name}" }
                        }
                    }
                    select {
                        class: "{field} cursor-pointer",
                        title: "Style",
                        value: "{item.style}",
                        onchange: move |e| {
                            let style = e.value();
                            change(&move |item| item.style = style.clone());
                            save();
                        },
                        for (value, label) in [("outline", "Outline"), ("box", "Dark box"), ("plain", "Plain")] {
                            option { key: "{value}", value, selected: item.style == value, "{label}" }
                        }
                    }
                    input {
                        r#type: "color",
                        class: "rounded-md bg-zinc-950 border border-zinc-700 cursor-pointer",
                        style: "width: 34px; height: 28px; padding: 3px;",
                        title: "Text color",
                        value: "{item.color}",
                        oninput: move |e| {
                            let color = e.value();
                            change(&move |item| item.color = color.clone());
                        },
                        onchange: move |_| save(),
                    }
                } else {
                    span {
                        class: "text-xs text-zinc-400 truncate",
                        style: "max-width: 180px;",
                        title: "{item.path}",
                        {Path::new(&item.path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()}
                    }
                }
                div { class: "flex items-center gap-2",
                    span { class: "text-[11px] text-zinc-200 shrink-0", "Opacity" }
                    input {
                        r#type: "range",
                        min: "5",
                        max: "100",
                        step: "1",
                        value: "{item.opacity.round()}",
                        class: "accent-teal-500 cursor-pointer",
                        style: "width: 90px;",
                        oninput: move |e| {
                            if let Ok(value) = e.value().parse::<f64>() {
                                change(&move |item| item.opacity = value);
                            }
                        },
                        onchange: move |_| save(),
                    }
                    span { class: "text-[11px] text-zinc-400 tabular-nums", style: "width: 34px;", "{item.opacity.round()}%" }
                }
            }

            if has_items && !other_clips.is_empty() {
                div { style: "width: 240px;",
                    SameFor { label: "Same overlay for", other_clips, chosen, opens_up: true }
                }
            }

            div { class: "flex items-center gap-1.5 ml-auto",
                button {
                    r#type: "submit",
                    class: "h-7 px-5 rounded-md bg-[#e2ff22] hover:bg-[#a7cb12] text-black text-xs font-bold transition cursor-pointer",
                    "OK"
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
