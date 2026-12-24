use dioxus::prelude::*;
use crate::state::VideoMetadata;
use crate::time_utils::{format_timecode, parse_timecode};

/// Editable playhead time + frame display (click to type a time or frame and jump there).
/// Lives in the left side of the player's transport bar. timeline.js keeps the values live
/// through the `timeline-hud-timecode` / `timeline-hud-frame` element IDs.
#[component]
pub fn PlayheadHud(
    #[props(default)]
    metadata: Option<VideoMetadata>,
    #[props(default = 1.0)]
    duration: f64,
    #[props(default = 30.0)]
    fps: f64,
    current_time: Signal<f64>,
    on_seek: EventHandler<f64>,
) -> Element {
    let meta_ref = metadata.as_ref();
    let effective_duration = meta_ref.map(|m| m.duration).unwrap_or(duration).max(0.1);
    let effective_fps = meta_ref
        .map(|m| if m.fps > 0.0 { m.fps } else { 30.0 })
        .unwrap_or(if fps > 0.0 { fps } else { 30.0 });
    let total_frames_count = ((effective_duration * effective_fps).round() as i64).max(1);
    let peek_time = *current_time.peek();
    let current_frame_number = ((peek_time * effective_fps).round() as i64).clamp(0, total_frames_count);
    let cur_time_str = format_timecode(peek_time, true);

    let mut is_editing_frame = use_signal(|| false);
    let mut frame_input_val = use_signal(|| current_frame_number.to_string());
    let mut is_editing_time = use_signal(|| false);
    let mut time_input_val = use_signal(|| cur_time_str.clone());

    rsx! {
            div {
                class: "flex items-center gap-1.5 bg-zinc-950 px-2.5 py-1 rounded-lg border border-zinc-800 text-xs font-mono shadow-xs select-none focus-within:border-zinc-700",
                title: "Playhead: {cur_time_str} (Frame {current_frame_number} of {total_frames_count} @ {effective_fps:.2} fps)",

                input {
                    id: "timeline-hud-timecode",
                    r#type: "text",
                    class: "w-28 bg-transparent text-center font-mono font-semibold text-zinc-100 focus:outline-none focus:bg-zinc-900 rounded px-1 cursor-text",
                    value: if *is_editing_time.read() { "{time_input_val.read()}" } else { "{cur_time_str}" },
                    title: "Current Playhead Time (Click to edit: HH:MM:SS.mmm)",
                    onfocus: move |_| {
                        is_editing_time.set(true);
                        time_input_val.set(format_timecode(*current_time.peek(), true));
                    },
                    oninput: move |e| time_input_val.set(e.value()),
                    onblur: move |_| {
                        is_editing_time.set(false);
                        let val = time_input_val.read().clone();
                        let parsed = parse_timecode(&val, effective_fps);
                        if !parsed.is_nan() && parsed >= 0.0 {
                            let clamped = parsed.clamp(0.0, effective_duration);
                            on_seek.call(clamped);
                            time_input_val.set(format_timecode(clamped, true));
                        } else {
                            time_input_val.set(format_timecode(*current_time.peek(), true));
                        }
                    },
                    onkeydown: move |e: KeyboardEvent| {
                        if e.key() == Key::Enter {
                            is_editing_time.set(false);
                            let val = time_input_val.read().clone();
                            let parsed = parse_timecode(&val, effective_fps);
                            if !parsed.is_nan() && parsed >= 0.0 {
                                let clamped = parsed.clamp(0.0, effective_duration);
                                on_seek.call(clamped);
                                time_input_val.set(format_timecode(clamped, true));
                            } else {
                                time_input_val.set(format_timecode(*current_time.peek(), true));
                            }
                        } else if e.key() == Key::Escape {
                            is_editing_time.set(false);
                            time_input_val.set(format_timecode(*current_time.peek(), true));
                        }
                    },
                }

                div { class: "flex items-center gap-1",
                    input {
                        id: "timeline-hud-frame",
                        r#type: "text",
                        inputmode: "numeric",
                        class: "w-16 bg-transparent text-center font-mono font-bold text-amber-400 focus:outline-none focus:bg-zinc-900 rounded px-0.5 cursor-text",
                        value: if *is_editing_frame.read() { "{frame_input_val.read()}" } else { "{current_frame_number}" },
                        title: "Playhead Frame ({current_frame_number} of {total_frames_count} @ {effective_fps:.2} fps) - Click to jump",
                        onfocus: move |_| {
                            is_editing_frame.set(true);
                            let cur_f = ((*current_time.peek() * effective_fps).round() as i64).clamp(0, total_frames_count);
                            frame_input_val.set(cur_f.to_string());
                        },
                        oninput: move |e| {
                            let filtered = e.value().chars().filter(|c| c.is_ascii_digit()).collect::<String>();
                            frame_input_val.set(filtered);
                        },
                        onblur: move |_| {
                            is_editing_frame.set(false);
                            let val = frame_input_val.read().clone();
                            if let Ok(parsed) = val.trim().parse::<i64>() {
                                let clamped = parsed.clamp(0, total_frames_count);
                                let target = (clamped as f64) / effective_fps;
                                on_seek.call(target.clamp(0.0, effective_duration));
                                frame_input_val.set(clamped.to_string());
                            } else {
                                let cur_f = ((*current_time.peek() * effective_fps).round() as i64).clamp(0, total_frames_count);
                                frame_input_val.set(cur_f.to_string());
                            }
                        },
                        onkeydown: move |e: KeyboardEvent| {
                            if e.key() == Key::Enter {
                                is_editing_frame.set(false);
                                let val = frame_input_val.read().clone();
                                if let Ok(parsed) = val.trim().parse::<i64>() {
                                    let clamped = parsed.clamp(0, total_frames_count);
                                    let target = (clamped as f64) / effective_fps;
                                    on_seek.call(target.clamp(0.0, effective_duration));
                                    frame_input_val.set(clamped.to_string());
                                } else {
                                    let cur_f = ((*current_time.peek() * effective_fps).round() as i64).clamp(0, total_frames_count);
                                    frame_input_val.set(cur_f.to_string());
                                }
                            } else if e.key() == Key::Escape {
                                is_editing_frame.set(false);
                                let cur_f = ((*current_time.peek() * effective_fps).round() as i64).clamp(0, total_frames_count);
                                frame_input_val.set(cur_f.to_string());
                            }
                        },
                    }
                    span { class: "hc-hud-label text-[11px] text-zinc-400 font-medium select-none", "Frames" }
                }
            }
    }
}
