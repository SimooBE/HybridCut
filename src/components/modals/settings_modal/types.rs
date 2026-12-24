use dioxus::prelude::{GlobalSignal, Readable, Signal};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTabId {
    General,
    Interface,
    Shortcuts,
}

impl SettingsTabId {
    pub fn as_str(&self) -> &'static str {
        match self {
            SettingsTabId::General => "general",
            SettingsTabId::Interface => "interface",
            SettingsTabId::Shortcuts => "shortcuts",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            SettingsTabId::General => "General",
            SettingsTabId::Interface => "Interface",
            SettingsTabId::Shortcuts => "Shortcuts",
        }
    }
}

pub const SETTINGS_CATEGORIES: [SettingsTabId; 3] = [
    SettingsTabId::General,
    SettingsTabId::Interface,
    SettingsTabId::Shortcuts,
];

pub struct ColorPreset {
    pub name: &'static str,
    pub hex: &'static str,
}

pub const PRESET_COLORS: [ColorPreset; 11] = [
    ColorPreset { name: "Lime", hex: "#A6FF12" },
    ColorPreset { name: "Red", hex: "#d91e41" },
    ColorPreset { name: "Teal", hex: "#14b8a6" },
    ColorPreset { name: "Blue", hex: "#3b82f6" },
    ColorPreset { name: "Purple", hex: "#8b5cf6" },
    ColorPreset { name: "Pink", hex: "#ec4899" },
    ColorPreset { name: "Orange", hex: "#f97316" },
    ColorPreset { name: "Emerald", hex: "#10b981" },
    ColorPreset { name: "Amber", hex: "#f59e0b" },
    ColorPreset { name: "Cyan", hex: "#06b6d4" },
    ColorPreset { name: "Indigo", hex: "#6366f1" },
];

pub struct ScaleOption {
    pub label: &'static str,
    pub factor: f64,
    pub pct: &'static str,
}

pub const SCALE_OPTIONS: [ScaleOption; 5] = [
    ScaleOption { label: "Small", factor: 0.9, pct: "90%" },
    ScaleOption { label: "Default", factor: 1.0, pct: "100%" },
    ScaleOption { label: "Medium", factor: 1.1, pct: "110%" },
    ScaleOption { label: "Large", factor: 1.2, pct: "120%" },
    ScaleOption { label: "X-Large", factor: 1.3, pct: "130%" },
];

pub struct ShortcutAction {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub default_key: &'static str,
}

