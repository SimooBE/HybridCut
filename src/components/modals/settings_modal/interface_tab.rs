use super::types::{PRESET_COLORS, SCALE_OPTIONS};
use dioxus::prelude::*;

#[component]
pub fn InterfaceTab(
    theme: String,
    on_change_theme: EventHandler<String>,
    accent_color: String,
    on_change_accent_color: EventHandler<String>,
    zoom: f64,
    on_change_zoom: EventHandler<f64>,
) -> Element {
    let mut custom_hex = use_signal(|| accent_color.clone());

    let is_valid_hex = |val: &str| -> bool {
        if val.len() != 7 || !val.starts_with('#') {
            return false;
        }
        val[1..].chars().all(|c| c.is_ascii_hexdigit())
    };

    let themes = [("dark", "Dark"), ("light", "Light")];

    let current_pct = format!("{}%", (zoom * 100.0).round() as i32);
    let accent_color_blur = accent_color.clone();

    rsx! {
        div { class: "space-y-6 text-xs",
            section {
                p { class: "block text-[12px] font-semibold text-zinc-100 mb-2.5", "Theme" }
                div { class: "grid grid-cols-2 gap-2",
                    for (t_id, t_label) in themes.iter() {
                        {
                            let selected = theme == *t_id;
                            let id_str = t_id.to_string();
                            rsx! {
                                button {
                                    key: "{t_id}",
                                    r#type: "button",
                                    onclick: move |_| on_change_theme.call(id_str.clone()),
                                    class: if selected {
                                        "px-3 py-2 rounded-md border text-[12px] text-left transition cursor-pointer bg-zinc-800 border-zinc-600 text-zinc-100"
                                    } else {
                                        "px-3 py-2 rounded-md border text-[12px] text-left transition cursor-pointer border-zinc-800 text-zinc-400 hover:text-zinc-200 hover:border-zinc-700"
                                    },
                                    "{t_label}"
                                }
                            }
                        }
                    }
                }
            }

            section {
                p { class: "block text-[12px] font-semibold text-zinc-100 mb-2.5", "Accent color" }
                div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                    div { class: "px-4 py-3 flex flex-wrap gap-2.5",
                        for c in PRESET_COLORS.iter() {
                            {
                                let is_sel = accent_color.eq_ignore_ascii_case(c.hex);
                                let hex_val = c.hex.to_string();
                                rsx! {
                                    button {
                                        key: "{c.hex}",
                                        r#type: "button",
                                        title: "{c.name}",
                                        onclick: move |_| {
                                            custom_hex.set(hex_val.clone());
                                            on_change_accent_color.call(hex_val.clone());
                                        },
                                        class: if is_sel {
                                            "w-7 h-7 rounded-full border-2 border-white cursor-pointer transition"
                                        } else {
                                            "w-7 h-7 rounded-full border-2 border-transparent hover:border-zinc-500 cursor-pointer transition"
                                        },
                                        style: "background-color: {c.hex};",
                                    }
                                }
                            }
                        }
                    }
                    div { class: "px-4 py-3 flex items-center gap-2.5",
                        span { class: "text-[11px] text-zinc-400", "Custom" }
                        input {
                            r#type: "text",
                            value: "{custom_hex}",
                            placeholder: "#14b8a6",
                            oninput: move |e| {
                                let val = e.value();
                                custom_hex.set(val.clone());
                                if is_valid_hex(&val) {
                                    on_change_accent_color.call(val);
                                }
                            },
                            onblur: move |_| {
                                // Show the color actually applied (invalid or too-dark input is replaced).
                                custom_hex.set(accent_color_blur.clone());
                            },
                            class: "w-28 bg-zinc-900 border border-zinc-700 rounded-lg px-3 py-2 text-xs text-zinc-200 tabular-nums focus:outline-none focus:border-teal-500",
                        }
                        div {
                            class: "w-7 h-7 rounded-md border border-zinc-700",
                            style: "background-color: {accent_color};",
                        }
                        if is_valid_hex(&custom_hex.read()) && !custom_hex.read().eq_ignore_ascii_case(&accent_color) {
                            span { class: "text-[11px] text-zinc-500", "Too dark to see. Brightened to {accent_color}." }
                        }
                    }
                }
            }

            section {
                div { class: "flex items-center justify-between mb-2.5",
                    p { class: "text-[12px] font-semibold text-zinc-100", "Interface scale" }
                    span { class: "text-[11px] text-zinc-400 tabular-nums", "{current_pct}" }
                }
                div { class: "grid grid-cols-5 gap-2",
                    for scale in SCALE_OPTIONS.iter() {
                        {
                            let selected = (zoom - scale.factor).abs() < 0.02;
                            let factor = scale.factor;
                            rsx! {
                                button {
                                    key: "{scale.label}",
                                    r#type: "button",
                                    title: "{scale.pct}",
                                    onclick: move |_| on_change_zoom.call(factor),
                                    class: if selected {
                                        "px-3 py-2 rounded-md border text-[12px] transition cursor-pointer bg-zinc-800 border-zinc-600 text-zinc-100"
                                    } else {
                                        "px-3 py-2 rounded-md border text-[12px] transition cursor-pointer border-zinc-800 text-zinc-400 hover:text-zinc-200 hover:border-zinc-700"
                                    },
                                    "{scale.label}"
                                }
                            }
                        }
                    }
                }
                p { class: "text-[11px] text-zinc-500 mt-2", "Increase on high-resolution displays." }
            }
        }
    }
}
