use dioxus::prelude::*;
use crate::media::color_science::{ColorGradeSettings, COLOR_GRADE_PRESETS};

/// Dispatches real-time color updates directly to the WebGL2 preview engine.
pub fn sync_grade_to_js(grade: &ColorGradeSettings) {
    if let Ok(json) = serde_json::to_string(grade) {
        let js = format!(
            "if (window.__hybridcutColor) {{ window.__hybridcutColor.setGradeState({{ grade: {} }}); }}",
            json
        );
        let _ = dioxus::document::eval(&js);
    }
}

/// One labelled slider. Clicking the value resets it to neutral.
#[component]
fn ColorSlider(
    label: &'static str,
    value: f64,
    min: f64,
    max: f64,
    #[props(default = 0.0)] neutral: f64,
    on_change: EventHandler<f64>,
) -> Element {
    let shown = format!("{:+.0}", value);
    let is_changed = (value - neutral).abs() > 0.5;
    rsx! {
        div { class: "space-y-1.5",
            div { class: "flex items-center justify-between text-[11px]",
                span { class: "text-zinc-400", "{label}" }
                button {
                    r#type: "button",
                    title: "Reset",
                    class: if is_changed {
                        "tabular-nums text-zinc-100 hover:text-teal-300 cursor-pointer transition"
                    } else {
                        "tabular-nums text-zinc-500"
                    },
                    onclick: move |_| on_change.call(neutral),
                    "{shown}"
                }
            }
            input {
                r#type: "range",
                min: "{min}",
                max: "{max}",
                step: "1",
                value: "{value}",
                class: "w-full accent-teal-500 cursor-pointer",
                oninput: move |e| {
                    if let Ok(v) = e.value().parse::<f64>() {
                        on_change.call(v);
                    }
                },
            }
        }
    }
}

