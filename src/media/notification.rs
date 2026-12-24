#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::OnceLock;

/// Configuration options for dispatching a notification.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NotificationOptions {
    pub title: String,
    pub body: String,
    pub output_file_path: Option<String>,
    pub silent: Option<bool>,
}

/// Resolved task display metadata for notifications based on tool name and custom options.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedTaskInfo {
    pub tool_name: String,
    pub action_name: String,
    pub action_verb: String,
    pub target_name: Option<String>,
    pub output_file_path: Option<String>,
    pub title: Option<String>,
    pub body: Option<String>,
}

static IS_ENABLED: AtomicBool = AtomicBool::new(true);
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static GLOBAL_SERVICE: OnceLock<NotificationService> = OnceLock::new();

/// Clean canonical path to strip Windows UNC prefix `\\?\` if present.
fn clean_canonical_path(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        p
    }
}

/// NotificationService coordinates desktop toast notifications.
#[derive(Debug, Clone)]
pub struct NotificationService {
    enabled: bool,
    icon_path: Option<PathBuf>,
}

impl NotificationService {
    /// Constructs a new NotificationService with icon resolution.
    pub fn new(enabled: bool) -> Self {
        let icon_path = Self::resolve_icon_path();
        #[cfg(target_os = "windows")]
        ensure_windows_aumid_registered(icon_path.as_deref());
        Self { enabled, icon_path }
    }

    /// Sets whether notifications are enabled.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Returns whether notifications are enabled.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Returns the resolved icon path, if found.
    pub fn icon_path(&self) -> Option<&Path> {
        self.icon_path.as_deref()
    }

    /// Resolves the app icon path from common project and binary candidate locations.
    pub fn resolve_icon_path() -> Option<PathBuf> {
        let mut candidates = Vec::new();

        // 1. Current working directory candidates
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("assets").join("icon.png"));
            candidates.push(cwd.join("icon.png"));
            candidates.push(cwd.join("resources").join("icon.png"));
            candidates.push(cwd.join("assets").join("icon.ico"));
            candidates.push(cwd.join("icon.ico"));
            candidates.push(cwd.join("build").join("icon.png"));
            candidates.push(cwd.join("public").join("icon.png"));
            candidates.push(cwd.join("dist").join("icon.png"));
            candidates.push(cwd.join("build").join("icon.ico"));
            candidates.push(cwd.join("public").join("icon.ico"));
        }

        // 2. Binary directory candidates
        if let Ok(exe_path) = std::env::current_exe() {
            if let Some(exe_dir) = exe_path.parent() {
                candidates.push(exe_dir.join("assets").join("icon.png"));
                candidates.push(exe_dir.join("icon.png"));
                candidates.push(exe_dir.join("resources").join("icon.png"));
                candidates.push(exe_dir.join("icon.ico"));
                candidates.push(exe_dir.join("dist").join("icon.png"));
                candidates.push(exe_dir.join("build").join("icon.png"));
                candidates.push(exe_dir.join("public").join("icon.png"));
                candidates.push(exe_dir.join("dist").join("icon.ico"));
            }
        }

        // 3. Embedded icon extracted to %LOCALAPPDATA%\HybridCut (works in standalone .exe builds
        // without shipping separate icon files in resources/)
        let persistent_ico = crate::file_association::ensure_persistent_icons();
        if let Some(dir) = persistent_ico.parent() {
            candidates.push(dir.join("icon.png"));
            candidates.push(dir.join("icon.ico"));
        }

        // 4. Compile-time manifest candidates
        candidates.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/icon.png")));
        candidates.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/icon.png")));
        candidates.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/resources/icon.png")));

        for c in candidates {
            if c.exists() {
                if let Ok(canon) = std::fs::canonicalize(&c) {
                    return Some(clean_canonical_path(canon));
                }
                return Some(c);
            }
        }

        None
    }

    /// Generic method to dispatch a notification when the window is not focused.
    /// Returns true if dispatched, false otherwise.
    pub fn notify(&self, options: &NotificationOptions) -> bool {
        if !self.enabled {
            return false;
        }

        // Check if the user is currently focused on the HybridCut window
        if is_window_focused() {
            // User is actively focused on HybridCut window, do not send OS notification toast
            return false;
        }

        dispatch_system_notification(options, self.icon_path.as_deref())
    }

    /// Sends a Windows notification if notifications are enabled and the user is NOT
    /// currently focused on the application window (e.g. user is on another window or minimized).
    pub fn notify_export_complete(
        &self,
        title: &str,
        body: &str,
        output_file_path: Option<&str>,
    ) -> bool {
        self.notify(&NotificationOptions {
            title: title.to_string(),
            body: body.to_string(),
            output_file_path: output_file_path.map(|s| s.to_string()),
            silent: Some(false),
        })
    }

    /// Sends a Windows error notification if export fails while user is on another window.
    pub fn notify_export_failed(&self, title: &str, body: &str) -> bool {
        self.notify(&NotificationOptions {
            title: title.to_string(),
            body: body.to_string(),
            output_file_path: None,
            silent: Some(false),
        })
    }

    /// Sends a specialized notification for completion of a tool (e.g. Stream Downloader, GIF Maker).
    pub fn notify_tool_complete(
        &self,
        tool_name: &str,
        action_name: &str,
        target_name: Option<&str>,
        output_file_path: Option<&str>,
    ) -> bool {
        let title = format!("{} - {} Completed", tool_name, action_name);
        let body = if let Some(target) = target_name {
            format!("Finished {}: {}.", action_name.to_lowercase(), target)
        } else {
            format!("{} completed successfully.", tool_name)
        };
        self.notify(&NotificationOptions {
            title,
            body,
            output_file_path: output_file_path.map(|s| s.to_string()),
            silent: Some(false),
        })
    }

    /// Sends a specialized notification for failure of a tool.
    pub fn notify_tool_failed(
        &self,
        tool_name: &str,
        action_name: &str,
        target_name: Option<&str>,
    ) -> bool {
        let title = format!("{} - {} Failed", tool_name, action_name);
        let body = if let Some(target) = target_name {
            format!(
                "An error occurred while {}: {}.",
                action_name.to_lowercase(),
                target
            )
        } else {
            format!("An error occurred during {}.", action_name.to_lowercase())
        };
        self.notify(&NotificationOptions {
            title,
            body,
            output_file_path: None,
            silent: Some(false),
        })
    }
}

