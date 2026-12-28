use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use base64::Engine;

use crate::media::cutter::{find_black_borders, output_frame, OutputFrame};
use crate::state::{ExportSettings, OverlayItem, OverlayKind, Segment, VideoMetadata};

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
    if let Some(lost) = items.iter().find(|i| i.kind == OverlayKind::Image && !std::path::Path::new(&i.path).is_file()) {
        return Err(format!("This image can't be found:\n{}", lost.path));
    }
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
        let picture = match drawn.iter().find(|(same, _)| *same == items) {
            Some((_, picture)) => picture.clone(),
            None => {
                let file = draw_picture(&items, &frame).await.map_err(|e| format!("{}: {e}", seg.name))?;
                let picture = file.to_string_lossy().to_string();
                drawn.push((items, picture.clone()));
                picture
            }
        };
        seg.overlay_picture = Some(picture);
    }
    Ok(())
}
