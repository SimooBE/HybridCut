#![windows_subsystem = "windows"]

use dioxus::desktop::{Config, WindowBuilder};

mod app;
mod applog;
mod components;
pub mod file_association;
mod languages;
mod media;
mod state;
mod time_utils;
pub mod tools;
mod updater;
#[cfg(target_os = "linux")]
mod linux_drop;

fn load_app_window_icon() -> Option<dioxus::desktop::tao::window::Icon> {
    let png_bytes = include_bytes!("../assets/icon.png");
    if let Ok(img) = image::load_from_memory(png_bytes) {
        let rgba = img.into_rgba8();
        let (width, height) = rgba.dimensions();
        dioxus::desktop::tao::window::Icon::from_rgba(rgba.into_raw(), width, height).ok()
    } else {
        None
    }
}

fn configure_webview2_browser_args() {
    #[cfg(target_os = "windows")]
    {
        // Ensure WebView2 audio playback and local loopback media streaming work reliably
        // across Windows audio APOs (e.g. Realtek/Nahimic) and Edge WebView2 156+ updates:
        // - AudioServiceSandbox / AudioServiceOutOfProcess / RendererAppContainer: prevents
        //   WASAPI / MediaFoundation audio renderer hangs that stall paused seeks and force
        //   delayed video-only fallback playback.
        // - LocalNetworkAccessChecks / BlockInsecurePrivateNetworkRequests: allows <video>
        //   and scrub frame <img> requests from dioxus.index.html to 127.0.0.1 media server.
        // - msWebOOUI,msPdfOOUI,msSmartScreenProtection: preserves wry's default flags when
        //   Chromium merges --disable-features switches.
        const REQUIRED_ARGS: &str = "--autoplay-policy=no-user-gesture-required --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,AudioServiceSandbox,AudioServiceOutOfProcess,RendererAppContainer,LocalNetworkAccessChecks,BlockInsecurePrivateNetworkRequests";
        match std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS") {
            Ok(existing) if !existing.trim().is_empty() => {
                if !existing.contains("AudioServiceSandbox") {
                    std::env::set_var(
                        "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
                        format!("{} {}", existing.trim(), REQUIRED_ARGS),
                    );
                }
            }
            _ => {
                std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", REQUIRED_ARGS);
            }
        }
    }
}

/// The app keeps its files in APPDATA (settings) and LOCALAPPDATA (caches, updates). Other systems
/// don't have those, so they point to the user's own folders there.
#[cfg(not(windows))]
fn set_app_folders() {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let user_dir = |xdg: &str, linux: &str| {
        if cfg!(target_os = "macos") {
            return home.join("Library").join("Application Support");
        }
        std::env::var_os(xdg)
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home.join(linux))
    };
    for (name, dir) in [
        ("APPDATA", user_dir("XDG_CONFIG_HOME", ".config")),
        ("LOCALAPPDATA", user_dir("XDG_DATA_HOME", ".local/share")),
    ] {
        if std::env::var_os(name).is_none() {
            std::env::set_var(name, dir);
        }
    }
}

/// WebKitGTK's DMABUF renderer needs a real graphics card. In a virtual machine the processor does its
/// work (almost twice the load while a video plays), and with NVIDIA's driver the window can stay blank.
#[cfg(target_os = "linux")]
fn configure_webkit() {
    let nvidia = std::path::Path::new("/proc/driver/nvidia/version").exists();
    if (nvidia || !has_real_graphics_card()) && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
}

/// False in virtual machines and on systems without a graphics driver.
#[cfg(target_os = "linux")]
fn has_real_graphics_card() -> bool {
    const VIRTUAL: &[&str] = &[
        "vmwgfx", "vboxvideo", "virtio_gpu", "virtio-pci", "virtio-mmio", "qxl", "bochs-drm", "cirrus",
        "cirrus-qemu", "hyperv_drm", "vgem", "vkms", "simple-framebuffer", "simpledrm",
    ];
    let Ok(cards) = std::fs::read_dir("/sys/class/drm") else { return false };
    cards.flatten().any(|card| {
        card.file_name().to_string_lossy().starts_with("renderD")
            && std::fs::read_link(card.path().join("device/driver"))
                .ok()
                .and_then(|driver| driver.file_name().map(|n| n.to_string_lossy().into_owned()))
                .is_some_and(|driver| !VIRTUAL.contains(&driver.as_str()))
    })
}

