use dioxus::prelude::*;

const SHOW_LIST: &str = r#"
    requestAnimationFrame(() => requestAnimationFrame(() => {
        document.getElementById('same-for-list')?.scrollIntoView({ block: 'nearest' });
    }));
"#;

#[derive(Clone, PartialEq)]
pub struct OtherClip {
    pub id: String,
    pub name: String,
    pub color: String,
}

impl OtherClip {
    pub fn all_but(segments: &[crate::state::Segment], id: &str) -> Vec<Self> {
        segments
            .iter()
            .filter(|s| s.id != id)
            .map(|s| Self { id: s.id.clone(), name: s.name.clone(), color: s.color.clone() })
            .collect()
    }
}

#[component]
pub fn SameFor(
    label: String,
    other_clips: Vec<OtherClip>,
    chosen: Signal<Vec<String>>,
    #[props(default)]
    opens_up: bool,
) -> Element {
    let mut list_open = use_signal(|| false);
    let all_ids: Vec<String> = other_clips.iter().map(|c| c.id.clone()).collect();
    let all_chosen = all_ids.iter().all(|id| chosen.read().contains(id));
    let chosen_names: Vec<&str> =
        other_clips.iter().filter(|c| chosen.read().contains(&c.id)).map(|c| c.name.as_str()).collect();
    let chosen_text = match chosen_names.len() {
        0 => "Choose clips".to_string(),
        _ if all_chosen => "All clips".to_string(),
        _ => chosen_names.join(", "),
    };
    let is_list_open = *list_open.read();
    let side = if opens_up { "bottom" } else { "top" };

    rsx! {
        div { class: "flex items-center gap-1.5",
            span { class: "text-[11px] text-zinc-200 shrink-0", "{label}" }
            div { class: "relative flex-1 min-w-0",
                if is_list_open {
                    div {
                        class: "fixed inset-0 z-40 bg-transparent",
                        style: "cursor: default;",
                        onmousedown: move |e| {
                            e.stop_propagation();
                            list_open.set(false);
                        },
                    }
                }
                button {
                    r#type: "button",
                    class: "relative z-50 w-full h-7 px-2 flex items-center justify-between gap-1.5 rounded-md text-xs bg-zinc-950 border border-zinc-700 text-zinc-200 transition cursor-pointer",
                    onclick: move |_| {
                        list_open.set(!is_list_open);
                        if !is_list_open {
                            let _ = dioxus::document::eval(SHOW_LIST);
                        }
                    },
                    span { class: "truncate", "{chosen_text}" }
                    svg { class: "w-3.5 h-3.5 shrink-0 text-zinc-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                        polyline { points: "6 9 12 15 18 9" }
                    }
                }
                if is_list_open {
                    div {
                        id: "same-for-list",
                        class: "absolute left-0 right-0 z-50 overflow-y-auto rounded-md border border-zinc-700 bg-zinc-900 p-1",
                        style: "{side}: 32px; max-height: 190px;",
                        label { class: "flex items-center gap-1.5 px-1.5 py-1 rounded cursor-pointer text-xs text-zinc-200 hover:bg-zinc-800",
                            input {
                                r#type: "checkbox",
                                class: "accent-teal-500 cursor-pointer shrink-0",
                                checked: all_chosen,
                                onchange: move |_| chosen.set(if all_chosen { Vec::new() } else { all_ids.clone() }),
                            }
                            span { "All clips" }
                        }
                        for clip in other_clips {
                            label {
                                key: "{clip.id}",
                                class: "flex items-center gap-1.5 px-1.5 py-1 rounded cursor-pointer text-xs text-zinc-200 hover:bg-zinc-800",
                                input {
                                    r#type: "checkbox",
                                    class: "accent-teal-500 cursor-pointer shrink-0",
                                    checked: chosen.read().contains(&clip.id),
                                    onchange: {
                                        let id = clip.id.clone();
                                        move |_| {
                                            let mut ids = chosen.write();
                                            match ids.iter().position(|c| *c == id) {
                                                Some(at) => {
                                                    ids.remove(at);
                                                }
                                                None => ids.push(id.clone()),
                                            }
                                        }
                                    },
                                }
                                span { style: "width: 8px; height: 8px; border-radius: 50%; flex-shrink: 0; background-color: {clip.color};" }
                                span { class: "truncate", "{clip.name}" }
                            }
                        }
                    }
                }
            }
        }
    }
}
