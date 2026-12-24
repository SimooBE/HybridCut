use dioxus::prelude::*;
use crate::state::Segment;

#[component]
pub fn RemoveClipsModal(
    fps: f64,
    segments: Vec<Segment>,
    active_segment_id: Option<String>,
    selected_segment_ids: Vec<String>,
    on_close: EventHandler<()>,
    on_remove_segments: EventHandler<Vec<String>>,
) -> Element {
    let mut mode = use_signal(|| "selected".to_string()); // "selected" | "short"
    let mut frame_threshold = use_signal(|| 5usize);
    let mut frame_input = use_signal(|| "5".to_string());

    let safe_fps = if fps <= 0.0 { 30.0 } else { fps };

    let selected_clips: Vec<Segment> = {
        let matched: Vec<Segment> = segments
            .iter()
            .filter(|s| selected_segment_ids.contains(&s.id))
            .cloned()
            .collect();
        if !matched.is_empty() {
            matched
        } else if let Some(ref act_id) = active_segment_id {
            segments.iter().filter(|s| s.id == *act_id).cloned().collect()
        } else if let Some(first) = segments.first() {
            vec![first.clone()]
        } else {
            vec![]
        }
    };

    let selected_ids: Vec<String> = selected_clips.iter().map(|s| s.id.clone()).collect();

    let thresh = *frame_threshold.read();
    let short_clips: Vec<Segment> = segments
        .iter()
        .filter(|s| {
            let dur = (s.end - s.start).max(0.0);
            let frames = (dur * safe_fps).round() as usize;
            frames <= thresh
        })
        .cloned()
        .collect();

    let short_clip_ids: Vec<String> = short_clips.iter().map(|s| s.id.clone()).collect();

    let is_selected_mode = *mode.read() == "selected";
    let target_ids = if is_selected_mode {
        selected_ids.clone()
    } else {
        short_clip_ids.clone()
    };
    let can_remove = !target_ids.is_empty();

    let display_fps = if safe_fps.fract() == 0.0 {
        format!("{:.0}", safe_fps)
    } else {
        format!("{:.2}", safe_fps)
    };

    let plural_s = if short_clips.len() == 1 { "" } else { "s" };
    let short_alert_msg = format!(
        "{} clip{} with {} or fewer frames at {} fps.",
        short_clips.len(),
        plural_s,
        thresh,
        display_fps,
    );

    let remove_btn_text = if is_selected_mode {
        if !selected_clips.is_empty() {
            format!("Remove {} clip{}", selected_clips.len(), if selected_clips.len() == 1 { "" } else { "s" })
        } else {
            "Remove".to_string()
        }
    } else {
        if !short_clips.is_empty() {
            format!("Remove {} clip{}", short_clips.len(), plural_s)
        } else {
            "Remove".to_string()
        }
    };

    let selected_subtext = if selected_clips.len() > 1 {
        format!("Remove the {} clips currently selected.", selected_clips.len())
    } else if selected_clips.len() == 1 {
        format!("Remove \"{}\".", selected_clips[0].name)
    } else {
        "No clip is currently selected.".to_string()
    };

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4 select-none",
            onclick: move |_| on_close.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden flex flex-col",
                style: "max-width: 420px;",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-5 py-4 border-b border-zinc-800 flex items-center justify-between",
                    h2 { class: "text-sm font-semibold text-zinc-100", "Remove clips" }
                    button {
                        r#type: "button",
                        class: "p-1 text-zinc-500 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                        onclick: move |_| on_close.call(()),
                        svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "p-5 space-y-4",
                    div {
                        onclick: move |_| mode.set("selected".to_string()),
                        class: "flex items-start gap-3 cursor-pointer",
                        input {
                            r#type: "radio",
                            name: "removeMode",
                            checked: is_selected_mode,
                            onchange: move |_| mode.set("selected".to_string()),
                            class: "mt-0.5 w-4 h-4 shrink-0 accent-teal-400 cursor-pointer",
                        }
                        div { class: "min-w-0",
                            p { class: "text-sm font-medium text-zinc-100", "Selected clips" }
                            p { class: "text-xs text-zinc-400 mt-0.5", "{selected_subtext}" }
                        }
                    }

                    div {
                        onclick: move |_| mode.set("short".to_string()),
                        class: "flex items-start gap-3 cursor-pointer",
                        input {
                            r#type: "radio",
                            name: "removeMode",
                            checked: !is_selected_mode,
                            onchange: move |_| mode.set("short".to_string()),
                            class: "mt-0.5 w-4 h-4 shrink-0 accent-teal-400 cursor-pointer",
                        }
                        div { class: "min-w-0 flex-1",
                            p { class: "text-sm font-medium text-zinc-100", "Short clips" }
                            p { class: "text-xs text-zinc-400 mt-0.5", "Every clip with {thresh} or fewer frames." }

                            if !is_selected_mode {
                                div {
                                    class: "mt-3 flex items-center gap-2",
                                    onclick: move |e| e.stop_propagation(),
                                    span { class: "text-xs text-zinc-300", "Max frames" }
                                    input {
                                        r#type: "number",
                                        min: "1",
                                        max: "99999",
                                        value: "{frame_input}",
                                        oninput: move |e| {
                                            let val = e.value();
                                            frame_input.set(val.clone());
                                            if let Ok(p) = val.parse::<usize>() {
                                                if p > 0 {
                                                    frame_threshold.set(p);
                                                }
                                            }
                                        },
                                        class: "w-20 h-8 px-2 text-xs text-zinc-100 bg-zinc-950 border border-zinc-700 rounded-md focus:outline-none focus:border-teal-500",
                                    }
                                }
                                if !short_clips.is_empty() {
                                    p { class: "text-xs text-zinc-300 mt-2", "{short_alert_msg}" }
                                } else {
                                    p { class: "text-xs text-zinc-500 mt-2", "No clips have {thresh} or fewer frames." }
                                }
                            }
                        }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#141519] flex justify-end gap-2",
                    button {
                        r#type: "button",
                        onclick: move |_| on_close.call(()),
                        class: "px-4 py-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                        "Cancel"
                    }
                    button {
                        r#type: "button",
                        disabled: !can_remove,
                        onclick: move |_| {
                            if can_remove {
                                on_remove_segments.call(target_ids.clone());
                                on_close.call(());
                            }
                        },
                        class: "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-rose-600 hover:bg-rose-500 text-white cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed",
                        "{remove_btn_text}"
                    }
                }
            }
        }
    }
}