pub const DEFAULT_SHORTCUT_ACTIONS: [ShortcutAction; 32] = [
    // Playback
    ShortcutAction {
        id: "play_pause",
        name: "Play / Pause",
        category: "Playback",
        description: "Toggle video playback",
        default_key: "Space",
    },
    ShortcutAction {
        id: "seek_backward",
        name: "Seek Backward",
        category: "Playback",
        description: "Seek backward by standard step (2-5s)",
        default_key: "ArrowLeft",
    },
    ShortcutAction {
        id: "seek_forward",
        name: "Seek Forward",
        category: "Playback",
        description: "Seek forward by standard step (2-5s)",
        default_key: "ArrowRight",
    },
    ShortcutAction {
        id: "fast_seek_backward",
        name: "Fast Seek Backward",
        category: "Playback",
        description: "Fast seek backward (10s)",
        default_key: "Shift+ArrowLeft",
    },
    ShortcutAction {
        id: "fast_seek_forward",
        name: "Fast Seek Forward",
        category: "Playback",
        description: "Fast seek forward (10s)",
        default_key: "Shift+ArrowRight",
    },
    ShortcutAction {
        id: "step_frame_backward",
        name: "Step 1 Frame Backward",
        category: "Playback",
        description: "Step backward by exactly 1 frame",
        default_key: ",",
    },
    ShortcutAction {
        id: "step_frame_forward",
        name: "Step 1 Frame Forward",
        category: "Playback",
        description: "Step forward by exactly 1 frame",
        default_key: ".",
    },
    ShortcutAction {
        id: "shuttle_reverse",
        name: "Shuttle Rewind",
        category: "Playback",
        description: "Jump backward 5s (J shuttle)",
        default_key: "J",
    },
    ShortcutAction {
        id: "shuttle_pause",
        name: "Shuttle Play / Pause",
        category: "Playback",
        description: "Toggle playback (K shuttle)",
        default_key: "K",
    },
    ShortcutAction {
        id: "shuttle_forward",
        name: "Shuttle Forward",
        category: "Playback",
        description: "Jump forward 5s (L shuttle)",
        default_key: "L",
    },
    // Editing
    ShortcutAction {
        id: "set_in_point",
        name: "Set In Point",
        category: "Editing",
        description: "Set start time for active cut clip",
        default_key: "I",
    },
    ShortcutAction {
        id: "set_out_point",
        name: "Set Out Point",
        category: "Editing",
        description: "Set end time for active cut clip",
        default_key: "O",
    },
    ShortcutAction {
        id: "jump_in_point",
        name: "Jump to In Point",
        category: "Editing",
        description: "Seek playhead to active clip start",
        default_key: "Shift+I",
    },
    ShortcutAction {
        id: "jump_out_point",
        name: "Jump to Out Point",
        category: "Editing",
        description: "Seek playhead to active clip end",
        default_key: "Shift+O",
    },
    ShortcutAction {
        id: "undo",
        name: "Undo",
        category: "Editing",
        description: "Undo previous clip action",
        default_key: "Ctrl+Z",
    },
    ShortcutAction {
        id: "redo",
        name: "Redo",
        category: "Editing",
        description: "Redo previously undone action",
        default_key: "Ctrl+Y",
    },
    ShortcutAction {
        id: "capture_snapshot",
        name: "Capture Frame Snapshot",
        category: "Editing",
        description: "Capture high-res still frame at playhead",
        default_key: "Ctrl+Shift+S",
    },
    // File
    ShortcutAction {
        id: "open_file",
        name: "Open Video File",
        category: "File",
        description: "Open a local video file",
        default_key: "Ctrl+O",
    },
    ShortcutAction {
        id: "open_url",
        name: "Open Stream / URL",
        category: "File",
        description: "Download HLS / m3u8 stream or direct URL",
        default_key: "Ctrl+U",
    },
    ShortcutAction {
        id: "save_project",
        name: "Save Project",
        category: "File",
        description: "Save cutting project (.hcut)",
        default_key: "Ctrl+S",
    },
    ShortcutAction {
        id: "save_project_as",
        name: "Save Project As",
        category: "File",
        description: "Save cutting project as a new file",
        default_key: "Ctrl+Alt+S",
    },
    ShortcutAction {
        id: "open_project",
        name: "Open Project",
        category: "File",
        description: "Open existing cutting project (.hcut)",
        default_key: "Ctrl+Shift+O",
    },
    ShortcutAction {
        id: "export_modal",
        name: "Export Settings",
        category: "File",
        description: "Open export options and cut dialog",
        default_key: "Ctrl+E",
    },
    // Tools
    ShortcutAction {
        id: "toggle_queue",
        name: "Batch Job Queue",
        category: "Tools",
        description: "View background cut tasks and queue",
        default_key: "Ctrl+J",
    },
    ShortcutAction {
        id: "toggle_silence_detect",
        name: "Silence Detector",
        category: "Tools",
        description: "Auto-detect and trim silent sections",
        default_key: "Ctrl+Alt+D",
    },
    ShortcutAction {
        id: "toggle_scene_detect",
        name: "Scene Detector",
        category: "Tools",
        description: "Detect visual scene changes and cuts",
        default_key: "Ctrl+Alt+C",
    },
    ShortcutAction {
        id: "toggle_settings",
        name: "Settings",
        category: "Tools",
        description: "Open preferences and configuration",
        default_key: "Ctrl+,",
    },
    ShortcutAction {
        id: "toggle_command_history",
        name: "FFmpeg Command History",
        category: "Tools",
        description: "View FFmpeg command history and copy CLI commands",
        default_key: "Ctrl+L",
    },
    // View
    ShortcutAction {
        id: "zoom_in",
        name: "Zoom In",
        category: "View",
        description: "Increase user interface scale",
        default_key: "Ctrl++",
    },
    ShortcutAction {
        id: "zoom_out",
        name: "Zoom Out",
        category: "View",
        description: "Decrease user interface scale",
        default_key: "Ctrl+-",
    },
    ShortcutAction {
        id: "zoom_reset",
        name: "Reset Zoom",
        category: "View",
        description: "Reset interface scale to 100%",
        default_key: "Ctrl+0",
    },
    ShortcutAction {
        id: "toggle_sidebar",
        name: "Toggle Cut List Sidebar",
        category: "View",
        description: "Collapse or expand clips sidebar to widen timeline",
        default_key: "Ctrl+B",
    },
];

#[allow(dead_code)]
pub struct PresetScheme {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
}

pub const SHORTCUT_PRESETS: [PresetScheme; 1] = [
    PresetScheme {
        id: "hybridcut",
        name: "HybridCut Standard (Default)",
        description: "Fast, intuitive layout tailored for frame-accurate video cutting.",
    },
];

/// HybridCut's shortcut set (the only preset).
pub fn get_preset_shortcuts(_preset_id: &str) -> HashMap<String, String> {
    DEFAULT_SHORTCUT_ACTIONS
        .iter()
        .map(|a| (a.id.to_string(), a.default_key.to_string()))
        .collect()
}

