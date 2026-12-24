use dioxus::prelude::*;
use crate::state::{get_clip_color, Segment, VideoMetadata};
use crate::time_utils::format_timecode;

#[component]
pub fn PasteRangesModal(
    metadata: VideoMetadata,
    on_close: EventHandler<()>,
    on_add_segments: EventHandler<Vec<Segment>>,
) -> Element {
    let mut input_text = use_signal(|| String::new());
    let mut input_type = use_signal(|| "frames".to_string());
    let mut error_msg = use_signal(|| Option::<String>::None);

    let fps = if metadata.fps > 0.0 { metadata.fps } else { 30.0 };
    let display_fps = if (fps.fract()).abs() < 0.001 {
        format!("{:.0}", fps)
    } else {
        format!("{:.2}", fps)
    };

    let meta_clone = metadata.clone();
    let handle_parse = move |_| {
        error_msg.set(None);
        let raw = input_text.read().clone();
        let lines: Vec<&str> = raw
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect();

        if lines.is_empty() {
            error_msg.set(Some("Please paste at least one frame range (format: START END).".to_string()));
            return;
        }

        let mut parsed_segments = Vec::new();
        let mut errors = Vec::new();
        let itype = input_type.read().clone();

        for (idx, line) in lines.iter().enumerate() {
            let parts: Vec<&str> = line
                .split(|c: char| c.is_whitespace() || c == ',' || c == '\t')
                .filter(|p| !p.is_empty())
                .collect();

            if parts.len() < 2 {
                errors.push(format!("Line {}: Expected 2 values (START END), got '{}'", idx + 1, line));
                continue;
            }

            let (raw_start, raw_end) = if itype == "frames" {
                let start_frame = parts[0].parse::<i64>();
                let end_frame = parts[1].parse::<i64>();

                match (start_frame, end_frame) {
                    (Ok(sf), Ok(ef)) => {
                        if sf < 0 || ef < sf {
                            errors.push(format!("Line {}: Invalid range ({} -> {})", idx + 1, sf, ef));
                            continue;
                        }
                        ((sf as f64) / fps, ((ef + 1) as f64) / fps)
                    }
                    _ => {
                        errors.push(format!("Line {}: Non-numeric frame number in '{}'", idx + 1, line));
                        continue;
                    }
                }
            } else {
                let parse_time = |val: &str| -> Option<f64> {
                    if val.contains(':') {
                        let t_parts: Vec<&str> = val.split(':').collect();
                        if t_parts.len() == 3 {
                            let h = t_parts[0].parse::<f64>().ok()?;
                            let m = t_parts[1].parse::<f64>().ok()?;
                            let s = t_parts[2].parse::<f64>().ok()?;
                            return Some(h * 3600.0 + m * 60.0 + s);
                        } else if t_parts.len() == 2 {
                            let m = t_parts[0].parse::<f64>().ok()?;
                            let s = t_parts[1].parse::<f64>().ok()?;
                            return Some(m * 60.0 + s);
                        }
                    }
                    val.parse::<f64>().ok()
                };

                match (parse_time(parts[0]), parse_time(parts[1])) {
                    (Some(s), Some(e)) => {
                        if s < 0.0 || e <= s {
                            errors.push(format!("Line {}: Invalid timestamp range in '{}'", idx + 1, line));
                            continue;
                        }
                        (s, e)
                    }
                    _ => {
                        errors.push(format!("Line {}: Invalid timestamp range in '{}'", idx + 1, line));
                        continue;
                    }
                }
            };

            let start_sec = raw_start.max(0.0).min(meta_clone.duration);
            let end_sec = (start_sec + 0.05).max(raw_end).min(meta_clone.duration);

            let new_id = format!("seg-paste-{}-{}-{}", fastrand::u64(..), idx, fastrand::u32(..));
            parsed_segments.push(Segment::new(
                &new_id,
                &format!("Clip {}", idx + 1),
                start_sec,
                end_sec,
                get_clip_color(idx),
            ));
        }

        if !errors.is_empty() && parsed_segments.is_empty() {
            let max_shown = errors.iter().take(3).cloned().collect::<Vec<_>>().join("\n");
            error_msg.set(Some(max_shown));
            return;
        }

        if !parsed_segments.is_empty() {
            on_add_segments.call(parsed_segments);
            on_close.call(());
        }
    };

    rsx! {
        div {
            class: "fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4",
            onclick: move |_| on_close.call(()),

            div {
                class: "bg-[#18191d] border border-zinc-700/80 rounded-lg w-full max-w-xl shadow-2xl shadow-black/50 overflow-hidden flex flex-col max-h-[85vh]",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-5 py-3.5 border-b border-zinc-800 bg-[#15161a] flex items-center justify-between",
                    div {
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Paste Ranges" }
                        p { class: "mt-0.5 text-[11px] text-zinc-500", "Create clips from copied in and out values" }
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| on_close.call(()),
                        class: "w-7 h-7 flex items-center justify-center text-zinc-500 hover:text-zinc-200 hover:bg-zinc-800 rounded-md transition cursor-pointer",
                        title: "Close",
                        svg {
                            class: "w-4 h-4",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "p-4 space-y-4 overflow-y-auto",
                    div { class: "border border-zinc-800 bg-[#101115] rounded-md p-3",
                        div { class: "flex items-center justify-between gap-4 mb-2.5",
                            div {
                                p { class: "text-xs font-medium text-zinc-200", "Input format" }
                                p { class: "mt-0.5 text-[11px] text-zinc-500", "Select how the values in your clipboard are written." }
                            }
                            span { class: "text-[10px] text-zinc-100 shrink-0", "{display_fps} fps" }
                        }
                        div { class: "grid grid-cols-2 gap-1 rounded-md border border-zinc-800 bg-[#15161a] p-1",
                            button {
                                r#type: "button",
                                onclick: move |_| input_type.set("frames".to_string()),
                                class: if *input_type.read() == "frames" {
                                    "px-3 py-1.5 rounded-sm text-xs font-medium border transition bg-zinc-800 border-zinc-600 text-zinc-100 font-semibold cursor-pointer"
                                } else {
                                    "px-3 py-1.5 rounded-sm text-xs font-medium border transition border-transparent text-zinc-500 hover:text-zinc-200 hover:bg-zinc-800 cursor-pointer"
                                },
                                "Frame numbers"
                            }
                            button {
                                r#type: "button",
                                onclick: move |_| input_type.set("seconds".to_string()),
                                class: if *input_type.read() == "seconds" {
                                    "px-3 py-1.5 rounded-sm text-xs font-medium border transition bg-zinc-800 border-zinc-600 text-zinc-100 font-semibold cursor-pointer"
                                } else {
                                    "px-3 py-1.5 rounded-sm text-xs font-medium border transition border-transparent text-zinc-500 hover:text-zinc-200 hover:bg-zinc-800 cursor-pointer"
                                },
                                "Seconds / Timecodes"
                            }
                        }
                    }

                    div { class: "space-y-2",
                        div { class: "flex items-center justify-between",
                            label { class: "text-xs font-medium text-zinc-200", "Ranges" }
                            span { class: "text-[10px] text-zinc-500",
                                "One range per line · "
                                code { class: "text-zinc-100", "START END" }
                            }
                        }
                        textarea {
                            value: "{input_text.read()}",
                            oninput: move |e| input_text.set(e.value()),
                            placeholder: if *input_type.read() == "frames" {
                                "100 500\n1200 1850\n2400 3100"
                            } else {
                                "10.5 25.0\n00:01:15 00:02:40\n180.2 210.8"
                            },
                            rows: "8",
                            class: "w-full bg-[#101115] border border-zinc-800 rounded-md p-3 text-xs text-zinc-200 placeholder:text-zinc-700 focus:outline-none focus:border-teal-500 focus:ring-1 focus:ring-teal-500/20 resize-none transition",
                        }
                        p { class: "text-[11px] text-zinc-500",
                            if *input_type.read() == "frames" {
                                "Use inclusive frame numbers: start frame followed by end frame."
                            } else {
                                "Use seconds or timecodes such as 00:01:15."
                            }
                        }
                    }

                    if let Some(ref err) = *error_msg.read() {
                        div { class: "p-3 border-l-2 border-zinc-800 bg-[#101115] text-rose-200 flex items-start gap-2 text-xs whitespace-pre-line",
                            svg {
                                class: "w-4 h-4 shrink-0 text-red-400 mt-0.5",
                                view_box: "0 0 24 24",
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "2",
                                circle { cx: "12", cy: "12", r: "10" }
                                line { x1: "12", y1: "8", x2: "12", y2: "12" }
                                line { x1: "12", y1: "16", x2: "12.01", y2: "16" }
                            }
                            span { "{err}" }
                        }
                    }

                    div { class: "flex items-center justify-between border-t border-zinc-800 pt-3 text-[11px] text-zinc-500",
                        span { "Video duration" }
                        span { class: "text-zinc-300", "{format_timecode(metadata.duration, false)}" }
                    }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-end gap-2",
                    button {
                        r#type: "button",
                        onclick: move |_| on_close.call(()),
                        class: "px-3.5 py-1.5 text-xs text-zinc-400 hover:text-zinc-200 hover:bg-zinc-800 rounded-md transition cursor-pointer",
                        "Cancel"
                    }
                    button {
                        r#type: "button",
                        onclick: handle_parse,
                        class: "flex items-center gap-1.5 px-3.5 py-1.5 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md text-xs font-bold transition active:scale-[0.98] cursor-pointer",
                        svg {
                            class: "w-3.5 h-3.5 text-black",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2.5",
                            polyline { points: "20 6 9 17 4 12" }
                        }
                        span { "Add clips" }
                    }
                }
            }
        }
    }
}
