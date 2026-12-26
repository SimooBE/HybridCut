use dioxus::prelude::*;

use crate::components::modals::settings_modal::general_tab::Choice;
use crate::state::{AudioChannelAnalysis, VideoMetadata};
use crate::tools::modal::{options, Row};

fn suggested(found: &AudioChannelAnalysis) -> &'static str {
    match found.status.as_str() {
        "left_only" => "left_to_both",
        "right_only" => "right_to_both",
        "alternating" => "blend_both",
        _ => "none",
    }
}

fn explain(found: &AudioChannelAnalysis) -> &'static str {
    match found.status.as_str() {
        "left_only" => "The right side is silent. \"Left on both\" repairs it.",
        "right_only" => "The left side is silent. \"Right on both\" repairs it.",
        "alternating" => "The sound jumps between left and right. \"Mix both\" repairs it.",
        "mono" => "This video has one audio channel, which already plays on both sides.",
        "silent" => "No sound was found on either side.",
        _ => "Both sides have sound. Nothing needs a repair.",
    }
}

fn level(db: Option<f64>, silent: bool) -> String {
    match db {
        Some(db) if !silent => format!("Sound found, up to {db:.1} dB"),
        _ => "No sound".to_string(),
    }
}

#[component]
pub fn StereoRepairModal(
    video: VideoMetadata,
    known: Option<AudioChannelAnalysis>,
    current: Option<String>,
    on_apply: EventHandler<Option<String>>,
    on_close: EventHandler<()>,
) -> Element {
    let current = current.filter(|c| c != "none");
    let start_mode = current.clone().or_else(|| known.as_ref().map(|k| suggested(k).to_string()));
    let mut mode = use_signal(|| start_mode.unwrap_or_else(|| "none".to_string()));
    let mut touched = use_signal(|| current.is_some());
    let mut found = use_signal(|| known.clone());
    let mut checking = use_signal(|| known.is_none() && video.has_audio);

    use_hook(|| {
        if !*checking.peek() {
            return;
        }
        let (path, duration) = (video.file_path.clone(), video.duration);
        spawn(async move {
            let result =
                tokio::task::spawn_blocking(move || crate::media::probe::detect_audio_channels(&path, Some(duration)))
                    .await
                    .ok()
                    .flatten();
            if let Some(result) = result {
                if !*touched.peek() {
                    mode.set(suggested(&result).to_string());
                }
                found.set(Some(result));
            }
            checking.set(false);
        });
    });

    let is_checking = *checking.read();
    let side = |left: bool| -> String {
        let found = found.read();
        let Some(found) = found.as_ref() else {
            return if is_checking { "Checking..." } else { "Unknown" }.to_string();
        };
        if found.status == "mono" {
            return level(found.left_peak_db, false);
        }
        let silent = found.status == "silent" || found.status == if left { "right_only" } else { "left_only" };
        level(if left { found.left_peak_db } else { found.right_peak_db }, silent)
    };
    let note = if !video.has_audio {
        "This video has no audio."
    } else if let Some(found) = found.read().as_ref() {
        explain(found)
    } else if is_checking {
        "Listening to both sides..."
    } else {
        "The two sides could not be checked. You can still choose a repair."
    };
    let hint = match mode.read().as_str() {
        "left_to_both" => "You hear the left side in both ears",
        "right_to_both" => "You hear the right side in both ears",
        "blend_both" => "Left and right are mixed, both ears hear the same",
        _ => "The sound stays as it is",
    };

    let quiet_button = "px-4 py-2 text-xs font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer";
    let main_button = "px-4 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black disabled:opacity-40 disabled:cursor-not-allowed rounded-md text-xs font-bold transition cursor-pointer";

    rsx! {
        div {
            class: "fixed inset-0 z-50 bg-black/75 flex items-center justify-center p-4 select-none",
            onclick: move |_| on_close.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-700/80 shadow-2xl overflow-hidden flex flex-col w-full max-w-2xl max-h-[90vh] rounded-xl",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-5 py-3.5 border-b border-zinc-800 bg-[#15161a] flex items-center justify-between shrink-0",
                    div {
                        h3 { class: "font-semibold text-zinc-100 text-sm", "Repair Stereo Channel" }
                        p { class: "text-[11px] text-zinc-500 mt-0.5", "For videos where you hear the sound in one ear only" }
                    }
                    button {
                        r#type: "button",
                        class: "w-7 h-7 flex items-center justify-center text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer",
                        title: "Close",
                        onclick: move |_| on_close.call(()),
                        svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "p-5 space-y-4 overflow-y-auto",
                    div { class: "border border-zinc-800 rounded-md divide-y divide-zinc-800",
                        Row { label: "Left side",
                            span { class: "text-xs text-zinc-400 tabular-nums", "{side(true)}" }
                        }
                        Row { label: "Right side",
                            span { class: "text-xs text-zinc-400 tabular-nums", "{side(false)}" }
                        }
                        Row { label: "Repair", hint: "{hint}",
                            Choice {
                                options: options(&[
                                    ("none", "Off"),
                                    ("left_to_both", "Left on both"),
                                    ("right_to_both", "Right on both"),
                                    ("blend_both", "Mix both"),
                                ]),
                                value: "{mode}",
                                on_change: move |v| {
                                    touched.set(true);
                                    mode.set(v);
                                },
                            }
                        }
                    }
                    p { class: "text-xs text-zinc-400", "{note}" }
                }

                div { class: "px-5 py-3 border-t border-zinc-800 bg-[#15161a] flex items-center justify-between gap-4 shrink-0",
                    p { class: "text-xs text-zinc-400 min-w-0 truncate", "You hear it in the player, and it is in your next export" }
                    div { class: "flex items-center gap-2 shrink-0",
                        button { r#type: "button", onclick: move |_| on_close.call(()), class: "{quiet_button}", "Cancel" }
                        button {
                            r#type: "button",
                            disabled: !video.has_audio,
                            onclick: move |_| {
                                let chosen = mode.peek().clone();
                                on_apply.call(if chosen == "none" { None } else { Some(chosen) });
                            },
                            class: "{main_button}",
                            "Apply"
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
    fn healthy_stereo_is_left_alone() {
        let found = |status: &str| serde_json::from_value::<AudioChannelAnalysis>(serde_json::json!({ "status": status })).unwrap();
        assert_eq!(suggested(&found("stereo")), "none");
        assert_eq!(suggested(&found("mono")), "none");
        assert_eq!(suggested(&found("left_only")), "left_to_both");
        assert_eq!(suggested(&found("right_only")), "right_to_both");
        assert_eq!(suggested(&found("alternating")), "blend_both");
    }
}