impl Default for NotificationService {
    fn default() -> Self {
        Self::new(true)
    }
}

/// Resolves task display metadata for notifications based on tool name and custom options.
/// Matches `taskbarProgressService.ts:resolveTaskInfo` 1:1.
pub fn resolve_task_info(
    task_name: Option<&str>,
    options: Option<&crate::media::taskbar::StandaloneTaskOptions>,
) -> ResolvedTaskInfo {
    let raw = options
        .and_then(|o| o.tool_name.as_deref())
        .or(task_name)
        .unwrap_or("Tool")
        .trim();
    let lower = raw.to_lowercase();

    let mut tool_name = options
        .and_then(|o| o.tool_name.clone())
        .unwrap_or_else(|| raw.to_string());
    let mut action_name = options.and_then(|o| o.action_name.clone());
    let mut action_verb = options.and_then(|o| o.action_verb.clone());

    if action_name.is_none() || action_verb.is_none() {
        if lower.contains("download") || lower.contains("hls") || lower.contains("stream") {
            if options.and_then(|o| o.tool_name.as_ref()).is_none() {
                tool_name = "Stream Downloader".to_string();
            }
            if action_name.is_none() {
                action_name = Some("Download".to_string());
            }
            if action_verb.is_none() {
                action_verb = Some("downloading".to_string());
            }
        } else if lower.contains("gif") || lower.contains("animation") || lower.contains("webp") {
            if options.and_then(|o| o.tool_name.as_ref()).is_none() {
                tool_name = "GIF Maker".to_string();
            }
            if action_name.is_none() {
                action_name = Some("Animation Generation".to_string());
            }
            if action_verb.is_none() {
                action_verb = Some("generating animation".to_string());
            }
        } else if lower.contains("extract") && lower.contains("audio") {
            if options.and_then(|o| o.tool_name.as_ref()).is_none() {
                tool_name = "Audio Extractor".to_string();
            }
            if action_name.is_none() {
                action_name = Some("Audio Extraction".to_string());
            }
            if action_verb.is_none() {
                action_verb = Some("extracting audio".to_string());
            }
        } else if lower.contains("rotate") || lower.contains("flip") {
            if options.and_then(|o| o.tool_name.as_ref()).is_none() {
                tool_name = "Video Rotate".to_string();
            }
            if action_name.is_none() {
                action_name = Some("Video Rotation".to_string());
            }
            if action_verb.is_none() {
                action_verb = Some("rotating video".to_string());
            }
        } else if lower.contains("remux") || lower.contains("merge") {
            if options.and_then(|o| o.tool_name.as_ref()).is_none() {
                tool_name = "Video Remuxer".to_string();
            }
            if action_name.is_none() {
                action_name = Some("Video Remux".to_string());
            }
            if action_verb.is_none() {
                action_verb = Some("remuxing video".to_string());
            }
        } else if lower.contains("mux") {
            if options.and_then(|o| o.tool_name.as_ref()).is_none() {
                tool_name = "Audio Muxer".to_string();
            }
            if action_name.is_none() {
                action_name = Some("Audio Multiplexing".to_string());
            }
            if action_verb.is_none() {
                action_verb = Some("muxing audio".to_string());
            }
        } else if lower.contains("loudness") || lower.contains("normaliz") {
            if options.and_then(|o| o.tool_name.as_ref()).is_none() {
                tool_name = "Loudness Normalizer".to_string();
            }
            if action_name.is_none() {
                action_name = Some("Loudness Normalization".to_string());
            }
            if action_verb.is_none() {
                action_verb = Some("normalizing loudness".to_string());
            }
        } else if lower.contains("channel") || lower.contains("repair") {
            if options.and_then(|o| o.tool_name.as_ref()).is_none() {
                tool_name = "Audio Channel Repair".to_string();
            }
            if action_name.is_none() {
                action_name = Some("Channel Repair".to_string());
            }
            if action_verb.is_none() {
                action_verb = Some("repairing audio channels".to_string());
            }
        } else {
            if action_name.is_none() {
                action_name = Some("Processing".to_string());
            }
            if action_verb.is_none() {
                action_verb = Some("processing".to_string());
            }
        }
    }

    ResolvedTaskInfo {
        tool_name,
        action_name: action_name.unwrap_or_else(|| "Processing".to_string()),
        action_verb: action_verb.unwrap_or_else(|| "processing".to_string()),
        target_name: options.and_then(|o| o.target_name.clone()),
        output_file_path: options.and_then(|o| o.output_file_path.clone()),
        title: options.and_then(|o| o.title.clone()),
        body: options.and_then(|o| o.body.clone()),
    }
}

