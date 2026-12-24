use super::icons::*;
use super::types::*;
use dioxus::document::eval;
use dioxus::prelude::*;
use std::collections::HashMap;

const CATEGORIES: [&str; 6] = ["All", "Playback", "Editing", "File", "Tools", "View"];

#[component]
pub fn ShortcutsTab(
    shortcuts: Signal<HashMap<String, String>>,
    preset: Signal<String>,
    on_change_shortcuts: EventHandler<(HashMap<String, String>, Option<String>)>,
) -> Element {
    let mut search_query = use_signal(String::new);
    let mut selected_category = use_signal(|| "All".to_string());
    let mut recording_action_id = use_signal(|| None::<String>);
    let mut status_message = use_signal(|| None::<(String, bool)>); // (text, is_success)

    let conflicts = detect_shortcut_conflicts(&shortcuts.read());

    // Watch for recording action changes to spawn keyboard listener
    use_effect(move || {
        let rec_id = recording_action_id.read().clone();
        if let Some(action_id) = rec_id {
            let cb = on_change_shortcuts;
            let current_shortcuts = shortcuts.read().clone();
            let mut rec_sig = recording_action_id;
            let mut stat_sig = status_message;

            spawn(async move {
                let mut eval_channel = eval(r#"
                    window.__stopKeyRecord = false;
                    window.__keyRecordHandler = function(e) {
                        if (window.__stopKeyRecord) return;
                        if (!document.getElementById('hc-key-recording')) {
                            // Settings was closed while waiting for a key.
                            window.__stopKeyRecord = true;
                            window.removeEventListener('keydown', window.__keyRecordHandler, true);
                            return;
                        }
                        var combo = window.__hcComboFromEvent(e);
                        if (!combo) return;
                        e.preventDefault();
                        e.stopPropagation();

                        if (e.key === 'Escape') {
                            dioxus.send({ "type": "cancel" });
                            return;
                        }

                        dioxus.send({ "type": "combo", "combo": combo });
                    };
                    window.addEventListener('keydown', window.__keyRecordHandler, true);
                "#);

                if let Ok(msg) = eval_channel.recv::<serde_json::Value>().await {
                    let msg_type = msg.get("type").and_then(|t| t.as_str()).unwrap_or("");
                    if msg_type == "combo" {
                        if let Some(combo) = msg.get("combo").and_then(|c| c.as_str()) {
                            let mut updated = current_shortcuts;
                            updated.insert(action_id.clone(), combo.to_string());
                            cb.call((updated, Some("custom".to_string())));
                            stat_sig.set(Some((format!("Bound to {}", combo), true)));
                        }
                    }
                    let _ = eval(r#"
                        window.__stopKeyRecord = true;
                        if (window.__keyRecordHandler) {
                            window.removeEventListener('keydown', window.__keyRecordHandler, true);
                        }
                    "#).await;
                    rec_sig.set(None);
                }
            });
        }
    });

    let on_reset_all = move |_| {
        let default_map = get_preset_shortcuts("hybridcut");
        on_change_shortcuts.call((default_map, Some("hybridcut".to_string())));
        status_message.set(Some(("All shortcuts reset to defaults".to_string(), true)));
    };

    let on_export = move |_| {
        let sc_map = shortcuts.read().clone();
        let cur_preset = preset.read().clone();
        let mut active_map = HashMap::new();
        for a in DEFAULT_SHORTCUT_ACTIONS.iter() {
            active_map.insert(a.id.to_string(), get_active_shortcut(a.id, &sc_map));
        }
        let export_data = serde_json::json!({
            "app": "HybridCut",
            "version": 1,
            "preset": cur_preset,
            "shortcuts": active_map,
        });

        let mut stat_sig = status_message;
        let file_name = format!("hybridcut-shortcuts-{}.json", cur_preset);
        spawn(async move {
            if let Some(file) = rfd::AsyncFileDialog::new()
                .set_title("Export Shortcuts Configuration")
                .set_file_name(&file_name)
                .add_filter("JSON (*.json)", &["json"])
                .save_file()
                .await
            {
                let json_str = serde_json::to_string_pretty(&export_data).unwrap_or_default();
                let _ = std::fs::write(file.path(), json_str);
                stat_sig.set(Some(("Exported shortcuts to JSON".to_string(), true)));
            }
        });
    };

    let on_import = move |_| {
        let cb = on_change_shortcuts;
        let mut stat_sig = status_message;
        spawn(async move {
            if let Some(file) = rfd::AsyncFileDialog::new()
                .set_title("Import Shortcuts Configuration")
                .add_filter("JSON (*.json)", &["json"])
                .pick_file()
                .await
            {
                if let Ok(content) = std::fs::read_to_string(file.path()) {
                    if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&content) {
                        let shortcuts_obj = parsed.get("shortcuts").unwrap_or(&parsed);
                        if let Some(obj) = shortcuts_obj.as_object() {
                            let mut valid_map = HashMap::new();
                            let valid_ids: std::collections::HashSet<&str> =
                                DEFAULT_SHORTCUT_ACTIONS.iter().map(|a| a.id).collect();

                            for (k, v) in obj {
                                if valid_ids.contains(k.as_str()) {
                                    if let Some(combo_str) = v.as_str() {
                                        valid_map.insert(k.clone(), normalize_combo(combo_str));
                                    }
                                }
                            }

                            if !valid_map.is_empty() {
                                let count = valid_map.len();
                                cb.call((valid_map, Some("custom".to_string())));
                                stat_sig.set(Some((format!("Successfully imported {} shortcuts!", count), true)));
                                return;
                            }
                        }
                    }
                }
                stat_sig.set(Some(("Invalid shortcut configuration JSON file.".to_string(), false)));
            }
        });
    };

    let query = search_query.read().to_lowercase();
    let cat_filter = selected_category.read().clone();
    let sc_read = shortcuts.read();

    let filtered_actions: Vec<&ShortcutAction> = DEFAULT_SHORTCUT_ACTIONS
        .iter()
        .filter(|action| {
            if cat_filter != "All" && action.category != cat_filter {
                return false;
            }
            if !query.is_empty() {
                let active = get_active_shortcut(action.id, &sc_read).to_lowercase();
                let name = action.name.to_lowercase();
                let desc = action.description.to_lowercase();
                let cat = action.category.to_lowercase();

                if !name.contains(&query) && !desc.contains(&query) && !active.contains(&query) && !cat.contains(&query) {
                    return false;
                }
            }
            true
        })
        .collect();

    let rec_id = recording_action_id.read().clone();
    let rec_action_name = rec_id
        .as_ref()
        .and_then(|id| DEFAULT_SHORTCUT_ACTIONS.iter().find(|a| a.id == id).map(|a| a.name))
        .unwrap_or("");

    let conflict_list: Vec<(String, String)> = conflicts
        .iter()
        .map(|(combo, action_ids)| {
            let names = action_ids
                .iter()
                .map(|id| DEFAULT_SHORTCUT_ACTIONS.iter().find(|a| a.id == id).map(|a| a.name).unwrap_or(id))
                .collect::<Vec<&str>>()
                .join(" and ");
            (format_shortcut_display(combo), names)
        })
        .collect();

    let cur_preset = preset.read().clone();

    rsx! {
        div { class: "flex flex-col h-full space-y-4",
            div { class: "flex flex-wrap items-center justify-between gap-3",
                div { class: "flex items-center gap-2",
                    span { class: "text-[11px] text-zinc-400", "Shortcut set" }
                    select {
                        value: "{cur_preset}",
                        onchange: move |e| {
                            let p_id = e.value();
                            if p_id != "custom" {
                                let new_map = get_preset_shortcuts(&p_id);
                                let preset_name = SHORTCUT_PRESETS
                                    .iter()
                                    .find(|p| p.id == p_id)
                                    .map(|p| p.name)
                                    .unwrap_or(&p_id)
                                    .to_string();
                                on_change_shortcuts.call((new_map, Some(p_id)));
                                status_message.set(Some((format!("Switched to {}", preset_name), true)));
                            }
                        },
                        class: "bg-zinc-900 border border-zinc-700 text-zinc-100 rounded-md px-2.5 py-1.5 text-xs focus:outline-none focus:border-teal-500 font-medium cursor-pointer",
                        for p in SHORTCUT_PRESETS.iter() {
                            option { key: "{p.id}", value: "{p.id}", "{p.name}" }
                        }
                        if cur_preset == "custom" {
                            option { value: "custom", "Custom (User-Defined)" }
                        }
                    }
                }

                div { class: "flex items-center gap-1.5 ml-auto",
                    button {
                        r#type: "button",
                        onclick: on_reset_all,
                        title: "Reset all shortcuts to defaults",
                        class: "flex items-center gap-1.5 px-2.5 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 hover:text-white rounded-md text-xs transition cursor-pointer",
                        RotateCcwIcon { class: "w-3.5 h-3.5" }
                        span { "Reset All" }
                    }
                    button {
                        r#type: "button",
                        onclick: on_export,
                        title: "Export shortcuts configuration to JSON",
                        class: "flex items-center gap-1.5 px-2.5 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 hover:text-white rounded-md text-xs transition cursor-pointer",
                        DownloadIcon { class: "w-3.5 h-3.5" }
                        span { "Export" }
                    }
                    button {
                        r#type: "button",
                        onclick: on_import,
                        title: "Import shortcuts from JSON",
                        class: "flex items-center gap-1.5 px-2.5 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 hover:text-white rounded-md text-xs transition cursor-pointer",
                        UploadIcon { class: "w-3.5 h-3.5" }
                        span { "Import" }
                    }
                }
            }

            if let Some((msg, is_success)) = status_message.read().clone() {
                div {
                    class: if is_success {
                        "flex items-center justify-between px-3.5 py-2.5 rounded-lg text-xs border bg-teal-500/15 border-teal-500/40 text-teal-300 animate-fadeIn transition"
                    } else {
                        "flex items-center justify-between px-3.5 py-2.5 rounded-lg text-xs border bg-rose-500/15 border-rose-500/40 text-rose-300 animate-fadeIn transition"
                    },
                    div { class: "flex items-center gap-2",
                        if is_success {
                            CheckIcon { class: "w-4 h-4 text-teal-400" }
                        } else {
                            AlertTriangleIcon { class: "w-4 h-4 text-rose-400" }
                        }
                        span { "{msg}" }
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| status_message.set(None),
                        class: "text-zinc-400 hover:text-white p-0.5 cursor-pointer",
                        XIcon { class: "w-3.5 h-3.5" }
                    }
                }
            }

            if !conflict_list.is_empty() {
                div { class: "bg-amber-500/10 border border-amber-500/30 p-3.5 rounded-lg flex items-start gap-2.5 text-amber-200 text-xs",
                    AlertTriangleIcon { class: "w-4 h-4 text-amber-400 shrink-0 mt-0.5" }
                    div { class: "flex-1 space-y-1",
                        span { class: "font-semibold text-amber-300 block",
                            "{conflict_list.len()} Shortcut Conflict(s) Detected"
                        }
                        div { class: "space-y-1 text-[11px] text-amber-200/80",
                            for (display_combo, names) in conflict_list.iter() {
                                div { key: "{display_combo}", class: "flex items-center gap-1.5 flex-wrap",
                                    kbd { class: "px-1.5 py-0.5 bg-amber-950/80 border border-amber-600/40 rounded font-mono text-[10px] text-amber-300",
                                        "{display_combo}"
                                    }
                                    span {
                                        "is shared by: "
                                        strong { class: "text-amber-100", "{names}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if recording_action_id.read().is_some() {
                div { id: "hc-key-recording", class: "px-3.5 py-2.5 border border-teal-500/40 rounded-md flex items-center justify-between",
                    div { class: "flex items-center gap-2 text-zinc-200 text-xs",
                        span {
                            "Press new shortcut key combination for "
                            strong { class: "text-white", "{rec_action_name}" }
                            "..."
                        }
                    }
                    button {
                        r#type: "button",
                        onclick: move |_| {
                            let _ = eval(r#"
                                window.__stopKeyRecord = true;
                                if (window.__keyRecordHandler) {
                                    window.removeEventListener('keydown', window.__keyRecordHandler, true);
                                }
                            "#);
                            recording_action_id.set(None);
                        },
                        class: "px-2 py-0.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 hover:text-white rounded text-[11px] font-medium border border-zinc-700 cursor-pointer",
                        "Cancel (Esc)"
                    }
                }
            }

            div { class: "flex flex-col sm:flex-row gap-2 items-center justify-between",
                div { class: "flex flex-wrap gap-1 w-full sm:w-auto",
                    for cat in CATEGORIES.iter() {
                        {
                            let is_sel = *selected_category.read() == *cat;
                            let cat_str = cat.to_string();
                            rsx! {
                                button {
                                    key: "{cat}",
                                    r#type: "button",
                                    onclick: move |_| selected_category.set(cat_str.clone()),
                                    class: if is_sel {
                                        "px-2.5 py-1 rounded-md text-xs font-medium transition cursor-pointer bg-zinc-800 text-zinc-100 border border-zinc-600"
                                    } else {
                                        "px-2.5 py-1 rounded-md text-xs font-medium transition cursor-pointer text-zinc-400 hover:text-zinc-200 border border-zinc-800 hover:border-zinc-700"
                                    },
                                    "{cat}"
                                }
                            }
                        }
                    }
                }

                div { class: "relative w-full sm:w-56",
                    SearchIcon { class: "w-3.5 h-3.5 text-zinc-500 absolute left-2.5 top-1/2 -translate-y-1/2" }
                    input {
                        r#type: "text",
                        placeholder: "Search shortcuts...",
                        value: "{search_query}",
                        oninput: move |e| search_query.set(e.value()),
                        class: "w-full bg-[#101115] border border-zinc-800 rounded-md pl-8 pr-7 py-1.5 text-xs text-zinc-200 focus:outline-none focus:border-teal-500",
                    }
                    if !search_query.read().is_empty() {
                        button {
                            r#type: "button",
                            onclick: move |_| search_query.set(String::new()),
                            class: "absolute right-2 top-1/2 -translate-y-1/2 text-zinc-500 hover:text-zinc-300 p-0.5 cursor-pointer",
                            XIcon { class: "w-3 h-3" }
                        }
                    }
                }
            }

            div { class: "flex-1 overflow-y-auto max-h-[380px] border border-zinc-800 rounded-md divide-y divide-zinc-800",
                if filtered_actions.is_empty() {
                    div { class: "p-8 text-center text-zinc-500 text-xs",
                        "No keyboard shortcuts matched your search criteria."
                    }
                } else {
                    for action in filtered_actions.iter() {
                        {
                            let active_key = get_active_shortcut(action.id, &shortcuts.read());
                            let is_customized = shortcuts.read().get(action.id).map(|k| k != action.default_key).unwrap_or(false);
                            let is_recording_this = recording_action_id.read().as_deref() == Some(action.id);
                            let normalized_active = normalize_combo(&active_key);
                            let conflict_action_ids = conflicts.get(&normalized_active);
                            let has_conflict = conflict_action_ids.map(|ids| ids.len() > 1).unwrap_or(false);

                            let action_id_clone = action.id.to_string();
                            let action_name_clone = action.name.to_string();
                            let default_key_clone = action.default_key.to_string();
                            let display_active = format_shortcut_display(&active_key);

                            let other_names = if has_conflict {
                                conflict_action_ids
                                    .map(|ids| {
                                        ids.iter()
                                            .filter(|id| *id != action.id)
                                            .map(|id| DEFAULT_SHORTCUT_ACTIONS.iter().find(|a| a.id == id).map(|a| a.name).unwrap_or(id))
                                            .collect::<Vec<&str>>()
                                            .join(", ")
                                    })
                                    .unwrap_or_default()
                            } else {
                                String::new()
                            };

                            let row_class = if is_recording_this {
                                "p-3 flex items-center justify-between gap-3 transition bg-teal-500/10 border-l-2 border-teal-500"
                            } else if has_conflict {
                                "p-3 flex items-center justify-between gap-3 transition bg-amber-500/5 hover:bg-zinc-900/60"
                            } else {
                                "p-3 flex items-center justify-between gap-3 transition hover:bg-zinc-900/60"
                            };

                            let badge_class = if !active_key.is_empty() {
                                if has_conflict {
                                    "min-w-[70px] text-center px-2.5 py-1 rounded-lg border font-mono text-xs transition cursor-pointer bg-amber-950/60 border-amber-600/50 text-amber-200 hover:border-amber-400"
                                } else if is_customized {
                                    "min-w-[70px] text-center px-2.5 py-1 rounded-lg border font-mono text-xs transition cursor-pointer bg-teal-950/60 border-teal-500/50 text-teal-200 hover:border-teal-400"
                                } else {
                                    "min-w-[70px] text-center px-2.5 py-1 rounded-lg border font-mono text-xs transition cursor-pointer bg-zinc-900 border-zinc-700 text-zinc-200 hover:border-zinc-500"
                                }
                            } else {
                                "min-w-[70px] text-center px-2.5 py-1 rounded-lg border font-mono text-xs transition cursor-pointer bg-zinc-950 border-zinc-800 text-zinc-500 italic hover:border-zinc-700"
                            };

                            let id_reset = action.id.to_string();
                            let def_reset = default_key_clone.clone();
                            let name_reset = action_name_clone.clone();

                            let id_clear = action.id.to_string();
                            let name_clear = action_name_clone.clone();

                            rsx! {
                                div {
                                    key: "{action.id}",
                                    class: "{row_class}",

                                    div { class: "flex-1 min-w-0",
                                        div { class: "flex items-center gap-2 flex-wrap",
                                            span { class: "font-semibold text-zinc-200 text-xs truncate", "{action.name}" }
                                            span { class: "px-1.5 py-0.5 rounded text-[10px] font-mono bg-zinc-800/80 text-zinc-400 border border-zinc-700/50",
                                                "{action.category}"
                                            }
                                            if is_customized {
                                                span { class: "w-1.5 h-1.5 rounded-full bg-teal-400", title: "Customized by user" }
                                            }
                                        }
                                        p { class: "text-[11px] text-zinc-500 truncate mt-0.5", "{action.description}" }
                                        if has_conflict {
                                            span { class: "text-[10px] text-amber-400 flex items-center gap-1 mt-1 font-medium",
                                                AlertTriangleIcon { class: "w-3 h-3 shrink-0" }
                                                "Shares key with {other_names}"
                                            }
                                        }
                                    }

                                    div { class: "flex items-center gap-2 shrink-0",
                                        if is_recording_this {
                                            button {
                                                r#type: "button",
                                                onclick: move |_| {
                                                    let _ = eval(r#"
                                                        window.__stopKeyRecord = true;
                                                        if (window.__keyRecordHandler) {
                                                            window.removeEventListener('keydown', window.__keyRecordHandler, true);
                                                        }
                                                    "#);
                                                    recording_action_id.set(None);
                                                },
                                                class: "px-3 py-1 bg-teal-500/20 hover:bg-teal-500/30 text-teal-300 hover:text-teal-200 border border-teal-500/40 rounded-lg text-xs font-semibold animate-pulse shadow-sm cursor-pointer",
                                                "Recording... (Esc)"
                                            }
                                        } else {
                                            button {
                                                r#type: "button",
                                                onclick: move |_| recording_action_id.set(Some(action_id_clone.clone())),
                                                title: "Click to rebind shortcut",
                                                class: "{badge_class}",
                                                if !active_key.is_empty() {
                                                    "{display_active}"
                                                } else {
                                                    "Unassigned"
                                                }
                                            }
                                        }

                                        if is_customized {
                                            button {
                                                r#type: "button",
                                                onclick: move |_| {
                                                    let mut updated = shortcuts.read().clone();
                                                    updated.remove(&id_reset);
                                                    on_change_shortcuts.call((updated, Some("custom".to_string())));
                                                    status_message.set(Some((format!("Reset \"{}\" to default ({})", name_reset, def_reset), true)));
                                                },
                                                title: "Reset to default ({action.default_key})",
                                                class: "p-1 text-zinc-400 hover:text-teal-300 rounded hover:bg-zinc-800 transition cursor-pointer",
                                                RotateCcwIcon { class: "w-3.5 h-3.5" }
                                            }
                                        }

                                        if !active_key.is_empty() {
                                            button {
                                                r#type: "button",
                                                onclick: move |_| {
                                                    let mut updated = shortcuts.read().clone();
                                                    updated.insert(id_clear.clone(), String::new());
                                                    on_change_shortcuts.call((updated, Some("custom".to_string())));
                                                    status_message.set(Some((format!("Unbound \"{}\"", name_clear), true)));
                                                },
                                                title: "Unbind shortcut",
                                                class: "p-1 text-zinc-500 hover:text-rose-400 rounded hover:bg-zinc-800 transition cursor-pointer",
                                                XIcon { class: "w-3.5 h-3.5" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            div { class: "text-[11px] text-zinc-500 flex items-center justify-between px-1",
                span {
                    "💡 Click any key combo badge to rebind it. Press "
                    kbd { class: "px-1 py-0.5 bg-zinc-800 rounded font-mono text-[10px] text-zinc-300", "Esc" }
                    " to cancel."
                }
                span { "{filtered_actions.len()} actions" }
            }
        }
    }
}
