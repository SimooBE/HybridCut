use dioxus::prelude::*;
use crate::state::Segment;
use crate::time_utils::{format_timecode, parse_timecode};

#[component]
pub fn TimecodeDisplay(
    fps: f64,
    duration: f64,
    active_segment: Option<Segment>,
    on_update_segment: EventHandler<(f64, f64)>,
    on_nudge_start: EventHandler<i32>,
    on_nudge_end: EventHandler<i32>,
) -> Element {
    let seg = match active_segment {
        Some(s) => s,
        None => {
            return rsx! {
                div { class: "h-9 flex items-center justify-center text-xs text-zinc-500", "No clip selected" }
            };
        }
    };

    let safe_fps = if fps <= 0.0 { 30.0 } else { fps };
    let total_frames = (duration * safe_fps).round() as i64;
    let in_frame = (seg.start * safe_fps).round() as i64;
    // Out shows the clip's last frame; the clip itself ends one frame later (seg.end).
    let frame_sec = 1.0 / safe_fps;
    let out_frame = ((seg.end * safe_fps).round() as i64 - 1).max(in_frame);

    let in_tc = format_timecode(seg.start, true);
    let out_tc = format_timecode((seg.end - frame_sec).max(seg.start), true);

    let mut in_text = use_signal(|| in_tc.clone());
    let mut out_text = use_signal(|| out_tc.clone());
    let mut in_frame_text = use_signal(|| in_frame.to_string());
    let mut out_frame_text = use_signal(|| out_frame.to_string());

    let mut is_editing_in = use_signal(|| false);
    let mut is_editing_out = use_signal(|| false);
    let mut is_editing_in_frame = use_signal(|| false);
    let mut is_editing_out_frame = use_signal(|| false);

    let display_in_text = if *is_editing_in.read() { in_text.read().clone() } else { in_tc.clone() };
    let display_out_text = if *is_editing_out.read() { out_text.read().clone() } else { out_tc.clone() };
    let display_in_frame_text = if *is_editing_in_frame.read() { in_frame_text.read().clone() } else { in_frame.to_string() };
    let display_out_frame_text = if *is_editing_out_frame.read() { out_frame_text.read().clone() } else { out_frame.to_string() };

    // Keep inputs synced when active_segment changes externally and user is NOT typing in that input
    use_effect(use_reactive((&seg.id, &seg.start, &seg.end, &safe_fps), move |(_id, s, e, f)| {
        if !*is_editing_in.read() {
            in_text.set(format_timecode(s, true));
        }
        if !*is_editing_out.read() {
            out_text.set(format_timecode((e - 1.0 / f).max(s), true));
        }
        if !*is_editing_in_frame.read() {
            in_frame_text.set(((s * f).round() as i64).to_string());
        }
        if !*is_editing_out_frame.read() {
            out_frame_text.set(((e * f).round() as i64 - 1).max((s * f).round() as i64).to_string());
        }
    }));

    let mut commit_in = {
        let seg = seg.clone();
        let on_update_segment = on_update_segment.clone();
        move || {
            let text = in_text.read().clone();
            let parsed = parse_timecode(&text, safe_fps);
            let valid = parsed.clamp(0.0, seg.end - (1.0 / safe_fps));
            on_update_segment.call((valid, seg.end));
            in_text.set(format_timecode(valid, true));
            in_frame_text.set(((valid * safe_fps).round() as i64).to_string());
            is_editing_in.set(false);
        }
    };

    let mut commit_out = {
        let seg = seg.clone();
        let on_update_segment = on_update_segment.clone();
        move || {
            let text = out_text.read().clone();
            let parsed = parse_timecode(&text, safe_fps);
            let valid = (parsed + frame_sec).clamp(seg.start + frame_sec, duration);
            on_update_segment.call((seg.start, valid));
            out_text.set(format_timecode(valid - frame_sec, true));
            out_frame_text.set(((valid * safe_fps).round() as i64 - 1).to_string());
            is_editing_out.set(false);
        }
    };

    let mut commit_in_frame = {
        let seg = seg.clone();
        let on_update_segment = on_update_segment.clone();
        move || {
            let text = in_frame_text.read().clone();
            if let Ok(f) = text.trim().parse::<i64>() {
                let target_sec = (f.clamp(0, total_frames) as f64) / safe_fps;
                let valid = target_sec.clamp(0.0, seg.end - (1.0 / safe_fps));
                on_update_segment.call((valid, seg.end));
                in_text.set(format_timecode(valid, true));
                in_frame_text.set(((valid * safe_fps).round() as i64).to_string());
            } else {
                in_frame_text.set(((seg.start * safe_fps).round() as i64).to_string());
            }
            is_editing_in_frame.set(false);
        }
    };

    let mut commit_out_frame = {
        let seg = seg.clone();
        let on_update_segment = on_update_segment.clone();
        move || {
            let text = out_frame_text.read().clone();
            if let Ok(f) = text.trim().parse::<i64>() {
                let target_sec = ((f.clamp(0, total_frames) + 1) as f64) / safe_fps;
                let valid = target_sec.clamp(seg.start + frame_sec, duration);
                on_update_segment.call((seg.start, valid));
                out_text.set(format_timecode(valid - frame_sec, true));
                out_frame_text.set(((valid * safe_fps).round() as i64 - 1).to_string());
            } else {
                out_frame_text.set(((seg.end * safe_fps).round() as i64 - 1).to_string());
            }
            is_editing_out_frame.set(false);
        }
    };

    rsx! {
        div { class: "h-9 flex items-center justify-center gap-2 text-xs flex-nowrap overflow-x-auto w-full select-none",
            div { class: "flex items-center gap-1.5 bg-zinc-900 border border-zinc-800 rounded-lg p-1 px-2 shadow-xs shrink-0",
                span { class: "font-bold text-teal-400", "IN" }

                button {
                    r#type: "button",
                    class: "p-0.5 text-zinc-400 hover:text-white rounded cursor-pointer transition",
                    title: "Nudge back 1 frame",
                    onclick: move |_| on_nudge_start.call(-1),
                    svg {
                        class: "w-3.5 h-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "2",
                        polyline { points: "15 18 9 12 15 6" }
                    }
                }

                input {
                    r#type: "text",
                    class: "w-28 shrink-0 bg-zinc-950 border border-zinc-800 rounded px-1 py-0.5 text-center font-mono font-semibold text-zinc-100 focus:outline-none focus:border-teal-500",
                    value: "{display_in_text}",
                    onfocus: move |_| {
                        is_editing_in.set(true);
                        in_text.set(in_tc.clone());
                    },
                    oninput: move |e| in_text.set(e.value()),
                    onblur: move |_| commit_in(),
                    onkeydown: move |e| {
                        if e.key() == Key::Enter {
                            commit_in();
                        }
                    },
                }

                button {
                    r#type: "button",
                    class: "p-0.5 text-zinc-400 hover:text-white rounded cursor-pointer transition",
                    title: "Nudge forward 1 frame",
                    onclick: move |_| on_nudge_start.call(1),
                    svg {
                        class: "w-3.5 h-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "2",
                        polyline { points: "9 18 15 12 9 6" }
                    }
                }

                div { class: "flex items-center bg-zinc-950 border border-zinc-800 focus-within:border-zinc-700 rounded px-1.5 py-0.5 ml-0.5 gap-1",
                    input {
                        r#type: "text",
                        class: "w-14 bg-transparent text-center font-mono font-bold text-amber-400 focus:outline-none",
                        title: "IN Frame (0 - {total_frames})",
                        value: "{display_in_frame_text}",
                        onfocus: move |_| {
                            is_editing_in_frame.set(true);
                            in_frame_text.set(in_frame.to_string());
                        },
                        oninput: move |e| in_frame_text.set(e.value()),
                        onblur: move |_| commit_in_frame(),
                        onkeydown: move |e| {
                            if e.key() == Key::Enter {
                                commit_in_frame();
                            }
                        },
                    }
                    span { class: "text-[11px] text-zinc-400 font-medium select-none", "Frames" }
                }
            }

            div { class: "flex items-center gap-1.5 bg-zinc-900 border border-zinc-800 rounded-lg p-1 px-2 shadow-xs shrink-0",
                span { class: "font-bold text-teal-400", "OUT" }

                button {
                    r#type: "button",
                    class: "p-0.5 text-zinc-400 hover:text-white rounded cursor-pointer transition",
                    title: "Nudge back 1 frame",
                    onclick: move |_| on_nudge_end.call(-1),
                    svg {
                        class: "w-3.5 h-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "2",
                        polyline { points: "15 18 9 12 15 6" }
                    }
                }

                input {
                    r#type: "text",
                    class: "w-28 shrink-0 bg-zinc-950 border border-zinc-800 rounded px-1 py-0.5 text-center font-mono font-semibold text-zinc-100 focus:outline-none focus:border-teal-500",
                    value: "{display_out_text}",
                    onfocus: move |_| {
                        is_editing_out.set(true);
                        out_text.set(out_tc.clone());
                    },
                    oninput: move |e| out_text.set(e.value()),
                    onblur: move |_| commit_out(),
                    onkeydown: move |e| {
                        if e.key() == Key::Enter {
                            commit_out();
                        }
                    },
                }

                button {
                    r#type: "button",
                    class: "p-0.5 text-zinc-400 hover:text-white rounded cursor-pointer transition",
                    title: "Nudge forward 1 frame",
                    onclick: move |_| on_nudge_end.call(1),
                    svg {
                        class: "w-3.5 h-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "2",
                        polyline { points: "9 18 15 12 9 6" }
                    }
                }

                div { class: "flex items-center bg-zinc-950 border border-zinc-800 focus-within:border-zinc-700 rounded px-1.5 py-0.5 ml-0.5 gap-1",
                    input {
                        r#type: "text",
                        class: "w-14 bg-transparent text-center font-mono font-bold text-amber-400 focus:outline-none",
                        title: "OUT Frame (0 - {total_frames})",
                        value: "{display_out_frame_text}",
                        onfocus: move |_| {
                            is_editing_out_frame.set(true);
                            out_frame_text.set(out_frame.to_string());
                        },
                        oninput: move |e| out_frame_text.set(e.value()),
                        onblur: move |_| commit_out_frame(),
                        onkeydown: move |e| {
                            if e.key() == Key::Enter {
                                commit_out_frame();
                            }
                        },
                    }
                    span { class: "text-[11px] text-zinc-400 font-medium select-none", "Frames" }
                }
            }
        }
    }
}
