use crate::media::command_log::{
    clear_all_commands, get_all_commands, get_command_history_version, FfmpegCommandEntry,
};
use crate::media::command_runner::{self, RunCheck, RunStep};
use dioxus::document::eval;
use dioxus::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// A history line: one command, or all steps of one export.
enum HistoryItem {
    Single(FfmpegCommandEntry),
    Group { id: String, label: String, steps: Vec<FfmpegCommandEntry> },
}

/// Newest first; the steps of one export become one group (steps in run order).
fn group_commands(list: &[FfmpegCommandEntry]) -> Vec<HistoryItem> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for c in list {
        if let Some(g) = &c.group_id {
            *counts.entry(g.clone()).or_default() += 1;
        }
    }
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for c in list {
        match &c.group_id {
            Some(g) if counts.get(g).copied().unwrap_or(0) > 1 => {
                if seen.insert(g.clone()) {
                    let mut steps: Vec<FfmpegCommandEntry> =
                        list.iter().filter(|x| x.group_id.as_ref() == Some(g)).cloned().collect();
                    steps.reverse();
                    items.push(HistoryItem::Group {
                        id: g.clone(),
                        label: c.group_label.clone().unwrap_or_else(|| "Export".to_string()),
                        steps,
                    });
                }
            }
            _ => items.push(HistoryItem::Single(c.clone())),
        }
    }
    items
}

#[derive(Clone, PartialEq)]
struct RunNotice {
    ok: bool,
    message: String,
    output: Option<String>,
}

type PendingRun = Option<(String, Vec<RunStep>, RunCheck)>;

/// Checks the steps first: missing files or an existing output file are asked about.
fn start_run(
    label: String,
    steps: Vec<RunStep>,
    mut pending: Signal<PendingRun>,
    running: Signal<Option<Arc<AtomicBool>>>,
    notice: Signal<Option<RunNotice>>,
) {
    let check = command_runner::check_steps(&steps);
    if !check.missing.is_empty() || check.overwrite.is_some() {
        pending.set(Some((label, steps, check)));
    } else {
        launch_run(label, steps, running, notice);
    }
}

fn launch_run(
    label: String,
    steps: Vec<RunStep>,
    mut running: Signal<Option<Arc<AtomicBool>>>,
    mut notice: Signal<Option<RunNotice>>,
) {
    let stop = Arc::new(AtomicBool::new(false));
    running.set(Some(stop.clone()));
    notice.set(None);
    spawn(async move {
        let res = tokio::task::spawn_blocking(move || command_runner::run_steps(&label, steps, stop))
            .await
            .unwrap_or_else(|_| Err("The run stopped unexpectedly.".to_string()));
        running.set(None);
        notice.set(Some(match res {
            Ok(out) => RunNotice {
                ok: true,
                message: match &out {
                    Some(o) => format!(
                        "Finished: {}",
                        std::path::Path::new(o).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| o.clone())
                    ),
                    None => "Finished.".to_string(),
                },
                output: out,
            },
            Err(e) if e == "Stopped." => RunNotice { ok: false, message: "Stopped.".to_string(), output: None },
            Err(_) => RunNotice {
                ok: false,
                message: "A step failed. Its error is shown in the list below.".to_string(),
                output: None,
            },
        }));
    });
}

fn copy_to_clipboard(text: String) {
    if let Ok(mut cb) = arboard::Clipboard::new() {
        let _ = cb.set_text(text.clone());
    }
    spawn(async move {
        let js = format!(
            r#"try {{
                if (navigator.clipboard && navigator.clipboard.writeText) {{
                    navigator.clipboard.writeText({:?}).catch(function() {{}});
                }}
            }} catch(e) {{}}"#,
            text
        );
        let _ = eval(&js).await;
    });
}

