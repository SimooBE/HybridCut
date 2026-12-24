use crate::state::CutJob;
use dioxus::document::eval;
use dioxus::prelude::*;
use std::collections::HashSet;

pub const WHEN_DONE_OPTIONS: [(&str, &str); 7] = [
    ("doNothing", "Do nothing"),
    ("shutdown", "Shutdown"),
    ("sleep", "Sleep"),
    ("hibernate", "Hibernate"),
    ("lock", "Lock System"),
    ("logoff", "Log off"),
    ("quit", "Quit HybridCut"),
];

/// Job name without the old " [MODE]" suffix (older queues stored the mode in the name).
fn display_job_name(name: &str) -> String {
    for tag in [" [FAST]", " [SMART]", " [ACCURATE]"] {
        if let Some(stripped) = name.strip_suffix(tag) {
            return stripped.to_string();
        }
    }
    name.to_string()
}

/// Plain-language cutting mode.
fn mode_label(mode: &str) -> &'static str {
    match mode {
        "fast" => "Lossless",
        "smart" => "Smart",
        _ => "Full re-encode",
    }
}

/// Readable encoder name, e.g. "h264_nvenc" -> "H.264 (NVENC)".
fn encoder_label(enc: &str) -> String {
    let e = enc.to_lowercase();
    let codec = if e.contains("264") {
        "H.264"
    } else if e.contains("265") || e.contains("hevc") {
        "H.265"
    } else if e.contains("av1") {
        "AV1"
    } else if e.contains("vp9") {
        "VP9"
    } else if e.contains("vp8") {
        "VP8"
    } else {
        return enc.to_string();
    };
    let hw = if e.contains("nvenc") {
        " (NVENC)"
    } else if e.contains("qsv") {
        " (Quick Sync)"
    } else if e.contains("amf") {
        " (AMF)"
    } else {
        ""
    };
    format!("{}{}", codec, hw)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum QueueConfirmType {
    ClearAll,
    ClearSelected,
}

/// The full error report of a failed job (copied, and shown in the details box).
fn job_error_report(job: &CutJob) -> String {
    format!(
        "=== HybridCut Job Error ===\nJob: {}\nStatus: {}\nMode: {}\nVideo Encoder: {}\nAudio Action: {}{}\nSource: {}\nOutput: {}\nError Details:\n{}",
        job.name,
        job.status,
        job.settings.mode.to_uppercase(),
        job.settings.video_encoder,
        job.settings.audio_action,
        if !job.settings.audio_bitrate.is_empty() { format!(" ({})", job.settings.audio_bitrate) } else { String::new() },
        job.source_file,
        job.output_file,
        job.error.clone().unwrap_or_default()
    )
}

fn trigger_copy_error(mut copied_id: Signal<Option<String>>, job: CutJob) {
    let err_text = job_error_report(&job);
    copied_id.set(Some(job.id.clone()));
    if let Ok(mut cb) = arboard::Clipboard::new() {
        let _ = cb.set_text(err_text.clone());
    }
    spawn(async move {
        let js = format!(
            r#"try {{
                if (navigator.clipboard && navigator.clipboard.writeText) {{
                    navigator.clipboard.writeText({:?}).catch(function() {{}});
                }}
            }} catch(e) {{}}"#,
            err_text
        );
        let _ = eval(&js).await;
        tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
        copied_id.set(None);
    });
}

fn trigger_import_queue(mut jobs: Signal<Vec<CutJob>>) {
    spawn(async move {
        if let Some(file) = rfd::AsyncFileDialog::new()
            .set_title("Import Batch Queue")
            .add_filter("HybridCut Queue (*.json)", &["json"])
            .add_filter("All Files (*.*)", &["*"])
            .pick_file()
            .await
        {
            let bytes = file.read().await;
            if let Ok(imported_jobs) = crate::media::job_queue::import_jobs_from_json(&bytes) {
                let mut cur = jobs.read().clone();
                cur.extend(imported_jobs);
                jobs.set(cur.clone());
                crate::media::taskbar::handle_queue_update(&cur);
            }
        }
    });
}

fn trigger_export_queue(jobs: Signal<Vec<CutJob>>) {
    let jobs_val = jobs.read().clone();
    spawn(async move {
        let date_str = crate::components::export_panel::get_current_date_string();
        let default_name = format!("hybridcut-queue-{}.json", date_str);
        if let Some(file) = rfd::AsyncFileDialog::new()
            .set_title("Export Batch Queue")
            .add_filter("HybridCut Queue (*.json)", &["json"])
            .add_filter("All Files (*.*)", &["*"])
            .set_file_name(&default_name)
            .save_file()
            .await
        {
            if let Ok(json) = crate::media::job_queue::export_jobs_to_json(&jobs_val) {
                let _ = file.write(json.as_bytes()).await;
            }
        }
    });
}

