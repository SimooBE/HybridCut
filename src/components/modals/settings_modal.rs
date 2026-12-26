pub mod general_tab;
pub mod icons;
pub mod interface_tab;
pub mod shortcuts_tab;
pub mod types;

use self::general_tab::GeneralTab;
use self::icons::*;
use self::interface_tab::InterfaceTab;
use self::shortcuts_tab::ShortcutsTab;
pub use self::types::*;
use crate::state::AppSettings;
use dioxus::document::eval;
use dioxus::prelude::*;

#[component]
pub fn SettingsModal(
    settings: AppSettings,
    on_save: EventHandler<AppSettings>,
    on_close: EventHandler<()>,
    #[props(default = SettingsTabId::General)] initial_tab: SettingsTabId,
) -> Element {
    let mut active_tab = use_signal(|| initial_tab);
    let mut theme = use_signal(|| settings.theme.clone());
    let mut zoom = use_signal(|| settings.zoom_factor);
    let mut default_export_dir = use_signal(|| settings.default_export_dir.clone());
    let snap_to_framerate_default = use_signal(|| settings.snap_to_framerate_default);
    let mut autosave_enabled = use_signal(|| settings.autosave_enabled);
    let mut taskbar_progress_enabled = use_signal(|| settings.taskbar_progress_enabled);
    let mut notifications_enabled = use_signal(|| settings.notifications_enabled);
    let mut acut_save_location = use_signal(|| settings.hcut_save_location.clone());
    let mut acut_custom_dir = use_signal(|| settings.hcut_custom_dir.clone());
    let mut accent_color = use_signal(|| crate::state::ensure_visible_accent(&settings.accent_color));
    let mut shortcuts = use_signal(|| settings.shortcuts.clone());
    let mut shortcut_preset = use_signal(|| settings.shortcut_preset.clone());
    let mut custom_ffmpeg_path = use_signal(|| settings.custom_ffmpeg_path.clone());
    let mut custom_ffprobe_path = use_signal(|| settings.custom_ffprobe_path.clone());
    let mut snapshot_format = use_signal(|| settings.snapshot_format.clone());
    let mut snapshot_jpeg_quality = use_signal(|| settings.snapshot_jpeg_quality);
    let mut keep_source_file_date = use_signal(|| settings.keep_source_file_date);
    let mut confirm_close_unsaved = use_signal(|| settings.confirm_close_unsaved);
    let mut chapter_import = use_signal(|| settings.chapter_import.clone());
    let mut auto_update = use_signal(|| settings.auto_update);
    let mut hevc_system_decoder = use_signal(|| settings.hevc_system_decoder);
    let mut saved_message = use_signal(|| false);

    let initial_zoom = settings.zoom_factor;
    let initial_accent = settings.accent_color.clone();
    let initial_theme = settings.theme.clone();

    let on_click_overlay = {
        let initial_accent = initial_accent.clone();
        let initial_theme = initial_theme.clone();
        move |_| {
            dioxus::desktop::window().set_zoom_level(initial_zoom);
            let _ = eval(&format!(
                "if (window.__applyAccentColor) window.__applyAccentColor({:?});",
                initial_accent
            ));
            let _ = eval(&format!(
                "if (window.__setTheme) window.__setTheme({:?});",
                initial_theme
            ));
            on_close.call(());
        }
    };

    let on_click_close_btn = {
        let initial_accent = initial_accent.clone();
        let initial_theme = initial_theme.clone();
        move |_| {
            dioxus::desktop::window().set_zoom_level(initial_zoom);
            let _ = eval(&format!(
                "if (window.__applyAccentColor) window.__applyAccentColor({:?});",
                initial_accent
            ));
            let _ = eval(&format!(
                "if (window.__setTheme) window.__setTheme({:?});",
                initial_theme
            ));
            on_close.call(());
        }
    };

    let on_click_cancel_btn = {
        let initial_accent = initial_accent.clone();
        let initial_theme = initial_theme.clone();
        move |_| {
            dioxus::desktop::window().set_zoom_level(initial_zoom);
            let _ = eval(&format!(
                "if (window.__applyAccentColor) window.__applyAccentColor({:?});",
                initial_accent
            ));
            let _ = eval(&format!(
                "if (window.__setTheme) window.__setTheme({:?});",
                initial_theme
            ));
            on_close.call(());
        }
    };

    let on_keydown_overlay = {
        let initial_accent = initial_accent.clone();
        let initial_theme = initial_theme.clone();
        move |evt: KeyboardEvent| {
            if evt.key() == Key::Escape {
                dioxus::desktop::window().set_zoom_level(initial_zoom);
                let _ = eval(&format!(
                    "if (window.__applyAccentColor) window.__applyAccentColor({:?});",
                    initial_accent
                ));
                let _ = eval(&format!(
                    "if (window.__setTheme) window.__setTheme({:?});",
                    initial_theme
                ));
                on_close.call(());
            }
        }
    };

    let own_languages = settings.own_languages.clone();
    let on_handle_save = move |_| {
        let new_s = AppSettings {
            theme: theme.read().clone(),
            zoom_factor: *zoom.read(),
            default_export_dir: default_export_dir.read().clone(),
            snap_to_framerate_default: *snap_to_framerate_default.read(),
            snap_to_keyframes_default: *snap_to_framerate_default.read(),
            autosave_enabled: *autosave_enabled.read(),
            autosave_interval: if *autosave_enabled.read() { 5 } else { 0 },
            taskbar_progress_enabled: *taskbar_progress_enabled.read(),
            notifications_enabled: *notifications_enabled.read(),
            hcut_save_location: acut_save_location.read().clone(),
            hcut_custom_dir: acut_custom_dir.read().trim().to_string(),
            accent_color: accent_color.read().clone(),
            shortcuts: shortcuts.read().clone(),
            shortcut_preset: shortcut_preset.read().clone(),
            custom_ffmpeg_path: custom_ffmpeg_path.read().trim().to_string(),
            custom_ffprobe_path: custom_ffprobe_path.read().trim().to_string(),
            own_languages: own_languages.clone(),
            snapshot_format: snapshot_format.read().clone(),
            snapshot_jpeg_quality: (*snapshot_jpeg_quality.read()).clamp(50, 100),
            keep_source_file_date: *keep_source_file_date.read(),
            confirm_close_unsaved: *confirm_close_unsaved.read(),
            chapter_import: chapter_import.read().clone(),
            auto_update: *auto_update.read(),
            hevc_system_decoder: *hevc_system_decoder.read(),
        };

        on_save.call(new_s);
        saved_message.set(true);

        let close_cb = on_close;
        let mut save_msg_sig = saved_message;
        spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(700)).await;
            save_msg_sig.set(false);
            close_cb.call(());
        });
    };

    let cur_tab = *active_tab.read();

    rsx! {
        div {
            class: "fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4 select-none outline-none",
            tabindex: "0",
            onclick: on_click_overlay,
            onkeydown: on_keydown_overlay,
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg max-w-4xl w-full shadow-2xl overflow-hidden flex flex-col md:flex-row max-h-[90vh]",
                style: "height: 640px;",
                onclick: move |e| e.stop_propagation(),

                aside { class: "w-full md:w-60 shrink-0 bg-[#15161a] border-b md:border-b-0 md:border-r border-zinc-800 flex flex-col",
                    div { class: "px-5 py-4 border-b border-zinc-800",
                        h2 { class: "text-sm font-semibold text-zinc-100", "Settings" }
                    }
                    nav { class: "p-2 space-y-0.5",
                        for cat in SETTINGS_CATEGORIES.iter() {
                            {
                                let is_active = cur_tab == *cat;
                                let cat_id = *cat;
                                rsx! {
                                    button {
                                        key: "{cat.as_str()}",
                                        r#type: "button",
                                        onclick: move |_| active_tab.set(cat_id),
                                        class: if is_active {
                                            "w-full px-3 py-2 rounded-md text-left text-[12px] font-medium cursor-pointer bg-zinc-800 text-zinc-100"
                                        } else {
                                            "w-full px-3 py-2 rounded-md text-left text-[12px] cursor-pointer text-zinc-400 hover:text-zinc-200 hover:bg-zinc-800/50 transition"
                                        },
                                        "{cat.label()}"
                                    }
                                }
                            }
                        }
                    }
                }

                main { class: "flex-1 flex flex-col min-w-0 h-full",
                    header { class: "px-6 py-4 border-b border-zinc-800 flex items-center justify-between shrink-0",
                        h3 { class: "text-sm font-semibold text-zinc-100", "{cur_tab.label()}" }
                        button {
                            r#type: "button",
                            onclick: on_click_close_btn,
                            title: "Close (Esc)",
                            class: "text-zinc-400 hover:text-white p-1.5 hover:bg-zinc-800 rounded-md transition cursor-pointer",
                            XIcon { class: "w-4 h-4" }
                        }
                    }

                    section { class: "p-6 flex-1 overflow-y-auto min-h-0",
                        match cur_tab {
                            SettingsTabId::General => rsx! {
                                GeneralTab {
                                    default_export_dir: default_export_dir.read().clone(),
                                    on_change_default_export_dir: move |val| default_export_dir.set(val),
                                    autosave_enabled: *autosave_enabled.read(),
                                    on_change_autosave_enabled: move |val| autosave_enabled.set(val),
                                    taskbar_progress_enabled: *taskbar_progress_enabled.read(),
                                    on_change_taskbar_progress_enabled: move |val| taskbar_progress_enabled.set(val),
                                    notifications_enabled: *notifications_enabled.read(),
                                    on_change_notifications_enabled: move |val| notifications_enabled.set(val),
                                    custom_ffmpeg_path: custom_ffmpeg_path.read().clone(),
                                    on_change_custom_ffmpeg_path: move |val| custom_ffmpeg_path.set(val),
                                    custom_ffprobe_path: custom_ffprobe_path.read().clone(),
                                    on_change_custom_ffprobe_path: move |val| custom_ffprobe_path.set(val),
                                    keep_source_file_date: *keep_source_file_date.read(),
                                    on_change_keep_source_file_date: move |val| keep_source_file_date.set(val),
                                    confirm_close_unsaved: *confirm_close_unsaved.read(),
                                    on_change_confirm_close_unsaved: move |val| confirm_close_unsaved.set(val),
                                    chapter_import: chapter_import.read().clone(),
                                    on_change_chapter_import: move |val| chapter_import.set(val),
                                    auto_update: *auto_update.read(),
                                    hcut_save_location: acut_save_location.read().clone(),
                                    on_change_hcut_save_location: move |val| acut_save_location.set(val),
                                    hcut_custom_dir: acut_custom_dir.read().clone(),
                                    on_change_hcut_custom_dir: move |val| acut_custom_dir.set(val),
                                    on_change_auto_update: move |val| auto_update.set(val),
                                    hevc_system_decoder: *hevc_system_decoder.read(),
                                    on_change_hevc_system_decoder: move |val| hevc_system_decoder.set(val),
                                    snapshot_format: snapshot_format.read().clone(),
                                    on_change_snapshot_format: move |val| snapshot_format.set(val),
                                    snapshot_jpeg_quality: *snapshot_jpeg_quality.read(),
                                    on_change_snapshot_jpeg_quality: move |val| snapshot_jpeg_quality.set(val),
                                }
                            },
                            SettingsTabId::Interface => rsx! {
                                InterfaceTab {
                                    theme: theme.read().clone(),
                                    on_change_theme: move |t: String| {
                                        theme.set(t.clone());
                                        let _ = eval(&format!("if (window.__setTheme) window.__setTheme({:?});", t));
                                    },
                                    accent_color: accent_color.read().clone(),
                                    on_change_accent_color: move |hex: String| {
                                        // Colors too dark to see on the dark UI are brightened.
                                        let hex = crate::state::ensure_visible_accent(&hex);
                                        accent_color.set(hex.clone());
                                        let _ = eval(&format!("if (window.__applyAccentColor) window.__applyAccentColor({:?});", hex));
                                    },
                                    zoom: *zoom.read(),
                                    on_change_zoom: move |factor: f64| {
                                        zoom.set(factor);
                                        // Same window zoom the app uses (a page zoom here would apply on top of it).
                                        dioxus::desktop::window().set_zoom_level(factor);
                                    },
                                }
                            },
                            SettingsTabId::Shortcuts => rsx! {
                                ShortcutsTab {
                                    shortcuts: shortcuts,
                                    preset: shortcut_preset,
                                    on_change_shortcuts: move |(new_sc, new_preset): (std::collections::HashMap<String, String>, Option<String>)| {
                                        shortcuts.set(new_sc);
                                        if let Some(p) = new_preset {
                                            shortcut_preset.set(p);
                                        }
                                    },
                                }
                            },
                        }
                    }

                    footer { class: "px-6 py-4 border-t border-zinc-800 bg-[#141519] flex items-center justify-end gap-2 shrink-0",
                        button {
                            r#type: "button",
                            onclick: on_click_cancel_btn,
                            class: "px-4 py-2 text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md text-xs font-medium transition cursor-pointer",
                            "Cancel"
                        }
                        button {
                            r#type: "button",
                            onclick: on_handle_save,
                            class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black font-semibold rounded-md text-xs transition cursor-pointer",
                            if *saved_message.read() { "Saved" } else { "Save" }
                        }
                    }
                }
            }
        }
    }
}