#[component]
fn CommandRow(
    cmd: FfmpegCommandEntry,
    is_copied: bool,
    on_copy: EventHandler<FfmpegCommandEntry>,
    /// The user's edited command, if changed (kept by the history window).
    #[props(default)]
    edit: Option<String>,
    on_edit: EventHandler<(String, Option<String>)>,
    /// Shows Run in the editor (standalone commands, not steps of an export).
    #[props(default)]
    can_run: bool,
    #[props(default)]
    run_disabled: bool,
    #[props(default)]
    on_run: EventHandler<()>,
    /// Step inside an export group.
    #[props(default)]
    indent: bool,
) -> Element {
    let status = cmd.status.clone();
    let tool_display = cmd.tool_name.clone().unwrap_or_else(|| cmd.tool.clone());
    let status_dot_class = if status == "completed" {
        "w-2 h-2 rounded-full bg-teal-400"
    } else if status == "running" {
        "w-2 h-2 rounded-full bg-amber-400 animate-pulse"
    } else {
        "w-2 h-2 rounded-full bg-rose-400"
    };

    let copy_btn_class = if is_copied {
        "px-3 py-1.5 text-xs font-semibold rounded-md transition-colors flex items-center gap-1.5 cursor-pointer text-teal-200 bg-teal-500/20 border border-teal-500/30"
    } else {
        "px-3 py-1.5 text-xs font-semibold rounded-md transition-colors flex items-center gap-1.5 cursor-pointer text-zinc-300 hover:text-white bg-zinc-800 hover:bg-zinc-700"
    };

    // Double-click a row to edit its command (for copying a changed version; the history keeps
    // the original).
    let mut editing = use_signal(|| false);
    let text = edit.clone().unwrap_or_else(|| cmd.command.clone());
    let is_edited = text != cmd.command;
    let edit_id = cmd.id.clone();
    let reset_id = cmd.id.clone();

    let mut cmd_for_click = cmd.clone();
    cmd_for_click.command = text.clone();
    // Steps of an export are indented under it.
    let row_style = if indent { "padding-left: 3.5rem;" } else { "" };

    rsx! {
        div {
            class: "group grid grid-cols-[minmax(0,1fr)_120px_130px_90px] gap-4 px-6 py-3 border-b border-zinc-800/70 hover:bg-zinc-900/50 transition-colors items-center",
            style: "{row_style}",
            title: if *editing.read() { "" } else { "Double-click to edit the command" },
            ondoubleclick: move |_| editing.set(true),

            div { class: "min-w-0",
                div { class: "flex items-center gap-2",
                    if status == "completed" {
                        svg {
                            class: "w-4 h-4 text-teal-400 shrink-0",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                            circle { cx: "12", cy: "12", r: "10" }
                            path { d: "m9 12 2 2 4-4" }
                        }
                    } else if status == "running" {
                        svg {
                            class: "w-4 h-4 text-amber-400 animate-spin shrink-0",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                            path { d: "M21 12a9 9 0 1 1-6.219-8.56" }
                        }
                    } else {
                        svg {
                            class: "w-4 h-4 text-rose-400 shrink-0",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                            circle { cx: "12", cy: "12", r: "10" }
                            line { x1: "15", y1: "9", x2: "9", y2: "15" }
                            line { x1: "9", y1: "9", x2: "15", y2: "15" }
                        }
                    }
                    span { class: "text-sm font-semibold text-zinc-100 truncate",
                        "{tool_display}"
                    }
                    if is_edited {
                        span { class: "text-[11px] text-amber-400 shrink-0", "Edited" }
                    }
                }
                if *editing.read() {
                    div { class: "mt-1.5 space-y-1.5",
                        ondoubleclick: move |e| e.stop_propagation(),
                        textarea {
                            class: "w-full font-mono text-xs text-zinc-200 bg-zinc-900 border border-zinc-700 rounded-md px-2.5 py-2 focus:outline-none focus:border-teal-500 select-text",
                            style: "min-height: 96px; resize: vertical;",
                            spellcheck: "false",
                            autofocus: true,
                            value: "{text}",
                            oninput: move |e| on_edit.call((edit_id.clone(), Some(e.value()))),
                            // Esc closes the editor, not the whole window.
                            onkeydown: move |e: KeyboardEvent| {
                                e.stop_propagation();
                                if e.key() == Key::Escape {
                                    editing.set(false);
                                }
                            },
                        }
                        div { class: "flex items-center gap-2",
                            button {
                                r#type: "button",
                                onclick: move |_| editing.set(false),
                                class: "px-3 py-1 text-xs font-semibold rounded-md bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer transition-colors",
                                "Done"
                            }
                            if can_run {
                                button {
                                    r#type: "button",
                                    disabled: run_disabled,
                                    onclick: move |_| on_run.call(()),
                                    title: "Run this command with HybridCut's FFmpeg",
                                    class: if run_disabled { "px-3 py-1 text-xs font-semibold rounded-md bg-zinc-800 text-zinc-500 cursor-not-allowed" } else { "px-3 py-1 text-xs font-semibold rounded-md bg-[#e2ff22] hover:bg-[#a7cb12] text-black cursor-pointer transition-colors" },
                                    "Run"
                                }
                            }
                            if is_edited {
                                button {
                                    r#type: "button",
                                    onclick: move |_| on_edit.call((reset_id.clone(), None)),
                                    class: "px-3 py-1 text-xs font-medium rounded-md text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 cursor-pointer transition-colors",
                                    "Reset"
                                }
                            }
                            span { class: "text-[11px] text-zinc-500",
                                if can_run { "Copy copies your edited command; Run runs it." } else { "Copy copies your edited step. Run all steps on the export runs them together." }
                            }
                        }
                    }
                } else {
                    code {
                        class: "block font-mono text-xs text-zinc-400/80 mt-1 truncate",
                        title: "{text}",
                        "{text}"
                    }
                }
                if status == "failed" {
                    if let Some(err) = cmd.error.as_ref() {
                        p {
                            class: "text-xs text-rose-300 mt-1 flex items-center gap-1 font-medium truncate",
                            title: "{err}",
                            span { "Error: {err}" }
                        }
                    }
                }
            }

            div { class: "flex items-center gap-2",
                span { class: "{status_dot_class}" }
                span { class: "text-xs font-semibold text-zinc-200 capitalize",
                    "{status}"
                }
            }

            div { class: "text-xs text-zinc-400 font-mono space-y-0.5",
                div { "{cmd.formatted_time}" }
                if let Some(dur) = cmd.duration_ms {
                    div { class: "flex items-center gap-1 text-zinc-400",
                        svg {
                            class: "w-3.5 h-3.5 text-zinc-500",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                            circle { cx: "12", cy: "12", r: "10" }
                            polyline { points: "12 6 12 12 16.5 12" }
                        }
                        span { "{dur as f64 / 1000.0:.2}s" }
                    }
                }
            }

            div { class: "flex justify-end",
                button {
                    r#type: "button",
                    onclick: move |_| on_copy.call(cmd_for_click.clone()),
                    class: "{copy_btn_class}",
                    if is_copied {
                        svg {
                            class: "w-3.5 h-3.5 text-teal-300",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                            polyline { points: "20 6 9 17 4 12" }
                        }
                        span { "Copied" }
                    } else {
                        svg {
                            class: "w-3.5 h-3.5",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                            rect { x: "9", y: "9", width: "13", height: "13", rx: "2", ry: "2" }
                            path { d: "M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" }
                        }
                        span { "Copy" }
                    }
                }
            }
        }
    }
}