/// Builds completion notification options matching `taskbarProgressService.ts:complete`.
pub fn build_completion_notification(
    task_name: Option<&str>,
    options: Option<&crate::media::taskbar::StandaloneTaskOptions>,
) -> NotificationOptions {
    let info = resolve_task_info(task_name, options);

    let title = if let Some(ref t) = info.title {
        t.clone()
    } else if info.action_name != "Processing" && info.action_name != "Operation" {
        format!("{} - {} Completed", info.tool_name, info.action_name)
    } else {
        format!("{} - Completed", info.tool_name)
    };

    let body = if let Some(ref b) = info.body {
        b.clone()
    } else if let Some(ref target) = info.target_name {
        format!("Finished {}: {}.", info.action_verb, target)
    } else if info.action_name == "Download" {
        format!("{}: Finished downloading stream.", info.tool_name)
    } else {
        format!(
            "Finished {}: {}.",
            info.action_verb,
            task_name.unwrap_or(&info.tool_name)
        )
    };

    NotificationOptions {
        title,
        body,
        output_file_path: info.output_file_path,
        silent: Some(false),
    }
}

/// Builds error notification options matching `taskbarProgressService.ts:setError`.
pub fn build_error_notification(
    task_name: Option<&str>,
    options: Option<&crate::media::taskbar::StandaloneTaskOptions>,
) -> NotificationOptions {
    let info = resolve_task_info(task_name, options);

    let title = if let Some(ref t) = info.title {
        t.clone()
    } else if info.action_name != "Processing" && info.action_name != "Operation" {
        format!("{} - {} Failed", info.tool_name, info.action_name)
    } else {
        format!("{} - Failed", info.tool_name)
    };

    let body = if let Some(ref b) = info.body {
        b.clone()
    } else if let Some(ref target) = info.target_name {
        format!(
            "An error occurred while {}: {}.",
            info.action_verb, target
        )
    } else if info.action_name == "Download" {
        "An error occurred while downloading stream.".to_string()
    } else {
        format!(
            "An error occurred while {}: {}.",
            info.action_verb,
            task_name.unwrap_or(&info.tool_name)
        )
    };

    NotificationOptions {
        title,
        body,
        output_file_path: None,
        silent: Some(false),
    }
}

