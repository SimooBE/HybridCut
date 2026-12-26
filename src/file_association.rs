use std::path::PathBuf;
use std::sync::OnceLock;

pub const APP_ICON_ICO: &[u8] = include_bytes!("../assets/icon.ico");
pub const APP_ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");
pub const APP_LOGO_PNG: &[u8] = include_bytes!("../assets/app_logo.png");

static ICON_DATA_URL: OnceLock<String> = OnceLock::new();

pub fn get_icon_data_url() -> &'static str {
    ICON_DATA_URL.get_or_init(|| {
        format!("data:image/png;base64,{}", crate::media::cutter::to_base64(APP_LOGO_PNG))
    })
}

pub fn get_appdata_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("HybridCut")
}

pub fn ensure_persistent_icons() -> PathBuf {
    let dir = get_appdata_dir();
    let _ = std::fs::create_dir_all(&dir);

    let ico_path = dir.join("icon.ico");
    let needs_ico = !ico_path.exists()
        || std::fs::metadata(&ico_path)
            .map(|m| m.len() as usize != APP_ICON_ICO.len())
            .unwrap_or(true);
    if needs_ico {
        let _ = std::fs::write(&ico_path, APP_ICON_ICO);
    }

    let png_path = dir.join("icon.png");
    let needs_png = !png_path.exists()
        || std::fs::metadata(&png_path)
            .map(|m| m.len() as usize != APP_ICON_PNG.len())
            .unwrap_or(true);
    if needs_png {
        let _ = std::fs::write(&png_path, APP_ICON_PNG);
    }

    ico_path
}

#[cfg(target_os = "windows")]
pub fn ensure_project_file_associations() {
    use std::os::windows::process::CommandExt;

    let ico_path = ensure_persistent_icons();
    let ico_path_str = ico_path.to_string_lossy();

    let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("hybridcut.exe"));
    let exe_path_str = exe_path.to_string_lossy();

    let run_reg_add = |args: &[&str]| {
        let mut cmd = std::process::Command::new("reg");
        cmd.arg("add");
        for arg in args {
            cmd.arg(arg);
        }
        cmd.arg("/f");
        cmd.creation_flags(0x08000000);
        let _ = cmd.output();
    };

    run_reg_add(&[
        r"HKCU\Software\Classes\HybridCut.Project",
        "/ve",
        "/d",
        "HybridCut Project",
    ]);
    run_reg_add(&[
        r"HKCU\Software\Classes\HybridCut.Project",
        "/v",
        "FriendlyTypeName",
        "/d",
        "HybridCut Project File",
    ]);

    let icon_val = format!("\"{}\",0", ico_path_str);
    run_reg_add(&[
        r"HKCU\Software\Classes\HybridCut.Project\DefaultIcon",
        "/ve",
        "/d",
        &icon_val,
    ]);

    let open_val = format!("\"{}\" \"%1\"", exe_path_str);
    run_reg_add(&[
        r"HKCU\Software\Classes\HybridCut.Project\shell\open\command",
        "/ve",
        "/d",
        &open_val,
    ]);

    run_reg_add(&[
        r"HKCU\Software\Classes\.hcut",
        "/ve",
        "/d",
        "HybridCut.Project",
    ]);
    run_reg_add(&[
        r"HKCU\Software\Classes\.hcut",
        "/v",
        "Content Type",
        "/d",
        "application/json",
    ]);
    run_reg_add(&[
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.hcut\OpenWithProgids",
        "/v",
        "HybridCut.Project",
    ]);

    run_reg_add(&[
        r"HKCU\Software\Classes\.hybridcut",
        "/ve",
        "/d",
        "HybridCut.Project",
    ]);
    run_reg_add(&[
        r"HKCU\Software\Classes\.hybridcut",
        "/v",
        "Content Type",
        "/d",
        "application/json",
    ]);
    run_reg_add(&[
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.hybridcut\OpenWithProgids",
        "/v",
        "HybridCut.Project",
    ]);

    extern "system" {
        fn SHChangeNotify(
            wEventId: i32,
            uFlags: u32,
            dwItem1: *const std::ffi::c_void,
            dwItem2: *const std::ffi::c_void,
        );
    }
    const SHCNE_ASSOCCHANGED: i32 = 0x08000000;
    const SHCNF_IDLIST: u32 = 0x0000;
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
    }
}

#[cfg(not(target_os = "windows"))]
pub fn ensure_project_file_associations() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_embedded_icons_are_valid() {
        assert!(!APP_ICON_ICO.is_empty(), "Embedded ICO icon should not be empty");
        assert!(!APP_ICON_PNG.is_empty(), "Embedded PNG icon should not be empty");

        assert_eq!(&APP_ICON_PNG[0..4], &[0x89, 0x50, 0x4E, 0x47], "Valid PNG header expected");

        assert_eq!(&APP_ICON_ICO[0..4], &[0x00, 0x00, 0x01, 0x00], "Valid ICO header expected");
    }

    #[test]
    fn test_ensure_persistent_icons_creates_files() {
        let ico_path = ensure_persistent_icons();
        assert!(ico_path.exists(), "Persistent icon.ico should exist: {:?}", ico_path);
        assert!(ico_path.parent().unwrap().join("icon.png").exists(), "Persistent icon.png should exist");
    }

    #[test]
    fn test_get_icon_data_url() {
        let url = get_icon_data_url();
        assert!(url.starts_with("data:image/png;base64,"));
        assert!(url.len() > 100);
    }
}