fn main() {
    // First: everything below reads these folders.
    #[cfg(not(windows))]
    set_app_folders();
    #[cfg(target_os = "linux")]
    configure_webkit();
    applog::init();
    configure_webview2_browser_args();

    // Start zero-latency local HTTP media server
    media::server::start_streaming_server();

    // Register project file associations (.hcut and .hybridcut) so Windows Explorer uses the HybridCut icon
    #[cfg(target_os = "windows")]
    {
        std::thread::spawn(|| {
            file_association::ensure_project_file_associations();
        });
    }

    let was_maximized = state::load_window_state().maximized;
    let initial_settings = state::load_settings();

    // Updates: a downloaded newer version is installed now when auto update is on (HybridCut
    // restarts by itself); leftovers of already installed versions are removed.
    updater::clean_old_updates();
    if initial_settings.auto_update {
        if let Some((version, dir)) = updater::pending_update().filter(|_| updater::CAN_INSTALL) {
            let _ = updater::install_and_restart(&version, &dir);
        }
    }
    let is_light = initial_settings.theme == "light";
    let initial_theme_class = if is_light { "light" } else { "dark" };
    let initial_color_scheme = if is_light { "light" } else { "dark" };
    let bg_color = if is_light { (208, 211, 217, 255) } else { (9, 9, 11, 255) };
    let win_theme = if is_light {
        dioxus::desktop::tao::window::Theme::Light
    } else {
        dioxus::desktop::tao::window::Theme::Dark
    };

    let mut win_builder = WindowBuilder::new()
        .with_title(format!("HybridCut v{}", env!("CARGO_PKG_VERSION")))
        .with_theme(Some(win_theme))
        .with_window_icon(load_app_window_icon())
        .with_inner_size(dioxus::desktop::LogicalSize::new(1280.0, 800.0))
        .with_min_inner_size(dioxus::desktop::LogicalSize::new(900.0, 600.0))
        .with_maximized(was_maximized);

    if !was_maximized {
        #[cfg(target_os = "windows")]
        {
            extern "system" {
                fn GetSystemMetrics(nIndex: i32) -> i32;
            }
            let sw = unsafe { GetSystemMetrics(0) }; // SM_CXSCREEN
            let sh = unsafe { GetSystemMetrics(1) }; // SM_CYSCREEN
            if sw > 0 && sh > 0 {
                let x = ((sw - 1280) / 2).max(0);
                let y = ((sh - 800) / 2).max(0);
                win_builder = win_builder.with_position(dioxus::desktop::tao::dpi::PhysicalPosition::new(x, y));
            }
        }
    }

    // Applied in the page head so the saved accent is there before the first paint (no default-color flash).
    let initial_accent = initial_settings.accent_color.clone();
    // Linux fonts are wider: at the default window size the player's buttons need this room.
    let css = if cfg!(target_os = "linux") {
        concat!(
            include_str!("../assets/style.css"),
            "\n@media (max-width: 1400px) { .hc-hud-label { display: none; } .main-tool-controls { gap: 2px; } }\n"
        )
    } else {
        include_str!("../assets/style.css")
    };
    let timeline_js = include_str!("../assets/timeline.js");
    let crop_js = include_str!("../assets/crop_overlay.js");
    let color_js = include_str!("../assets/color_grading.js");
    let context_menu_js = include_str!("../assets/context_menu.js");
    let shortcuts_js = include_str!("../assets/shortcuts.js");
    let data_dir = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("HybridCut")
        .join("WebView2");
    let _ = std::fs::create_dir_all(&data_dir);

    let server_port = media::server::SERVER_PORT.load(std::sync::atomic::Ordering::SeqCst);

    let cfg = Config::new()
        // The close button only hides the window; App decides whether to really quit
        // (it asks first when the project has unsaved changes).
        .with_close_behaviour(dioxus::desktop::WindowCloseBehaviour::LastWindowHides)
        .with_menu(None)
        .with_background_color(bg_color)
        .with_window(win_builder)
        .with_data_directory(data_dir)
        .with_custom_head(format!(
            r#"<meta name="color-scheme" content="{}">
<link rel="icon" type="image/png" href="http://127.0.0.1:{}/icon.png">
<script>document.documentElement.classList.add('{}');</script>
<script>{}</script>
<script>if (window.__applyAccentColor) window.__applyAccentColor({:?});</script>
<script>{}</script>
<script>{}</script>
<script>{}</script>
<script>{}</script>
<style>
html, body {{
    margin: 0;
    padding: 0;
    width: 100vw;
    height: 100vh;
    overflow: hidden;
    background-color: #09090b;
    color: #f4f4f5;
    color-scheme: dark;
}}
html.dark, html.dark body {{
    background-color: #09090b;
    color: #f4f4f5;
    color-scheme: dark;
}}
html.light, html.light body {{
    background-color: #d0d3d9;
    color: #0f172a;
    color-scheme: light;
}}
#hybridcut-canvas-container {{
    --container-w: 100%;
    --container-h: 100%;
    background-color: #000000 !important;
}}
#hybridcut-video-orient {{
    transition: transform 0.2s ease-out;
    transform-origin: center center;
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
}}
#hybridcut-video,
#hybridcut-freeze-canvas,
#hybridcut-initial-poster {{
    width: 100% !important;
    height: 100% !important;
    max-width: 100% !important;
    max-height: 100% !important;
    object-fit: contain !important;
    background-color: #000000;
}}
#hybridcut-play-pause-btn:active {{
    background-color: rgb(var(--accent-500-rgb)) !important;
    filter: brightness(0.8);
}}
.max-h-full {{
    max-height: 100% !important;
}}
.sidebar-transition {{
    transition: margin-left 300ms cubic-bezier(0.4, 0, 0.2, 1), opacity 300ms cubic-bezier(0.4, 0, 0.2, 1) !important;
}}
.sidebar-handle-transition {{
    transition: left 300ms cubic-bezier(0.4, 0, 0.2, 1), background-color 150ms ease, color 150ms ease !important;
}}
{}
/* Color Grading Studio Styling */
#hybridcut-color-deck {{
    position: fixed !important;
    z-index: 9999 !important;
    background-color: #14151b !important;
    color: #f4f4f5 !important;
    opacity: 1 !important;
    width: 820px !important;
    max-width: calc(100vw - 32px) !important;
}}
#hybridcut-color-deck * {{
    box-sizing: border-box;
}}
html.light #hybridcut-color-deck {{
    background-color: #dee1e6 !important;
    color: #0f172a !important;
    border-color: #aeb3bc !important;
}}
</style>"#,
            initial_color_scheme, server_port, initial_theme_class, timeline_js, initial_accent, crop_js, color_js, context_menu_js, shortcuts_js, css
        ));

    dioxus::LaunchBuilder::desktop()
        .with_cfg(cfg)
        .launch(app::App);
}