/// Registers the application's main window handle (HWND on Windows)
/// to enable checking if the window is currently focused.
pub fn set_main_hwnd(hwnd: isize) {
    MAIN_HWND.store(hwnd, Ordering::Relaxed);
}

/// Restores and brings the main window to the foreground if minimized or blurred.
pub fn restore_and_focus_window() {
    #[cfg(target_os = "windows")]
    {
        let hwnd = MAIN_HWND.load(Ordering::Relaxed);
        if hwnd != 0 {
            extern "system" {
                fn ShowWindow(hWnd: isize, nCmdShow: i32) -> i32;
                fn SetForegroundWindow(hWnd: isize) -> i32;
                fn IsIconic(hWnd: isize) -> i32;
            }
            unsafe {
                if IsIconic(hwnd) != 0 {
                    // SW_RESTORE = 9
                    ShowWindow(hwnd, 9);
                }
                SetForegroundWindow(hwnd);
            }
        }
    }
}

static WINDOW_FOCUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Told by the window's own focus events.
pub fn set_window_focused(focused: bool) {
    WINDOW_FOCUSED.store(focused, Ordering::Relaxed);
}

/// Checks if the main application window is currently focused by the user.
pub fn is_window_focused() -> bool {
    #[cfg(target_os = "windows")]
    {
        let hwnd = MAIN_HWND.load(Ordering::Relaxed);
        if hwnd != 0 {
            extern "system" {
                fn GetForegroundWindow() -> isize;
            }
            return unsafe { GetForegroundWindow() == hwnd };
        }
        false
    }
    #[cfg(not(target_os = "windows"))]
    WINDOW_FOCUSED.load(Ordering::Relaxed)
}

fn get_global_service() -> &'static NotificationService {
    GLOBAL_SERVICE.get_or_init(|| {
        let initial_settings = crate::state::load_settings();
        let service = NotificationService::new(initial_settings.notifications_enabled);
        IS_ENABLED.store(initial_settings.notifications_enabled, Ordering::Relaxed);
        service
    })
}

/// Sets whether global notifications are enabled.
pub fn set_enabled(enabled: bool) {
    IS_ENABLED.store(enabled, Ordering::Relaxed);
}

/// Checks whether global notifications are enabled.
pub fn is_enabled() -> bool {
    IS_ENABLED.load(Ordering::Relaxed)
}

/// Dispatches a notification using the global NotificationService.
pub fn notify(options: NotificationOptions) -> bool {
    if !is_enabled() {
        return false;
    }
    get_global_service().notify(&options)
}

/// Dispatches an export completed notification.
pub fn notify_export_complete(
    title: impl AsRef<str>,
    body: impl AsRef<str>,
    output_file_path: Option<&str>,
) -> bool {
    if !is_enabled() {
        return false;
    }
    get_global_service().notify_export_complete(title.as_ref(), body.as_ref(), output_file_path)
}

