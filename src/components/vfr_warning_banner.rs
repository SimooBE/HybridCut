use dioxus::prelude::*;
use super::warning_toast::WarningToast;

#[derive(Props, Clone, PartialEq)]
pub struct VfrWarningBannerProps {
    pub is_vfr: bool,
    pub reason: Option<String>,
    pub on_dismiss: EventHandler<()>,
}

/// Variable Frame Rate warning banner toast notification.
#[component]
pub fn VfrWarningBanner(props: VfrWarningBannerProps) -> Element {
    if !props.is_vfr {
        return rsx! {};
    }

    let default_reason = "This file uses variable frame timing. Frame-accurate export helps preserve audio sync and reliable cuts.".to_string();
    let display_reason = props.reason.clone().unwrap_or(default_reason);

    rsx! {
        WarningToast {
            on_dismiss: props.on_dismiss,
            duration: 9000,

            div { class: "flex items-start justify-between gap-3",
                div { class: "flex items-start gap-2.5 min-w-0",
                    svg {
                        class: "w-5 h-5 text-amber-400 shrink-0 mt-0.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "2",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        path { d: "m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3Z" }
                        line { x1: "12", y1: "9", x2: "12", y2: "13" }
                        line { x1: "12", y1: "17", x2: "12.01", y2: "17" }
                    }
                    div { class: "min-w-0",
                        span { class: "font-semibold text-sm text-amber-300", "Variable frame rate detected" }
                        p { class: "text-xs text-amber-200/80 mt-1 leading-relaxed",
                            "{display_reason}"
                        }
                    }
                }
            }
        }
    }
}
