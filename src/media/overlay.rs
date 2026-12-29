use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use base64::Engine;

use crate::components::modals::batch_modal::probe_metadata;
use crate::media::cutter::{find_black_borders, output_frame, OutputFrame};
use crate::state::{ExportSettings, OverlayItem, OverlayKind, OverlayLayer, OverlayVideo, Segment, VideoMetadata};

const PICTURE_NAME: &str = "hybridcut_overlay_";
const KEEP_PICTURES: Duration = Duration::from_secs(7 * 24 * 60 * 60);

const RENDER: &str = r#"
    try {
        dioxus.send({ picture: await window.__hybridcutOverlay.render(ITEMS, WIDTH, HEIGHT) });
    } catch (e) {
        dioxus.send({ error: String(e && e.message ? e.message : e) });
    }
"#;

pub fn installed_fonts() -> &'static [String] {
    static FONTS: OnceLock<Vec<String>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let mut names: Vec<String> = db
            .faces()
            .filter_map(|face| face.families.first().map(|(name, _)| name.trim().to_string()))
            .filter(|name| !name.is_empty() && !name.starts_with(['.', '@']))
            .collect();
        names.sort_by_key(|name| name.to_lowercase());
        names.dedup();
        names
    })
}

fn remove_old_pictures() {
    let Ok(files) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for file in files.flatten() {
        let is_ours = file.file_name().to_string_lossy().starts_with(PICTURE_NAME);
        let is_old = || file.metadata().ok()?.modified().ok()?.elapsed().ok().map(|age| age > KEEP_PICTURES);
        if is_ours && is_old() == Some(true) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

async fn draw_picture(items: &[OverlayItem], frame: &OutputFrame) -> Result<PathBuf, String> {
    let items = serde_json::to_string(items).map_err(|e| e.to_string())?;
    let script = RENDER
        .replace("WIDTH", &frame.width.to_string())
        .replace("HEIGHT", &frame.height.to_string())
        .replace("ITEMS", &items);
    let answer = dioxus::document::eval(&script).recv::<serde_json::Value>().await.map_err(|e| format!("{e:?}"))?;
    let Some(picture) = answer["picture"].as_str() else {
        return Err(answer["error"].as_str().unwrap_or("The text and images could not be drawn.").to_string());
    };
    let bytes = base64::engine::general_purpose::STANDARD.decode(picture).map_err(|e| e.to_string())?;
    let file = std::env::temp_dir().join(format!("{PICTURE_NAME}{}_{:08x}.png", std::process::id(), fastrand::u32(..)));
    std::fs::write(&file, bytes).map_err(|e| format!("The text and images could not be saved: {e}"))?;
    Ok(file)
}

pub async fn draw_overlays(segments: &mut [Segment], settings: &ExportSettings, metadata: &VideoMetadata) -> Result<(), String> {
    if settings.multi_cut_mode == "chapters" || !segments.iter().any(|s| s.has_overlay()) {
        return Ok(());
    }
    let (mut edits, video) = (settings.clone(), metadata.clone());
    let frame = tokio::task::spawn_blocking(move || {
        remove_old_pictures();
        find_black_borders(&mut edits, &video.file_path, &video);
        output_frame(&edits, &video)
    })
    .await
    .map_err(|e| e.to_string())?;
    let mut drawn: Vec<(Vec<OverlayItem>, String)> = Vec::new();
    for seg in segments.iter_mut().filter(|s| s.has_overlay()) {
        let items = seg.overlay_items();
        if let Some(lost) = items.iter().find(|i| i.kind != OverlayKind::Text && !std::path::Path::new(&i.path).is_file()) {
            let kind = if lost.kind == OverlayKind::Video { "video" } else { "image" };
            return Err(format!("{}: This {kind} can't be found:\n{}", seg.name, lost.path));
        }
        let mut layers = Vec::new();
        for run in items.chunk_by(|a, b| a.kind != OverlayKind::Video && b.kind != OverlayKind::Video) {
            if run[0].kind == OverlayKind::Video {
                if run[0].plays_between(seg.start, seg.end) {
                    layers.push(video_layer(&run[0], &frame).await.map_err(|e| format!("{}: {e}", seg.name))?);
                }
                continue;
            }
            let path = match drawn.iter().find(|(same, _)| same == run) {
                Some((_, picture)) => picture.clone(),
                None => {
                    let file = draw_picture(run, &frame).await.map_err(|e| format!("{}: {e}", seg.name))?;
                    let picture = file.to_string_lossy().to_string();
                    drawn.push((run.to_vec(), picture.clone()));
                    picture
                }
            };
            layers.push(OverlayLayer { path, video: None });
        }
        seg.overlay_layers = Some(layers);
    }
    Ok(())
}

async fn video_layer(item: &OverlayItem, frame: &OutputFrame) -> Result<OverlayLayer, String> {
    let path = item.path.clone();
    let info = tokio::task::spawn_blocking(move || probe_metadata(&path))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|_| format!("This video can't be opened:\n{}", item.path))?;
    let even = |v: f64| (v / 2.0).round() as i64 * 2;
    let width = even(item.size * frame.width as f64).max(2);
    let height = even(width as f64 * item.height as f64 / item.width as f64).max(2);
    Ok(OverlayLayer {
        path: item.path.clone(),
        video: Some(OverlayVideo {
            start_at: item.start_at,
            left: even(item.x * frame.width as f64 - width as f64 / 2.0),
            top: even(item.y * frame.height as f64 - height as f64 / 2.0),
            width,
            height,
            opacity: item.opacity,
            turned: info.rotation.rem_euclid(360),
            sound: item.sound && info.has_audio,
        }),
    })
}

pub fn video_item(path: &str, start_at: f64, frame_shape: f64) -> Result<OverlayItem, String> {
    let info = probe_metadata(path).map_err(|_| "This video can't be opened.".to_string())?;
    let (width, height) = if info.rotation.rem_euclid(180) == 90 { (info.height, info.width) } else { (info.width, info.height) };
    let taller = frame_shape * height as f64 / width.max(1) as f64;
    let size = (0.4 / taller).min(0.25);
    Ok(OverlayItem {
        kind: OverlayKind::Video,
        path: path.to_string(),
        size,
        x: 0.98 - size / 2.0,
        y: 1.0 - 0.02 * frame_shape - size * taller / 2.0,
        start_at,
        has_sound: info.has_audio,
        width,
        height,
        duration: info.duration,
        ..Default::default()
    })
}

pub fn shown_video(path: &str, must_copy: bool) -> Result<PathBuf, String> {
    static KNOWN: Mutex<Vec<(String, bool, PathBuf)>> = Mutex::new(Vec::new());
    let known = |list: &Vec<(String, bool, PathBuf)>| list.iter().find(|(p, copy, _)| p == path && *copy == must_copy).map(|k| k.2.clone());
    if let Some(shown) = KNOWN.lock().ok().and_then(|list| known(&list)).filter(|shown| shown.is_file()) {
        return Ok(shown);
    }
    let shown = find_shown_video(path, must_copy)?;
    if let Ok(mut list) = KNOWN.lock() {
        list.retain(|(p, copy, _)| p != path || *copy != must_copy);
        list.push((path.to_string(), must_copy, shown.clone()));
    }
    Ok(shown)
}

fn find_shown_video(path: &str, must_copy: bool) -> Result<PathBuf, String> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let info = probe_metadata(path)?;
    let codec = info.video_codec.to_ascii_lowercase();
    let pix_fmt = info.streams.iter().find(|s| s.codec_type == "video").and_then(|s| s.pix_fmt.clone()).unwrap_or_default();
    let ext = std::path::Path::new(path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let is_shown = matches!(ext.as_str(), "mkv" | "webm" | "mp4" | "m4v" | "mov")
        && (matches!(codec.as_str(), "vp8" | "vp9" | "av1" | "hevc") || (codec == "h264" && matches!(pix_fmt.as_str(), "" | "yuv420p" | "yuvj420p")))
        && (!info.has_audio || matches!(info.audio_codec.to_ascii_lowercase().as_str(), "aac" | "mp3" | "opus" | "vorbis" | "flac"));
    if is_shown && !must_copy {
        return Ok(PathBuf::from(path));
    }
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let mut hasher = DefaultHasher::new();
    let changed = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    (path, info.file_size, changed).hash(&mut hasher);
    let copy = std::env::temp_dir().join(format!("{PICTURE_NAME}view_{:016x}.mp4", hasher.finish()));
    if copy.is_file() {
        return Ok(copy);
    }
    let colors = crate::media::video_colors::video_colors(path).sdr_options("bt709");
    let part = copy.with_extension("part.mp4");
    let mut cmd = std::process::Command::new(crate::media::cutter::get_ffmpeg_path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let made = cmd
        .args(["-y", "-v", "error", "-i", path, "-map", "0:V:0", "-map", "0:a:0?"])
        .args(["-vf", &format!("scale=-2:'2*trunc(min(540,ih)/2)'{colors},setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709")])
        .args(["-c:v", "libx264", "-preset", "ultrafast", "-crf", "24", "-pix_fmt", "yuv420p", "-g", "30"])
        .args(["-c:a", "aac", "-ac", "2", "-movflags", "+faststart"])
        .arg(&part)
        .output()
        .map_err(|e| e.to_string())?;
    if !made.status.success() || std::fs::rename(&part, &copy).is_err() {
        let _ = std::fs::remove_file(&part);
        return Err(String::from_utf8_lossy(&made.stderr).to_string());
    }
    Ok(copy)
}