/// Dispatches an export failed notification.
pub fn notify_export_failed(title: impl AsRef<str>, body: impl AsRef<str>) -> bool {
    if !is_enabled() {
        return false;
    }
    get_global_service().notify_export_failed(title.as_ref(), body.as_ref())
}

/// Dispatches a specialized tool completed notification.
pub fn notify_tool_complete(
    tool_name: &str,
    action_name: &str,
    target_name: Option<&str>,
    output_file_path: Option<&str>,
) -> bool {
    if !is_enabled() {
        return false;
    }
    get_global_service().notify_tool_complete(tool_name, action_name, target_name, output_file_path)
}

/// Dispatches a specialized tool failed notification.
pub fn notify_tool_failed(
    tool_name: &str,
    action_name: &str,
    target_name: Option<&str>,
) -> bool {
    if !is_enabled() {
        return false;
    }
    get_global_service().notify_tool_failed(tool_name, action_name, target_name)
}

/// Ensures that HybridCut's AppUserModelID (AUMID) and branding are registered with Windows
/// so that notifications show "HybridCut" and the app icon instead of "Windows PowerShell".
#[cfg(target_os = "windows")]
pub fn ensure_windows_aumid_registered(icon_path: Option<&Path>) {
    use std::os::windows::ffi::OsStrExt;

    // 1. Set explicit process AppUserModelID
    extern "system" {
        fn SetCurrentProcessExplicitAppUserModelID(AppID: *const u16) -> i32;
    }
    let wide: Vec<u16> = std::ffi::OsStr::new("HybridCut")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
    }

    // 2. Register AUMID in user registry for toast notification branding
    use std::os::windows::process::CommandExt;
    let mut cmd = std::process::Command::new("reg");
    cmd.args(&[
        "add",
        r"HKCU\Software\Classes\AppUserModelId\HybridCut",
        "/v",
        "DisplayName",
        "/d",
        "HybridCut",
        "/f",
    ]);
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    let _ = cmd.output();

    if let Some(icon) = icon_path {
        let mut cmd = std::process::Command::new("reg");
        cmd.args(&[
            "add",
            r"HKCU\Software\Classes\AppUserModelId\HybridCut",
            "/v",
            "IconUri",
            "/d",
            &icon.to_string_lossy(),
            "/f",
        ]);
        cmd.creation_flags(0x08000000);
        let _ = cmd.output();
    }
}

