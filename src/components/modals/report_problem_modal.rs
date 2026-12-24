use dioxus::prelude::*;

/// Help > Report a Problem: the problem report (version, system, FFmpeg, recent failures, log end),
/// ready to copy into a GitHub issue.
#[component]
pub fn ReportProblemModal(on_close: EventHandler<()>) -> Element {
    let mut report = use_signal(|| None::<String>);
    let mut copied = use_signal(|| false);

    use_hook(move || {
        spawn(async move {
            let text = tokio::task::spawn_blocking(crate::applog::problem_report)
                .await
                .unwrap_or_else(|_| "Couldn't build the report.".to_string());
            report.set(Some(text));
        });
    });

    let issues_url = if crate::updater::UPDATE_REPO.starts_with("OWNER/") {
        None
    } else {
        Some(format!("https://github.com/{}/issues/new", crate::updater::UPDATE_REPO))
    };

    let on_copy = move |_| {
        if let Some(text) = report.read().clone() {
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(text);
            }
            copied.set(true);
            spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
                copied.set(false);
            });
        }
    };

    let secondary = "px-4 py-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer";
    let primary = "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-[#e2ff22] hover:bg-[#a7cb12] text-black cursor-pointer";

    rsx! {
        div {
            class: "fixed inset-0 z-[100] flex items-center justify-center bg-black/70 p-4 select-none",
            onclick: move |_| on_close.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden flex flex-col",
                style: "max-width: 760px; max-height: 82vh;",
                onclick: move |e| e.stop_propagation(),
                div { class: "px-6 py-4 border-b border-zinc-800",
                    h2 { class: "text-sm font-semibold text-zinc-100", "Report a problem" }
                    p { class: "text-[12px] leading-relaxed text-zinc-400 mt-1",
                        "Copy this and paste it into your bug report. It contains file paths from your computer, so check it before posting."
                    }
                }
                div { class: "px-6 py-4 overflow-y-auto",
                    if let Some(text) = report.read().clone() {
                        pre {
                            class: "text-[11px] leading-relaxed font-mono text-zinc-300 bg-zinc-900 border border-zinc-800 rounded-md p-3 select-text",
                            style: "white-space: pre-wrap; word-break: break-word;",
                            "{text}"
                        }
                    } else {
                        p { class: "text-[12px] text-zinc-400", "Collecting information..." }
                    }
                }
                footer { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex items-center justify-between gap-2",
                    button {
                        r#type: "button",
                        onclick: move |_| crate::state::open_with_default_app(&crate::applog::log_dir().to_string_lossy()),
                        class: "{secondary}",
                        "Open log folder"
                    }
                    div { class: "flex gap-2",
                        if let Some(url) = issues_url.clone() {
                            button {
                                r#type: "button",
                                onclick: move |_| crate::state::open_url(&url),
                                class: "{secondary}",
                                "Open GitHub issues"
                            }
                        }
                        button { r#type: "button", onclick: move |_| on_close.call(()), class: "{secondary}", "Close" }
                        button {
                            r#type: "button",
                            onclick: on_copy,
                            class: "{primary}",
                            if *copied.read() { "Copied" } else { "Copy report" }
                        }
                    }
                }
            }
        }
    }
}
