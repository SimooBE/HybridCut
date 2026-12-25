use dioxus::prelude::*;
use crate::components::modals::settings_modal::general_tab::{Choice, Toggle};
use crate::state::{Segment, VideoMetadata};
use crate::time_utils::{format_bytes, format_timecode};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClipsModalTab {
    Duration,
    FileSize,
    NumClips,
    Random,
}

/// What the user typed, as a number. 0 when it isn't one.
fn number(text: &str) -> f64 {
    text.trim().replace(',', ".").parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.0)
}

/// How many clips of `length` fit in `range`, and the length of the last one. A rest of 0.05
/// seconds or less gets no clip of its own.
fn pieces(range: f64, length: f64) -> (usize, f64) {
    if range <= 0.0 || length <= 0.0 {
        return (0, 0.0);
    }
    let full = (range / length + 1e-9).floor();
    let rest = range - full * length;
    if rest > 0.05 {
        (full as usize + 1, rest)
    } else {
        (full as usize, length)
    }
}

/// Small number field with up and down buttons.
#[component]
fn NumberField(value: Signal<String>, step: f64, min: f64) -> Element {
    let mut value = value;
    let mut change = move |by: f64| {
        let next = (number(&value.read()) + by).max(min);
        value.set(next.to_string());
    };
    rsx! {
        div { class: "h-7 w-20 flex items-center bg-zinc-900 border border-zinc-700 rounded-md overflow-hidden shrink-0 focus-within:border-teal-500 transition",
            input {
                r#type: "text",
                inputmode: "decimal",
                value: "{value}",
                oninput: move |e| value.set(e.value()),
                class: "flex-1 min-w-0 bg-transparent px-2 text-xs text-zinc-100 focus:outline-none",
            }
            div { class: "flex flex-col border-l border-zinc-700 shrink-0 self-stretch w-5",
                button {
                    r#type: "button",
                    tabindex: "-1",
                    class: "flex-1 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 transition cursor-pointer",
                    onclick: move |_| change(step),
                    svg { class: "w-2.5 h-2.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.5",
                        polyline { points: "18 15 12 9 6 15" }
                    }
                }
                button {
                    r#type: "button",
                    tabindex: "-1",
                    class: "flex-1 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 transition cursor-pointer",
                    onclick: move |_| change(-step),
                    svg { class: "w-2.5 h-2.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.5",
                        polyline { points: "6 9 12 15 18 9" }
                    }
                }
            }
        }
    }
}

/// One line: what it is on the left, the control on the right.
#[component]
fn Row(label: String, #[props(default)] hint: String, children: Element) -> Element {
    rsx! {
        div { class: "px-4 py-2.5 flex items-center justify-between gap-4",
            div { class: "min-w-0",
                p { class: "text-[12px] text-zinc-100", "{label}" }
                if !hint.is_empty() {
                    p { class: "text-[11px] text-zinc-500 mt-0.5", "{hint}" }
                }
            }
            div { class: "flex items-center gap-2 shrink-0", {children} }
        }
    }
}

