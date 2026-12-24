use dioxus::prelude::*;
use super::warning_toast::WarningToast;
use crate::state::AudioChannelAnalysis;

#[derive(Props, Clone, PartialEq)]
pub struct AudioChannelWarningBannerProps {
    pub issue: AudioChannelAnalysis,
    pub on_dismiss: EventHandler<()>,
    pub on_apply_repair: EventHandler<String>,
}

/// Warning banner toast notification shown when a video has single-channel or alternating audio issues.
#[component]
pub fn AudioChannelWarningBanner(props: AudioChannelWarningBannerProps) -> Element {
    let status = &props.issue.status;
    if status != "left_only" && status != "right_only" && status != "alternating" {
        return rsx! {};
    }

    let is_alternating = status == "alternating";
    let is_left_only = status == "left_only";

    let title = if is_alternating {
        "Audio channels alternate".to_string()
    } else {
        "Audio is present on one channel".to_string()
    };

    let description = if is_alternating {
        "The audio signal moves between left and right channels. Repair can blend both channels into a balanced stereo output.".to_string()
    } else if is_left_only {
        "The right channel has no usable signal. Repair can copy the available audio to both channels.".to_string()
    } else {
        "The left channel has no usable signal. Repair can copy the available audio to both channels.".to_string()
    };

    let recommended_mode: String = match props.issue.recommended_fix.as_deref() {
        Some(fix) if fix != "none" => fix.to_string(),
        _ => {
            if is_left_only {
                "left_to_both".to_string()
            } else if is_alternating {
                "blend_both".to_string()
            } else {
                "right_to_both".to_string()
            }
        }
    };

    let quick_fix_label = match recommended_mode.as_str() {
        "blend_both" => "Blend",
        "left_to_both" => "Left to Both",
        _ => "Right to Both",
    };

    let rec_mode_for_click = recommended_mode.clone();

    rsx! {
        WarningToast {
            on_dismiss: props.on_dismiss,
            duration: 12000,

            p { class: "text-sm font-semibold text-zinc-100", "{title}" }
            p { class: "text-xs text-zinc-400 mt-1.5 leading-relaxed", "{description}" }
            p { class: "text-xs text-zinc-500 mt-1.5 leading-relaxed", "Applied on export. The video is not re-encoded." }
            div { class: "flex items-center justify-end gap-2 mt-3",
                button {
                    r#type: "button",
                    onclick: {
                        let mode = rec_mode_for_click.clone();
                        let on_apply = props.on_apply_repair;
                        let on_dismiss = props.on_dismiss;
                        move |_| {
                            on_apply.call(mode.clone());
                            on_dismiss.call(());
                        }
                    },
                    class: "px-3 py-1.5 rounded-md text-xs font-semibold transition-colors bg-[#e2ff22] hover:bg-[#a7cb12] text-black cursor-pointer",
                    "Apply {quick_fix_label}"
                }
            }
        }
    }
}
