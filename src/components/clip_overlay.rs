use std::path::Path;

use dioxus::prelude::*;

use crate::components::modals::batch_modal::VIDEO_EXTS;
use crate::components::modals::settings_modal::general_tab::Choice;
use crate::components::same_for::{OtherClip, SameFor};
use crate::state::{OverlayItem, OverlayKind, Segment};
use crate::time_utils::{format_timecode, parse_timecode};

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

const FRAME_SHAPE: &str = r#"
    const frame = window.__hybridcutOverlay && window.__hybridcutOverlay.frame;
    dioxus.send(frame && frame.height > 0 ? frame.width / frame.height : 1.7778);
"#;

const WIDTH: i32 = 288;

fn signed_timecode(seconds: f64) -> String {
    let ms = (seconds * 1000.0).round();
    format!("{}{}", if ms < 0.0 { "-" } else { "" }, format_timecode((ms.abs() + 0.1) / 1000.0, true))
}

fn parse_signed(text: &str, fps: f64) -> Option<f64> {
    let text = text.trim();
    let (sign, digits) = text.strip_prefix('-').map_or((1.0, text), |rest| (-1.0, rest.trim()));
    let is_time = digits.contains(|c: char| c.is_ascii_digit()) && digits.chars().all(|c| c.is_ascii_digit() || ".:,".contains(c));
    is_time.then(|| sign * parse_timecode(&digits.replace(',', "."), fps)).filter(|v| v.is_finite())
}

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
pub fn ClipOverlayPanel(
    seg: Segment,
    fps: f64,
    other_clips: Vec<OtherClip>,
    is_hidden: Signal<bool>,
    on_apply: EventHandler<(Vec<String>, Vec<OverlayItem>)>,
    on_show_clip: EventHandler<bool>,
    on_close: EventHandler<()>,
) -> Element {
    let chosen = use_signal(Vec::<String>::new);
    let before = use_hook(|| seg.overlay.clone());
    let clip_id = use_signal(|| seg.id.clone());
    let mut items = use_signal(|| seg.overlay.clone());
    let mut picked = use_signal(|| seg.overlay.len().checked_sub(1));
    let mut problem = use_signal(String::new);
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
        problem.set(String::new());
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
    let hidden = *is_hidden.read();
    let handle_at = if hidden { 0 } else { WIDTH };
    let is_video = item.as_ref().is_some_and(|i| i.kind == OverlayKind::Video);
    let frame = 1.0 / if fps > 0.0 { fps } else { 30.0 };
    let mut set_start = move |time: f64| {
        change(&move |item| item.start_at = (time * 1000.0).round() / 1000.0);
        save();
        if let Some(item) = picked.peek().and_then(|at| items.peek().get(at).cloned()) {
            let _ = dioxus::document::eval(&format!("const field = document.getElementById('overlay-start'); if (field) field.value = '{}';", signed_timecode(item.start_at)));
        }
    };
    let nudge = "w-8 h-8 flex items-center justify-center rounded-md bg-zinc-950 border border-zinc-700 text-zinc-400 hover:text-zinc-200 hover:bg-zinc-800 transition cursor-pointer shrink-0";
    let add_button = "flex-1 h-8 flex items-center justify-center rounded-md text-xs font-medium bg-zinc-950 border border-zinc-700 text-zinc-200 hover:bg-zinc-800 transition cursor-pointer";
    let label = "block text-[11px] text-zinc-400 mb-1";

    rsx! {
        button {
            r#type: "button",
            title: if hidden { "Show the overlay panel" } else { "Hide the overlay panel" },
            class: "absolute top-1/2 -translate-y-1/2 z-30 w-3.5 h-12 flex items-center justify-center bg-zinc-800/90 hover:bg-zinc-700 text-zinc-400 hover:text-teal-300 border border-zinc-700/80 shadow-md cursor-pointer",
            style: "right: {handle_at}px; border-right-width: 0; border-radius: 6px 0 0 6px; transition: right 300ms cubic-bezier(0.4, 0, 0.2, 1);",
            onclick: move |_| is_hidden.set(!hidden),
            svg { class: "w-3 h-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                polyline { points: if hidden { "15 18 9 12 15 6" } else { "9 18 15 12 9 6" } }
            }
        }

        form {
            id: "clip-overlay-bar",
            class: "flex flex-col h-full bg-[#18191d] border-l border-zinc-800 shrink-0 relative select-none",
            style: if hidden {
                "width: {WIDTH}px; margin-right: -{WIDTH}px; visibility: hidden; transition: margin-right 300ms cubic-bezier(0.4, 0, 0.2, 1), visibility 300ms;"
            } else {
                "width: {WIDTH}px; margin-right: 0; transition: margin-right 300ms cubic-bezier(0.4, 0, 0.2, 1);"
            },
            onsubmit: move |e: FormEvent| {
                e.stop_propagation();
                let mut ids = chosen.peek().clone();
                ids.push(clip_id.peek().clone());
                on_apply.call((ids, items.peek().clone()));
                on_close.call(());
            },

            div { class: "px-4 py-3 border-b border-zinc-800 flex items-center gap-2 shrink-0",
                span { class: "text-sm font-semibold text-zinc-100 shrink-0", "Overlay" }
                span { style: "width: 8px; height: 8px; border-radius: 50%; flex-shrink: 0; background-color: {seg.color};" }
                span { class: "flex-1 min-w-0 text-xs text-zinc-400 truncate", "{seg.name}" }
                button {
                    r#type: "button",
                    title: "Cancel",
                    class: "p-1 text-zinc-500 hover:text-zinc-200 rounded transition cursor-pointer shrink-0",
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

            div { class: "flex-1 min-h-0 overflow-y-auto p-4 space-y-4",
                div { class: "flex items-center gap-2",
                    button {
                        r#type: "button",
                        class: add_button,
                        title: "Add text",
                        aria_label: "Add text",
                        onclick: move |_| {
                            let down = 0.8 - 0.12 * (items.peek().len() % 6) as f64;
                            add(OverlayItem { text: "Your text".to_string(), y: down, ..Default::default() });
                            let _ = dioxus::document::eval(TYPE_TEXT);
                        },
                        svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            polyline { points: "4 7 4 4 20 4 20 7" }
                            line { x1: "12", y1: "4", x2: "12", y2: "20" }
                            line { x1: "9", y1: "20", x2: "15", y2: "20" }
                        }
                    }
                    button {
                        r#type: "button",
                        class: add_button,
                        title: "Add an image",
                        aria_label: "Add an image",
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
                        svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            rect { x: "3", y: "4", width: "18", height: "16", rx: "2" }
                            circle { cx: "8.5", cy: "9.5", r: "1.5" }
                            polyline { points: "21 16 15.5 10.5 6 20" }
                        }
                    }
                    button {
                        r#type: "button",
                        class: add_button,
                        title: "Add a video",
                        aria_label: "Add a video",
                        onclick: move |_| {
                            spawn(async move {
                                let file = rfd::AsyncFileDialog::new()
                                    .set_title("Choose a video")
                                    .add_filter("Videos", &VIDEO_EXTS)
                                    .pick_file()
                                    .await;
                                let Some(file) = file else { return };
                                let path = file.path().to_string_lossy().to_string();
                                let shape = dioxus::document::eval(FRAME_SHAPE).recv::<f64>().await.unwrap_or(1.7778);
                                let made = tokio::task::spawn_blocking(move || crate::media::overlay::video_item(&path, start, shape)).await;
                                match made {
                                    Ok(Ok(item)) => add(item),
                                    Ok(Err(reason)) => problem.set(reason),
                                    Err(_) => {}
                                }
                            });
                        },
                        svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            rect { x: "2", y: "5", width: "14", height: "14", rx: "2" }
                            polygon { points: "22 8 16 12 22 16 22 8" }
                        }
                    }
                }
                if !problem.read().is_empty() {
                    p { class: "text-[11px] text-amber-400", "{problem}" }
                }

                if let Some(item) = item {
                    if is_text {
                        div {
                            label { class: label, r#for: "overlay-text", "Text" }
                            textarea {
                                id: "overlay-text",
                                class: "block w-full px-2 rounded-md text-xs bg-zinc-950 border border-zinc-700 text-zinc-200 select-text",
                                style: "resize: none; padding-top: 6px; padding-bottom: 6px; line-height: 17px;",
                                rows: "3",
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
                        }
                        div {
                            label { class: label, r#for: "overlay-font", "Font" }
                            select {
                                id: "overlay-font",
                                class: "w-full h-8 px-2 rounded-md text-xs bg-zinc-950 border border-zinc-700 text-zinc-200 cursor-pointer",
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
                        }
                        div {
                            span { class: label, "Style" }
                            Choice {
                                options: [("outline", "Outline"), ("box", "Dark box"), ("plain", "Plain")]
                                    .map(|(value, label)| (value.to_string(), label.to_string()))
                                    .to_vec(),
                                value: item.style.clone(),
                                on_change: move |style: String| {
                                    change(&move |item| item.style = style.clone());
                                    save();
                                },
                            }
                        }
                        div { class: "flex items-center justify-between",
                            label { class: "text-[11px] text-zinc-400", r#for: "overlay-color", "Color" }
                            input {
                                id: "overlay-color",
                                r#type: "color",
                                class: "rounded-md bg-zinc-950 border border-zinc-700 cursor-pointer",
                                style: "width: 44px; height: 28px; padding: 3px;",
                                value: "{item.color}",
                                oninput: move |e| {
                                    let color = e.value();
                                    change(&move |item| item.color = color.clone());
                                },
                                onchange: move |_| save(),
                            }
                        }
                    } else {
                        div {
                            span { class: label, if is_video { "Video" } else { "Image" } }
                            p {
                                class: "text-xs text-zinc-200 truncate",
                                title: "{item.path}",
                                {Path::new(&item.path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()}
                            }
                        }
                    }
                    if is_video {
                        div {
                            label { class: label, r#for: "overlay-start", "Start at" }
                            div { class: "flex items-center gap-1.5",
                                button {
                                    r#type: "button",
                                    title: "One frame earlier",
                                    class: nudge,
                                    onclick: move |_| set_start(item.start_at - frame),
                                    svg { class: "w-3 h-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.5",
                                        polyline { points: "15 18 9 12 15 6" }
                                    }
                                }
                                input {
                                    id: "overlay-start",
                                    r#type: "text",
                                    class: "flex-1 min-w-0 h-8 px-2 rounded-md text-xs text-center tabular-nums bg-zinc-950 border border-zinc-700 text-zinc-200 select-text",
                                    title: "The time in the main video when this video begins",
                                    value: signed_timecode(item.start_at),
                                    onkeydown: move |e| {
                                        e.stop_propagation();
                                        if e.key() == Key::Enter {
                                            e.prevent_default();
                                            let _ = dioxus::document::eval("document.activeElement?.blur();");
                                        }
                                    },
                                    onchange: move |e| set_start(parse_signed(&e.value(), fps).unwrap_or(item.start_at)),
                                }
                                button {
                                    r#type: "button",
                                    title: "One frame later",
                                    class: nudge,
                                    onclick: move |_| set_start(item.start_at + frame),
                                    svg { class: "w-3 h-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.5",
                                        polyline { points: "9 18 15 12 9 6" }
                                    }
                                }
                            }
                            p { class: if item.plays_between(start, end) { "text-[11px] text-zinc-500 mt-1" } else { "text-[11px] text-amber-400 mt-1" },
                                if item.plays_between(start, end) {
                                    "The time in the main video when this one begins."
                                } else {
                                    "This video doesn't play during this clip. The clip goes from {signed_timecode(start)} to {signed_timecode(end)}."
                                }
                            }
                        }
                        if item.has_sound {
                            div { class: "flex items-center justify-between",
                                span { class: "text-[11px] text-zinc-400", "Sound" }
                                Choice {
                                    options: vec![("keep".to_string(), "Keep".to_string()), ("mute".to_string(), "Mute".to_string())],
                                    value: if item.sound { "keep" } else { "mute" },
                                    on_change: move |choice: String| {
                                        change(&move |item| item.sound = choice == "keep");
                                        save();
                                    },
                                }
                            }
                        }
                    }
                    div {
                        div { class: "flex items-center justify-between mb-1",
                            label { class: "text-[11px] text-zinc-400", r#for: "overlay-opacity", "Opacity" }
                            span { class: "text-[11px] text-zinc-400 tabular-nums", "{item.opacity.round()}%" }
                        }
                        input {
                            id: "overlay-opacity",
                            r#type: "range",
                            min: "5",
                            max: "100",
                            step: "1",
                            value: "{item.opacity.round()}",
                            class: "block w-full accent-teal-500 cursor-pointer",
                            oninput: move |e| {
                                if let Ok(value) = e.value().parse::<f64>() {
                                    change(&move |item| item.opacity = value);
                                }
                            },
                            onchange: move |_| save(),
                        }
                    }
                } else {
                    p { class: "text-[11px] text-zinc-500",
                        if has_items { "Click a text, an image or a video in the player to change it." } else { "Add text, an image or a video, then drag it to its place in the player." }
                    }
                }
            }

            div { class: "px-4 py-3 border-t border-zinc-800 space-y-3 shrink-0",
                if has_items && !other_clips.is_empty() {
                    SameFor { label: "Same overlay for", other_clips, chosen, opens_up: true }
                }
                button {
                    r#type: "submit",
                    class: "w-full h-8 rounded-md bg-[#e2ff22] hover:bg-[#a7cb12] text-black text-xs font-bold transition cursor-pointer",
                    "Apply"
                }
            }
        }
    }
}
