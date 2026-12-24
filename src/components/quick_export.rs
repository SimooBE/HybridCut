use crate::components::export_panel::{reencode_reasons_for, webm_conflict_for};
use crate::state::{ExportSettings, Preset, VideoMetadata};
use dioxus::prelude::*;
use std::path::Path;

/// Copies a preset's format and encoding choices onto the current export settings.
/// Everything tied to the loaded video (tracks, output folder, file name, clips mode, crop,
/// rotation, color, thumbnail) stays as it is.
pub fn apply_preset_encoding(current: &ExportSettings, preset: &ExportSettings) -> ExportSettings {
    let mut s = current.clone();
    s.mode = preset.mode.clone();
    s.output_container = preset.output_container.clone();
    s.video_encoder = preset.video_encoder.clone();
    s.audio_action = preset.audio_action.clone();
    s.audio_bitrate = preset.audio_bitrate.clone();
    s.audio_sample_rate = preset.audio_sample_rate.clone();
    s.audio_channels = preset.audio_channels.clone();
    s.crf = preset.crf;
    s.target_size_enabled = preset.target_size_enabled;
    s.target_size_mb = preset.target_size_mb;
    s.smart_quality = preset.smart_quality.clone();
    s.preset = preset.preset.clone();
    s.normalize_audio = preset.normalize_audio;
    s.target_lufs = preset.target_lufs;
    s.audio_fade_ms = preset.audio_fade_ms;
    s
}

fn mode_label(mode: &str) -> &'static str {
    match mode {
        "fast" => "Lossless",
        "smart" => "Smart",
        _ => "Full re-encode",
    }
}

fn container_label(container: &str) -> String {
    if container.is_empty() || container == "original" {
        "same format as source".to_string()
    } else {
        container.to_uppercase()
    }
}

/// Same folder rule as the export job itself.
fn output_folder(meta: &VideoMetadata, settings: &ExportSettings, default_export_dir: &str) -> String {
    let source_dir = || {
        Path::new(&meta.file_path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| ".".to_string())
    };
    if settings.save_in_source_dir {
        source_dir()
    } else if !settings.output_dir.is_empty() {
        settings.output_dir.clone()
    } else if !default_export_dir.is_empty() {
        default_export_dir.to_string()
    } else {
        source_dir()
    }
}

