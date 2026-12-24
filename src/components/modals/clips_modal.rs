use dioxus::prelude::*;
use crate::state::{Segment, VideoMetadata};
use crate::time_utils::{format_bytes, format_timecode};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClipsModalTab {
    FixedDuration,
    ByteSized,
    NumClips,
    RandomClips,
}

#[component]
pub fn ClipsModal(
    metadata: VideoMetadata,
    segments: Vec<Segment>,
    active_segment_id: Option<String>,
    on_close: EventHandler<()>,
    on_create_fixed_duration: EventHandler<(f64, String)>,
    on_create_num_clips: EventHandler<(usize, String)>,
    on_create_byte_sized: EventHandler<(f64, String)>,
    on_create_random_clips: EventHandler<(usize, f64, f64, bool, bool)>,
) -> Element {
    let mut active_tab = use_signal(|| ClipsModalTab::FixedDuration);

    let active_clip = segments
        .iter()
        .find(|s| active_segment_id.as_deref() == Some(&s.id))
        .cloned()
        .or_else(|| segments.first().cloned());

    let mut fixed_duration_amount = use_signal(|| "30".to_string());
    let mut fixed_duration_unit = use_signal(|| "seconds".to_string()); // "seconds" | "minutes" | "hours"
    let mut fixed_scope = use_signal(|| "full".to_string()); // "full" | "active"

    let fixed_duration_sec: f64 = {
        let val: f64 = fixed_duration_amount.read().parse().unwrap_or(0.0);
        if val <= 0.0 {
            0.0
        } else if *fixed_duration_unit.read() == "hours" {
            val * 3600.0
        } else if *fixed_duration_unit.read() == "minutes" {
            val * 60.0
        } else {
            val
        }
    };

    let fixed_range_duration: f64 = {
        if *fixed_scope.read() == "active" {
            if let Some(ref c) = active_clip {
                (c.end - c.start).max(0.1)
            } else {
                metadata.duration.max(0.1)
            }
        } else {
            metadata.duration.max(0.1)
        }
    };

    let fixed_estimated_clips: usize = {
        if fixed_duration_sec <= 0.0 {
            0
        } else {
            (fixed_range_duration / fixed_duration_sec).ceil() as usize
        }
    };

    let mut num_clips_count = use_signal(|| "4".to_string());
    let mut num_scope = use_signal(|| "full".to_string());

    let num_clips_int: usize = num_clips_count.read().parse().unwrap_or(0);

    let num_range_duration: f64 = {
        if *num_scope.read() == "active" {
            if let Some(ref c) = active_clip {
                (c.end - c.start).max(0.1)
            } else {
                metadata.duration.max(0.1)
            }
        } else {
            metadata.duration.max(0.1)
        }
    };

    let duration_per_n_clip: f64 = {
        if num_clips_int == 0 {
            0.0
        } else {
            num_range_duration / num_clips_int as f64
        }
    };

    let mut target_size_val = use_signal(|| "25".to_string());
    let mut target_size_unit = use_signal(|| "MB".to_string()); // "MB" | "GB"
    let mut byte_scope = use_signal(|| "full".to_string());

    let target_bytes: f64 = {
        let val: f64 = target_size_val.read().parse().unwrap_or(0.0);
        if val <= 0.0 {
            0.0
        } else if *target_size_unit.read() == "GB" {
            val * 1024.0 * 1024.0 * 1024.0
        } else {
            val * 1024.0 * 1024.0
        }
    };

    let byte_range_duration: f64 = {
        if *byte_scope.read() == "active" {
            if let Some(ref c) = active_clip {
                (c.end - c.start).max(0.1)
            } else {
                metadata.duration.max(0.1)
            }
        } else {
            metadata.duration.max(0.1)
        }
    };

    let (byte_duration_per_clip, byte_estimated_clips, byte_is_valid) = {
        if metadata.file_size == 0 || metadata.duration <= 0.0 || target_bytes <= 0.0 {
            (0.0, 0, false)
        } else {
            let bytes_per_second = (metadata.file_size as f64) / metadata.duration;
            let effective_bytes = target_bytes * 0.98; // 2% container safety margin
            let dur_per_clip = effective_bytes / bytes_per_second;
            let est_clips = (byte_range_duration / dur_per_clip).ceil() as usize;
            (
                dur_per_clip.clamp(0.1, byte_range_duration),
                est_clips.max(1),
                true,
            )
        }
    };

    let mut random_count = use_signal(|| "5".to_string());
    let mut random_duration_type = use_signal(|| "fixed".to_string()); // "fixed" | "range"
    let mut random_fixed_duration = use_signal(|| "5".to_string());
    let mut random_min_duration = use_signal(|| "3".to_string());
    let mut random_max_duration = use_signal(|| "8".to_string());
    let mut random_avoid_overlap = use_signal(|| true);
    let mut random_sort_order = use_signal(|| true);

    rsx! {
        div {
            class: "fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4 select-none",
            onclick: move |_| on_close.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-700/80 shadow-2xl shadow-black/60 overflow-hidden flex flex-col transition-all duration-150 w-full max-w-2xl max-h-[90vh] rounded-xl",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-5 py-3.5 border-b border-zinc-800 bg-[#15161a] flex items-center justify-between shrink-0",
                    div {
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Clip Tools & Generators" }
                        p { class: "text-[11px] text-zinc-400", "Split and generate clips across your video timeline" }
                    }
                    button {
                        r#type: "button",
                        class: "w-7 h-7 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer",
                        title: "Close (Esc)",
                        onclick: move |_| on_close.call(()),
                        svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "flex border-b border-zinc-800 bg-[#121316] px-3 pt-2 gap-1 overflow-x-auto select-none shrink-0",
                    button {
                        r#type: "button",
                        onclick: move |_| active_tab.set(ClipsModalTab::FixedDuration),
                        class: if *active_tab.read() == ClipsModalTab::FixedDuration {
                            "flex items-center gap-1.5 px-3 py-2 text-xs font-medium rounded-t-lg transition border-b-2 shrink-0 whitespace-nowrap cursor-pointer bg-[#18191d] text-teal-300 border-teal-400 shadow-xs"
                        } else {
                            "flex items-center gap-1.5 px-3 py-2 text-xs font-medium rounded-t-lg transition border-b-2 shrink-0 whitespace-nowrap cursor-pointer text-zinc-400 hover:text-zinc-200 border-transparent hover:bg-zinc-800/40"
                        },
                        span { "Fixed Duration" }
                    }

                    button {
                        r#type: "button",
                        onclick: move |_| active_tab.set(ClipsModalTab::ByteSized),
                        class: if *active_tab.read() == ClipsModalTab::ByteSized {
                            "flex items-center gap-1.5 px-3 py-2 text-xs font-medium rounded-t-lg transition border-b-2 shrink-0 whitespace-nowrap cursor-pointer bg-[#18191d] text-teal-300 border-teal-400 shadow-xs"
                        } else {
                            "flex items-center gap-1.5 px-3 py-2 text-xs font-medium rounded-t-lg transition border-b-2 shrink-0 whitespace-nowrap cursor-pointer text-zinc-400 hover:text-zinc-200 border-transparent hover:bg-zinc-800/40"
                        },
                        span { "Byte-Sized" }
                    }

                    button {
                        r#type: "button",
                        onclick: move |_| active_tab.set(ClipsModalTab::NumClips),
                        class: if *active_tab.read() == ClipsModalTab::NumClips {
                            "flex items-center gap-1.5 px-3 py-2 text-xs font-medium rounded-t-lg transition border-b-2 shrink-0 whitespace-nowrap cursor-pointer bg-[#18191d] text-teal-300 border-teal-400 shadow-xs"
                        } else {
                            "flex items-center gap-1.5 px-3 py-2 text-xs font-medium rounded-t-lg transition border-b-2 shrink-0 whitespace-nowrap cursor-pointer text-zinc-400 hover:text-zinc-200 border-transparent hover:bg-zinc-800/40"
                        },
                        span { "Number of Clips (N)" }
                    }

                    button {
                        r#type: "button",
                        onclick: move |_| active_tab.set(ClipsModalTab::RandomClips),
                        class: if *active_tab.read() == ClipsModalTab::RandomClips {
                            "flex items-center gap-1.5 px-3 py-2 text-xs font-medium rounded-t-lg transition border-b-2 shrink-0 whitespace-nowrap cursor-pointer bg-[#18191d] text-teal-300 border-teal-400 shadow-xs"
                        } else {
                            "flex items-center gap-1.5 px-3 py-2 text-xs font-medium rounded-t-lg transition border-b-2 shrink-0 whitespace-nowrap cursor-pointer text-zinc-400 hover:text-zinc-200 border-transparent hover:bg-zinc-800/40"
                        },
                        span { "Random Clips" }
                    }
                }

                div { class: "p-4 sm:p-5 overflow-y-auto space-y-4 h-[520px] max-h-[calc(90vh-140px)]",
                    if *active_tab.read() == ClipsModalTab::FixedDuration {
                        div { class: "space-y-4",
                            div {
                                h4 { class: "text-sm font-semibold text-zinc-100", "Split into Fixed Duration Clips" }
                                p { class: "text-xs text-zinc-400 mt-0.5", "Slice the timeline into continuous clips of an exact duration." }
                            }

                            div { class: "border border-zinc-800 bg-[#121316] rounded-lg p-3 space-y-2",
                                label { class: "text-xs font-medium text-zinc-300", "Target Range" }
                                div { class: "grid grid-cols-2 gap-2",
                                    button {
                                        r#type: "button",
                                        onclick: move |_| fixed_scope.set("full".to_string()),
                                        class: if *fixed_scope.read() == "full" {
                                            "px-3 py-2 rounded-md border text-left text-xs transition cursor-pointer bg-zinc-800 border-zinc-600 text-zinc-100"
                                        } else {
                                            "px-3 py-2 rounded-md border text-left text-xs transition cursor-pointer bg-zinc-900 border-zinc-800 text-zinc-400 hover:text-zinc-200"
                                        },
                                        div { class: "font-semibold", "Entire Video" }
                                        div { class: "text-[10px] text-zinc-400 mt-0.5",
                                            "00:00:00 - {format_timecode(metadata.duration, false)}"
                                        }
                                    }

                                    button {
                                        r#type: "button",
                                        disabled: active_clip.is_none(),
                                        onclick: move |_| fixed_scope.set("active".to_string()),
                                        class: if *fixed_scope.read() == "active" {
                                            "px-3 py-2 rounded-md border text-left text-xs transition cursor-pointer bg-zinc-800 border-zinc-600 text-zinc-100"
                                        } else {
                                            "px-3 py-2 rounded-md border text-left text-xs transition cursor-pointer bg-zinc-900 border-zinc-800 text-zinc-400 hover:text-zinc-200 disabled:opacity-40"
                                        },
                                        div { class: "font-semibold", "Active Clip Only" }
                                        div { class: "text-[10px] text-zinc-400 mt-0.5 truncate",
                                            if let Some(ref c) = active_clip {
                                                "{format_timecode(c.start, false)} - {format_timecode(c.end, false)}"
                                            } else {
                                                "None selected"
                                            }
                                        }
                                    }
                                }
                            }

                            div { class: "border border-zinc-800 bg-[#121316] rounded-lg p-3 space-y-3",
                                label { class: "text-xs font-medium text-zinc-300", "Clip Duration" }
                                div { class: "flex gap-2",
                                    div { class: "flex-1 flex items-center bg-zinc-900 border border-zinc-700/80 rounded-md overflow-hidden focus-within:border-teal-500 transition",
                                        input {
                                            r#type: "number",
                                            min: "0.1",
                                            step: "1",
                                            value: "{fixed_duration_amount}",
                                            oninput: move |e| fixed_duration_amount.set(e.value()),
                                            class: "flex-1 bg-transparent px-3 py-2 text-xs text-zinc-100 focus:outline-none min-w-0",
                                            placeholder: "Duration",
                                        }
                                        div { class: "flex flex-col border-l border-zinc-700/80 shrink-0 self-stretch w-6",
                                            button {
                                                r#type: "button",
                                                class: "flex-1 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 transition cursor-pointer select-none",
                                                onclick: move |_| {
                                                    let cur: f64 = fixed_duration_amount.read().parse().unwrap_or(0.0);
                                                    fixed_duration_amount.set((cur + 1.0).max(1.0).to_string());
                                                },
                                                svg { class: "w-3 h-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                    polyline { points: "18 15 12 9 6 15" }
                                                }
                                            }
                                            button {
                                                r#type: "button",
                                                class: "flex-1 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 transition border-t border-zinc-700/80 cursor-pointer select-none",
                                                onclick: move |_| {
                                                    let cur: f64 = fixed_duration_amount.read().parse().unwrap_or(1.0);
                                                    fixed_duration_amount.set((cur - 1.0).max(1.0).to_string());
                                                },
                                                svg { class: "w-3 h-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                    polyline { points: "6 9 12 15 18 9" }
                                                }
                                            }
                                        }
                                    }

                                    select {
                                        value: "{fixed_duration_unit}",
                                        onchange: move |e| fixed_duration_unit.set(e.value()),
                                        class: "w-28 bg-zinc-900 border border-zinc-700/80 rounded-md px-3 py-2 text-xs text-zinc-200 focus:outline-none focus:border-teal-500 cursor-pointer transition shrink-0",
                                        option { value: "seconds", "Seconds" }
                                        option { value: "minutes", "Minutes" }
                                        option { value: "hours", "Hours" }
                                    }
                                }

                                div { class: "flex flex-wrap gap-1.5 pt-1",
                                    for (label, val, unit) in [
                                        ("10s", "10", "seconds"),
                                        ("15s", "15", "seconds"),
                                        ("30s", "30", "seconds"),
                                        ("60s", "60", "seconds"),
                                        ("2 min", "2", "minutes"),
                                        ("5 min", "5", "minutes"),
                                        ("10 min", "10", "minutes"),
                                        ("30 min", "30", "minutes"),
                                        ("1 hr", "1", "hours"),
                                        ("2 hrs", "2", "hours"),
                                    ] {
                                        {
                                            let is_selected = *fixed_duration_amount.read() == val && *fixed_duration_unit.read() == unit;
                                            rsx! {
                                                button {
                                                    r#type: "button",
                                                    key: "{label}",
                                                    onclick: move |_| {
                                                        fixed_duration_amount.set(val.to_string());
                                                        fixed_duration_unit.set(unit.to_string());
                                                    },
                                                    class: if is_selected {
                                                        "px-2.5 py-1 text-[11px] rounded-md transition cursor-pointer bg-zinc-700 text-zinc-100 border border-zinc-600"
                                                    } else {
                                                        "px-2.5 py-1 text-[11px] rounded-md transition cursor-pointer bg-zinc-900 hover:bg-zinc-800 border border-zinc-800 text-zinc-300 hover:text-white"
                                                    },
                                                    "{label}"
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            div { class: "border-t border-zinc-800 pt-4 text-xs flex items-center justify-between gap-3",
                                div { class: "min-w-0",
                                    p { class: "text-zinc-300 leading-relaxed",
                                        "Will create "
                                        strong { class: "text-zinc-100 font-semibold", "{fixed_estimated_clips}" }
                                        " clips of "
                                        strong { class: "text-zinc-100 font-semibold", "{format_timecode(fixed_duration_sec, true)}" }
                                        " each across "
                                        span { class: "text-zinc-200", "{format_timecode(fixed_range_duration, false)}" }
                                        "."
                                    }
                                }
                                button {
                                    r#type: "button",
                                    disabled: fixed_duration_sec <= 0.0,
                                    onclick: move |_| {
                                        if fixed_duration_sec > 0.0 {
                                            on_create_fixed_duration.call((fixed_duration_sec, fixed_scope.read().clone()));
                                            on_close.call(());
                                        }
                                    },
                                    class: "px-4 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black disabled:bg-zinc-800 disabled:text-zinc-600 disabled:border-zinc-700 disabled:opacity-40 disabled:cursor-not-allowed rounded-md text-xs font-bold transition cursor-pointer shrink-0 shadow-xs",
                                    "Create {fixed_estimated_clips} Clips"
                                }
                            }
                        }
                    }

                    if *active_tab.read() == ClipsModalTab::ByteSized {
                        div { class: "space-y-4",
                            div {
                                h4 { class: "text-sm font-semibold text-zinc-100", "Split into Byte-Sized Clips" }
                                p { class: "text-xs text-zinc-400 mt-0.5", "Split video into clips that fit within file size limits (Discord, WhatsApp, Email, FAT32)." }
                            }

                            div { class: "flex items-center justify-between px-3 py-2 bg-zinc-900 border border-zinc-800 rounded-md text-xs",
                                span { class: "text-zinc-400", "Source Video Size & Duration:" }
                                span { class: "text-zinc-200 font-medium",
                                    "{format_bytes(metadata.file_size)}, {format_timecode(metadata.duration, false)}"
                                }
                            }

                            div { class: "border border-zinc-800 bg-[#121316] rounded-lg p-3 space-y-2",
                                label { class: "text-xs font-medium text-zinc-300", "Target Range" }
                                div { class: "grid grid-cols-2 gap-2",
                                    button {
                                        r#type: "button",
                                        onclick: move |_| byte_scope.set("full".to_string()),
                                        class: if *byte_scope.read() == "full" {
                                            "px-3 py-2 rounded-md border text-left text-xs transition cursor-pointer bg-zinc-800 border-zinc-600 text-zinc-100"
                                        } else {
                                            "px-3 py-2 rounded-md border text-left text-xs transition cursor-pointer bg-zinc-900 border-zinc-800 text-zinc-400 hover:text-zinc-200"
                                        },
                                        div { class: "font-semibold", "Entire Video" }
                                        div { class: "text-[10px] text-zinc-400 mt-0.5",
                                            "{format_timecode(metadata.duration, false)}"
                                        }
                                    }

                                    button {
                                        r#type: "button",
                                        disabled: active_clip.is_none(),
                                        onclick: move |_| byte_scope.set("active".to_string()),
                                        class: if *byte_scope.read() == "active" {
                                            "px-3 py-2 rounded-md border text-left text-xs transition cursor-pointer bg-zinc-800 border-zinc-600 text-zinc-100"
                                        } else {
                                            "px-3 py-2 rounded-md border text-left text-xs transition cursor-pointer bg-zinc-900 border-zinc-800 text-zinc-400 hover:text-zinc-200 disabled:opacity-40"
                                        },
                                        div { class: "font-semibold", "Active Clip Only" }
                                        div { class: "text-[10px] text-zinc-400 mt-0.5 truncate",
                                            if let Some(ref c) = active_clip {
                                                "{format_timecode(c.start, false)} - {format_timecode(c.end, false)}"
                                            } else {
                                                "None selected"
                                            }
                                        }
                                    }
                                }
                            }

                            div { class: "border border-zinc-800 bg-[#121316] rounded-lg p-3 space-y-3",
                                label { class: "text-xs font-medium text-zinc-300", "Target Size per Clip" }
                                div { class: "flex gap-2",
                                    div { class: "flex-1 flex items-center bg-zinc-900 border border-zinc-700/80 rounded-md overflow-hidden focus-within:border-teal-500 transition",
                                        input {
                                            r#type: "number",
                                            min: "1",
                                            step: "1",
                                            value: "{target_size_val}",
                                            oninput: move |e| target_size_val.set(e.value()),
                                            class: "flex-1 bg-transparent px-3 py-2 text-xs text-zinc-100 focus:outline-none min-w-0",
                                            placeholder: "Target file size",
                                        }
                                        div { class: "flex flex-col border-l border-zinc-700/80 shrink-0 self-stretch w-6",
                                            button {
                                                r#type: "button",
                                                class: "flex-1 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 transition cursor-pointer select-none",
                                                onclick: move |_| {
                                                    let cur: f64 = target_size_val.read().parse().unwrap_or(0.0);
                                                    target_size_val.set((cur + 5.0).to_string());
                                                },
                                                svg { class: "w-3 h-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                    polyline { points: "18 15 12 9 6 15" }
                                                }
                                            }
                                            button {
                                                r#type: "button",
                                                class: "flex-1 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 transition border-t border-zinc-700/80 cursor-pointer select-none",
                                                onclick: move |_| {
                                                    let cur: f64 = target_size_val.read().parse().unwrap_or(5.0);
                                                    target_size_val.set((cur - 5.0).max(1.0).to_string());
                                                },
                                                svg { class: "w-3 h-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                    polyline { points: "6 9 12 15 18 9" }
                                                }
                                            }
                                        }
                                    }

                                    select {
                                        value: "{target_size_unit}",
                                        onchange: move |e| target_size_unit.set(e.value()),
                                        class: "w-24 bg-zinc-900 border border-zinc-700/80 rounded-md px-3 py-2 text-xs text-zinc-200 focus:outline-none focus:border-teal-500 cursor-pointer transition shrink-0",
                                        option { value: "MB", "MB" }
                                        option { value: "GB", "GB" }
                                    }
                                }

                                div { class: "flex flex-wrap gap-1.5 pt-1",
                                    for (label, val, unit) in [
                                        ("8 MB (Discord Free)", "8", "MB"),
                                        ("16 MB (WhatsApp)", "16", "MB"),
                                        ("25 MB (Discord Nitro)", "25", "MB"),
                                        ("50 MB", "50", "MB"),
                                        ("100 MB", "100", "MB"),
                                        ("500 MB", "500", "MB"),
                                        ("1 GB", "1", "GB"),
                                        ("4 GB (FAT32)", "4", "GB"),
                                    ] {
                                        {
                                            let is_selected = *target_size_val.read() == val && *target_size_unit.read() == unit;
                                            rsx! {
                                                button {
                                                    r#type: "button",
                                                    key: "{label}",
                                                    onclick: move |_| {
                                                        target_size_val.set(val.to_string());
                                                        target_size_unit.set(unit.to_string());
                                                    },
                                                    class: if is_selected {
                                                        "px-2.5 py-1 text-[11px] rounded-md transition cursor-pointer bg-zinc-700 text-zinc-100 border border-zinc-600"
                                                    } else {
                                                        "px-2.5 py-1 text-[11px] rounded-md transition cursor-pointer bg-zinc-900 hover:bg-zinc-800 border border-zinc-800 text-zinc-300 hover:text-white"
                                                    },
                                                    "{label}"
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            div { class: "border-t border-zinc-800 pt-4 text-xs flex items-center justify-between gap-3",
                                div { class: "min-w-0",
                                    p { class: "text-zinc-300 leading-relaxed",
                                        "Estimated duration: "
                                        strong { class: "text-zinc-100 font-semibold", "~{format_timecode(byte_duration_per_clip, true)}" }
                                        " per clip (approx. "
                                        strong { class: "text-zinc-100 font-semibold", "{byte_estimated_clips}" }
                                        " clips total with 2% container safety buffer)."
                                    }
                                }
                                button {
                                    r#type: "button",
                                    disabled: !byte_is_valid || target_bytes <= 0.0,
                                    onclick: move |_| {
                                        if byte_is_valid && target_bytes > 0.0 {
                                            on_create_byte_sized.call((target_bytes, byte_scope.read().clone()));
                                            on_close.call(());
                                        }
                                    },
                                    class: "px-4 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black disabled:bg-zinc-800 disabled:text-zinc-600 disabled:border-zinc-700 disabled:opacity-40 disabled:cursor-not-allowed rounded-md text-xs font-bold transition cursor-pointer shrink-0 shadow-xs",
                                    "Create {byte_estimated_clips} Clips"
                                }
                            }
                        }
                    }

                    if *active_tab.read() == ClipsModalTab::NumClips {
                        div { class: "space-y-4",
                            div {
                                h4 { class: "text-sm font-semibold text-zinc-100", "Split into N Equal Clips" }
                                p { class: "text-xs text-zinc-400 mt-0.5", "Divide the timeline into an exact number of equal-duration pieces." }
                            }

                            div { class: "border border-zinc-800 bg-[#121316] rounded-lg p-3 space-y-2",
                                label { class: "text-xs font-medium text-zinc-300", "Target Range" }
                                div { class: "grid grid-cols-2 gap-2",
                                    button {
                                        r#type: "button",
                                        onclick: move |_| num_scope.set("full".to_string()),
                                        class: if *num_scope.read() == "full" {
                                            "px-3 py-2 rounded-md border text-left text-xs transition cursor-pointer bg-zinc-800 border-zinc-600 text-zinc-100"
                                        } else {
                                            "px-3 py-2 rounded-md border text-left text-xs transition cursor-pointer bg-zinc-900 border-zinc-800 text-zinc-400 hover:text-zinc-200"
                                        },
                                        div { class: "font-semibold", "Entire Video" }
                                        div { class: "text-[10px] text-zinc-400 mt-0.5",
                                            "{format_timecode(metadata.duration, false)}"
                                        }
                                    }

                                    button {
                                        r#type: "button",
                                        disabled: active_clip.is_none(),
                                        onclick: move |_| num_scope.set("active".to_string()),
                                        class: if *num_scope.read() == "active" {
                                            "px-3 py-2 rounded-md border text-left text-xs transition cursor-pointer bg-zinc-800 border-zinc-600 text-zinc-100"
                                        } else {
                                            "px-3 py-2 rounded-md border text-left text-xs transition cursor-pointer bg-zinc-900 border-zinc-800 text-zinc-400 hover:text-zinc-200 disabled:opacity-40"
                                        },
                                        div { class: "font-semibold", "Active Clip Only" }
                                        div { class: "text-[10px] text-zinc-400 mt-0.5 truncate",
                                            if let Some(ref c) = active_clip {
                                                "{format_timecode(c.start, false)} - {format_timecode(c.end, false)}"
                                            } else {
                                                "None selected"
                                            }
                                        }
                                    }
                                }
                            }

                            div { class: "border border-zinc-800 bg-[#121316] rounded-lg p-3 space-y-3",
                                label { class: "text-xs font-medium text-zinc-300", "Number of Clips" }
                                div { class: "flex items-center bg-zinc-900 border border-zinc-700/80 rounded-md overflow-hidden focus-within:border-teal-500 transition",
                                    input {
                                        r#type: "number",
                                        min: "2",
                                        max: "100",
                                        step: "1",
                                        value: "{num_clips_count}",
                                        oninput: move |e| num_clips_count.set(e.value()),
                                        class: "flex-1 bg-transparent px-3 py-2 text-xs text-zinc-100 focus:outline-none min-w-0",
                                        placeholder: "Number of clips (e.g. 4)",
                                    }
                                    div { class: "flex flex-col border-l border-zinc-700/80 shrink-0 self-stretch w-6",
                                        button {
                                            r#type: "button",
                                            class: "flex-1 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 transition cursor-pointer select-none",
                                            onclick: move |_| {
                                                let cur: usize = num_clips_count.read().parse().unwrap_or(2);
                                                num_clips_count.set((cur + 1).min(100).to_string());
                                            },
                                            svg { class: "w-3 h-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                polyline { points: "18 15 12 9 6 15" }
                                            }
                                        }
                                        button {
                                            r#type: "button",
                                            class: "flex-1 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 transition border-t border-zinc-700/80 cursor-pointer select-none",
                                            onclick: move |_| {
                                                let cur: usize = num_clips_count.read().parse().unwrap_or(4);
                                                num_clips_count.set((cur.saturating_sub(1)).max(2).to_string());
                                            },
                                            svg { class: "w-3 h-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                polyline { points: "6 9 12 15 18 9" }
                                            }
                                        }
                                    }
                                }

                                div { class: "flex flex-wrap gap-1.5 pt-1",
                                    for count in [2, 3, 4, 5, 6, 8, 10, 12, 16] {
                                        {
                                            let count_str = count.to_string();
                                            let is_selected = *num_clips_count.read() == count_str;
                                            rsx! {
                                                button {
                                                    r#type: "button",
                                                    key: "{count}",
                                                    onclick: move |_| num_clips_count.set(count_str.clone()),
                                                    class: if is_selected {
                                                        "px-2.5 py-1 text-[11px] rounded-md transition cursor-pointer bg-zinc-700 text-zinc-100 border border-zinc-600"
                                                    } else {
                                                        "px-2.5 py-1 text-[11px] rounded-md transition cursor-pointer bg-zinc-900 hover:bg-zinc-800 border border-zinc-800 text-zinc-300 hover:text-white"
                                                    },
                                                    "{count} clips"
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            div { class: "border-t border-zinc-800 pt-4 text-xs flex items-center justify-between gap-3",
                                div { class: "min-w-0",
                                    p { class: "text-zinc-300 leading-relaxed",
                                        "Will create "
                                        strong { class: "text-zinc-100 font-semibold", "{num_clips_int}" }
                                        " equal clips of "
                                        strong { class: "text-zinc-100 font-semibold", "{format_timecode(duration_per_n_clip, true)}" }
                                        " each."
                                    }
                                }
                                button {
                                    r#type: "button",
                                    disabled: num_clips_int < 2,
                                    onclick: move |_| {
                                        if num_clips_int >= 2 {
                                            on_create_num_clips.call((num_clips_int, num_scope.read().clone()));
                                            on_close.call(());
                                        }
                                    },
                                    class: "px-4 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black disabled:bg-zinc-800 disabled:text-zinc-600 disabled:border-zinc-700 disabled:opacity-40 disabled:cursor-not-allowed rounded-md text-xs font-bold transition cursor-pointer shrink-0 shadow-xs",
                                    "Create {num_clips_int} Clips"
                                }
                            }
                        }
                    }

                    if *active_tab.read() == ClipsModalTab::RandomClips {
                        div { class: "space-y-4",
                            div {
                                h4 { class: "text-sm font-semibold text-zinc-100", "Generate Random Clips" }
                                p { class: "text-xs text-zinc-400 mt-0.5", "Place clips at random positions in the video." }
                            }

                            div { class: "grid grid-cols-2 gap-3",
                                div { class: "border border-zinc-800 bg-[#121316] rounded-lg p-3 space-y-2",
                                    label { class: "text-xs font-medium text-zinc-300", "Number of Random Clips" }
                                    div { class: "flex items-center bg-zinc-900 border border-zinc-700/80 rounded-md overflow-hidden focus-within:border-teal-500 transition",
                                        input {
                                            r#type: "number",
                                            min: "1",
                                            max: "50",
                                            step: "1",
                                            value: "{random_count}",
                                            oninput: move |e| random_count.set(e.value()),
                                            class: "flex-1 bg-transparent px-3 py-2 text-xs text-zinc-100 focus:outline-none min-w-0",
                                        }
                                        div { class: "flex flex-col border-l border-zinc-700/80 shrink-0 self-stretch w-6",
                                            button {
                                                r#type: "button",
                                                class: "flex-1 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 transition cursor-pointer select-none",
                                                onclick: move |_| {
                                                    let cur: usize = random_count.read().parse().unwrap_or(1);
                                                    random_count.set((cur + 1).min(50).to_string());
                                                },
                                                svg { class: "w-3 h-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                    polyline { points: "18 15 12 9 6 15" }
                                                }
                                            }
                                            button {
                                                r#type: "button",
                                                class: "flex-1 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 transition border-t border-zinc-700/80 cursor-pointer select-none",
                                                onclick: move |_| {
                                                    let cur: usize = random_count.read().parse().unwrap_or(5);
                                                    random_count.set((cur.saturating_sub(1)).max(1).to_string());
                                                },
                                                svg { class: "w-3 h-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                    polyline { points: "6 9 12 15 18 9" }
                                                }
                                            }
                                        }
                                    }

                                    div { class: "flex gap-1 pt-1",
                                        for cnt in ["3", "5", "8", "12"] {
                                            {
                                                let is_selected = *random_count.read() == cnt;
                                                rsx! {
                                                    button {
                                                        r#type: "button",
                                                        key: "{cnt}",
                                                        onclick: move |_| random_count.set(cnt.to_string()),
                                                        class: if is_selected {
                                                            "px-2 py-0.5 text-[10px] rounded transition cursor-pointer bg-zinc-700 text-zinc-100 border border-zinc-600"
                                                        } else {
                                                            "px-2 py-0.5 text-[10px] rounded transition cursor-pointer bg-zinc-900 hover:bg-zinc-800 border border-zinc-800 text-zinc-400 hover:text-white"
                                                        },
                                                        "{cnt}"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }

                                div { class: "border border-zinc-800 bg-[#121316] rounded-lg p-3 space-y-2",
                                    label { class: "text-xs font-medium text-zinc-300", "Clip Duration" }
                                    if *random_duration_type.read() == "fixed" {
                                        div { class: "flex gap-2 items-center",
                                            div { class: "flex-1 flex items-center bg-zinc-900 border border-zinc-700/80 rounded-md overflow-hidden focus-within:border-teal-500 transition",
                                                input {
                                                    r#type: "number",
                                                    min: "0.5",
                                                    step: "0.5",
                                                    value: "{random_fixed_duration}",
                                                    oninput: move |e| random_fixed_duration.set(e.value()),
                                                    class: "flex-1 bg-transparent px-3 py-2 text-xs text-zinc-100 focus:outline-none min-w-0",
                                                    placeholder: "Seconds",
                                                }
                                            }
                                            span { class: "text-xs text-zinc-400", "seconds" }
                                        }
                                    } else {
                                        div { class: "flex gap-2 items-center",
                                            input {
                                                r#type: "number",
                                                min: "0.5",
                                                step: "0.5",
                                                value: "{random_min_duration}",
                                                oninput: move |e| random_min_duration.set(e.value()),
                                                class: "w-20 bg-zinc-900 border border-zinc-700/80 rounded-md px-2 py-1.5 text-xs text-zinc-100 focus:outline-none focus:border-teal-500",
                                                placeholder: "Min",
                                            }
                                            span { class: "text-zinc-500 text-xs", "to" }
                                            input {
                                                r#type: "number",
                                                min: "1",
                                                step: "0.5",
                                                value: "{random_max_duration}",
                                                oninput: move |e| random_max_duration.set(e.value()),
                                                class: "w-20 bg-zinc-900 border border-zinc-700/80 rounded-md px-2 py-1.5 text-xs text-zinc-100 focus:outline-none focus:border-teal-500",
                                                placeholder: "Max",
                                            }
                                            span { class: "text-xs text-zinc-400", "sec" }
                                        }
                                    }

                                    div { class: "flex gap-3 text-[11px] pt-1",
                                        button {
                                            r#type: "button",
                                            onclick: move |_| random_duration_type.set("fixed".to_string()),
                                            class: if *random_duration_type.read() == "fixed" {
                                                "text-xs cursor-pointer text-zinc-100 underline underline-offset-2"
                                            } else {
                                                "text-xs cursor-pointer text-zinc-500 hover:text-zinc-300"
                                            },
                                            "Fixed length"
                                        }
                                        button {
                                            r#type: "button",
                                            onclick: move |_| random_duration_type.set("range".to_string()),
                                            class: if *random_duration_type.read() == "range" {
                                                "text-xs cursor-pointer text-zinc-100 underline underline-offset-2"
                                            } else {
                                                "text-xs cursor-pointer text-zinc-500 hover:text-zinc-300"
                                            },
                                            "Variable range"
                                        }
                                    }
                                }
                            }

                            div { class: "border border-zinc-800 bg-[#121316] rounded-lg p-3 space-y-2 text-xs",
                                label { class: "flex items-center gap-2 text-zinc-300 cursor-pointer",
                                    input {
                                        r#type: "checkbox",
                                        checked: *random_avoid_overlap.read(),
                                        onchange: move |e| random_avoid_overlap.set(e.checked()),
                                        class: "accent-teal-500 rounded cursor-pointer",
                                    }
                                    span { "Avoid overlapping clips where possible" }
                                }
                                label { class: "flex items-center gap-2 text-zinc-300 cursor-pointer",
                                    input {
                                        r#type: "checkbox",
                                        checked: *random_sort_order.read(),
                                        onchange: move |e| random_sort_order.set(e.checked()),
                                        class: "accent-teal-500 rounded cursor-pointer",
                                    }
                                    span { "Sort clips chronologically by start time" }
                                }
                            }

                            div { class: "border-t border-zinc-800 pt-4 text-xs flex items-center justify-between gap-3",
                                div { class: "min-w-0",
                                    p { class: "text-zinc-300 leading-relaxed",
                                        "Will generate "
                                        strong { class: "text-zinc-100 font-semibold", "{random_count}" }
                                        " random clips across the video."
                                    }
                                }
                                button {
                                    r#type: "button",
                                    onclick: move |_| {
                                        let cnt: usize = random_count.read().parse().unwrap_or(5);
                                        let (min_d, max_d) = if *random_duration_type.read() == "fixed" {
                                            let d: f64 = random_fixed_duration.read().parse().unwrap_or(5.0);
                                            (d, d)
                                        } else {
                                            let min_v: f64 = random_min_duration.read().parse().unwrap_or(3.0);
                                            let max_v: f64 = random_max_duration.read().parse().unwrap_or(8.0);
                                            (min_v, max_v.max(min_v))
                                        };
                                        on_create_random_clips.call((
                                            cnt,
                                            min_d,
                                            max_d,
                                            *random_avoid_overlap.read(),
                                            *random_sort_order.read(),
                                        ));
                                        on_close.call(());
                                    },
                                    class: "px-4 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md text-xs font-bold transition cursor-pointer shrink-0 shadow-xs",
                                    "Generate {random_count} Clips"
                                }
                            }
                        }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#141519] flex justify-end shrink-0",
                    button {
                        r#type: "button",
                        onclick: move |_| on_close.call(()),
                        class: "px-4 py-1.5 text-xs font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer",
                        "Close"
                    }
                }
            }
        }
    }
}