#[component]
pub fn BatchQueueModal(
    jobs: Signal<Vec<CutJob>>,
    is_paused: Signal<bool>,
    when_done_action: Signal<String>,
    on_start_queue: EventHandler<()>,
    on_pause_queue: EventHandler<()>,
    on_stop_queue: EventHandler<()>,
    on_cancel_job: EventHandler<String>,
    on_remove_job: EventHandler<String>,
    on_retry_job: EventHandler<String>,
    on_clear_completed: EventHandler<()>,
    on_clear_all: EventHandler<()>,
    on_clear_selected: EventHandler<Vec<String>>,
    on_reset_selected: EventHandler<Vec<String>>,
    on_retry_failed: EventHandler<()>,
    on_retry_all: EventHandler<()>,
    on_close: EventHandler<()>,
) -> Element {
    let copied_job_id = use_signal(|| None::<String>);
    // Failed job whose full error is shown in the details box.
    let mut error_details_job = use_signal(|| None::<CutJob>);
    let selected_job_ids = use_signal(HashSet::<String>::new);
    let is_when_done_open = use_signal(|| false);
    let is_queue_options_open = use_signal(|| false);
    let context_menu = use_signal(|| None::<(i32, i32)>);
    let mut confirm_action = use_signal(|| None::<QueueConfirmType>);

    let job_list = jobs.read().clone();
    let queued: Vec<_> = job_list.iter().filter(|j| j.status == "queued").cloned().collect();
    let completed: Vec<_> = job_list.iter().filter(|j| j.status == "completed").cloned().collect();
    let running: Vec<_> = job_list.iter().filter(|j| j.status == "running").cloned().collect();
    let failed: Vec<_> = job_list.iter().filter(|j| j.status == "failed").cloned().collect();
    let active_job = running.first().cloned();

    let total_len = job_list.len();

    // The overall bar follows the current batch only: jobs still to do, plus jobs finished since
    // the oldest of them was added. Exports finished before that (an earlier batch) don't count,
    // otherwise a new export would start at 50% next to an old finished one.
    // Times are compared in seconds (created_at is stored in ms, completed_at in s).
    let to_secs = |t: u64| -> u64 { if t > 100_000_000_000 { t / 1000 } else { t } };
    let is_unfinished = |j: &CutJob| j.status == "running" || j.status == "queued";
    let batch_jobs: Vec<CutJob> = match job_list
        .iter()
        .filter(|j| is_unfinished(*j))
        .map(|j| to_secs(j.created_at))
        .min()
    {
        Some(batch_start) => job_list
            .iter()
            .filter(|j| {
                is_unfinished(*j) || j.completed_at.map(|c| to_secs(c) >= batch_start).unwrap_or(false)
            })
            .cloned()
            .collect(),
        None => job_list.clone(),
    };
    let batch_len = batch_jobs.len();
    let batch_completed = batch_jobs.iter().filter(|j| j.status == "completed").count();

    let overall: f64 = if batch_len > 0 {
        let sum: f64 = batch_jobs.iter().map(|job| {
            if job.status == "completed" {
                100.0
            } else if job.status == "running" {
                job.progress.clamp(0.0, 100.0)
            } else {
                0.0
            }
        }).sum();
        sum / (batch_len as f64)
    } else {
        0.0
    };

    let cur_paused = *is_paused.read();
    let cur_when_done = when_done_action.read().clone();
    let sel_ids = selected_job_ids.read().clone();
    let is_all_selected = total_len > 0 && sel_ids.len() == total_len;

    let when_done_label = WHEN_DONE_OPTIONS
        .iter()
        .find(|(id, _)| *id == cur_when_done)
        .map(|(_, l)| *l)
        .unwrap_or("Do nothing");

    let handle_toggle_select_all = move |_: FormEvent| {
        let total = jobs.read().len();
        let mut selected_job_ids = selected_job_ids;
        if selected_job_ids.read().len() == total && total > 0 {
            selected_job_ids.set(HashSet::new());
        } else {
            let all: HashSet<_> = jobs.read().iter().map(|j| j.id.clone()).collect();
            selected_job_ids.set(all);
        }
    };

    // Overall progress line: shown whenever the queue has jobs (a quick lossless export finishes
    // in a second or two, so it must stay visible after the job is done).
    let show_progress = total_len > 0;
    let progress_label = if let Some(ref aj) = active_job {
        if cur_paused {
            format!("Paused: {}", display_job_name(&aj.name))
        } else {
            display_job_name(&aj.name)
        }
    } else if running.is_empty() && queued.is_empty() {
        "Finished".to_string()
    } else if cur_paused {
        "Paused".to_string()
    } else {
        "Waiting to start".to_string()
    };
    let done_of_total = format!("{} of {} done", batch_completed, batch_len);

    let summary = {
        let mut parts = vec![format!("{} job{}", total_len, if total_len == 1 { "" } else { "s" })];
        if !completed.is_empty() {
            parts.push(format!("{} done", completed.len()));
        }
        if !queued.is_empty() {
            parts.push(format!("{} waiting", queued.len()));
        }
        if !failed.is_empty() {
            parts.push(format!("{} failed", failed.len()));
        }
        parts.join(" · ")
    };

    let is_start_disabled = if cur_paused {
        running.is_empty() && queued.is_empty()
    } else {
        !running.is_empty() || queued.is_empty()
    };

    let start_btn_title = if cur_paused {
        "Resume the queue"
    } else if !running.is_empty() {
        "The queue is running"
    } else if queued.is_empty() {
        "No jobs waiting"
    } else {
        "Start all waiting jobs"
    };

    let start_btn_label = if cur_paused { "Resume" } else { "Start" };

    // Resuming is done with the Start/Resume button, so Pause is only for pausing.
    let is_pause_disabled = cur_paused || (running.is_empty() && queued.is_empty());
    let is_stop_disabled = running.is_empty() && queued.is_empty();

    let primary_btn = "px-4 py-1.5 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md text-xs font-semibold transition cursor-pointer disabled:bg-zinc-800 disabled:text-zinc-500 disabled:cursor-not-allowed";
    let secondary_btn = "px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed";
    let menu_item = "w-full text-left px-3 py-1.5 text-zinc-300 hover:bg-zinc-800 hover:text-white disabled:opacity-40 disabled:hover:bg-transparent flex items-center justify-between cursor-pointer";
    let menu_count = "text-[11px] text-zinc-500 tabular-nums";

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4 select-none",
            onclick: move |_| {
                let mut is_when_done_open = is_when_done_open;
                let mut is_queue_options_open = is_queue_options_open;
                let mut context_menu = context_menu;
                is_when_done_open.set(false);
                is_queue_options_open.set(false);
                context_menu.set(None);
                on_close.call(());
            },

            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg max-w-5xl w-full shadow-2xl overflow-hidden flex flex-col max-h-[92vh] relative",
                style: "height: 680px;",
                onclick: move |e| {
                    e.stop_propagation();
                    let mut is_when_done_open = is_when_done_open;
                    let mut is_queue_options_open = is_queue_options_open;
                    let mut context_menu = context_menu;
                    is_when_done_open.set(false);
                    is_queue_options_open.set(false);
                    context_menu.set(None);
                },

                header { class: "px-6 py-4 border-b border-zinc-800 flex justify-between items-center gap-4 shrink-0",
                    h2 { class: "text-sm font-semibold text-zinc-100", "Batch Queue" }

                    div { class: "flex gap-2 items-center shrink-0 flex-wrap justify-end",
                        button {
                            r#type: "button",
                            onclick: move |_| on_start_queue.call(()),
                            disabled: is_start_disabled,
                            title: "{start_btn_title}",
                            class: "{primary_btn}",
                            "{start_btn_label}"
                        }

                        button {
                            r#type: "button",
                            onclick: move |_| on_pause_queue.call(()),
                            disabled: is_pause_disabled,
                            title: "Pause the queue and the export in progress",
                            class: "{secondary_btn}",
                            "Pause"
                        }

                        button {
                            r#type: "button",
                            onclick: move |_| on_stop_queue.call(()),
                            disabled: is_stop_disabled,
                            title: "Cancel the export in progress and pause the queue",
                            class: "{secondary_btn}",
                            "Stop"
                        }

                        div { class: "relative",
                            div { class: "flex items-center rounded-md border border-zinc-700 bg-zinc-900 hover:border-zinc-600 text-xs transition",
                                span { class: "pl-2.5 pr-1 py-1.5 text-zinc-400 select-none text-[11px]", "When done:" }
                                button {
                                    r#type: "button",
                                    onclick: move |e| {
                                        e.stop_propagation();
                                        let mut is_when_done_open = is_when_done_open;
                                        let mut is_queue_options_open = is_queue_options_open;
                                        let cur = *is_when_done_open.read();
                                        is_when_done_open.set(!cur);
                                        is_queue_options_open.set(false);
                                    },
                                    class: "pr-2.5 pl-1 py-1.5 text-zinc-200 hover:text-white flex items-center gap-1.5 cursor-pointer",
                                    title: "Action to execute when queue finishes",
                                    span { class: "text-xs",
                                        "{when_done_label}"
                                    }
                                    svg { class: if *is_when_done_open.read() { "w-3 h-3 text-zinc-400 transition-transform rotate-180" } else { "w-3 h-3 text-zinc-400 transition-transform" }, view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                        polyline { points: "6 9 12 15 18 9" }
                                    }
                                }
                            }

                            if *is_when_done_open.read() {
                                div { class: "absolute right-0 mt-1 w-44 bg-[#1b1c21] border border-zinc-700 rounded-md shadow-2xl py-1 z-50",
                                    for (opt_id, opt_label) in WHEN_DONE_OPTIONS {
                                        button {
                                            r#type: "button",
                                            onclick: {
                                                let opt_id_str = opt_id.to_string();
                                                move |e: MouseEvent| {
                                                    e.stop_propagation();
                                                    let mut when_done_action = when_done_action;
                                                    let mut is_when_done_open = is_when_done_open;
                                                    when_done_action.set(opt_id_str.clone());
                                                    is_when_done_open.set(false);
                                                }
                                            },
                                            class: if cur_when_done == opt_id { "w-full text-left px-3 py-1.5 text-xs flex items-center justify-between transition-colors bg-zinc-800 text-zinc-100" } else { "w-full text-left px-3 py-1.5 text-xs flex items-center justify-between transition-colors text-zinc-300 hover:bg-zinc-800 hover:text-white" },
                                            span { "{opt_label}" }
                                            if cur_when_done == opt_id {
                                                svg { class: "w-3.5 h-3.5 text-zinc-300", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", polyline { points: "20 6 9 17 4 12" } }
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        div { class: "relative",
                            button {
                                r#type: "button",
                                onclick: move |e| {
                                    e.stop_propagation();
                                    let mut is_queue_options_open = is_queue_options_open;
                                    let mut is_when_done_open = is_when_done_open;
                                    let cur = *is_queue_options_open.read();
                                    is_queue_options_open.set(!cur);
                                    is_when_done_open.set(false);
                                },
                                class: "flex items-center gap-1 px-3 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-md text-xs font-medium transition cursor-pointer",
                                title: "Queue options",
                                span { "Options" }
                                svg { class: if *is_queue_options_open.read() { "w-3.5 h-3.5 text-zinc-400 transition-transform rotate-180" } else { "w-3.5 h-3.5 text-zinc-400 transition-transform" }, view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    polyline { points: "6 9 12 15 18 9" }
                                }
                            }

                            if *is_queue_options_open.read() {
                                div { class: "absolute right-0 mt-1 w-52 bg-[#1b1c21] border border-zinc-700 rounded-md shadow-2xl py-1 z-50 text-xs",
                                    button {
                                        r#type: "button",
                                        disabled: failed.is_empty(),
                                        onclick: move |e: MouseEvent| {
                                            e.stop_propagation();
                                            on_retry_failed.call(());
                                            let mut is_queue_options_open = is_queue_options_open;
                                            is_queue_options_open.set(false);
                                        },
                                        class: "{menu_item}",
                                        span { "Retry failed" }
                                        if !failed.is_empty() { span { class: "{menu_count}", "{failed.len()}" } }
                                    }

                                    button {
                                        r#type: "button",
                                        disabled: sel_ids.is_empty(),
                                        onclick: move |e: MouseEvent| {
                                            e.stop_propagation();
                                            let s_vec: Vec<_> = selected_job_ids.read().iter().cloned().collect();
                                            if !s_vec.is_empty() {
                                                on_reset_selected.call(s_vec);
                                                let mut selected_job_ids = selected_job_ids;
                                                selected_job_ids.set(HashSet::new());
                                            }
                                            let mut is_queue_options_open = is_queue_options_open;
                                            is_queue_options_open.set(false);
                                        },
                                        class: "{menu_item}",
                                        span { "Reset selected" }
                                        if !sel_ids.is_empty() { span { class: "{menu_count}", "{sel_ids.len()}" } }
                                    }

                                    button {
                                        r#type: "button",
                                        disabled: job_list.is_empty(),
                                        onclick: move |e: MouseEvent| {
                                            e.stop_propagation();
                                            on_retry_all.call(());
                                            let mut is_queue_options_open = is_queue_options_open;
                                            is_queue_options_open.set(false);
                                        },
                                        class: "{menu_item}",
                                        "Retry all"
                                    }

                                    div { class: "my-1 border-t border-zinc-800" }

                                    button {
                                        r#type: "button",
                                        disabled: completed.is_empty(),
                                        onclick: move |e: MouseEvent| {
                                            e.stop_propagation();
                                            on_clear_completed.call(());
                                            let mut is_queue_options_open = is_queue_options_open;
                                            is_queue_options_open.set(false);
                                        },
                                        class: "{menu_item}",
                                        span { "Clear completed" }
                                        if !completed.is_empty() { span { class: "{menu_count}", "{completed.len()}" } }
                                    }

                                    button {
                                        r#type: "button",
                                        disabled: job_list.is_empty(),
                                        onclick: move |e: MouseEvent| {
                                            e.stop_propagation();
                                            let mut is_queue_options_open = is_queue_options_open;
                                            is_queue_options_open.set(false);
                                            confirm_action.set(Some(QueueConfirmType::ClearAll));
                                        },
                                        class: "w-full text-left px-3 py-1.5 text-rose-300 hover:bg-zinc-800 disabled:opacity-40 disabled:hover:bg-transparent cursor-pointer",
                                        "Clear all"
                                    }

                                    button {
                                        r#type: "button",
                                        disabled: sel_ids.is_empty(),
                                        onclick: move |e: MouseEvent| {
                                            e.stop_propagation();
                                            let mut is_queue_options_open = is_queue_options_open;
                                            is_queue_options_open.set(false);
                                            confirm_action.set(Some(QueueConfirmType::ClearSelected));
                                        },
                                        class: "{menu_item}",
                                        span { "Clear selected" }
                                        if !sel_ids.is_empty() { span { class: "{menu_count}", "{sel_ids.len()}" } }
                                    }

                                    div { class: "my-1 border-t border-zinc-800" }

                                    button {
                                        r#type: "button",
                                        onclick: move |e: MouseEvent| {
                                            e.stop_propagation();
                                            trigger_import_queue(jobs);
                                            let mut is_queue_options_open = is_queue_options_open;
                                            is_queue_options_open.set(false);
                                        },
                                        class: "{menu_item}",
                                        span { "Import queue" }
                                    }

                                    button {
                                        r#type: "button",
                                        disabled: job_list.is_empty(),
                                        onclick: move |e: MouseEvent| {
                                            e.stop_propagation();
                                            trigger_export_queue(jobs);
                                            let mut is_queue_options_open = is_queue_options_open;
                                            is_queue_options_open.set(false);
                                        },
                                        class: "{menu_item}",
                                        span { "Export queue" }
                                    }
                                }
                            }
                        }

                        button {
                            r#type: "button",
                            onclick: move |_| on_close.call(()),
                            class: "text-zinc-400 hover:text-white p-1.5 rounded-md hover:bg-zinc-800 transition-colors cursor-pointer",
                            svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", line { x1: "18", y1: "6", x2: "6", y2: "18" } line { x1: "6", y1: "6", x2: "18", y2: "18" } }
                        }
                    }
                }

                if show_progress {
                    div { class: "px-6 py-3 border-b border-zinc-800 space-y-2 shrink-0",
                        div { class: "flex items-center justify-between gap-3 text-xs",
                            span { class: "text-zinc-200 truncate", "{progress_label}" }
                            span { class: "text-zinc-400 tabular-nums shrink-0", "{done_of_total} · {(overall.clamp(0.0, 100.0)).round() as u32}%" }
                        }
                        div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                            div {
                                class: if cur_paused { "h-full rounded-full bg-amber-500 transition-all duration-300" } else { "h-full rounded-full bg-teal-500 transition-all duration-300" },
                                style: "width: {overall.clamp(0.0, 100.0)}%;"
                            }
                        }
                    }
                }

                main {
                    class: "flex-1 min-h-0 overflow-y-auto",
                    oncontextmenu: move |e| {
                        e.prevent_default();
                        let mut context_menu = context_menu;
                        context_menu.set(Some((e.client_coordinates().x as i32, e.client_coordinates().y as i32)));
                    },

                    if total_len == 0 {
                        div { class: "h-full flex flex-col items-center justify-center text-center px-8",
                            p { class: "text-[12px] text-zinc-400", "No jobs in the queue." }
                            button {
                                r#type: "button",
                                onclick: move |_| {
                                    trigger_import_queue(jobs);
                                },
                                class: "mt-3 {secondary_btn}",
                                "Import queue"
                            }
                        }
                    } else {
                        div { class: "min-w-[720px]",
                            div { class: "sticky top-0 z-10 grid grid-cols-[36px_minmax(220px,1fr)_100px_125px_130px] gap-3 px-6 py-2 bg-[#18191d] border-b border-zinc-800 text-[11px] text-zinc-500 items-center",
                                div { class: "flex items-center justify-center",
                                    input {
                                        id: "queue-select-all",
                                        r#type: "checkbox",
                                        checked: is_all_selected,
                                        onchange: handle_toggle_select_all,
                                        class: "w-3.5 h-3.5 cursor-pointer accent-teal-500",
                                        title: if is_all_selected { "Deselect all" } else { "Select all" },
                                    }
                                }
                                span { "Job" }
                                span { "Status" }
                                span { "Progress" }
                                span {}
                            }

                            for job in job_list.iter() {
                                QueueRow {
                                    key: "{job.id}",
                                    job: job.clone(),
                                    is_queue_paused: cur_paused,
                                    is_selected: sel_ids.contains(&job.id),
                                    copied: copied_job_id.read().as_ref() == Some(&job.id),
                                    on_toggle_select: {
                                        let j_id = job.id.clone();
                                        move |_| {
                                            let mut selected_job_ids = selected_job_ids;
                                            let mut set = selected_job_ids.read().clone();
                                            if set.contains(&j_id) {
                                                set.remove(&j_id);
                                            } else {
                                                set.insert(j_id.clone());
                                            }
                                            selected_job_ids.set(set);
                                        }
                                    },
                                    on_copy_error: move |j| {
                                        trigger_copy_error(copied_job_id, j);
                                    },
                                    on_view_error: move |j| error_details_job.set(Some(j)),
                                    on_cancel: move |id| on_cancel_job.call(id),
                                    on_remove: move |id| on_remove_job.call(id),
                                    on_retry: move |id| {
                                        on_retry_job.call(id);
                                    },
                                }
                            }
                        }
                    }

                    if let Some((mx, my)) = *context_menu.read() {
                        div {
                            class: "fixed bg-[#1b1c21] border border-zinc-700 rounded-md shadow-2xl py-1 z-50 text-xs w-48",
                            style: "left: {mx}px; top: {my}px;",
                            onclick: move |e| e.stop_propagation(),

                            button {
                                r#type: "button",
                                disabled: failed.is_empty(),
                                onclick: move |_| {
                                    on_retry_failed.call(());
                                    let mut context_menu = context_menu;
                                    context_menu.set(None);
                                },
                                class: "{menu_item}",
                                "Retry failed"
                            }
                            button {
                                r#type: "button",
                                disabled: sel_ids.is_empty(),
                                onclick: move |_| {
                                    let s_vec: Vec<_> = selected_job_ids.read().iter().cloned().collect();
                                    if !s_vec.is_empty() {
                                        on_reset_selected.call(s_vec);
                                        let mut selected_job_ids = selected_job_ids;
                                        selected_job_ids.set(HashSet::new());
                                    }
                                    let mut context_menu = context_menu;
                                    context_menu.set(None);
                                },
                                class: "{menu_item}",
                                "Reset selected"
                            }
                            button {
                                r#type: "button",
                                disabled: job_list.is_empty(),
                                onclick: move |_| {
                                    on_retry_all.call(());
                                    let mut context_menu = context_menu;
                                    context_menu.set(None);
                                },
                                class: "{menu_item}",
                                "Retry all"
                            }
                            div { class: "my-1 border-t border-zinc-800" }
                            button {
                                r#type: "button",
                                disabled: completed.is_empty(),
                                onclick: move |_| {
                                    on_clear_completed.call(());
                                    let mut context_menu = context_menu;
                                    context_menu.set(None);
                                },
                                class: "{menu_item}",
                                "Clear completed"
                            }
                            button {
                                r#type: "button",
                                disabled: job_list.is_empty(),
                                onclick: move |_| {
                                    let mut context_menu = context_menu;
                                    context_menu.set(None);
                                    confirm_action.set(Some(QueueConfirmType::ClearAll));
                                },
                                class: "w-full text-left px-3 py-1.5 text-rose-300 hover:bg-zinc-800 disabled:opacity-40 disabled:hover:bg-transparent cursor-pointer",
                                "Clear all"
                            }
                            button {
                                r#type: "button",
                                disabled: sel_ids.is_empty(),
                                onclick: move |_| {
                                    let mut context_menu = context_menu;
                                    context_menu.set(None);
                                    confirm_action.set(Some(QueueConfirmType::ClearSelected));
                                },
                                class: "{menu_item}",
                                "Clear selected"
                            }
                            div { class: "my-1 border-t border-zinc-800" }
                            button {
                                r#type: "button",
                                onclick: move |_| {
                                    trigger_import_queue(jobs);
                                    let mut context_menu = context_menu;
                                    context_menu.set(None);
                                },
                                class: "{menu_item}",
                                "Import queue"
                            }
                            button {
                                r#type: "button",
                                disabled: job_list.is_empty(),
                                onclick: move |_| {
                                    trigger_export_queue(jobs);
                                    let mut context_menu = context_menu;
                                    context_menu.set(None);
                                },
                                class: "{menu_item}",
                                "Export queue"
                            }
                        }
                    }
                }

                footer { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex justify-between items-center text-[11px] text-zinc-500 shrink-0",
                    span { class: "tabular-nums", "{summary}" }
                    if cur_when_done != "doNothing" {
                        span { "When done: {when_done_label}" }
                    }
                }
            }

            if let Some(job) = error_details_job.read().clone() {
                {
                    let report = job_error_report(&job);
                    let copy_job = job.clone();
                    let is_copied = copied_job_id.read().as_ref() == Some(&job.id);
                    rsx! {
                        div {
                            class: "fixed inset-0 z-[100] flex items-center justify-center bg-black/70 p-4",
                            onclick: move |_| error_details_job.set(None),
                            div {
                                class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden flex flex-col",
                                style: "max-width: 720px; max-height: 80vh;",
                                onclick: move |e| e.stop_propagation(),
                                div { class: "px-6 py-4 border-b border-zinc-800",
                                    h2 { class: "text-sm font-semibold text-zinc-100", "Error details" }
                                    p { class: "text-[12px] text-zinc-500 mt-0.5 truncate", title: "{job.name}", "{job.name}" }
                                }
                                div { class: "px-6 py-4 overflow-y-auto",
                                    pre {
                                        class: "text-[11px] leading-relaxed font-mono text-zinc-300 bg-zinc-900 border border-zinc-800 rounded-md p-3 select-text",
                                        style: "white-space: pre-wrap; word-break: break-word;",
                                        "{report}"
                                    }
                                }
                                footer { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex justify-end gap-2",
                                    button {
                                        r#type: "button",
                                        onclick: move |_| trigger_copy_error(copied_job_id, copy_job.clone()),
                                        class: "px-4 py-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                                        if is_copied { "Copied" } else { "Copy" }
                                    }
                                    button {
                                        r#type: "button",
                                        onclick: move |_| error_details_job.set(None),
                                        class: "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-[#e2ff22] hover:bg-[#a7cb12] text-black cursor-pointer",
                                        "Close"
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if let Some(action) = *confirm_action.read() {
                QueueConfirmModal {
                    action,
                    total_len,
                    selected_count: sel_ids.len(),
                    on_confirm: move |_| {
                        match action {
                            QueueConfirmType::ClearAll => {
                                on_clear_all.call(());
                                let mut selected_job_ids = selected_job_ids;
                                selected_job_ids.set(HashSet::new());
                            }
                            QueueConfirmType::ClearSelected => {
                                let s_vec: Vec<_> = selected_job_ids.read().iter().cloned().collect();
                                if !s_vec.is_empty() {
                                    on_clear_selected.call(s_vec);
                                    let mut selected_job_ids = selected_job_ids;
                                    selected_job_ids.set(HashSet::new());
                                }
                            }
                        }
                        let mut confirm_action = confirm_action;
                        confirm_action.set(None);
                    },
                    on_cancel: move |_| {
                        let mut confirm_action = confirm_action;
                        confirm_action.set(None);
                    },
                }
            }
        }
    }
}

#[component]
fn QueueConfirmModal(
    action: QueueConfirmType,
    total_len: usize,
    selected_count: usize,
    on_confirm: EventHandler<()>,
    on_cancel: EventHandler<()>,
) -> Element {
    let (title, message, confirm_btn_label) = match action {
        QueueConfirmType::ClearAll => (
            "Clear the queue?",
            format!(
                "All {} job{} will be removed. An export in progress will be stopped.",
                total_len,
                if total_len == 1 { "" } else { "s" }
            ),
            "Clear all",
        ),
        QueueConfirmType::ClearSelected => (
            "Remove selected jobs?",
            format!(
                "{} selected job{} will be removed from the queue.",
                selected_count,
                if selected_count == 1 { "" } else { "s" }
            ),
            "Remove",
        ),
    };

    rsx! {
        div {
            class: "fixed inset-0 z-[100] flex items-center justify-center bg-black/70 p-4 select-none",
            onclick: move |e| {
                e.stop_propagation();
                on_cancel.call(());
            },
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden",
                style: "max-width: 400px;",
                onclick: move |e| e.stop_propagation(),
                div { class: "px-6 py-5",
                    h2 { class: "text-sm font-semibold text-zinc-100", "{title}" }
                    p { class: "text-[12px] leading-relaxed text-zinc-400 mt-1.5", "{message}" }
                }
                footer { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex justify-end gap-2",
                    button {
                        r#type: "button",
                        onclick: move |_| on_cancel.call(()),
                        class: "px-4 py-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                        "Cancel"
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| on_confirm.call(()),
                        class: "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-rose-600 hover:bg-rose-500 text-white cursor-pointer",
                        "{confirm_btn_label}"
                    }
                }
            }
        }
    }
}

#[component]
fn QueueRow(
    job: CutJob,
    is_queue_paused: bool,
    is_selected: bool,
    copied: bool,
    on_toggle_select: EventHandler<()>,
    on_copy_error: EventHandler<CutJob>,
    on_view_error: EventHandler<CutJob>,
    on_cancel: EventHandler<String>,
    on_remove: EventHandler<String>,
    on_retry: EventHandler<String>,
) -> Element {
    let is_running = job.status == "running";
    let is_job_paused = is_running && is_queue_paused;
    let is_done = job.status == "completed";
    let is_failed = job.status == "failed";
    let is_cancelled = job.status == "cancelled";
    let is_terminal = is_done || is_failed || is_cancelled || job.status == "queued";
    let progress = if is_done { 100.0 } else { job.progress.clamp(0.0, 100.0) };

    let (status_text, status_class) = if is_job_paused {
        ("Paused", "text-amber-400")
    } else if is_running {
        ("Processing", "text-teal-400")
    } else if is_done {
        ("Done", "text-emerald-400")
    } else if is_failed {
        ("Failed", "text-rose-400")
    } else if is_cancelled {
        ("Cancelled", "text-zinc-500")
    } else {
        ("Waiting", "text-zinc-400")
    };

    let progress_pct = progress.round() as u32;

    let row_bg = if is_selected { "bg-zinc-800/50" } else { "hover:bg-zinc-900/60" };

    let name = display_job_name(&job.name);
    let details = if job.settings.mode == "accurate" {
        format!("{} · {}", mode_label(&job.settings.mode), encoder_label(&job.settings.video_encoder))
    } else {
        mode_label(&job.settings.mode).to_string()
    };

    let j_id_remove = job.id.clone();
    let j_id_cancel = job.id.clone();
    let j_id_retry = job.id.clone();
    let out_file_open = job.output_file.clone();
    let out_file_play = job.output_file.clone();
    let job_clone_for_copy = job.clone();
    let job_clone_for_view = job.clone();

    rsx! {
        div {
            onclick: move |_| on_toggle_select.call(()),
            class: "group grid grid-cols-[36px_minmax(220px,1fr)_100px_125px_130px] gap-3 px-6 py-3 border-b border-zinc-800 transition-colors cursor-pointer {row_bg}",

            div {
                class: "flex items-center justify-center",
                onclick: move |e| e.stop_propagation(),
                input {
                    r#type: "checkbox",
                    checked: is_selected,
                    onchange: move |_| on_toggle_select.call(()),
                    class: "w-3.5 h-3.5 cursor-pointer accent-teal-500",
                }
            }

            div {
                class: "min-w-0",
                onclick: move |e| e.stop_propagation(),
                p { class: "text-[12px] text-zinc-100 truncate", title: "{name}", "{name}" }
                p { class: "text-[11px] text-zinc-500 truncate mt-0.5", title: "{job.output_file}",
                    "{details} → {job.output_file}"
                }
                if let Some(ref err) = job.error {
                    div { class: "mt-1.5",
                        div { class: "flex items-center justify-between gap-2",
                            span { class: "text-[11px] text-rose-400 truncate", title: "{err}", "{err}" }
                            div { class: "flex items-center shrink-0",
                                button {
                                    r#type: "button",
                                    onclick: move |_| on_view_error.call(job_clone_for_view.clone()),
                                    title: "Show full error",
                                    class: "p-1 text-zinc-500 hover:text-zinc-100 hover:bg-zinc-800 rounded-md cursor-pointer transition",
                                    svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                        path { d: "M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" }
                                        polyline { points: "14 2 14 8 20 8" }
                                        line { x1: "8", y1: "13", x2: "16", y2: "13" }
                                        line { x1: "8", y1: "17", x2: "16", y2: "17" }
                                    }
                                }
                                button {
                                    r#type: "button",
                                    onclick: move |_| on_copy_error.call(job_clone_for_copy.clone()),
                                    title: if copied { "Copied" } else { "Copy error" },
                                    class: "p-1 text-zinc-500 hover:text-zinc-100 hover:bg-zinc-800 rounded-md cursor-pointer transition",
                                    if copied {
                                        svg { class: "w-3.5 h-3.5 text-emerald-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                            polyline { points: "20 6 9 17 4 12" }
                                        }
                                    } else {
                                        svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                            rect { x: "9", y: "9", width: "13", height: "13", rx: "2", ry: "2" }
                                            path { d: "M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            div { class: "flex items-center",
                span { class: "text-[12px] {status_class}", "{status_text}" }
            }

            // Progress: live while processing, full once done
            div { class: "flex items-center gap-2",
                if is_running || is_done {
                    div { class: "flex-1 h-1.5 bg-zinc-800 rounded-full overflow-hidden",
                        div {
                            class: if is_job_paused {
                                "h-full bg-amber-500 rounded-full transition-[width] duration-300"
                            } else {
                                "h-full bg-teal-500 rounded-full transition-[width] duration-300"
                            },
                            style: "width: {progress}%;"
                        }
                    }
                    span { class: "text-[11px] text-zinc-400 tabular-nums shrink-0", "{progress_pct}%" }
                }
            }

            div {
                class: "flex justify-end items-center gap-1",
                onclick: move |e| e.stop_propagation(),

                if is_failed || is_cancelled {
                    button {
                        r#type: "button",
                        onclick: move |_| on_retry.call(j_id_retry.clone()),
                        title: "Retry this job",
                        class: "p-1.5 text-zinc-500 hover:text-zinc-100 hover:bg-zinc-800 rounded-md cursor-pointer transition",
                        svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", path { d: "M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8" } path { d: "M3 3v5h5" } }
                    }
                }

                if is_done {
                    button {
                        r#type: "button",
                        onclick: move |_| crate::state::open_with_default_app(&out_file_play),
                        title: "Play video",
                        class: "p-1.5 text-zinc-500 hover:text-zinc-100 hover:bg-zinc-800 rounded-md cursor-pointer transition",
                        svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "currentColor", stroke: "none", polygon { points: "7 4 20 12 7 20 7 4" } }
                    }
                }

                if is_done {
                    button {
                        r#type: "button",
                        onclick: move |_| crate::state::show_item_in_folder(&out_file_open),
                        title: "Show in folder",
                        class: "p-1.5 text-zinc-500 hover:text-zinc-100 hover:bg-zinc-800 rounded-md cursor-pointer transition",
                        svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", path { d: "M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z" } }
                    }
                }

                if is_running {
                    button {
                        r#type: "button",
                        onclick: move |_| on_cancel.call(j_id_cancel.clone()),
                        class: "px-2.5 py-1 text-[11px] text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md cursor-pointer transition",
                        "Cancel"
                    }
                }

                if is_terminal {
                    button {
                        r#type: "button",
                        onclick: move |_| on_remove.call(j_id_remove.clone()),
                        title: "Remove from queue",
                        class: "p-1.5 text-rose-400 hover:text-rose-300 hover:bg-zinc-800 rounded-md cursor-pointer transition",
                        svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", polyline { points: "3 6 5 6 21 6" } path { d: "M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2" } }
                    }
                }
            }
        }
    }
}

pub use BatchQueueModal as QueueModal;
