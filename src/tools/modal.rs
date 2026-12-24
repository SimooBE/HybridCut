use dioxus::prelude::*;

#[component]
pub fn ToolModalShell(
    title: String,
    subtitle: String,
    icon: Element,
    on_close: EventHandler<()>,
    left_col: Element,
    right_col: Element,
    footer_left: Option<Element>,
    footer_right: Option<Element>,
) -> Element {
    let _ = icon;
    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4 select-none",
            onclick: move |_| on_close.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-700/80 rounded-xl max-w-5xl w-full shadow-2xl overflow-hidden flex flex-col h-[780px] max-h-[94vh]",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-6 py-4 border-b border-zinc-800 flex items-center justify-between shrink-0 bg-[#16171d]",
                    div {
                        h2 { class: "text-base font-semibold text-zinc-100", "{title}" }
                        p { class: "text-xs text-zinc-400 mt-0.5", "{subtitle}" }
                    }
                    button {
                        r#type: "button",
                        class: "text-zinc-400 hover:text-white p-2 rounded-lg hover:bg-zinc-800 transition-colors cursor-pointer",
                        onclick: move |_| on_close.call(()),
                        svg { class: "w-5 h-5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "grid grid-cols-1 md:grid-cols-[0.85fr_1.15fr] flex-1 min-h-0 overflow-hidden",
                    section { class: "p-6 border-b md:border-b-0 md:border-r border-zinc-800 bg-[#15161a] overflow-y-auto space-y-6",
                        {left_col}
                    }

                    section { class: "p-6 flex flex-col h-full min-h-0 bg-[#18191d] overflow-y-auto",
                        {right_col}
                    }
                }

                div { class: "px-6 py-4 border-t border-zinc-800 flex items-center justify-between shrink-0 bg-[#16171d]",
                    div { class: "flex items-center gap-2",
                        if let Some(fl) = footer_left {
                            {fl}
                        }
                    }
                    div { class: "flex items-center gap-2.5",
                        if let Some(fr) = footer_right {
                            {fr}
                        } else {
                            button {
                                r#type: "button",
                                class: "px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-lg font-medium text-xs transition-colors cursor-pointer border border-zinc-700",
                                onclick: move |_| on_close.call(()),
                                "Close"
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn ToolProgressBar(
    progress: f64,
    label: String,
    detail: Option<String>,
) -> Element {
    let clamped = progress.clamp(0.0, 100.0);
    rsx! {
        div { class: "w-full space-y-2 bg-[#121317] border border-zinc-800/80 rounded-lg p-4",
            div { class: "flex justify-between items-center text-xs font-medium",
                span { class: "text-zinc-300 font-semibold", "{label}" }
                span { class: "text-zinc-100 font-semibold", "{clamped.round() as u32}%" }
            }
            div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                div {
                    class: "h-full rounded-full bg-teal-500 transition-all duration-300",
                    style: "width: {clamped}%",
                }
            }
            if let Some(det) = detail {
                div { class: "flex justify-end items-center text-[11px] text-zinc-400",
                    span { "{det}" }
                }
            }
        }
    }
}

#[component]
pub fn NumberStepper(
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    decimals: usize,
    unit: Option<String>,
    disabled: Option<bool>,
    on_change: EventHandler<f64>,
) -> Element {
    let is_dis = disabled.unwrap_or(false);
    let val_str = format!("{:.*}", decimals, value);

    let on_step_up = move |_| {
        if !is_dis {
            let next = (value + step).min(max);
            on_change.call(next);
        }
    };

    let on_step_down = move |_| {
        if !is_dis {
            let next = (value - step).max(min);
            on_change.call(next);
        }
    };

    let container_cls = if is_dis {
        "flex items-center bg-[#101115] border border-zinc-700 rounded-lg overflow-hidden focus-within:border-teal-400 transition-colors opacity-50 pointer-events-none"
    } else {
        "flex items-center bg-[#101115] border border-zinc-700 rounded-lg overflow-hidden focus-within:border-teal-400 transition-colors"
    };

    rsx! {
        div { class: "{container_cls}",
            input {
                r#type: "text",
                disabled: is_dis,
                class: "w-18 h-10 px-2 text-center text-sm text-zinc-100 font-semibold bg-transparent focus:outline-none",
                value: "{val_str}",
                oninput: move |e| {
                    if let Ok(v) = e.value().parse::<f64>() {
                        if v >= min && v <= max {
                            on_change.call(v);
                        }
                    }
                },
            }
            if let Some(u) = unit {
                span { class: "text-xs text-zinc-400 pr-2 select-none", "{u}" }
            }
            div { class: "flex flex-col border-l border-zinc-700 h-10 justify-center",
                button {
                    r#type: "button",
                    disabled: is_dis || value >= max,
                    onclick: on_step_up,
                    class: "px-2 h-5 flex items-center justify-center text-zinc-400 hover:text-teal-300 hover:bg-zinc-800 transition disabled:opacity-30 cursor-pointer",
                    svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.5",
                        polyline { points: "18 15 12 9 6 15" }
                    }
                }
                button {
                    r#type: "button",
                    disabled: is_dis || value <= min,
                    onclick: on_step_down,
                    class: "px-2 h-5 flex items-center justify-center text-zinc-400 hover:text-teal-300 hover:bg-zinc-800 transition border-t border-zinc-700 disabled:opacity-30 cursor-pointer",
                    svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.5",
                        polyline { points: "6 9 12 15 18 9" }
                    }
                }
            }
        }
    }
}