/// Underlying OS notification dispatch.
fn dispatch_system_notification(
    options: &NotificationOptions,
    icon_path: Option<&Path>,
) -> bool {
    let title = options.title.clone();
    let body = options.body.clone();
    let silent = options.silent.unwrap_or(false);
    let icon_str = icon_path.map(|p| p.to_string_lossy().to_string());

    // Spawn on blocking thread to prevent any UI interruption
    std::thread::spawn(move || {
        let mut notif = notify_rust::Notification::new();
        notif.appname("HybridCut")
            .summary(&title)
            .body(&body);

        #[cfg(target_os = "windows")]
        notif.app_id("HybridCut");

        if let Some(ref icon) = icon_str {
            notif.icon(icon);
        }

        if !silent {
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            notif.sound_name("Default");
        }

        match notif.show() {
            Ok(_) => true,
            Err(e) => {
                eprintln!("[NotificationService] Warning: Failed to show notification: {}", e);
                false
            }
        }
    });

    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_notification_service_initialization() {
        let service = NotificationService::new(true);
        assert!(service.is_enabled());

        let disabled = NotificationService::new(false);
        assert!(!disabled.is_enabled());
    }

    #[test]
    fn test_resolve_icon_path_finds_icon() {
        let icon = NotificationService::resolve_icon_path();
        assert!(icon.is_some(), "Expected icon.png to be resolved");
        let path = icon.unwrap();
        assert!(path.exists(), "Resolved icon path does not exist: {:?}", path);
    }

    #[test]
    fn test_resolve_task_info_stream_downloader() {
        let info = resolve_task_info(Some("Stream Downloader"), None);
        assert_eq!(info.tool_name, "Stream Downloader");
        assert_eq!(info.action_name, "Download");
        assert_eq!(info.action_verb, "downloading");

        let custom = crate::media::taskbar::StandaloneTaskOptions {
            target_name: Some("https://example.com/video.m3u8".to_string()),
            ..Default::default()
        };
        let notif = build_completion_notification(Some("Stream Downloader"), Some(&custom));
        assert_eq!(notif.title, "Stream Downloader - Download Completed");
        assert_eq!(notif.body, "Finished downloading: https://example.com/video.m3u8.");
    }

    #[test]
    fn test_resolve_task_info_gif_maker() {
        let info = resolve_task_info(Some("GIF Maker"), None);
        assert_eq!(info.tool_name, "GIF Maker");
        assert_eq!(info.action_name, "Animation Generation");
        assert_eq!(info.action_verb, "generating animation");

        let err_notif = build_error_notification(Some("GIF Maker"), None);
        assert_eq!(err_notif.title, "GIF Maker - Animation Generation Failed");
        assert_eq!(err_notif.body, "An error occurred while generating animation: GIF Maker.");
    }

    #[test]
    fn test_resolve_task_info_audio_extractor() {
        let info = resolve_task_info(Some("Audio Extractor"), None);
        assert_eq!(info.tool_name, "Audio Extractor");
        assert_eq!(info.action_name, "Audio Extraction");
        assert_eq!(info.action_verb, "extracting audio");
    }

    #[test]
    fn test_resolve_task_info_video_rotate() {
        let info = resolve_task_info(Some("Video Rotate"), None);
        assert_eq!(info.tool_name, "Video Rotate");
        assert_eq!(info.action_name, "Video Rotation");
        assert_eq!(info.action_verb, "rotating video");
    }

    #[test]
    fn test_resolve_task_info_audio_muxer() {
        let info = resolve_task_info(Some("Audio Muxer"), None);
        assert_eq!(info.tool_name, "Audio Muxer");
        assert_eq!(info.action_name, "Audio Multiplexing");
        assert_eq!(info.action_verb, "muxing audio");
    }

    #[test]
    fn test_resolve_task_info_loudness() {
        let info = resolve_task_info(Some("Loudness Normalizer"), None);
        assert_eq!(info.tool_name, "Loudness Normalizer");
        assert_eq!(info.action_name, "Loudness Normalization");
        assert_eq!(info.action_verb, "normalizing loudness");
    }

    #[test]
    fn test_resolve_task_info_channel_repair() {
        let info = resolve_task_info(Some("Audio Channel Repair"), None);
        assert_eq!(info.tool_name, "Audio Channel Repair");
        assert_eq!(info.action_name, "Channel Repair");
        assert_eq!(info.action_verb, "repairing audio channels");
    }

    #[test]
    fn test_resolve_task_info_video_remuxer() {
        let info = resolve_task_info(Some("Video Remuxer"), None);
        assert_eq!(info.tool_name, "Video Remuxer");
        assert_eq!(info.action_name, "Video Remux");
        assert_eq!(info.action_verb, "remuxing video");
    }

    #[test]
    fn test_resolve_task_info_custom_override() {
        let custom = crate::media::taskbar::StandaloneTaskOptions {
            tool_name: Some("Custom Tool".to_string()),
            action_name: Some("Custom Action".to_string()),
            action_verb: Some("custom processing".to_string()),
            title: Some("My Custom Title".to_string()),
            body: Some("My Custom Body".to_string()),
            ..Default::default()
        };
        let notif = build_completion_notification(None, Some(&custom));
        assert_eq!(notif.title, "My Custom Title");
        assert_eq!(notif.body, "My Custom Body");
    }

    #[test]
    fn test_notify_disabled_returns_false() {
        let service = NotificationService::new(false);
        let opts = NotificationOptions {
            title: "Test".to_string(),
            body: "Body".to_string(),
            output_file_path: None,
            silent: Some(false),
        };
        assert!(!service.notify(&opts));
    }
}
