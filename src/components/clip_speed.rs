use dioxus::prelude::*;

use crate::components::modals::settings_modal::general_tab::Toggle;
use crate::state::{speed_text, Segment, FASTEST_CLIP, SLOWEST_CLIP};
use crate::time_utils::format_compact_timecode;

const SPEEDS: [f64; 6] = [0.5, 1.0, 1.25, 1.5, 2.0, 4.0];

#[component]
pub fn ClipSpeedBox(
    seg: Segment,
    several_clips: bool,
    on_apply: EventHandler<(f64, bool, bool)>,
    on_close: EventHandler<()>,
) -> Element {
    let mut all_clips = use_signal(|| false);
    let mut smooth = use_signal(|| seg.smooth);
    let mut text = use_signal(|| speed_text(seg.rate()));
    let chosen = text
        .read()
        .trim()
        .trim_end_matches(['x', 'X'])
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| (SLOWEST_CLIP..=FASTEST_CLIP).contains(v));

    let changes_speed = chosen.is_some_and(|v| (v - 1.0).abs() > 0.0005);

    rsx! {
        form {
            class: "mt-2.5 rounded-lg border border-teal-500/25 bg-teal-500/5 p-2.5 space-y-2",
            onsubmit: move |e: FormEvent| {
                e.stop_propagation();
                if let Some(speed) = chosen {
                    on_apply.call((speed, changes_speed && *smooth.peek(), several_clips && *all_clips.peek()));
                }
            },
            onclick: move |e: MouseEvent| e.stop_propagation(),
            ondoubleclick: move |e: MouseEvent| e.stop_propagation(),

            div { class: "flex items-center justify-between",
                span { class: "text-[11px] font-semibold text-zinc-200", "Change speed" }
                button {
                    r#type: "button",
                    title: "Close",
                    class: "p-0.5 text-zinc-500 hover:text-zinc-200 rounded transition cursor-pointer",
                    onclick: move |_| on_close.call(()),
                    svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                        line { x1: "18", y1: "6", x2: "6", y2: "18" }
                        line { x1: "6", y1: "6", x2: "18", y2: "18" }
                    }
                }
            }

            div { style: "display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 6px;",
                for speed in SPEEDS {
                    button {
                        key: "{speed}",
                        r#type: "button",
                        class: if chosen == Some(speed) {
                            "h-7 rounded-md text-xs font-semibold bg-zinc-700 text-zinc-100 transition cursor-pointer"
                        } else {
                            "h-7 rounded-md text-xs font-medium bg-zinc-900 border border-zinc-700 text-zinc-400 hover:text-zinc-200 transition cursor-pointer"
                        },
                        onclick: move |_| text.set(speed_text(speed)),
                        if speed == 1.0 { "Normal" } else { "{speed_text(speed)}x" }
                    }
                }
            }

            div { class: "flex items-center gap-1.5",
                input {
                    r#type: "text",
                    value: "{text}",
                    oninput: move |e| text.set(e.value()),
                    class: "min-w-0 flex-1 rounded-md border border-zinc-700 bg-zinc-950 px-2 py-1.5 text-xs font-mono text-zinc-100 outline-none transition focus:border-teal-500 focus:ring-1 focus:ring-teal-500/30",
                }
                span { class: "text-xs text-zinc-400", "x" }
                button {
                    r#type: "submit",
                    disabled: chosen.is_none(),
                    class: "rounded-md bg-[#e2ff22] hover:bg-[#a7cb12] text-black px-2.5 py-1.5 text-[11px] font-bold transition disabled:cursor-not-allowed disabled:opacity-40 cursor-pointer",
                    "Apply"
                }
            }

            if changes_speed {
                label { class: "flex items-center gap-1.5 cursor-pointer select-none",
                    input {
                        r#type: "checkbox",
                        checked: *smooth.read(),
                        onchange: move |_| smooth.toggle(),
                        class: "accent-teal-500 cursor-pointer shrink-0",
                    }
                    span { class: "text-[11px] text-zinc-200", "Smooth motion" }
                }
                if *smooth.read() {
                    p { class: "text-[11px] text-zinc-400", "Visible in the exported file, not in the player. Exporting takes longer." }
                }
            }

            if several_clips {
                div { class: "flex items-center justify-between",
                    span { class: "text-[11px] text-zinc-200", "Apply to all clips" }
                    Toggle { on: *all_clips.read(), on_change: move |v| all_clips.set(v) }
                }
            }

            p { class: if chosen.is_some() { "text-[11px] text-zinc-400" } else { "text-[11px] text-amber-400" },
                if let Some(speed) = chosen {
                    "New length: {format_compact_timecode((seg.end - seg.start).max(0.0) / speed)}"
                } else {
                    "Type a number from {SLOWEST_CLIP} to {FASTEST_CLIP}"
                }
            }
        }
    }
}
