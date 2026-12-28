use dioxus::prelude::*;
use crate::components::modals::paste_ranges_modal::PasteRangesModal;
use crate::state::{
    compute_timeline_clip_positions, is_clip_order_changed, Segment, TimelineClipPosition,
    VideoMetadata, CLIP_COLOR_PRESETS,
};
use crate::time_utils::{format_compact_timecode, format_timecode};

const WAIT_FOR_RELEASE: &str = r#"
    const list = document.getElementById('clip-list');
    let step = 0;
    const move = (e) => {
        const box = list.getBoundingClientRect();
        step = e.clientY < box.top + 40 ? -12 : (e.clientY > box.bottom - 40 ? 12 : 0);
    };
    const timer = setInterval(() => { if (list && step) list.scrollTop += step; }, 16);
    if (list) window.addEventListener('mousemove', move);
    await new Promise((done) => {
        window.addEventListener('mouseup', done, { once: true, capture: true });
        window.addEventListener('blur', done, { once: true });
    });
    clearInterval(timer);
    window.removeEventListener('mousemove', move);
    return true;
"#;

#[component]
fn CutCard(
    seg: Segment,
    idx: usize,
    total_clips: usize,
    safe_fps: f64,
    is_active: bool,
    is_selected: bool,
    can_delete: bool,
    can_drag: bool,
    timeline_pos: TimelineClipPosition,
    is_extending: bool,
    mut extension_amount: Signal<String>,
    mut extension_unit: Signal<String>,
    mut color_picker_segment_id: Signal<Option<String>>,
    mut dragged_idx: Signal<Option<usize>>,
    mut drop_idx: Signal<Option<usize>>,
    on_select_segment: EventHandler<String>,
    on_toggle_select_segment: EventHandler<(String, bool, bool)>,
    on_seek: EventHandler<f64>,
    on_play_segment: EventHandler<String>,
    on_move_segment: EventHandler<(usize, i32)>,
    on_reorder_segment: EventHandler<(usize, usize)>,
    on_delete_segment: EventHandler<String>,
    on_update_name: EventHandler<(String, String)>,
    on_update_color: EventHandler<(String, String)>,
    on_toggle_audio_muted: EventHandler<String>,
    on_set_speed: EventHandler<(Option<String>, f64, bool)>,
    mut speed_segment_id: Signal<Option<String>>,
    on_set_zoom: EventHandler<(Vec<String>, Option<crate::state::ClipZoom>)>,
    mut zoom_segment_id: Signal<Option<String>>,
    zoom_targets: Vec<crate::components::clip_zoom::OtherClip>,
    on_extend_segment: EventHandler<(String, f64)>,
    on_toggle_extending: EventHandler<String>,
) -> Element {
    let seg_id = seg.id.clone();
    let _ = &timeline_pos;
    let duration = seg.output_duration();
    let is_speed_open = speed_segment_id.read().as_deref() == Some(&seg_id);
    let is_zoom_open = zoom_segment_id.read().as_deref() == Some(&seg_id);
    let zoomed = seg.zoomed();
    let clip_frames = if duration > 0.0 {
        ((duration * safe_fps).round() as i64).max(1)
    } else {
        0
    };
    let is_hours_clip = duration >= 3600.0;
    let clip_color = crate::state::clip_css_color(&seg.color);
    let is_dragging_this = *dragged_idx.read() == Some(idx);
    let is_color_picker_open = color_picker_segment_id.read().as_deref() == Some(&seg_id);

    let drop_mark = match (*dragged_idx.read(), *drop_idx.read()) {
        (Some(from), Some(to)) if to == idx && from != to => " box-shadow: 0 0 0 2px rgb(var(--accent-raw-rgb));",
        _ => "",
    };
    let card_style = format!("--clip-color: {};{}", clip_color, drop_mark);
    let card_state_class = if is_active {
        "hc-clip-card is-active"
    } else if is_selected {
        "hc-clip-card is-selected"
    } else {
        "hc-clip-card"
    };

    let in_str = format_timecode(seg.start, true);
    let out_str = format_timecode((seg.end - 1.0 / safe_fps).max(seg.start), true);
    let dur_str = format_compact_timecode(duration);

    let ext_amount_num = extension_amount.read().parse::<f64>().unwrap_or(0.0);
    let ext_multiplier = match extension_unit.read().as_str() {
        "hours" => 3600.0,
        "minutes" => 60.0,
        _ => 1.0,
    };
    let is_times = extension_unit.read().as_str() == "times";
    let loop_len = match (seg.loop_start, seg.loop_end) {
        (Some(a), Some(b)) if b > a => b - a,
        _ => (seg.end - seg.start).max(0.0),
    };
    let extension_seconds = if is_times {
        ext_amount_num * loop_len - (seg.end - seg.start)
    } else {
        ext_amount_num * ext_multiplier
    };
    let extension_is_valid = extension_seconds > 0.0;

    let seg_id_for_select = seg_id.clone();
    let clip_start = seg.start;
    let card_class = if is_dragging_this {
        format!("{} is-dragging p-2.5 rounded-lg border transition-all cursor-pointer select-none relative opacity-40", card_state_class)
    } else if is_color_picker_open || is_zoom_open {
        format!("{} p-2.5 rounded-lg border transition-all cursor-pointer select-none relative z-50", card_state_class)
    } else {
        format!("{} p-2.5 rounded-lg border transition-all cursor-pointer select-none relative hover:brightness-110", card_state_class)
    };

    rsx! {
        div {
            class: "{card_class}",
            style: "{card_style}",
            onmouseenter: move |_| {
                if dragged_idx.peek().is_some() {
                    drop_idx.set(Some(idx));
                }
            },
            onclick: move |e| {
                let shift = e.modifiers().shift();
                let ctrl = e.modifiers().ctrl() || e.modifiers().meta();
                if shift || ctrl {
                    on_toggle_select_segment.call((seg_id_for_select.clone(), shift, ctrl));
                } else {
                    on_select_segment.call(seg_id_for_select.clone());
                    on_seek.call(clip_start);
                }
            },
            ondoubleclick: {
                let s_id = seg_id.clone();
                move |e: MouseEvent| {
                    e.stop_propagation();
                    on_select_segment.call(s_id.clone());
                    on_play_segment.call(s_id.clone());
                }
            },

            div { class: "flex items-center justify-between mb-2 gap-1.5",
                div { class: "flex items-center gap-1.5 min-w-0 flex-1",
                    if can_drag {
                        div {
                            class: "cursor-grab active:cursor-grabbing text-zinc-500 hover:text-zinc-300 p-0.5 -ml-1 shrink-0",
                            title: "Drag onto another clip to swap them",
                            ondoubleclick: move |e: MouseEvent| e.stop_propagation(),
                            onmousedown: move |e: MouseEvent| {
                                e.prevent_default();
                                e.stop_propagation();
                                dragged_idx.set(Some(idx));
                                drop_idx.set(Some(idx));
                                spawn(async move {
                                    let _ = dioxus::document::eval(WAIT_FOR_RELEASE).await;
                                    let to = *drop_idx.peek();
                                    dragged_idx.set(None);
                                    drop_idx.set(None);
                                    if let Some(to) = to.filter(|to| *to != idx) {
                                        on_reorder_segment.call((idx, to));
                                    }
                                });
                            },
                            svg {
                                class: "w-4 h-4",
                                view_box: "0 0 24 24",
                                fill: "currentColor",
                                circle { cx: "9", cy: "5", r: "1.5" }
                                circle { cx: "9", cy: "12", r: "1.5" }
                                circle { cx: "9", cy: "19", r: "1.5" }
                                circle { cx: "15", cy: "5", r: "1.5" }
                                circle { cx: "15", cy: "12", r: "1.5" }
                                circle { cx: "15", cy: "19", r: "1.5" }
                            }
                        }
                    }

                    div {
                        class: "relative shrink-0 flex items-center",
                        ondoubleclick: move |e: MouseEvent| e.stop_propagation(),
                        if is_color_picker_open {
                            div {
                                class: "fixed inset-0 z-50 bg-transparent",
                                style: "cursor: default;",
                                onmousedown: move |e| {
                                    e.stop_propagation();
                                    color_picker_segment_id.set(None);
                                },
                                onclick: move |e| {
                                    e.stop_propagation();
                                    color_picker_segment_id.set(None);
                                },
                            }
                        }

                        button {
                            r#type: "button",
                            title: "Clip color (Click to change)",
                            class: if is_color_picker_open {
                                "hc-clip-tone-bg relative z-50 w-3 h-3 rounded-full border border-white/30 hover:border-white transition-transform hover:scale-125 shadow-xs cursor-pointer"
                            } else {
                                "hc-clip-tone-bg w-3 h-3 rounded-full border border-white/30 hover:border-white transition-transform hover:scale-125 shadow-xs cursor-pointer"
                            },
                            onmousedown: move |e: MouseEvent| e.stop_propagation(),
                            onclick: {
                                let s_id = seg_id.clone();
                                move |e: MouseEvent| {
                                    e.stop_propagation();
                                    let cur = color_picker_segment_id.read().clone();
                                    if cur.as_deref() == Some(&s_id) {
                                        color_picker_segment_id.set(None);
                                    } else {
                                        color_picker_segment_id.set(Some(s_id.clone()));
                                    }
                                }
                            },
                        }

                        if is_color_picker_open {
                            div {
                                class: "absolute left-0 top-5 z-50 p-2 bg-zinc-900 border border-zinc-700 rounded-lg shadow-2xl grid grid-cols-5 gap-1.5 w-44",
                                onmousedown: move |e| e.stop_propagation(),
                                onclick: move |e| e.stop_propagation(),
                                for preset in CLIP_COLOR_PRESETS.iter() {
                                    {
                                        let is_current = clip_color.eq_ignore_ascii_case(preset.hex);
                                        let preset_hex = preset.hex.to_string();
                                        let seg_id_color = seg_id.clone();
                                        rsx! {
                                            button {
                                                key: "{preset.hex}",
                                                r#type: "button",
                                                title: "{preset.name}",
                                                style: "--swatch-color: {preset.hex};",
                                                class: if is_current {
                                                    "hc-clip-swatch w-5 h-5 rounded-full border border-white ring-2 ring-white/40 scale-110 transition-transform flex items-center justify-center cursor-pointer"
                                                } else {
                                                    "hc-clip-swatch w-5 h-5 rounded-full border border-zinc-700/80 hover:border-zinc-400 transition-transform hover:scale-115 flex items-center justify-center cursor-pointer"
                                                },
                                                onclick: move |e| {
                                                    e.stop_propagation();
                                                    on_update_color.call((seg_id_color.clone(), preset_hex.clone()));
                                                    color_picker_segment_id.set(None);
                                                },
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    input {
                        r#type: "text",
                        class: "bg-transparent hover:bg-zinc-800/40 focus:bg-zinc-800 text-xs font-semibold text-zinc-200 focus:outline-none rounded px-1 py-0.5 min-w-0 flex-1 truncate transition",
                        value: "{seg.name}",
                        placeholder: "Clip name",
                        onclick: move |e: MouseEvent| e.stop_propagation(),
                        ondoubleclick: move |e: MouseEvent| e.stop_propagation(),
                        onkeydown: move |e: KeyboardEvent| {
                            if e.key() == Key::Enter {
                                let _ = dioxus::document::eval(
                                    "if (document.activeElement && document.activeElement.blur) document.activeElement.blur();",
                                );
                            }
                        },
                        onchange: {
                            let s_id = seg_id.clone();
                            move |e: FormEvent| on_update_name.call((s_id.clone(), e.value()))
                        },
                    }
                }

                div {
                    class: "flex items-center gap-0.5 shrink-0",
                    ondoubleclick: move |e: MouseEvent| e.stop_propagation(),
                    if can_drag {
                        button {
                            r#type: "button",
                            disabled: idx == 0,
                            title: if idx == 0 { "Already at top" } else { "Move clip up" },
                            class: "p-0.5 hover:bg-zinc-800 disabled:opacity-20 text-zinc-400 hover:text-teal-400 rounded transition cursor-pointer disabled:cursor-not-allowed",
                            onclick: move |e: MouseEvent| {
                                e.stop_propagation();
                                on_move_segment.call((idx, -1));
                            },
                            svg {
                                class: "w-4 h-4",
                                view_box: "0 0 24 24",
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "2",
                                line { x1: "12", y1: "19", x2: "12", y2: "5" }
                                polyline { points: "5 12 12 5 19 12" }
                            }
                        }
                        button {
                            r#type: "button",
                            disabled: idx + 1 >= total_clips,
                            title: if idx + 1 >= total_clips { "Already at bottom" } else { "Move clip down" },
                            class: "p-0.5 hover:bg-zinc-800 disabled:opacity-20 text-zinc-400 hover:text-teal-400 rounded transition cursor-pointer disabled:cursor-not-allowed",
                            onclick: move |e: MouseEvent| {
                                e.stop_propagation();
                                on_move_segment.call((idx, 1));
                            },
                            svg {
                                class: "w-4 h-4",
                                view_box: "0 0 24 24",
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "2",
                                line { x1: "12", y1: "5", x2: "12", y2: "19" }
                                polyline { points: "19 12 12 19 5 12" }
                            }
                        }
                    }

                    button {
                        r#type: "button",
                        title: "Loop clip from its Out point",
                        class: if is_extending {
                            "p-0.5 rounded transition cursor-pointer bg-teal-500/20 text-teal-300"
                        } else {
                            "p-0.5 rounded transition cursor-pointer text-zinc-400 hover:bg-zinc-800 hover:text-teal-400"
                        },
                        onclick: {
                            let s_id = seg_id.clone();
                            move |e: MouseEvent| {
                                e.stop_propagation();
                                on_toggle_extending.call(s_id.clone());
                            }
                        },
                        svg {
                            class: "w-4 h-4",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            path { d: "m2 9 3-3 3 3" }
                            path { d: "M13 18H7a2 2 0 0 1-2-2V6" }
                            path { d: "m22 15-3 3-3-3" }
                            path { d: "M11 6h6a2 2 0 0 1 2 2v10" }
                        }
                    }

                    button {
                        r#type: "button",
                        title: "Jump playhead to clip start",
                        class: "p-0.5 hover:bg-zinc-800 text-zinc-400 hover:text-teal-400 rounded transition cursor-pointer",
                        onclick: {
                            let s_id = seg_id.clone();
                            move |e: MouseEvent| {
                                e.stop_propagation();
                                on_select_segment.call(s_id.clone());
                                on_seek.call(clip_start);
                            }
                        },
                        svg {
                            class: "w-4 h-4",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            polyline { points: "11 17 6 12 11 7" }
                            polyline { points: "18 17 13 12 18 7" }
                        }
                    }

                    button {
                        r#type: "button",
                        title: if seg.audio_muted { "Unmute Audio" } else { "Mute Audio for this cut" },
                        class: if seg.audio_muted {
                            "p-0.5 rounded transition cursor-pointer text-rose-400 hover:bg-rose-500/20"
                        } else {
                            "p-0.5 rounded transition cursor-pointer text-zinc-500 hover:text-zinc-300 hover:bg-zinc-800"
                        },
                        onclick: {
                            let s_id = seg_id.clone();
                            move |e: MouseEvent| {
                                e.stop_propagation();
                                on_toggle_audio_muted.call(s_id.clone());
                            }
                        },
                        if seg.audio_muted {
                            svg {
                                class: "w-4 h-4",
                                view_box: "0 0 24 24",
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "2",
                                polygon { points: "11 5 6 9 2 9 2 15 6 15 11 19 11 5" }
                                line { x1: "22", y1: "9", x2: "16", y2: "15" }
                                line { x1: "16", y1: "9", x2: "22", y2: "15" }
                            }
                        } else {
                            svg {
                                class: "w-4 h-4",
                                view_box: "0 0 24 24",
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "2",
                                polygon { points: "11 5 6 9 2 9 2 15 6 15 11 19 11 5" }
                                path { d: "M15.54 8.46a5 5 0 0 1 0 7.07" }
                                path { d: "M19.07 4.93a10 10 0 0 1 0 14.14" }
                            }
                        }
                    }

                    button {
                        r#type: "button",
                        title: "Change speed",
                        class: if seg.has_speed() || is_speed_open {
                            "p-0.5 rounded transition cursor-pointer text-teal-400 hover:bg-zinc-800"
                        } else {
                            "p-0.5 rounded transition cursor-pointer text-zinc-500 hover:text-zinc-300 hover:bg-zinc-800"
                        },
                        onclick: {
                            let s_id = seg_id.clone();
                            move |e: MouseEvent| {
                                e.stop_propagation();
                                speed_segment_id.set(if is_speed_open { None } else { Some(s_id.clone()) });
                            }
                        },
                        if seg.has_speed() {
                            span { class: "block text-[11px] font-bold tabular-nums", "{crate::state::speed_text(seg.rate())}x" }
                        } else {
                            svg {
                                class: "w-4 h-4",
                                view_box: "0 0 24 24",
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "2",
                                path { d: "M4.9 19.1a10 10 0 1 1 14.2 0" }
                                path { d: "M12 12l4-4" }
                            }
                        }
                    }

                    button {
                        r#type: "button",
                        title: if let Some(z) = zoomed { "Zoom ({z.percent()}%)" } else { "Zoom" },
                        class: if zoomed.is_some() || is_zoom_open {
                            "p-0.5 rounded transition cursor-pointer text-teal-400 hover:bg-zinc-800"
                        } else {
                            "p-0.5 rounded transition cursor-pointer text-zinc-500 hover:text-zinc-300 hover:bg-zinc-800"
                        },
                        onclick: {
                            let s_id = seg_id.clone();
                            move |e: MouseEvent| {
                                e.stop_propagation();
                                zoom_segment_id.set(if is_zoom_open { None } else { Some(s_id.clone()) });
                            }
                        },
                        svg {
                            class: "w-4 h-4",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            circle { cx: "11", cy: "11", r: "7" }
                            line { x1: "21", y1: "21", x2: "16", y2: "16" }
                            line { x1: "11", y1: "8", x2: "11", y2: "14" }
                            line { x1: "8", y1: "11", x2: "14", y2: "11" }
                        }
                    }

                    if can_delete {
                        button {
                            r#type: "button",
                            title: "Delete clip",
                            class: "p-0.5 hover:bg-rose-500/20 text-zinc-500 hover:text-rose-400 rounded transition cursor-pointer",
                            onclick: {
                                let s_id = seg_id.clone();
                                move |e: MouseEvent| {
                                    e.stop_propagation();
                                    on_delete_segment.call(s_id.clone());
                                }
                            },
                            svg {
                                class: "w-4 h-4",
                                view_box: "0 0 24 24",
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "2",
                                polyline { points: "3 6 5 6 21 6" }
                                path { d: "M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" }
                            }
                        }
                    }
                }
            }

            div { class: "grid grid-cols-2 gap-2 py-2 border-y border-zinc-800/80 font-mono",
                div {
                    span { class: "block text-[11px] font-semibold text-zinc-400 uppercase tracking-wider", "In" }
                    span { class: "block text-sm font-semibold text-zinc-100 mt-0.5 tabular-nums", "{in_str}" }
                }
                div { class: "text-right",
                    span { class: "block text-[11px] font-semibold text-zinc-400 uppercase tracking-wider", "Out" }
                    span { class: "block text-sm font-semibold text-zinc-100 mt-0.5 tabular-nums", "{out_str}" }
                }
            }

            if is_speed_open {
                crate::components::clip_speed::ClipSpeedBox {
                    seg: seg.clone(),
                    several_clips: can_delete,
                    on_apply: {
                        let s_id = seg_id.clone();
                        move |(speed, smooth, all_clips): (f64, bool, bool)| {
                            on_set_speed.call((if all_clips { None } else { Some(s_id.clone()) }, speed, smooth));
                            speed_segment_id.set(None);
                        }
                    },
                    on_close: move |_| speed_segment_id.set(None),
                }
            }

            if is_zoom_open {
                crate::components::clip_zoom::ClipZoomBox {
                    seg: seg.clone(),
                    other_clips: zoom_targets.clone(),
                    on_apply: move |change| on_set_zoom.call(change),
                    on_show_clip: {
                        let s_id = seg_id.clone();
                        move |is_elsewhere: bool| {
                            on_select_segment.call(s_id.clone());
                            if is_elsewhere {
                                on_seek.call(clip_start);
                            }
                        }
                    },
                    on_close: move |_| zoom_segment_id.set(None),
                }
            }

            if is_extending {
                form {
                    class: "mt-2.5 rounded-lg border border-teal-500/25 bg-teal-500/5 p-2.5 space-y-2",
                    onsubmit: {
                        let s_id = seg_id.clone();
                        move |e: FormEvent| {
                            e.stop_propagation();
                            if extension_is_valid {
                                on_extend_segment.call((s_id.clone(), extension_seconds));
                                on_toggle_extending.call(s_id.clone());
                            }
                        }
                    },
                    onclick: move |e: MouseEvent| e.stop_propagation(),
                    ondoubleclick: move |e: MouseEvent| e.stop_propagation(),

                    div { class: "flex items-center justify-between",
                        div {
                            div { class: "flex items-center gap-1.5 text-[11px] font-semibold text-zinc-200",
                                svg {
                                    class: "w-3.5 h-3.5 text-teal-400",
                                    view_box: "0 0 24 24",
                                    fill: "none",
                                    stroke: "currentColor",
                                    stroke_width: "2",
                                    path { d: "m2 9 3-3 3 3" }
                                    path { d: "M13 18H7a2 2 0 0 1-2-2V6" }
                                    path { d: "m22 15-3 3-3-3" }
                                    path { d: "M11 6h6a2 2 0 0 1 2 2v10" }
                                }
                                span { "Loop clip" }
                            }
                            p { class: "mt-0.5 text-[9px] text-zinc-500", "Repeat this clip after its current Out point" }
                        }
                        button {
                            r#type: "button",
                            title: "Close extend control",
                            class: "p-0.5 text-zinc-500 hover:text-zinc-200 rounded transition cursor-pointer",
                            onclick: {
                                let s_id = seg_id.clone();
                                move |_| on_toggle_extending.call(s_id.clone())
                            },
                            svg {
                                class: "w-3.5 h-3.5",
                                view_box: "0 0 24 24",
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "2",
                                line { x1: "18", y1: "6", x2: "6", y2: "18" }
                                line { x1: "6", y1: "6", x2: "18", y2: "18" }
                            }
                        }
                    }

                    div { class: "flex items-center gap-1.5",
                        input {
                            r#type: "number",
                            min: "0.1",
                            step: "0.1",
                            value: "{extension_amount.read()}",
                            oninput: move |e| extension_amount.set(e.value()),
                            class: "min-w-0 flex-1 rounded-md border border-zinc-700 bg-zinc-950 px-2 py-1.5 text-xs font-mono text-zinc-100 outline-none transition focus:border-teal-500 focus:ring-1 focus:ring-teal-500/30",
                        }
                        select {
                            value: "{extension_unit.read()}",
                            onchange: move |e| extension_unit.set(e.value()),
                            class: "rounded-md border border-zinc-700 bg-zinc-950 px-2 py-1.5 text-xs text-zinc-200 outline-none focus:border-teal-500 cursor-pointer",
                            option { value: "seconds", "seconds" }
                            option { value: "minutes", "minutes" }
                            option { value: "hours", "hours" }
                            option { value: "times", "times" }
                        }
                        button {
                            r#type: "submit",
                            disabled: !extension_is_valid,
                            class: "rounded-md bg-[#e2ff22] hover:bg-[#a7cb12] text-black px-2.5 py-1.5 text-[11px] font-bold transition disabled:cursor-not-allowed disabled:bg-zinc-800 disabled:text-zinc-600 disabled:border-zinc-700 disabled:opacity-40 cursor-pointer",
                            "Apply"
                        }
                    }

                    div {
                        class: if extension_is_valid { "text-[9px] text-zinc-500" } else { "text-[9px] text-amber-400" },
                        if extension_seconds > 0.0 {
                            span {
                                {
                                    let new_out_str = format_timecode(seg.end + extension_seconds - 1.0 / safe_fps, true);
                                    let ext_str = format_timecode(extension_seconds, true);
                                    if is_times {
                                        format!("New Out: {} • Plays the clip {} times in total", new_out_str, extension_amount.read().trim())
                                    } else {
                                        format!("New Out: {} • Repeats selected content for {}", new_out_str, ext_str)
                                    }
                                }
                            }
                        } else if is_times {
                            span { "Enter more times than the clip plays now (at least 2)." }
                        } else {
                            span { "Enter an amount greater than zero." }
                        }
                    }
                }
            }

            div { class: "mt-2 flex items-center justify-between gap-1.5",
                div { class: "flex items-center gap-1 min-w-0",
                    span {
                        class: if is_hours_clip { "text-zinc-400 font-medium text-[11px]" } else { "text-zinc-400 font-medium text-xs" },
                        "Duration:"
                    }
                    span {
                        class: if is_hours_clip {
                            "hc-clip-tone-text font-mono font-bold tabular-nums whitespace-nowrap text-xs"
                        } else {
                            "hc-clip-tone-text font-mono font-bold tabular-nums whitespace-nowrap text-sm"
                        },
                        "{dur_str}"
                    }
                }
                div {
                    class: "flex items-center gap-1 shrink-0",
                    title: "{clip_frames} frames @ {safe_fps} fps",
                    span {
                        class: if is_hours_clip { "text-zinc-400 font-medium text-[11px]" } else { "text-zinc-400 font-medium text-xs" },
                        "Frames:"
                    }
                    span {
                        class: if is_hours_clip {
                            "hc-clip-tone-text font-mono font-bold tabular-nums whitespace-nowrap text-xs"
                        } else {
                            "hc-clip-tone-text font-mono font-bold tabular-nums whitespace-nowrap text-sm"
                        },
                        "{clip_frames}"
                    }
                }
            }
        }
    }
}

#[component]
pub fn CutList(
    fps: f64,
    metadata: Option<VideoMetadata>,
    segments: Vec<Segment>,
    active_segment_id: Option<String>,
    #[props(default)]
    selected_segment_ids: Vec<String>,
    #[props(default)]
    is_dirty: bool,
    #[props(default)]
    is_collapsed: bool,
    on_select_segment: EventHandler<String>,
    #[props(default)]
    on_toggle_select_segment: EventHandler<(String, bool, bool)>,
    on_seek: EventHandler<f64>,
    on_add_segment: EventHandler<()>,
    #[props(default)]
    on_add_multiple_segments: EventHandler<Vec<Segment>>,
    #[props(default)]
    on_sort_segments: EventHandler<()>,
    #[props(default)]
    on_move_segment: EventHandler<(usize, i32)>,
    #[props(default)]
    on_reorder_segment: EventHandler<(usize, usize)>,
    on_delete_segment: EventHandler<String>,
    on_update_name: EventHandler<(String, String)>,
    #[props(default)]
    on_update_color: EventHandler<(String, String)>,
    #[props(default)]
    on_toggle_audio_muted: EventHandler<String>,
    #[props(default)]
    on_set_speed: EventHandler<(Option<String>, f64, bool)>,
    #[props(default)]
    on_set_zoom: EventHandler<(Vec<String>, Option<crate::state::ClipZoom>)>,
    #[props(default)]
    on_extend_segment: EventHandler<(String, f64)>,
    #[props(default)]
    on_play_segment: EventHandler<String>,
    on_open_export: EventHandler<()>,
    #[props(default)]
    on_save_project: EventHandler<()>,
) -> Element {
    let safe_fps = if fps <= 0.0 { 30.0 } else { fps };
    let _ = (&on_save_project, is_dirty);
    let total_duration: f64 = segments.iter().map(|s| s.output_duration()).sum();
    let total_duration_str = format_timecode(total_duration, false);

    let is_reordered = is_clip_order_changed(&segments);
    let clip_positions = compute_timeline_clip_positions(&segments, is_reordered);

    let mut is_paste_modal_open = use_signal(|| false);
    let mut color_picker_segment_id = use_signal(|| Option::<String>::None);
    let speed_segment_id = use_signal(|| Option::<String>::None);
    let zoom_segment_id = use_signal(|| Option::<String>::None);
    let mut extension_segment_id = use_signal(|| Option::<String>::None);
    let mut extension_amount = use_signal(|| "5".to_string());
    let mut extension_unit = use_signal(|| "seconds".to_string());
    let dragged_idx = use_signal(|| Option::<usize>::None);
    let drop_idx = use_signal(|| Option::<usize>::None);

    dioxus::desktop::use_wry_event_handler(move |event, _| {
        if let dioxus::desktop::tao::event::Event::WindowEvent { event, .. } = event {
            if matches!(
                event,
                dioxus::desktop::tao::event::WindowEvent::Focused(false)
                    | dioxus::desktop::tao::event::WindowEvent::Moved(_)
                    | dioxus::desktop::tao::event::WindowEvent::Resized(_)
            ) && color_picker_segment_id.read().is_some()
            {
                color_picker_segment_id.set(None);
            }
        }
    });

    #[cfg(target_os = "windows")]
    {
        use_future(move || async move {
            use dioxus::desktop::tao::platform::windows::WindowExtWindows;
            let hwnd = dioxus::desktop::window().hwnd();
            let mut rx = crate::components::header::win_titlebar_dismiss::subscribe(hwnd);
            loop {
                match rx.recv().await {
                    Ok(()) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        if color_picker_segment_id.read().is_some() {
                            color_picker_segment_id.set(None);
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    use_effect(use_reactive((&is_collapsed,), move |(collapsed,)| {
        if collapsed && color_picker_segment_id.read().is_some() {
            color_picker_segment_id.set(None);
        }
    }));


    let meta_clone = metadata.clone();
    let add_disabled = match metadata.as_ref() {
        Some(m) => crate::state::segments_cover_full_video(&segments, m.duration, m.fps),
        None => true,
    };

    rsx! {
        aside {
            class: if is_collapsed {
                "w-80 flex flex-col h-full bg-[#18191d] border-r border-zinc-800 shrink-0 relative sidebar-transition -ml-80 opacity-0 pointer-events-none select-none"
            } else {
                "w-80 flex flex-col h-full bg-[#18191d] border-r border-zinc-800 shrink-0 relative sidebar-transition ml-0 opacity-100"
            },
            div { class: "px-4 py-2.5 border-b border-zinc-800 flex items-center justify-between shrink-0",
                div { class: "flex items-center",
                    h2 { class: "text-sm font-semibold text-zinc-100", "Clips" }
                }

                div { class: "flex items-center gap-1",
                    button {
                        r#type: "button",
                        disabled: segments.len() <= 1,
                        title: "Sort clips chronologically",
                        onclick: move |_| on_sort_segments.call(()),
                        class: "w-7 h-7 flex items-center justify-center hover:bg-zinc-800 disabled:opacity-40 text-zinc-400 hover:text-zinc-200 rounded-md transition cursor-pointer disabled:cursor-not-allowed",
                        svg {
                            class: "w-4 h-4",
                            view_box: "24 24 208 208",
                            g {
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "16",
                                stroke_linecap: "round",
                                stroke_linejoin: "round",
                                path { d: "M76 56V200M44 168L76 200L108 168" }
                                path { d: "M140 68H208M140 128H184M140 188H160" }
                            }
                        }
                    }

                    button {
                        r#type: "button",
                        title: "Paste ranges from clipboard",
                        onclick: move |_| is_paste_modal_open.set(true),
                        class: "w-7 h-7 flex items-center justify-center hover:bg-zinc-800 text-zinc-400 hover:text-zinc-200 rounded-md transition cursor-pointer",
                        svg {
                            class: "w-4 h-4",
                            view_box: "24 24 208 208",
                            g {
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "16",
                                stroke_linecap: "round",
                                stroke_linejoin: "round",
                                path { d: "M80 64.34A24 24 0 0 0 60 88V188A24 24 0 0 0 84 212H172A24 24 0 0 0 196 188V88A24 24 0 0 0 176 64.34" }
                                rect { x: "96", y: "42", width: "64", height: "36", rx: "14" }
                                path { d: "M96 128H160M96 168H136" }
                            }
                        }
                    }

                    button {
                        r#type: "button",
                        disabled: add_disabled,
                        class: "w-7 h-7 flex items-center justify-center hover:bg-zinc-800 text-zinc-400 hover:text-zinc-200 rounded-md transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed disabled:hover:bg-transparent",
                        title: if add_disabled { "A clip already covers the whole video" } else { "Add cut clip" },
                        onclick: move |_| on_add_segment.call(()),
                        svg {
                            class: "w-4 h-4",
                            view_box: "24 24 208 208",
                            path {
                                d: "M128 52V204M52 128H204",
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "16",
                                stroke_linecap: "round",
                            }
                        }
                    }
                }
            }

            div { id: "clip-list", class: "flex-1 overflow-y-auto p-2.5 space-y-2 bg-[#101115]",
                if segments.is_empty() {
                    div { class: "p-4 text-center text-xs text-zinc-500",
                        "No clips created."
                    }
                }

                for (idx, seg) in segments.iter().enumerate() {
                    {
                        let pos = clip_positions.get(idx).cloned().unwrap_or(TimelineClipPosition {
                            segment_id: seg.id.clone(),
                            index: idx,
                            timeline_start: seg.start,
                            timeline_end: seg.end,
                            duration: (seg.end - seg.start).max(0.0),
                            source_start: seg.start,
                            source_end: seg.end,
                        });
                        let is_act = active_segment_id.as_deref() == Some(&seg.id);
                        let is_sel = is_act || selected_segment_ids.contains(&seg.id);
                        let is_extending = extension_segment_id.read().as_deref() == Some(&seg.id);
                        rsx! {
                            CutCard {
                                key: "{seg.id}",
                                seg: seg.clone(),
                                idx: idx,
                                total_clips: segments.len(),
                                safe_fps: safe_fps,
                                is_active: is_act,
                                is_selected: is_sel,
                                can_delete: segments.len() > 1,
                                can_drag: segments.len() > 1,
                                timeline_pos: pos,
                                is_extending: is_extending,
                                extension_amount: extension_amount,
                                extension_unit: extension_unit,
                                color_picker_segment_id: color_picker_segment_id,
                                dragged_idx: dragged_idx,
                                drop_idx: drop_idx,
                                on_select_segment: on_select_segment,
                                on_toggle_select_segment: on_toggle_select_segment,
                                on_seek: on_seek,
                                on_play_segment: on_play_segment,
                                on_move_segment: on_move_segment,
                                on_reorder_segment: on_reorder_segment,
                                on_delete_segment: on_delete_segment,
                                on_update_name: on_update_name,
                                on_update_color: on_update_color,
                                on_toggle_audio_muted: on_toggle_audio_muted,
                                on_set_speed: on_set_speed,
                                speed_segment_id: speed_segment_id,
                                on_set_zoom: on_set_zoom,
                                zoom_segment_id: zoom_segment_id,
                                zoom_targets: if zoom_segment_id.read().as_deref() == Some(seg.id.as_str()) {
                                    segments
                                        .iter()
                                        .filter(|s| s.id != seg.id)
                                        .map(|s| crate::components::clip_zoom::OtherClip {
                                            id: s.id.clone(),
                                            name: s.name.clone(),
                                            color: s.color.clone(),
                                        })
                                        .collect()
                                } else {
                                    Vec::new()
                                },
                                on_extend_segment: on_extend_segment,
                                on_toggle_extending: move |id: String| {
                                    let cur = extension_segment_id.read().clone();
                                    if cur.as_deref() == Some(&id) {
                                        extension_segment_id.set(None);
                                    } else {
                                        extension_segment_id.set(Some(id));
                                        extension_amount.set("5".to_string());
                                        extension_unit.set("seconds".to_string());
                                    }
                                },
                            }
                        }
                    }
                }
            }

            div { class: "px-4 py-3 border-t border-zinc-800 bg-[#15161a] space-y-2.5 shrink-0",
                div { class: "flex items-center justify-between text-xs",
                    span { class: "text-zinc-500", "Total output duration" }
                    span { class: "font-mono font-medium text-teal-300",
                        "{total_duration_str}"
                    }
                }

                div { class: "flex justify-center",
                    button {
                        r#type: "button",
                        class: "px-8 py-2.5 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md text-sm font-semibold transition cursor-pointer",
                        onclick: move |_| on_open_export.call(()),
                        "Export"
                    }
                }
            }

            if *is_paste_modal_open.read() {
                if let Some(ref meta) = meta_clone {
                    PasteRangesModal {
                        metadata: meta.clone(),
                        on_close: move |_| is_paste_modal_open.set(false),
                        on_add_segments: move |new_segs: Vec<Segment>| {
                            on_add_multiple_segments.call(new_segs);
                        },
                    }
                }
            }
        }
    }
}