fn options(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(value, label)| (value.to_string(), label.to_string())).collect()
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
    let mut active_tab = use_signal(|| ClipsModalTab::Duration);
    let tab = *active_tab.read();

    // What to divide: "full" (the entire video) or "active" (only the active clip).
    let mut scope = use_signal(|| "full".to_string());
    let active_clip = segments
        .iter()
        .find(|s| active_segment_id.as_deref() == Some(&s.id))
        .or_else(|| segments.first());
    let (range_start, range_end) = match active_clip {
        Some(c) if *scope.read() == "active" => (c.start, c.end),
        _ => (0.0, metadata.duration),
    };
    let range = (range_end - range_start).max(0.1);

    let duration_amount = use_signal(|| "30".to_string());
    let mut duration_unit = use_signal(|| "seconds".to_string()); // "seconds" | "minutes" | "hours"
    let clip_length = number(&duration_amount.read())
        * match duration_unit.read().as_str() {
            "hours" => 3600.0,
            "minutes" => 60.0,
            _ => 1.0,
        };

    let size_amount = use_signal(|| "25".to_string());
    let mut size_unit = use_signal(|| "MB".to_string()); // "MB" | "GB"
    let target_bytes = number(&size_amount.read())
        * if *size_unit.read() == "GB" { 1024.0 * 1024.0 * 1024.0 } else { 1024.0 * 1024.0 };
    // The same estimate the clips are made with: the average size per second, 2% for the container.
    let size_length = if metadata.file_size == 0 || metadata.duration <= 0.0 || target_bytes <= 0.0 {
        0.0
    } else {
        (target_bytes * 0.98 / (metadata.file_size as f64 / metadata.duration)).max(0.2)
    };

    let num_clips = use_signal(|| "4".to_string());
    let num_clips_count = number(&num_clips.read()) as usize;

    let random_count = use_signal(|| "5".to_string());
    let mut random_type = use_signal(|| "fixed".to_string()); // "fixed" | "range"
    let random_length = use_signal(|| "5".to_string());
    let random_min = use_signal(|| "3".to_string());
    let random_max = use_signal(|| "8".to_string());
    let mut random_avoid_overlap = use_signal(|| true);
    let mut random_sort = use_signal(|| true);
    let random_clips = number(&random_count.read()) as usize;
    let (random_from, random_to) = if *random_type.read() == "fixed" {
        let d = number(&random_length.read());
        (d, d)
    } else {
        let from = number(&random_min.read());
        (from, number(&random_max.read()).max(from))
    };

    // How many clips the button makes (0: something is missing) and the line next to it.
    let (count, summary) = match tab {
        ClipsModalTab::Duration => {
            let (count, last) = pieces(range, clip_length);
            let shorter = count > 1 && clip_length - last > 0.001;
            (count, if shorter { format!("Last clip: {}", format_timecode(last, true)) } else { String::new() })
        }
        ClipsModalTab::FileSize => {
            let (count, _) = pieces(range, size_length);
            (count, if count > 1 { format!("About {} each", format_timecode(size_length, false)) } else { String::new() })
        }
        ClipsModalTab::NumClips if num_clips_count >= 2 => {
            (num_clips_count, format!("{} each", format_timecode(range / num_clips_count as f64, true)))
        }
        ClipsModalTab::NumClips => (0, String::new()),
        ClipsModalTab::Random => (if random_from > 0.0 { random_clips } else { 0 }, String::new()),
    };
    let summary = match (count, tab) {
        (0, ClipsModalTab::NumClips) => "Enter 2 or more".to_string(),
        (0, _) => "Enter a number above 0".to_string(),
        (1, ClipsModalTab::Duration | ClipsModalTab::FileSize) => "Everything fits in one clip".to_string(),
        _ => summary,
    };

    let create = move |_| {
        if count == 0 {
            return;
        }
        let scope = scope.read().clone();
        match tab {
            ClipsModalTab::Duration => on_create_fixed_duration.call((clip_length, scope)),
            ClipsModalTab::FileSize => on_create_byte_sized.call((target_bytes, scope)),
            ClipsModalTab::NumClips => on_create_num_clips.call((num_clips_count, scope)),
            ClipsModalTab::Random => on_create_random_clips.call((
                random_clips,
                random_from,
                random_to,
                *random_avoid_overlap.read(),
                *random_sort.read(),
            )),
        }
        on_close.call(());
    };

    rsx! {
        div {
            class: "fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4 select-none",
            onclick: move |_| on_close.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-700/80 shadow-2xl overflow-hidden flex flex-col w-full max-w-xl max-h-[90vh] rounded-xl",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-5 py-3.5 bg-[#15161a] flex items-center justify-between shrink-0",
                    h3 { class: "font-semibold text-zinc-100 text-sm", "Create Clips" }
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

                div { class: "flex border-b border-zinc-800 bg-[#15161a] px-3 gap-1 shrink-0",
                    for (value, label) in [
                        (ClipsModalTab::Duration, "Duration"),
                        (ClipsModalTab::FileSize, "File Size"),
                        (ClipsModalTab::NumClips, "Number of Clips"),
                        (ClipsModalTab::Random, "Random"),
                    ] {
                        button {
                            key: "{label}",
                            r#type: "button",
                            onclick: move |_| active_tab.set(value),
                            class: if tab == value {
                                "px-3 py-2 text-xs font-medium border-b-2 whitespace-nowrap cursor-pointer text-teal-300 border-teal-400"
                            } else {
                                "px-3 py-2 text-xs font-medium border-b-2 whitespace-nowrap transition cursor-pointer text-zinc-400 hover:text-zinc-200 border-transparent"
                            },
                            "{label}"
                        }
                    }
                }

                // Same height on every tab, so the window does not jump.
                div { class: "p-5 overflow-y-auto", style: "min-height: 228px;",
                    div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                        if tab != ClipsModalTab::Random {
                            Row {
                                label: "Divide",
                                hint: "{format_timecode(range_start, false)} to {format_timecode(range_end, false)}",
                                if active_clip.is_some() {
                                    Choice {
                                        options: options(&[("full", "Entire video"), ("active", "Active clip")]),
                                        value: scope.read().clone(),
                                        on_change: move |v| scope.set(v),
                                    }
                                } else {
                                    span { class: "text-xs text-zinc-300", "Entire video" }
                                }
                            }
                        }

                        match tab {
                            ClipsModalTab::Duration => rsx! {
                                Row { label: "Length of each clip",
                                    NumberField { value: duration_amount, step: 1.0, min: 1.0 }
                                    Choice {
                                        options: options(&[("seconds", "Seconds"), ("minutes", "Minutes"), ("hours", "Hours")]),
                                        value: duration_unit.read().clone(),
                                        on_change: move |v| duration_unit.set(v),
                                    }
                                }
                            },
                            ClipsModalTab::FileSize => rsx! {
                                Row {
                                    label: "Size of each clip",
                                    hint: "The video is {format_bytes(metadata.file_size)}",
                                    NumberField { value: size_amount, step: 1.0, min: 1.0 }
                                    Choice {
                                        options: options(&[("MB", "MB"), ("GB", "GB")]),
                                        value: size_unit.read().clone(),
                                        on_change: move |v| size_unit.set(v),
                                    }
                                }
                            },
                            ClipsModalTab::NumClips => rsx! {
                                Row { label: "Number of clips", hint: "All with the same length",
                                    NumberField { value: num_clips, step: 1.0, min: 2.0 }
                                }
                            },
                            ClipsModalTab::Random => rsx! {
                                Row { label: "Number of clips",
                                    NumberField { value: random_count, step: 1.0, min: 1.0 }
                                }
                                Row { label: "Length in seconds",
                                    if *random_type.read() == "fixed" {
                                        NumberField { value: random_length, step: 1.0, min: 1.0 }
                                    } else {
                                        NumberField { value: random_min, step: 1.0, min: 1.0 }
                                        span { class: "text-xs text-zinc-500", "to" }
                                        NumberField { value: random_max, step: 1.0, min: 1.0 }
                                    }
                                    Choice {
                                        options: options(&[("fixed", "Same"), ("range", "Varied")]),
                                        value: random_type.read().clone(),
                                        on_change: move |v| random_type.set(v),
                                    }
                                }
                                Row { label: "Avoid overlaps",
                                    Toggle { on: *random_avoid_overlap.read(), on_change: move |v| random_avoid_overlap.set(v) }
                                }
                                Row { label: "Sort by time",
                                    Toggle { on: *random_sort.read(), on_change: move |v| random_sort.set(v) }
                                }
                            },
                        }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-between gap-4 shrink-0",
                    p { class: "text-xs text-zinc-400 min-w-0", "{summary}" }
                    div { class: "flex items-center gap-2 shrink-0",
                        button {
                            r#type: "button",
                            onclick: move |_| on_close.call(()),
                            class: "px-4 py-2 text-xs font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer",
                            "Close"
                        }
                        button {
                            r#type: "button",
                            disabled: count == 0,
                            onclick: create,
                            class: "px-4 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black disabled:opacity-40 disabled:cursor-not-allowed rounded-md text-xs font-bold transition cursor-pointer",
                            if count == 1 { "Create 1 Clip" } else if count > 1 { "Create {count} Clips" } else { "Create Clips" }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pieces() {
        assert_eq!(pieces(120.0, 30.0), (4, 30.0));
        assert_eq!(pieces(20.0, 30.0), (1, 20.0));
        assert_eq!(pieces(100.03, 25.0), (4, 25.0)); // too short a rest for its own clip
        let (count, last) = pieces(100.0, 30.0);
        assert_eq!(count, 4);
        assert!((last - 10.0).abs() < 1e-6);
        assert_eq!(pieces(100.0, 0.0), (0, 0.0));
    }

    #[test]
    fn test_number() {
        assert_eq!(number("30"), 30.0);
        assert_eq!(number(" 2,5 "), 2.5);
        assert_eq!(number("abc"), 0.0);
        assert_eq!(number("-3"), 0.0);
        assert_eq!(number(""), 0.0);
    }
}
