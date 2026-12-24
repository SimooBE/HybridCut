use std::path::PathBuf;
use std::sync::RwLock;

static CUSTOM_FFMPEG: RwLock<Option<String>> = RwLock::new(None);
static CUSTOM_FFPROBE: RwLock<Option<String>> = RwLock::new(None);

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FfmpegDetectionResult {
    pub has_ffmpeg: bool,
    pub has_ffprobe: bool,
    pub ffmpeg_path: String,
    pub ffprobe_path: String,
    pub version: String,
}

pub fn set_custom_ffmpeg_path(path: Option<String>) {
    if let Ok(mut g) = CUSTOM_FFMPEG.write() {
        *g = path.filter(|s| !s.trim().is_empty());
    }
}

pub fn set_custom_ffprobe_path(path: Option<String>) {
    if let Ok(mut g) = CUSTOM_FFPROBE.write() {
        *g = path.filter(|s| !s.trim().is_empty());
    }
}

pub fn get_custom_ffmpeg_path() -> Option<String> {
    CUSTOM_FFMPEG.read().ok().and_then(|g| g.clone())
}

pub fn get_custom_ffprobe_path() -> Option<String> {
    CUSTOM_FFPROBE.read().ok().and_then(|g| g.clone())
}

pub fn resolve_binary(name: &str) -> PathBuf {
    let filename = if cfg!(windows) && !name.ends_with(".exe") {
        format!("{}.exe", name)
    } else {
        name.to_string()
    };

    // 0. Check custom path override if set
    let custom_str = if name.starts_with("ffmpeg") {
        get_custom_ffmpeg_path()
    } else if name.starts_with("ffprobe") {
        get_custom_ffprobe_path()
    } else {
        None
    };

    if let Some(custom) = custom_str {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_dir() {
                let candidate = p.join(&filename);
                if candidate.exists() {
                    return candidate.canonicalize().unwrap_or(candidate);
                }
            } else if p.exists() {
                return p.canonicalize().unwrap_or(p);
            } else if cfg!(windows) && !trimmed.ends_with(".exe") {
                let with_exe = PathBuf::from(format!("{}.exe", trimmed));
                if with_exe.exists() {
                    return with_exe.canonicalize().unwrap_or(with_exe);
                }
            }
        }
    }

    // If ffprobe was requested without explicit override, also check in custom ffmpeg folder
    if name.starts_with("ffprobe") {
        if let Some(custom_ffmpeg) = get_custom_ffmpeg_path() {
            let trimmed = custom_ffmpeg.trim();
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                let dir = if p.is_dir() {
                    Some(p)
                } else if p.is_file() || p.exists() {
                    p.parent().map(|d| d.to_path_buf())
                } else {
                    None
                };
                if let Some(d) = dir {
                    let probe_candidate = d.join(&filename);
                    if probe_candidate.exists() {
                        return probe_candidate.canonicalize().unwrap_or(probe_candidate);
                    }
                }
            }
        }
    }

    // 1. Direct in resources/
    let p1 = PathBuf::from("resources").join(&filename);
    if p1.exists() {
        return p1.canonicalize().unwrap_or(p1);
    }

    // 2. In ../resources/ (if running from a subdirectory)
    let p2 = PathBuf::from("../resources").join(&filename);
    if p2.exists() {
        return p2.canonicalize().unwrap_or(p2);
    }

    // 3. Next to current executable or in exe/resources/ or project root
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p3 = dir.join("resources").join(&filename);
            if p3.exists() {
                return p3.canonicalize().unwrap_or(p3);
            }
            let p4 = dir.join(&filename);
            if p4.exists() {
                return p4.canonicalize().unwrap_or(p4);
            }
            // In target/debug/ or target/release/ -> check project root resources
            if let Some(target) = dir.parent() {
                if let Some(root) = target.parent() {
                    let p5 = root.join("resources").join(&filename);
                    if p5.exists() {
                        return p5.canonicalize().unwrap_or(p5);
                    }
                }
            }
        }
    }

    // 4. Default to system PATH
    PathBuf::from(&filename)
}

pub fn detect_binaries() -> FfmpegDetectionResult {
    let ffmpeg_bin = resolve_binary("ffmpeg");
    let ffprobe_bin = resolve_binary("ffprobe");

    let mut has_ffmpeg = false;
    let mut version = "Unknown".to_string();
    let mut has_ffprobe = false;

    // Test ffmpeg -version
    let mut cmd = std::process::Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd.arg("-version");
    if let Ok(output) = cmd.output() {
        if output.status.success() {
            has_ffmpeg = true;
            let stdout_str = String::from_utf8_lossy(&output.stdout);
            let first_line = stdout_str.lines().next().unwrap_or("");
            if let Some(pos) = first_line.to_lowercase().find("ffmpeg version ") {
                let rest = &first_line[pos + 15..];
                let v = rest.split_whitespace().next().unwrap_or(rest);
                version = v.to_string();
            } else if !first_line.is_empty() {
                version = first_line.chars().take(35).collect();
            }
        }
    }

    // Test ffprobe -version
    let mut cmd_probe = std::process::Command::new(&ffprobe_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd_probe.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    cmd_probe.arg("-version");
    if let Ok(output) = cmd_probe.output() {
        if output.status.success() {
            has_ffprobe = true;
        }
    }

    FfmpegDetectionResult {
        has_ffmpeg,
        has_ffprobe,
        ffmpeg_path: ffmpeg_bin.to_string_lossy().to_string(),
        ffprobe_path: ffprobe_bin.to_string_lossy().to_string(),
        version,
    }
}

pub fn detect_binaries_fast() -> FfmpegDetectionResult {
    let ffmpeg_bin = resolve_binary("ffmpeg");
    let ffprobe_bin = resolve_binary("ffprobe");
    if ffmpeg_bin.is_file() && ffprobe_bin.is_file() {
        FfmpegDetectionResult {
            has_ffmpeg: true,
            has_ffprobe: true,
            ffmpeg_path: ffmpeg_bin.to_string_lossy().to_string(),
            ffprobe_path: ffprobe_bin.to_string_lossy().to_string(),
            version: "Bundled".to_string(),
        }
    } else {
        detect_binaries()
    }
}
