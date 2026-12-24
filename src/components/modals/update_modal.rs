use crate::updater::{self, UpdateInfo};
use dioxus::prelude::*;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

#[derive(Clone, PartialEq)]
enum Phase {
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Downloading(f64),
    Installing,
    Failed(String),
}

/// The release text as lines for the "What's new" box. Stops at "How to update", which is only
/// meant for people reading the release page.
fn note_lines(notes: &str) -> Vec<String> {
    notes
        .lines()
        .map(|l| l.trim().trim_start_matches('#').trim_start().replace("**", ""))
        .take_while(|l| !l.to_ascii_lowercase().starts_with("how to update"))
        .filter(|l| !l.is_empty())
        .collect()
}

/// Update dialog. `found`: an update the startup check already found; None runs a check first
/// (Help > Check for Updates).
#[component]
pub fn UpdateModal(found: Option<UpdateInfo>, on_close: EventHandler<()>) -> Element {
    let mut phase = use_signal(|| match found.clone() {
        Some(info) => Phase::Available(info),
        None => Phase::Checking,
    });

    use_hook(move || {
        if matches!(*phase.peek(), Phase::Checking) {
            spawn(async move {
                let result = tokio::task::spawn_blocking(updater::check_for_update)
                    .await
                    .unwrap_or_else(|_| Err("The update check stopped unexpectedly.".to_string()));
                phase.set(match result {
                    Ok(Some(info)) => Phase::Available(info),
                    Ok(None) => Phase::UpToDate,
                    Err(e) => Phase::Failed(e),
                });
            });
        }
    });

    let on_update_now = move |_| {
        let Phase::Available(info) = phase.read().clone() else { return };
        if !updater::CAN_INSTALL {
            crate::state::open_url(&info.download_url);
            on_close.call(());
            return;
        }
        phase.set(Phase::Downloading(0.0));
        let permille = Arc::new(AtomicU32::new(0));
        spawn(async move {
            let version = info.version.clone();
            let progress = permille.clone();
            let mut task = Some(tokio::task::spawn_blocking(move || {
                updater::download_update(&info, &|p| progress.store((p * 1000.0) as u32, Ordering::Relaxed))
            }));
            // The bar moves one percent at a time toward the real progress, so it counts up
            // smoothly, and reaches 100 only when the download is complete.
            let mut shown: u32 = 0;
            let mut finished: Option<Result<std::path::PathBuf, String>> = None;
            loop {
                if task.as_ref().map(|t| t.is_finished()).unwrap_or(false) {
                    if let Some(t) = task.take() {
                        finished = Some(t.await.unwrap_or_else(|_| Err("The download stopped unexpectedly.".to_string())));
                    }
                }
                match &finished {
                    Some(Err(_)) => break,
                    Some(Ok(_)) if shown >= 100 => break,
                    _ => {}
                }
                let target = if matches!(finished, Some(Ok(_))) {
                    100
                } else {
                    (permille.load(Ordering::Relaxed) / 10).min(99)
                };
                if shown < target {
                    shown += 1;
                    phase.set(Phase::Downloading(shown as f64 / 100.0));
                }
                tokio::time::sleep(std::time::Duration::from_millis(15)).await;
            }
            match finished {
                Some(Ok(dir)) => {
                    phase.set(Phase::Installing);
                    // Let the dialog show "Restarting" before HybridCut closes.
                    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                    if let Err(e) = updater::install_and_restart(&version, &dir) {
                        phase.set(Phase::Failed(e));
                    }
                }
                Some(Err(e)) => phase.set(Phase::Failed(e)),
                None => {}
            }
        });
    };

    let busy = matches!(*phase.read(), Phase::Downloading(_) | Phase::Installing);
    let current = updater::CURRENT_VERSION;
    let unsaved = crate::state::has_unsaved_changes();

    let notes = match &*phase.read() {
        Phase::Available(info) => note_lines(&info.notes),
        _ => Vec::new(),
    };

    let body = match phase.read().clone() {
        Phase::Checking => rsx! {
            h2 { class: "text-sm font-semibold text-zinc-100", "Checking for updates" }
            p { class: "text-[12px] leading-relaxed text-zinc-400 mt-1.5", "Looking for a newer version of HybridCut..." }
        },
        Phase::UpToDate => rsx! {
            h2 { class: "text-sm font-semibold text-zinc-100", "HybridCut is up to date" }
            p { class: "text-[12px] leading-relaxed text-zinc-400 mt-1.5", "Version {current} is the latest version." }
        },
        Phase::Available(info) => rsx! {
            h2 { class: "text-sm font-semibold text-zinc-100", "HybridCut {info.version} is available" }
            p { class: "text-[12px] leading-relaxed text-zinc-400 mt-1.5",
                if updater::CAN_INSTALL {
                    "You have version {current}. Updating downloads the new version, closes HybridCut and starts it again."
                } else {
                    "You have version {current}. Download the new version and install it over this one."
                }
            }
            if !notes.is_empty() {
                p { class: "text-[12px] font-semibold text-zinc-200 mt-4", "What's new" }
                div {
                    class: "mt-2 max-h-64 overflow-y-auto bg-[#101115] border border-zinc-800 rounded-md px-4 py-3 space-y-1.5 text-[12px] leading-relaxed text-zinc-300 select-text",
                    for line in notes.iter() {
                        if let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
                            div { class: "flex gap-2",
                                span { class: "text-teal-400 shrink-0", "\u{2022}" }
                                span { class: "min-w-0", "{item}" }
                            }
                        } else {
                            p { "{line}" }
                        }
                    }
                }
            }
            if unsaved && updater::CAN_INSTALL {
                p { class: "text-[12px] leading-relaxed text-amber-400 mt-3",
                    "Your project has unsaved changes. Save it before updating."
                }
            }
        },
        Phase::Downloading(p) => {
            let pct = (p * 100.0).round() as u32;
            rsx! {
                div { class: "flex items-center justify-between gap-3",
                    h2 { class: "text-sm font-semibold text-zinc-100", "Downloading update" }
                    span { class: "text-xs text-zinc-400 tabular-nums shrink-0", "{pct}%" }
                }
                div { class: "mt-3 h-3 w-full bg-zinc-800 rounded-full overflow-hidden",
                    div { class: "h-full rounded-full bg-teal-500", style: "width: {pct}%;" }
                }
            }
        }
        Phase::Installing => rsx! {
            h2 { class: "text-sm font-semibold text-zinc-100", "Restarting" }
            p { class: "text-[12px] leading-relaxed text-zinc-400 mt-1.5", "HybridCut will close and open again with the new version." }
        },
        Phase::Failed(msg) => rsx! {
            h2 { class: "text-sm font-semibold text-zinc-100", "Update failed" }
            p { class: "text-[12px] leading-relaxed text-zinc-400 mt-1.5 select-text", "{msg}" }
        },
    };

    let secondary = "px-4 py-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer";
    let primary = "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-[#e2ff22] hover:bg-[#a7cb12] text-black cursor-pointer";

    rsx! {
        div {
            class: "fixed inset-0 z-[100] flex items-center justify-center bg-black/70 p-4 select-none",
            onclick: move |_| {
                if !busy {
                    on_close.call(());
                }
            },
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden",
                style: "max-width: 460px;",
                onclick: move |e| e.stop_propagation(),
                div { class: "px-6 py-5",
                    {body}
                }
                if !busy {
                    footer { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex justify-end gap-2",
                        if matches!(*phase.read(), Phase::Available(_)) {
                            button { r#type: "button", onclick: move |_| on_close.call(()), class: "{secondary}", "Not now" }
                            button { r#type: "button", onclick: on_update_now, class: "{primary}", if updater::CAN_INSTALL { "Update now" } else { "Open download page" } }
                        } else {
                            button { r#type: "button", onclick: move |_| on_close.call(()), class: "{primary}", "OK" }
                        }
                    }
                }
            }
        }
    }
}