#[component]
pub fn CommandHistoryModal(on_close: EventHandler<()>) -> Element {
    let mut commands = use_signal(get_all_commands);
    let mut search_query = use_signal(String::new);
    let mut copied_latest = use_signal(|| false);
    let mut copied_all = use_signal(|| false);
    let copied_individual_id = use_signal(|| None::<String>);
    // Edited commands (by command id), open export groups, and the current run.
    let edits = use_signal(HashMap::<String, String>::new);
    let mut expanded = use_signal(HashSet::<String>::new);
    let running = use_signal(|| None::<Arc<AtomicBool>>);
    let mut run_notice = use_signal(|| None::<RunNotice>);
    let mut pending_run = use_signal(|| None::<(String, Vec<RunStep>, RunCheck)>);
    let is_running = running.read().is_some();
    let on_edit = move |(id, value): (String, Option<String>)| {
        let mut edits = edits;
        let mut map = edits.read().clone();
        match value {
            Some(t) => {
                map.insert(id, t);
            }
            None => {
                map.remove(&id);
            }
        }
        edits.set(map);
    };

    // Reactive polling loop while modal is open to track live command updates
    use_future(move || async move {
        let mut last_ver = get_command_history_version();
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            let current_ver = get_command_history_version();
            if current_ver != last_ver {
                last_ver = current_ver;
                commands.set(get_all_commands());
            }
        }
    });

    let active_commands = commands.read().clone();

    let filtered = {
        let q = search_query.read().trim().to_lowercase();
        if q.is_empty() {
            active_commands.clone()
        } else {
            active_commands
                .iter()
                .filter(|cmd| {
                    let tool = cmd.tool_name.as_deref().unwrap_or(&cmd.tool).to_lowercase();
                    tool.contains(&q) || cmd.command.to_lowercase().contains(&q)
                })
                .cloned()
                .collect()
        }
    };

    let items = if search_query.read().trim().is_empty() {
        group_commands(&filtered)
    } else {
        filtered.iter().cloned().map(HistoryItem::Single).collect()
    };

    let handle_copy_latest = move |_| {
        let cmds = commands.read();
        if let Some(cmd) = cmds.first() {
            copy_to_clipboard(cmd.command.clone());
            copied_latest.set(true);
            spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
                copied_latest.set(false);
            });
        }
    };

    let handle_copy_all = move |_| {
        let cmds = commands.read();
        if cmds.is_empty() {
            return;
        }
        let formatted_all = cmds
            .iter()
            .rev()
            .enumerate()
            .map(|(i, cmd)| {
                let tool = cmd.tool_name.as_deref().unwrap_or(&cmd.tool);
                format!("# {} · {} · {}\n{}", i + 1, tool, cmd.status, cmd.command)
            })
            .collect::<Vec<_>>()
            .join("\n\n");

        copy_to_clipboard(formatted_all);
        copied_all.set(true);
        spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
            copied_all.set(false);
        });
    };

    let handle_copy_individual = move |cmd: FfmpegCommandEntry| {
        let mut copied_id = copied_individual_id;
        copy_to_clipboard(cmd.command);
        copied_id.set(Some(cmd.id));
        spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
            copied_id.set(None);
        });
    };

    let handle_clear = move |_| {
        clear_all_commands();
        commands.set(Vec::new());
    };

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/85 p-4 select-none",
            tabindex: "0",
            onkeydown: move |evt: KeyboardEvent| {
                if evt.key() == Key::Escape {
                    on_close.call(());
                }
            },
            onclick: move |_| on_close.call(()),

            div {
                class: "bg-[#18191d] border border-zinc-700/80 rounded-xl w-full max-w-6xl shadow-2xl overflow-hidden flex flex-col h-[80vh] max-h-[88vh]",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-6 py-4 border-b border-zinc-800 flex items-center justify-between shrink-0",
                    div {
                        h2 { class: "text-xl font-bold text-zinc-100 tracking-tight",
                            "FFmpeg Command History"
                        }
                        p { class: "text-xs text-zinc-400 mt-0.5",
                            "Commands recorded during this editing session."
                        }
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| on_close.call(()),
                        class: "p-2 text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-lg transition-colors cursor-pointer",
                        title: "Close (Esc)",
                        svg {
                            class: "w-5 h-5",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "px-6 py-3 border-b border-zinc-800 bg-[#15161a] flex flex-wrap gap-3 justify-between items-center shrink-0",
                    div { class: "flex items-center gap-3",
                        span { class: "text-sm font-semibold text-zinc-300 tabular-nums",
                            "{active_commands.len()} "
                            if active_commands.len() == 1 { "command" } else { "commands" }
                        }
                        if !active_commands.is_empty() {
                            button {
                                r#type: "button",
                                onclick: handle_copy_latest,
                                class: "px-3 py-1.5 text-xs font-semibold text-zinc-300 hover:text-white hover:bg-zinc-800 rounded-md flex items-center gap-1.5 transition-colors cursor-pointer",
                                if *copied_latest.read() {
                                    svg {
                                        class: "w-3.5 h-3.5 text-teal-300",
                                        view_box: "0 0 24 24",
                                        fill: "none",
                                        stroke: "currentColor",
                                        stroke_width: "2",
                                        stroke_linecap: "round",
                                        stroke_linejoin: "round",
                                        polyline { points: "20 6 9 17 4 12" }
                                    }
                                    span { "Copied Latest" }
                                } else {
                                    svg {
                                        class: "w-3.5 h-3.5",
                                        view_box: "0 0 24 24",
                                        fill: "none",
                                        stroke: "currentColor",
                                        stroke_width: "2",
                                        stroke_linecap: "round",
                                        stroke_linejoin: "round",
                                        rect { x: "9", y: "9", width: "13", height: "13", rx: "2", ry: "2" }
                                        path { d: "M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" }
                                    }
                                    span { "Copy Latest" }
                                }
                            }
                            button {
                                r#type: "button",
                                onclick: handle_copy_all,
                                class: "px-3 py-1.5 text-xs font-semibold text-zinc-300 hover:text-white hover:bg-zinc-800 rounded-md flex items-center gap-1.5 transition-colors cursor-pointer",
                                if *copied_all.read() {
                                    svg {
                                        class: "w-3.5 h-3.5 text-teal-300",
                                        view_box: "0 0 24 24",
                                        fill: "none",
                                        stroke: "currentColor",
                                        stroke_width: "2",
                                        stroke_linecap: "round",
                                        stroke_linejoin: "round",
                                        polyline { points: "20 6 9 17 4 12" }
                                    }
                                    span { "Copied All" }
                                } else {
                                    svg {
                                        class: "w-3.5 h-3.5",
                                        view_box: "0 0 24 24",
                                        fill: "none",
                                        stroke: "currentColor",
                                        stroke_width: "2",
                                        stroke_linecap: "round",
                                        stroke_linejoin: "round",
                                        rect { x: "9", y: "9", width: "13", height: "13", rx: "2", ry: "2" }
                                        path { d: "M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" }
                                    }
                                    span { "Copy All" }
                                }
                            }
                            button {
                                r#type: "button",
                                onclick: handle_clear,
                                class: "px-3 py-1.5 text-xs font-semibold text-zinc-400 hover:text-rose-300 hover:bg-rose-500/10 rounded-md flex items-center gap-1.5 transition-colors cursor-pointer",
                                svg {
                                    class: "w-3.5 h-3.5 text-rose-400",
                                    view_box: "0 0 24 24",
                                    fill: "none",
                                    stroke: "currentColor",
                                    stroke_width: "2",
                                    stroke_linecap: "round",
                                    stroke_linejoin: "round",
                                    path { d: "M3 6h18" }
                                    path { d: "M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6" }
                                    path { d: "M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2" }
                                    line { x1: "10", y1: "11", x2: "10", y2: "17" }
                                    line { x1: "14", y1: "11", x2: "14", y2: "17" }
                                }
                                span { "Clear" }
                            }
                        }
                        if is_running {
                            span { class: "flex items-center gap-1.5 text-xs font-semibold text-amber-400",
                                svg { class: "w-3.5 h-3.5 animate-spin", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                    path { d: "M21 12a9 9 0 1 1-6.219-8.56" }
                                }
                                "Running…"
                            }
                            button {
                                r#type: "button",
                                onclick: move |_| {
                                    if let Some(stop) = running.read().as_ref() {
                                        stop.store(true, Ordering::Relaxed);
                                    }
                                },
                                class: "px-3 py-1.5 text-xs font-semibold text-rose-300 hover:bg-rose-500/10 rounded-md transition-colors cursor-pointer",
                                "Stop"
                            }
                        } else if let Some(notice) = run_notice.read().clone() {
                            span { class: if notice.ok { "text-xs font-semibold text-teal-400 truncate" } else { "text-xs font-semibold text-rose-400 truncate" },
                                style: "max-width: 20rem;",
                                title: "{notice.message}",
                                "{notice.message}"
                            }
                            if let Some(out) = notice.output.clone() {
                                button {
                                    r#type: "button",
                                    onclick: move |_| crate::state::show_item_in_folder(&out),
                                    class: "px-3 py-1.5 text-xs font-semibold text-zinc-300 hover:text-white hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                                    "Show in folder"
                                }
                            }
                            button {
                                r#type: "button",
                                onclick: move |_| run_notice.set(None),
                                title: "Dismiss",
                                class: "p-1 text-zinc-500 hover:text-zinc-200 rounded-md cursor-pointer",
                                svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                    line { x1: "18", y1: "6", x2: "6", y2: "18" }
                                    line { x1: "6", y1: "6", x2: "18", y2: "18" }
                                }
                            }
                        }
                    }

                    div { class: "relative",
                        svg {
                            class: "w-4 h-4 text-zinc-400 absolute left-3 top-1/2 -translate-y-1/2 pointer-events-none",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                            circle { cx: "11", cy: "11", r: "8" }
                            line { x1: "21", y1: "21", x2: "16.65", y2: "16.65" }
                        }
                        input {
                            value: "{search_query}",
                            oninput: move |e| search_query.set(e.value()),
                            placeholder: "Filter commands...",
                            class: "w-64 bg-[#101115] border border-zinc-700/80 rounded-lg pl-9 pr-8 py-2 text-sm text-zinc-100 placeholder-zinc-500 focus:outline-none focus:border-teal-500 transition-colors",
                        }
                        if !search_query.read().is_empty() {
                            button {
                                r#type: "button",
                                onclick: move |_| search_query.set(String::new()),
                                class: "absolute right-2.5 top-1/2 -translate-y-1/2 text-zinc-400 hover:text-zinc-200 cursor-pointer p-0.5",
                                svg {
                                    class: "w-3.5 h-3.5",
                                    view_box: "0 0 24 24",
                                    fill: "none",
                                    stroke: "currentColor",
                                    stroke_width: "2",
                                    stroke_linecap: "round",
                                    stroke_linejoin: "round",
                                    line { x1: "18", y1: "6", x2: "6", y2: "18" }
                                    line { x1: "6", y1: "6", x2: "18", y2: "18" }
                                }
                            }
                        }
                    }
                }

                div { class: "flex-1 overflow-y-auto bg-[#101115]",
                    if filtered.is_empty() {
                        div { class: "h-full flex flex-col justify-center items-center text-center px-8 py-12",
                            div { class: "w-12 h-12 rounded-lg bg-zinc-900 border border-zinc-800 flex justify-center items-center mb-3",
                                svg {
                                    class: "w-6 h-6 text-zinc-500",
                                    view_box: "0 0 24 24",
                                    fill: "none",
                                    stroke: "currentColor",
                                    stroke_width: "2",
                                    stroke_linecap: "round",
                                    stroke_linejoin: "round",
                                    polyline { points: "4 17 10 11 4 5" }
                                    line { x1: "12", y1: "19", x2: "20", y2: "19" }
                                }
                            }
                            p { class: "text-sm font-semibold text-zinc-300",
                                if !search_query.read().is_empty() {
                                    "No matching commands found."
                                } else {
                                    "No commands recorded."
                                }
                            }
                        }
                    } else {
                        div { class: "min-w-[700px]",
                            div { class: "sticky top-0 z-10 grid grid-cols-[minmax(0,1fr)_120px_130px_90px] gap-4 px-6 py-2.5 bg-[#18191d] border-b border-zinc-800 text-xs uppercase tracking-wider font-semibold text-zinc-400 select-none",
                                span { "Tool & Command" }
                                span { "Status" }
                                span { "Started" }
                                span { class: "text-right", "Action" }
                            }

                            for item in items.into_iter() {
                                {
                                    match item {
                                        HistoryItem::Single(item) => {
                                            let run_entry = item.clone();
                                            rsx! {
                                                CommandRow {
                                                    key: "{item.id}",
                                                    is_copied: *copied_individual_id.read() == Some(item.id.clone()),
                                                    on_copy: move |c| handle_copy_individual(c),
                                                    edit: edits.read().get(&item.id).cloned(),
                                                    on_edit: on_edit,
                                                    can_run: true,
                                                    run_disabled: is_running,
                                                    on_run: move |_| {
                                                        let edit = edits.read().get(&run_entry.id).cloned();
                                                        match command_runner::step_from_entry(&run_entry, edit.as_deref()) {
                                                            Ok(step) => start_run(format!("Run: {}", step.title), vec![step], pending_run, running, run_notice),
                                                            Err(e) => run_notice.set(Some(RunNotice { ok: false, message: e, output: None })),
                                                        }
                                                    },
                                                    cmd: item.clone(),
                                                }
                                            }
                                        }
                                        HistoryItem::Group { id, label, steps } => {
                                            let n = steps.len();
                                            let is_open = expanded.read().contains(&id);
                                            let failed_at = steps.iter().position(|s| s.status == "failed");
                                            let (dot, status_text) = if steps.iter().any(|s| s.status == "running") {
                                                ("w-2 h-2 rounded-full bg-amber-400 animate-pulse", "Running".to_string())
                                            } else if let Some(i) = failed_at {
                                                ("w-2 h-2 rounded-full bg-rose-400", format!("Failed at step {}", i + 1))
                                            } else {
                                                ("w-2 h-2 rounded-full bg-teal-400", "Completed".to_string())
                                            };
                                            let started = steps.first().map(|s| s.formatted_time.clone()).unwrap_or_default();
                                            let total_secs = steps.iter().filter_map(|s| s.duration_ms).sum::<u64>() as f64 / 1000.0;
                                            let edited_count = steps
                                                .iter()
                                                .filter(|s| edits.read().get(&s.id).map(|t| *t != s.command).unwrap_or(false))
                                                .count();
                                            let toggle_id = id.clone();
                                            let copy_id = id.clone();
                                            let copy_steps = steps.clone();
                                            let run_src = steps.clone();
                                            let run_label = label.clone();
                                            let group_copied = *copied_individual_id.read() == Some(id.clone());
                                            rsx! {
                                                div { key: "{id}", class: "border-b border-zinc-800/70",
                                                    div {
                                                        class: "grid grid-cols-[minmax(0,1fr)_120px_130px_90px] gap-4 px-6 py-3 items-center hover:bg-zinc-900/50 transition-colors cursor-pointer",
                                                        title: if is_open { "Hide the steps" } else { "Show the steps" },
                                                        onclick: move |_| {
                                                            let mut set = expanded.read().clone();
                                                            if !set.remove(&toggle_id) {
                                                                set.insert(toggle_id.clone());
                                                            }
                                                            expanded.set(set);
                                                        },
                                                        div { class: "min-w-0 flex items-center gap-2",
                                                            svg {
                                                                class: "w-4 h-4 text-zinc-400 shrink-0 transition-transform",
                                                                style: if is_open { "transform: rotate(90deg);" } else { "" },
                                                                view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                                                polyline { points: "9 18 15 12 9 6" }
                                                            }
                                                            span { class: "text-sm font-semibold text-zinc-100 truncate", title: "{label}", "{label}" }
                                                            span { class: "text-[11px] text-zinc-500 shrink-0", "{n} steps" }
                                                            if edited_count > 0 {
                                                                span { class: "text-[11px] text-amber-400 shrink-0", "Edited" }
                                                            }
                                                        }
                                                        div { class: "flex items-center gap-2",
                                                            span { class: "{dot}" }
                                                            span { class: "text-xs font-semibold text-zinc-200", "{status_text}" }
                                                        }
                                                        div { class: "text-xs text-zinc-400 font-mono space-y-0.5",
                                                            div { "{started}" }
                                                            div { "{total_secs:.2}s" }
                                                        }
                                                        div { class: "flex justify-end gap-1",
                                                            onclick: move |e| e.stop_propagation(),
                                                            // Copy all steps, in order (with your edits)
                                                            button {
                                                                r#type: "button",
                                                                title: if group_copied { "Copied" } else { "Copy all steps" },
                                                                onclick: move |_| {
                                                                    let map = edits.read().clone();
                                                                    let text = copy_steps
                                                                        .iter()
                                                                        .map(|s| map.get(&s.id).cloned().unwrap_or_else(|| s.command.clone()))
                                                                        .collect::<Vec<_>>()
                                                                        .join("\n");
                                                                    copy_to_clipboard(text);
                                                                    let mut copied_id = copied_individual_id;
                                                                    copied_id.set(Some(copy_id.clone()));
                                                                    spawn(async move {
                                                                        tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
                                                                        copied_id.set(None);
                                                                    });
                                                                },
                                                                class: "p-1.5 text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                                                                if group_copied {
                                                                    svg { class: "w-4 h-4 text-teal-300", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                                                        polyline { points: "20 6 9 17 4 12" }
                                                                    }
                                                                } else {
                                                                    svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                                                        rect { x: "9", y: "9", width: "13", height: "13", rx: "2", ry: "2" }
                                                                        path { d: "M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" }
                                                                    }
                                                                }
                                                            }
                                                            // Run all steps (with your edits)
                                                            button {
                                                                r#type: "button",
                                                                disabled: is_running,
                                                                title: "Run all steps",
                                                                onclick: move |_| {
                                                                    let map = edits.read().clone();
                                                                    let built: Result<Vec<RunStep>, String> = run_src
                                                                        .iter()
                                                                        .map(|s| command_runner::step_from_entry(s, map.get(&s.id).map(|t| t.as_str())))
                                                                        .collect();
                                                                    match built {
                                                                        Ok(steps) => start_run(format!("Run: {}", run_label), steps, pending_run, running, run_notice),
                                                                        Err(e) => run_notice.set(Some(RunNotice { ok: false, message: e, output: None })),
                                                                    }
                                                                },
                                                                class: if is_running { "p-1.5 text-zinc-600 rounded-md cursor-not-allowed" } else { "p-1.5 text-teal-400 hover:text-teal-300 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer" },
                                                                svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "currentColor", stroke: "none",
                                                                    polygon { points: "7 4 20 12 7 20 7 4" }
                                                                }
                                                            }
                                                        }
                                                    }
                                                    if is_open {
                                                        for step in steps.into_iter() {
                                                            CommandRow {
                                                                key: "{step.id}",
                                                                is_copied: *copied_individual_id.read() == Some(step.id.clone()),
                                                                on_copy: move |c| handle_copy_individual(c),
                                                                edit: edits.read().get(&step.id).cloned(),
                                                                on_edit: on_edit,
                                                                indent: true,
                                                                cmd: step.clone(),
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "px-6 py-3.5 border-t border-zinc-800 bg-[#141519] flex items-center gap-2 text-xs text-zinc-400 shrink-0 font-medium",
                    svg {
                        class: "w-4 h-4 text-zinc-400 shrink-0",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "2",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        path { d: "M3 6h18" }
                        path { d: "M7 12h10" }
                        path { d: "M10 18h4" }
                    }
                    span { "Commands are session-only. Double-click one to edit it, then copy or run it. An export's steps run together with Run all steps." }
                }
            }

            // Before a run: missing files, or an output file that would be replaced
            if let Some((label, steps, check)) = pending_run.read().clone() {
                div {
                    class: "fixed inset-0 z-[100] flex items-center justify-center bg-black/70 p-4",
                    onclick: move |e| {
                        e.stop_propagation();
                        pending_run.set(None);
                    },
                    div {
                        class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden",
                        style: "max-width: 520px;",
                        onclick: move |e| e.stop_propagation(),
                        if !check.missing.is_empty() {
                            div { class: "px-6 py-5",
                                h2 { class: "text-sm font-semibold text-zinc-100", "Can't run this" }
                                p { class: "text-[12px] leading-relaxed text-zinc-400 mt-1.5", "These files don't exist anymore:" }
                                div { class: "mt-2 max-h-48 overflow-y-auto space-y-1",
                                    for f in check.missing.iter() {
                                        p { class: "text-[11px] font-mono text-zinc-300 truncate", title: "{f}", "{f}" }
                                    }
                                }
                                p { class: "text-[12px] leading-relaxed text-zinc-400 mt-3",
                                    "A step of an export uses temporary files that are deleted when the export ends. Run all steps on the export instead, so they are made again."
                                }
                            }
                            footer { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex justify-end",
                                button {
                                    r#type: "button",
                                    onclick: move |_| pending_run.set(None),
                                    class: "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-[#e2ff22] hover:bg-[#a7cb12] text-black cursor-pointer",
                                    "OK"
                                }
                            }
                        } else {
                            div { class: "px-6 py-5",
                                h2 { class: "text-sm font-semibold text-zinc-100", "Replace the existing file?" }
                                p { class: "text-[12px] leading-relaxed text-zinc-400 mt-1.5", "This file already exists and will be replaced:" }
                                p { class: "text-[11px] font-mono text-zinc-300 mt-2 break-all", "{check.overwrite.clone().unwrap_or_default()}" }
                            }
                            footer { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex justify-end gap-2",
                                button {
                                    r#type: "button",
                                    onclick: move |_| pending_run.set(None),
                                    class: "px-4 py-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                                    "Cancel"
                                }
                                button {
                                    r#type: "button",
                                    onclick: move |_| {
                                        pending_run.set(None);
                                        launch_run(label.clone(), steps.clone(), running, run_notice);
                                    },
                                    class: "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-[#e2ff22] hover:bg-[#a7cb12] text-black cursor-pointer",
                                    "Replace and run"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