#[component]
pub fn ColorGradingPanel(
    settings: ColorGradeSettings,
    on_change: EventHandler<ColorGradeSettings>,
    split_enabled: bool,
    on_toggle_split: EventHandler<()>,
    on_close: EventHandler<()>,
) -> Element {
    // Applies one slider change; moving any slider switches color on.
    let set = {
        let settings = settings.clone();
        move |apply: fn(&mut ColorGradeSettings, f64), v: f64| {
            let mut next = settings.clone();
            next.enabled = true;
            apply(&mut next, v);
            on_change.call(next);
        }
    };

    // Brightness drives the midtone (gamma) master: slider ±100 = ±0.5.
    let brightness = settings.gamma.master * 200.0;

    let deck_style = "position: fixed; z-index: 50; top: 50%; left: 50%; transform: translate(calc(-50% + var(--deck-dx, 0px)), calc(-50% + var(--deck-dy, 0px))); width: 560px; max-width: calc(100vw - 32px);";

    let btn = "px-2.5 py-1 rounded-md text-[11px] font-medium bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer transition";
    let btn_on = "px-2.5 py-1 rounded-md text-[11px] font-medium bg-teal-500/15 text-teal-300 border border-teal-500/40 cursor-pointer transition";
    let icon_btn = "p-1.5 rounded-md text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 cursor-pointer transition";
    let icon_btn_on = "p-1.5 rounded-md bg-teal-500/15 text-teal-300 cursor-pointer transition";

    rsx! {
        div {
            id: "hybridcut-color-deck",
            class: "fixed z-50 bg-[#18191d] border border-zinc-800 rounded-lg shadow-2xl text-zinc-100 select-none overflow-hidden",
            style: "{deck_style}",
            onclick: move |e| e.stop_propagation(),

            div {
                id: "hybridcut-color-deck-header",
                class: "px-4 py-3 border-b border-zinc-800 flex items-center justify-between gap-3 cursor-grab active:cursor-grabbing",
                title: "Drag to move",
                h3 { class: "text-sm font-semibold text-zinc-100", "Color" }

                div { class: "flex items-center gap-1.5",
                    button {
                        r#type: "button",
                        title: "Auto: set brightness, contrast and white balance from the current frame",
                        class: "{icon_btn}",
                        onclick: move |_| {
                            let _ = dioxus::document::eval(
                                "if (window.__hybridcutColor) { window.__hybridcutColor.autoBalanceCurrentFrame(); }",
                            );
                        },
                        svg { class: "w-4 h-4", view_box: "24 24 208 208",
                            // Auto: sparkles
                            g { fill: "currentColor", stroke: "currentColor", stroke_width: "10", stroke_linejoin: "round",
                                path { d: "M108 80Q118.9 137.1 176 148Q118.9 158.9 108 216Q97.1 158.9 40 148Q97.1 137.1 108 80Z" }
                                path { d: "M194 40Q198.8 65.2 224 70Q198.8 74.8 194 100Q189.2 74.8 164 70Q189.2 65.2 194 40Z" }
                            }
                        }
                    }
                    button {
                        r#type: "button",
                        title: "Before / After: compare original and corrected side by side",
                        class: if split_enabled { icon_btn_on } else { icon_btn },
                        onclick: move |_| on_toggle_split.call(()),
                        svg { class: "w-4 h-4", view_box: "24 24 208 208",
                            // Split view: left half "before" (filled), right half "after"
                            rect { x: "44", y: "64", width: "168", height: "128", rx: "26", fill: "none", stroke: "currentColor", stroke_width: "16" }
                            path { d: "M128 64H70A26 26 0 0 0 44 90V166A26 26 0 0 0 70 192H128Z", fill: "currentColor" }
                            path { d: "M128 40V216", stroke: "currentColor", stroke_width: "16", stroke_linecap: "round" }
                        }
                    }
                    {
                        let s_toggle = settings.clone();
                        rsx! {
                            button {
                                r#type: "button",
                                title: if settings.enabled { "Turn color correction off" } else { "Turn color correction on" },
                                class: if settings.enabled { btn_on } else { btn },
                                onclick: move |_| {
                                    let mut next = s_toggle.clone();
                                    next.enabled = !next.enabled;
                                    on_change.call(next);
                                },
                                if settings.enabled { "On" } else { "Off" }
                            }
                        }
                    }
                    {
                        let s_reset = settings.clone();
                        rsx! {
                            button {
                                r#type: "button",
                                title: "Reset all",
                                disabled: !settings.has_adjustments(),
                                class: "p-1.5 rounded-md text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 disabled:opacity-30 disabled:cursor-not-allowed cursor-pointer transition",
                                onclick: move |_| {
                                    let mut next = s_reset.clone();
                                    next.reset_parameters();
                                    on_change.call(next);
                                },
                                svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                    path { d: "M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8" }
                                    polyline { points: "3 3 3 8 8 8" }
                                }
                            }
                        }
                    }
                    button {
                        r#type: "button",
                        title: "Close",
                        class: "p-1.5 rounded-md text-zinc-400 hover:text-white hover:bg-zinc-800 cursor-pointer transition",
                        onclick: move |_| on_close.call(()),
                        svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round",
                            path { d: "M18 6 6 18" }
                            path { d: "m6 6 12 12" }
                        }
                    }
                }
            }

            div { class: "p-4 space-y-4",
                div {
                    p { class: "text-[12px] font-semibold text-zinc-100 mb-2", "Presets" }
                    div { class: "flex flex-wrap gap-1.5",
                        for preset in COLOR_GRADE_PRESETS.iter() {
                            {
                                let p_build = preset.build;
                                let p_name = preset.name;
                                let p_desc = preset.description;
                                let mut built = p_build();
                                built.enabled = settings.enabled;
                                let is_current = settings.enabled && built == settings;
                                rsx! {
                                    button {
                                        key: "{preset.id}",
                                        r#type: "button",
                                        title: "{p_desc}",
                                        class: if is_current { btn_on } else { btn },
                                        onclick: move |_| on_change.call(p_build()),
                                        "{p_name}"
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "border-t border-zinc-800" }

                div { class: "grid grid-cols-2", style: "column-gap: 24px;",
                    div { class: "space-y-3",
                        p { class: "text-[12px] font-semibold text-zinc-100", "Light" }
                        ColorSlider {
                            label: "Brightness", value: brightness, min: -100.0, max: 100.0,
                            on_change: { let set = set.clone(); move |v: f64| set(|s, v| s.gamma.master = v / 200.0, v) },
                        }
                        ColorSlider {
                            label: "Contrast", value: settings.contrast, min: -100.0, max: 100.0,
                            on_change: { let set = set.clone(); move |v: f64| set(|s, v| s.contrast = v, v) },
                        }
                        ColorSlider {
                            label: "Shadows", value: settings.shadows, min: -100.0, max: 100.0,
                            on_change: { let set = set.clone(); move |v: f64| set(|s, v| s.shadows = v, v) },
                        }
                        ColorSlider {
                            label: "Highlights", value: settings.highlights, min: -100.0, max: 100.0,
                            on_change: { let set = set.clone(); move |v: f64| set(|s, v| s.highlights = v, v) },
                        }
                    }
                    div { class: "space-y-3",
                        p { class: "text-[12px] font-semibold text-zinc-100", "Color" }
                        ColorSlider {
                            label: "Temperature", value: settings.temperature, min: -100.0, max: 100.0,
                            on_change: { let set = set.clone(); move |v: f64| set(|s, v| s.temperature = v, v) },
                        }
                        ColorSlider {
                            label: "Tint", value: settings.tint, min: -100.0, max: 100.0,
                            on_change: { let set = set.clone(); move |v: f64| set(|s, v| s.tint = v, v) },
                        }
                        ColorSlider {
                            label: "Saturation", value: settings.saturation, min: -100.0, max: 100.0,
                            on_change: { let set = set.clone(); move |v: f64| set(|s, v| s.saturation = v, v) },
                        }
                        ColorSlider {
                            label: "Vibrance", value: settings.color_boost, min: -100.0, max: 100.0,
                            on_change: { let set = set.clone(); move |v: f64| set(|s, v| s.color_boost = v, v) },
                        }
                    }
                }
            }
        }
    }
}