/// Header button: pick an export preset and export right away, without the Export window.
/// `settings` must already carry the current rotation and flip.
#[component]
pub fn QuickExport(
    metadata: Option<VideoMetadata>,
    settings: ExportSettings,
    crop_mode: String,
    default_export_dir: String,
    on_export: EventHandler<ExportSettings>,
) -> Element {
    let mut is_open = use_signal(|| false);
    let mut presets = use_signal(Vec::<Preset>::new);
    let mut selected_id = use_signal(|| None::<String>);

    let has_file = metadata.is_some();

    let open = move |_| {
        if *is_open.read() {
            is_open.set(false);
            return;
        }
        // Reload so presets saved in the Export window show up here.
        let list = crate::state::load_presets();
        let pick = list
            .iter()
            .find(|p| p.is_default)
            .or_else(|| list.first())
            .map(|p| p.id.clone());
        let keep = selected_id.read().clone().filter(|id| list.iter().any(|p| &p.id == id));
        selected_id.set(keep.or(pick));
        presets.set(list);
        is_open.set(true);
    };

    // What would be exported with the selected preset.
    let meta = metadata.clone().unwrap_or_default();
    let chosen: Option<Preset> = {
        let sel = selected_id.read().clone();
        presets.read().iter().find(|p| Some(&p.id) == sel.as_ref()).cloned()
    };
    let mut final_settings: Option<ExportSettings> = None;
    let mut forced_note: Option<String> = None;
    let mut webm_conflict = false;
    if let Some(ref p) = chosen {
        let mut s = apply_preset_encoding(&settings, &p.settings);
        let reasons = reencode_reasons_for(&meta, &s, &crop_mode);
        if !reasons.is_empty() && s.mode != "accurate" {
            // Same rule as the Export window: these need a full re-encode.
            s.mode = "accurate".to_string();
            if s.audio_action == "copy" {
                s.audio_action = "aac".to_string();
            }
            let verb = if reasons.len() == 1 { "requires" } else { "require" };
            forced_note = Some(format!("{} {} Full re-encode, so this export will re-encode.", reasons.join(", "), verb));
        }
        webm_conflict = webm_conflict_for(&meta, &s);
        final_settings = Some(s);
    }
    let folder = output_folder(&meta, &settings, &default_export_dir);
    let can_export = has_file && final_settings.is_some() && !webm_conflict;

    rsx! {
        div { class: "relative mx-2",
            button {
                r#type: "button",
                disabled: !has_file,
                class: if *is_open.read() {
                    "h-9 px-3 flex items-center rounded-md border border-zinc-600 bg-zinc-800 text-sm font-medium text-zinc-100 transition cursor-pointer"
                } else {
                    "h-9 px-3 flex items-center rounded-md border border-zinc-700 text-sm font-medium text-zinc-200 hover:bg-zinc-800 transition cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
                },
                title: if has_file { "Export with a preset" } else { "Open a video first" },
                onclick: open,
                "Quick Export"
            }

            if *is_open.read() && has_file {
                // Click outside closes
                div {
                    class: "fixed inset-0 z-40 bg-transparent",
                    onclick: move |_| is_open.set(false),
                }
                div { class: "absolute top-full right-0 mt-2 w-80 bg-zinc-900 border border-zinc-700 rounded-xl shadow-2xl text-zinc-200 z-50",
                    div { class: "p-1.5 max-h-64 overflow-y-auto",
                        if presets.read().is_empty() {
                            p { class: "px-3 py-2 text-xs text-zinc-400", "No presets saved." }
                        }
                        for item in presets.read().iter() {
                            {
                                let p = item.clone();
                                let id = p.id.clone();
                                let is_sel = Some(&p.id) == selected_id.read().as_ref();
                                let detail = format!(
                                    "{} · {}",
                                    mode_label(&p.settings.mode),
                                    container_label(&p.settings.output_container)
                                );
                                rsx! {
                                    button {
                                        key: "{p.id}",
                                        r#type: "button",
                                        class: if is_sel {
                                            "w-full text-left px-3 py-2 rounded-lg bg-zinc-800 cursor-pointer"
                                        } else {
                                            "w-full text-left px-3 py-2 rounded-lg hover:bg-zinc-800/60 cursor-pointer"
                                        },
                                        onclick: move |_| selected_id.set(Some(id.clone())),
                                        div { class: if is_sel { "text-sm text-zinc-100" } else { "text-sm text-zinc-300" }, "{p.name}" }
                                        div { class: "text-xs text-zinc-500 mt-0.5", "{detail}" }
                                    }
                                }
                            }
                        }
                    }
                    div { class: "h-px bg-zinc-800" }
                    div { class: "px-4 py-3 space-y-2 text-xs text-zinc-400",
                        div { class: "truncate", title: "{folder}", "Saves to {folder}" }
                        if let Some(note) = forced_note.clone() {
                            div { "{note}" }
                        }
                        if webm_conflict {
                            div { class: "text-amber-400",
                                "WebM supports only VP8/VP9/AV1 video and Opus/Vorbis audio. Pick another preset or use the Export window."
                            }
                        }
                    }
                    div { class: "px-4 pb-4",
                        button {
                            r#type: "button",
                            disabled: !can_export,
                            class: "w-full py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black font-semibold rounded-md text-sm transition cursor-pointer disabled:bg-zinc-800 disabled:text-zinc-600 disabled:cursor-not-allowed",
                            onclick: {
                                let s = final_settings.clone();
                                move |_| {
                                    if let Some(ref s) = s {
                                        if !can_export {
                                            return;
                                        }
                                        is_open.set(false);
                                        on_export.call(s.clone());
                                    }
                                }
                            },
                            "Export"
                        }
                    }
                }
            }
        }
    }
}