pub fn normalize_combo(combo: &str) -> String {
    let mut trimmed = combo.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let has_trailing_plus = trimmed.ends_with("++") || trimmed == "+" || trimmed.ends_with("+ +");
    if has_trailing_plus {
        if let Some(stripped) = trimmed.strip_suffix("++") {
            trimmed = stripped;
        } else if let Some(stripped) = trimmed.strip_suffix("+ +") {
            trimmed = stripped;
        } else if trimmed == "+" {
            trimmed = "";
        }
    }

    let parts: Vec<&str> = trimmed.split('+').map(|p| p.trim()).filter(|p| !p.is_empty()).collect();
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut key = if has_trailing_plus { "+".to_string() } else { String::new() };

    for part in parts {
        let lower = part.to_lowercase();
        if lower == "ctrl" || lower == "control" || lower == "cmd" || lower == "command" || lower == "meta" {
            ctrl = true;
        } else if lower == "alt" || lower == "option" {
            alt = true;
        } else if lower == "shift" {
            shift = true;
        } else if !has_trailing_plus {
            key = part.to_string();
        }
    }

    if key != "+" {
        if key.chars().count() == 1 {
            key = key.to_uppercase();
            if ctrl && key == "=" {
                key = "+".to_string();
            }
        } else {
            let lower_key = key.to_lowercase();
            match lower_key.as_str() {
                "space" | " " => key = "Space".to_string(),
                "left" | "arrowleft" => key = "ArrowLeft".to_string(),
                "right" | "arrowright" => key = "ArrowRight".to_string(),
                "up" | "arrowup" => key = "ArrowUp".to_string(),
                "down" | "arrowdown" => key = "ArrowDown".to_string(),
                "pageup" => key = "PageUp".to_string(),
                "pagedown" => key = "PageDown".to_string(),
                "enter" | "return" => key = "Enter".to_string(),
                "backspace" => key = "Backspace".to_string(),
                "delete" => key = "Delete".to_string(),
                "escape" | "esc" => key = "Escape".to_string(),
                "tab" => key = "Tab".to_string(),
                _ => {}
            }
        }
    }

    let mut res = Vec::new();
    if ctrl {
        res.push("Ctrl");
    }
    if alt {
        res.push("Alt");
    }
    if shift {
        res.push("Shift");
    }
    if !key.is_empty() {
        res.push(&key);
    }

    res.join("+")
}

pub fn get_active_shortcut(action_id: &str, custom_shortcuts: &HashMap<String, String>) -> String {
    if let Some(val) = custom_shortcuts.get(action_id) {
        return val.clone();
    }
    for a in DEFAULT_SHORTCUT_ACTIONS.iter() {
        if a.id == action_id {
            return a.default_key.to_string();
        }
    }
    String::new()
}

/// The user's saved shortcut changes, shared by the key handling, menus and tooltips.
pub static CUSTOM_SHORTCUTS: GlobalSignal<HashMap<String, String>> =
    Signal::global(|| crate::state::load_settings().shortcuts);

/// The current shortcut of an action, as shown in menus ("Ctrl+O"). Empty when unassigned.
pub fn shortcut_label(action_id: &str) -> String {
    get_active_shortcut(action_id, &CUSTOM_SHORTCUTS.read())
}

/// A tooltip with the action's current shortcut: "Settings (Ctrl+,)".
pub fn with_shortcut(text: &str, action_id: &str) -> String {
    match shortcut_label(action_id) {
        key if key.is_empty() => text.to_string(),
        key => format!("{} ({})", text, key),
    }
}

/// [built-in key, current key] for every action, as assets/shortcuts.js expects it.
pub fn shortcut_pairs(custom_shortcuts: &HashMap<String, String>) -> Vec<[String; 2]> {
    DEFAULT_SHORTCUT_ACTIONS
        .iter()
        .map(|a| {
            [
                normalize_combo(a.default_key),
                normalize_combo(&get_active_shortcut(a.id, custom_shortcuts)),
            ]
        })
        .collect()
}

pub fn detect_shortcut_conflicts(custom_shortcuts: &HashMap<String, String>) -> HashMap<String, Vec<String>> {
    let mut combo_to_actions: HashMap<String, Vec<String>> = HashMap::new();

    for action in DEFAULT_SHORTCUT_ACTIONS.iter() {
        let active = get_active_shortcut(action.id, custom_shortcuts);
        if active.is_empty() {
            continue;
        }
        let normalized = normalize_combo(&active);
        if normalized.is_empty() {
            continue;
        }

        combo_to_actions.entry(normalized).or_default().push(action.id.to_string());
    }

    let mut conflicts = HashMap::new();
    for (combo, action_ids) in combo_to_actions {
        if action_ids.len() > 1 {
            conflicts.insert(combo, action_ids);
        }
    }
    conflicts
}

pub fn format_shortcut_display(combo: &str) -> String {
    if combo.is_empty() {
        return "None".to_string();
    }
    if combo.ends_with("++") || combo == "+" {
        let prefix = &combo[..combo.len() - 1];
        let mut parts: Vec<&str> = prefix.split('+').map(|p| p.trim()).filter(|p| !p.is_empty()).collect();
        parts.push("+");
        return parts.join(" + ");
    }

    let parts: Vec<&str> = combo.split('+').map(|p| p.trim()).collect();
    let formatted: Vec<String> = parts
        .into_iter()
        .map(|p| match p {
            "ArrowLeft" => "←".to_string(),
            "ArrowRight" => "→".to_string(),
            "ArrowUp" => "↑".to_string(),
            "ArrowDown" => "↓".to_string(),
            other => other.to_string(),
        })
        .collect();

    formatted.join(" + ")
}
