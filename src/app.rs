use dioxus::document::eval;
use dioxus::html::HasFileData;
use dioxus::prelude::*;
use crate::components::modals::settings_modal::types::{shortcut_pairs, CUSTOM_SHORTCUTS};
use crate::components::cut_list::CutList;
use crate::components::export_panel::ExportModal;
use crate::components::header::Header;
use crate::components::quick_export::QuickExport;
use crate::components::missing_ffmpeg_screen::MissingFfmpegScreen;
use crate::components::modals::alert_modal::{AppendProgressModal, ChapterImportModal, CloseConfirmModal, MissingMediaModal, ThemedAlertModal};
use crate::components::modals::clips_modal::ClipsModal;
use crate::components::modals::command_history_modal::CommandHistoryModal;
use crate::components::modals::help_modal::HelpModal;
use crate::components::modals::open_url_modal::OpenUrlModal;
use crate::components::modals::queue_modal::QueueModal;
use crate::components::modals::quick_actions_modal::QuickActionsModal;
use crate::components::modals::remove_clips_modal::RemoveClipsModal;
use crate::components::modals::settings_modal::SettingsModal;
use crate::components::modals::update_modal::UpdateModal;
use crate::components::modals::report_problem_modal::ReportProblemModal;
use crate::components::modals::export_clip_list_modal::ExportClipListModal;
use crate::components::modals::batch_modal::BatchModal;
use crate::components::timecode_display::TimecodeDisplay;
use crate::components::timeline::Timeline;
use crate::components::video_player::VideoPlayer;
use crate::media::probe::probe_video;
use crate::state::{
    add_recent_item_to_list, get_clip_color,
    load_recent_items, CutJob, ExportSettings, HelpModalType, ModalType, ProjectData, RecentItem, Segment,
    ChapterMetadata, StreamMetadata, ThumbnailItem, ToastNotification, VideoMetadata,
};
use std::collections::HashSet;
use crate::time_utils::format_compact_timecode;
use std::path::Path;

fn set_toast(_message: String, _is_error: bool, _toast: Signal<Option<ToastNotification>>) {
    // Notification messages are turned off.
}

/// Append progress box: shared so opening a project can rebuild its joined video with it.
pub static APPEND_PROGRESS: GlobalSignal<Option<f64>> = Signal::global(|| None);
pub static APPEND_NOTE: GlobalSignal<String> = Signal::global(String::new);

/// The project as last saved or opened (see `project_fingerprint`); None until known.
/// Unsaved changes = the current project differs from this.
pub static SAVED_PROJECT_STATE: GlobalSignal<Option<String>> = Signal::global(|| None);

/// Autosave's "save now", so opening another video or project first saves the open one's last edits.
pub static SAVE_OPEN_PROJECT: GlobalSignal<Option<Callback<(), bool>>> = Signal::global(|| None);

fn save_open_project_now() {
    let cb = *SAVE_OPEN_PROJECT.peek();
    if let Some(cb) = cb {
        cb.call(());
    }
}

/// Everything the user edits that a project file keeps: clips and the picture edits.
fn project_fingerprint(
    segments: &[Segment],
    rotate_deg: i32,
    flip: &str,
    crop_mode: &str,
    crop_position: f64,
    custom_crop: &Option<crate::state::CropRect>,
    color_grade: &crate::state::ColorGradeSettings,
) -> String {
    serde_json::json!([segments, rotate_deg, flip, crop_mode, crop_position, custom_crop, color_grade]).to_string()
}

#[derive(Clone)]
struct ChapterImportPrompt {
    chapters: Vec<ChapterMetadata>,
    duration: f64,
}

/// Replaces the clips with one clip per chapter. Returns false when no chapter was usable.
fn import_chapters_as_clips(
    prompt: &ChapterImportPrompt,
    mut segments: Signal<Vec<Segment>>,
    mut active_segment_id: Signal<Option<String>>,
    mut selected_segment_ids: Signal<Vec<String>>,
    mut current_time: Signal<f64>,
) -> bool {
    let imported: Vec<Segment> = prompt.chapters.iter().enumerate().filter_map(|(index, chapter)| {
        let start = chapter.start.clamp(0.0, prompt.duration);
        let end = chapter.end.clamp(start, prompt.duration);
        if end <= start + 0.001 {
            return None;
        }
        let title = if chapter.title.trim().is_empty() {
            format!("Chapter {}", index + 1)
        } else {
            chapter.title.clone()
        };
        Some(Segment::new(
            &format!("chapter-{}-{}", chapter.id, index + 1),
            &title,
            start,
            end,
            get_clip_color(index),
        ))
    }).collect();

    if let Some(first) = imported.first() {
        current_time.set(first.start);
        active_segment_id.set(Some(first.id.clone()));
        selected_segment_ids.set(vec![first.id.clone()]);
        segments.set(imported);
        true
    } else {
        false
    }
}

#[derive(Clone)]
struct MissingMediaPrompt {
    proj_path: String,
    proj_name: String,
    missing_media_path: String,
    project_data: ProjectData,
}

async fn load_video_path(
    path_str: String,
    mut metadata: Signal<Option<VideoMetadata>>,
    mut current_time: Signal<f64>,
    mut is_playing: Signal<bool>,
    mut segments: Signal<Vec<Segment>>,
    mut active_segment_id: Signal<Option<String>>,
    mut current_project_path: Signal<Option<String>>,
    mut chapter_import_prompt: Signal<Option<ChapterImportPrompt>>,
    _recent_items: Signal<Vec<RecentItem>>,
    toast: Signal<Option<ToastNotification>>,
    mut alert_dialog: Signal<Option<(String, String, Option<String>)>>,
) {
    let probe_target = path_str.clone();
    let poster_target = path_str.clone();
    let (probe_res, poster_res) = tokio::join!(
        tokio::task::spawn_blocking(move || probe_video(&probe_target)),
        tokio::time::timeout(
            std::time::Duration::from_millis(250),
            tokio::task::spawn_blocking(move || {
                crate::media::server::extract_initial_poster_data_url(&poster_target, 0.0)
            }),
        )
    );
    let initial_poster = poster_res.ok().and_then(|r| r.ok()).flatten();

    match probe_res {
        Ok(Ok(probe)) => {
            let path_buf = Path::new(&path_str);
            let ext = path_buf
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();

            let mut vid_codec = "none".to_string();
            let mut vid_pix_fmt = String::new();
            let mut found_video = false;
            let mut aud_codec = "none".to_string();
            let mut width = 1920;
            let mut height = 1080;
            let mut fps = 30.0;
            let mut has_audio = false;
            let mut has_cover = false;

            let streams: Vec<StreamMetadata> = probe
                .streams
                .into_iter()
                .map(|s| {
                    if s.codec_type == "video" && s.is_attached_pic {
                        has_cover = true;
                    }
                    if s.codec_type == "video" && !s.is_attached_pic && !found_video {
                        found_video = true;
                        vid_codec = s.codec_name.clone();
                        vid_pix_fmt = s.pix_fmt.clone().unwrap_or_default();
                        width = s.width.unwrap_or(1920);
                        height = s.height.unwrap_or(1080);
                        fps = s.fps.unwrap_or(30.0);
                    }
                    if s.codec_type == "audio" {
                        has_audio = true;
                        if aud_codec == "none" {
                            aud_codec = s.codec_name.clone();
                        }
                    }
                    StreamMetadata {
                        index: s.index,
                        codec_name: s.codec_name,
                        codec_type: s.codec_type,
                        width: s.width,
                        height: s.height,
                        fps: s.fps,
                        channels: s.channels,
                        sample_rate: s.sample_rate,
                        language: s.language,
                        title: s.title,
                        is_default: s.is_default,
                        is_forced: s.is_forced,
                        pix_fmt: s.pix_fmt,
                    }
                })
                .collect();

            let is_non_native = crate::media::probe::is_media_non_native(
                &ext,
                &probe.format_name,
                &vid_codec,
                &vid_pix_fmt,
                &aud_codec,
                has_audio,
            );

            let dur = probe.duration.max(0.1);
            let file_name = probe.file_name.clone();
            let chapters: Vec<crate::state::ChapterMetadata> = probe
                .chapters
                .into_iter()
                .map(|c| crate::state::ChapterMetadata {
                    id: c.id,
                    start: c.start,
                    end: c.end,
                    title: c.title,
                })
                .collect();

            let meta = VideoMetadata {
                file_path: path_str.clone(),
                file_name: file_name.clone(),
                file_size: probe.file_size,
                format_name: probe.format_name,
                duration: dur,
                width,
                height,
                fps,
                video_codec: vid_codec,
                audio_codec: aud_codec,
                has_audio,
                is_non_native,
                streams,
                chapters: chapters.clone(),
                keyframes: Vec::new(),
                is_vfr: probe.is_vfr,
                vfr_reason: probe.vfr_reason.clone(),
                declared_fps: Some(probe.declared_fps),
                avg_fps: Some(probe.avg_fps),
                rotation: probe.rotation,
                has_cover,
                initial_poster: if found_video { initial_poster } else { None },
            };

            save_open_project_now();
            metadata.set(Some(meta));
            current_time.set(0.0);
            is_playing.set(false);
            current_project_path.set(None);

            // Background VFR packet timing analysis
            // Deferred briefly so initial video frame decode has exclusive CPU/disk priority
            if !probe.is_vfr {
                let bg_path = path_str.clone();
                let check_path = bg_path.clone();
                let dec_fps = probe.declared_fps;
                let a_fps = probe.avg_fps;
                let mut bg_meta = metadata;
                spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                    let still_loaded = bg_meta
                        .peek()
                        .as_ref()
                        .map(|m| m.file_path == bg_path)
                        .unwrap_or(false);
                    if !still_loaded {
                        return;
                    }
                    let res = tokio::task::spawn_blocking(move || {
                        crate::media::probe::analyze_framerate_stability(&check_path, dec_fps, a_fps)
                    })
                    .await;
                    if let Ok((true, Some(reason))) = res {
                        let cur_opt = bg_meta.peek().clone();
                        if let Some(cur) = cur_opt {
                            if cur.file_path == bg_path {
                                let mut updated = cur;
                                updated.is_vfr = true;
                                updated.vfr_reason = Some(reason);
                                bg_meta.set(Some(updated));
                            }
                        }
                    }
                });
            }

            let _ = dioxus::document::eval(
                "if (window.__hybridcutTimeline && window.__hybridcutTimeline.resetForNewMedia) { window.__hybridcutTimeline.resetForNewMedia(); }",
            );

            let initial_seg = Segment::new("seg-1", "Clip 1", 0.0, dur, get_clip_color(0));
            segments.set(vec![initial_seg]);
            active_segment_id.set(Some("seg-1".to_string()));

            let valid_chapters: Vec<ChapterMetadata> = chapters
                .into_iter()
                .filter(|chapter| chapter.end > chapter.start + 0.001)
                .collect();
            if !valid_chapters.is_empty() {
                chapter_import_prompt.set(Some(ChapterImportPrompt {
                    chapters: valid_chapters,
                    duration: dur,
                }));
            } else {
                chapter_import_prompt.set(None);
            }

            crate::media::command_log::clear_all_commands();

            set_toast(format!("Loaded: {}", file_name), false, toast);
        }
        Ok(Err(err)) => {
            eprintln!("Failed to probe video: {}", err);
            alert_dialog.set(Some((
                "Failed to Open Video".to_string(),
                format!("HybridCut could not probe or read the media file:\n\n{}", err),
                None,
            )));
        }
        Err(e) => {
            eprintln!("Task execution error: {}", e);
            alert_dialog.set(Some((
                "Task Error".to_string(),
                format!("An unexpected task error occurred while probing the video:\n\n{}", e),
                None,
            )));
        }
    }
}

async fn load_project_with_data(
    proj_path: String,
    proj: ProjectData,
    was_relinked: bool,
    mut metadata: Signal<Option<VideoMetadata>>,
    mut current_time: Signal<f64>,
    mut is_playing: Signal<bool>,
    mut segments: Signal<Vec<Segment>>,
    mut active_segment_id: Signal<Option<String>>,
    mut current_project_path: Signal<Option<String>>,
    mut output_container: Signal<String>,
    mut output_dir: Signal<String>,
    mut rotate_deg: Signal<i32>,
    mut flip_mode: Signal<String>,
    mut crop_mode: Signal<String>,
    mut export_settings: Signal<ExportSettings>,
    mut recent_items: Signal<Vec<RecentItem>>,
    toast: Signal<Option<ToastNotification>>,
    mut alert_dialog: Signal<Option<(String, String, Option<String>)>>,
) {
    let m_path = proj.media_path.clone();
    let poster_path = proj.media_path.clone();
    let poster_time = proj.current_time.max(0.0);
    let (probe_res, poster_res) = tokio::join!(
        tokio::task::spawn_blocking(move || probe_video(&m_path)),
        tokio::time::timeout(
            std::time::Duration::from_millis(250),
            tokio::task::spawn_blocking(move || {
                crate::media::server::extract_initial_poster_data_url(&poster_path, poster_time)
            }),
        )
    );
    let initial_poster = poster_res.ok().and_then(|r| r.ok()).flatten();

    match probe_res {
        Ok(Ok(probe)) => {
            let path_buf = Path::new(&proj.media_path);
            let ext = path_buf
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();

            let mut vid_codec = "none".to_string();
            let mut vid_pix_fmt = String::new();
            let mut found_video = false;
            let mut aud_codec = "none".to_string();
            let mut width = 1920;
            let mut height = 1080;
            let mut fps = 30.0;
            let mut has_audio = false;
            let mut has_cover = false;

            let streams: Vec<StreamMetadata> = probe
                .streams
                .into_iter()
                .map(|s| {
                    if s.codec_type == "video" && s.is_attached_pic {
                        has_cover = true;
                    }
                    if s.codec_type == "video" && !s.is_attached_pic && !found_video {
                        found_video = true;
                        vid_codec = s.codec_name.clone();
                        vid_pix_fmt = s.pix_fmt.clone().unwrap_or_default();
                        width = s.width.unwrap_or(1920);
                        height = s.height.unwrap_or(1080);
                        fps = s.fps.unwrap_or(30.0);
                    }
                    if s.codec_type == "audio" {
                        has_audio = true;
                        if aud_codec == "none" {
                            aud_codec = s.codec_name.clone();
                        }
                    }
                    StreamMetadata {
                        index: s.index,
                        codec_name: s.codec_name,
                        codec_type: s.codec_type,
                        width: s.width,
                        height: s.height,
                        fps: s.fps,
                        channels: s.channels,
                        sample_rate: s.sample_rate,
                        language: s.language,
                        title: s.title,
                        is_default: s.is_default,
                        is_forced: s.is_forced,
                        pix_fmt: s.pix_fmt,
                    }
                })
                .collect();

            let is_non_native = crate::media::probe::is_media_non_native(
                &ext,
                &probe.format_name,
                &vid_codec,
                &vid_pix_fmt,
                &aud_codec,
                has_audio,
            );

            let dur = probe.duration.max(0.1);
            let chapters: Vec<crate::state::ChapterMetadata> = probe
                .chapters
                .into_iter()
                .map(|c| crate::state::ChapterMetadata {
                    id: c.id,
                    start: c.start,
                    end: c.end,
                    title: c.title,
                })
                .collect();

            let meta = VideoMetadata {
                file_path: proj.media_path.clone(),
                file_name: probe.file_name,
                file_size: probe.file_size,
                format_name: probe.format_name,
                duration: dur,
                width,
                height,
                fps,
                video_codec: vid_codec,
                audio_codec: aud_codec,
                has_audio,
                is_non_native,
                streams,
                chapters,
                keyframes: Vec::new(),
                is_vfr: probe.is_vfr,
                vfr_reason: probe.vfr_reason.clone(),
                declared_fps: Some(probe.declared_fps),
                avg_fps: Some(probe.avg_fps),
                rotation: probe.rotation,
                has_cover,
                initial_poster: if found_video { initial_poster } else { None },
            };

            let target_time = proj.current_time.clamp(0.0, dur);

            save_open_project_now();
            metadata.set(Some(meta));

            // Background VFR packet timing analysis
            // Deferred briefly so initial video frame decode has exclusive CPU/disk priority
            if !probe.is_vfr {
                let bg_path = proj.media_path.clone();
                let check_path = bg_path.clone();
                let dec_fps = probe.declared_fps;
                let a_fps = probe.avg_fps;
                let mut bg_meta = metadata;
                spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                    let still_loaded = bg_meta
                        .peek()
                        .as_ref()
                        .map(|m| m.file_path == bg_path)
                        .unwrap_or(false);
                    if !still_loaded {
                        return;
                    }
                    let res = tokio::task::spawn_blocking(move || {
                        crate::media::probe::analyze_framerate_stability(&check_path, dec_fps, a_fps)
                    })
                    .await;
                    if let Ok((true, Some(reason))) = res {
                        let cur_opt = bg_meta.peek().clone();
                        if let Some(cur) = cur_opt {
                            if cur.file_path == bg_path {
                                let mut updated = cur;
                                updated.is_vfr = true;
                                updated.vfr_reason = Some(reason);
                                bg_meta.set(Some(updated));
                            }
                        }
                    }
                });
            }

            current_time.set(target_time);
            is_playing.set(false);
            segments.set(proj.segments.clone());
            active_segment_id.set(proj.active_segment_id.clone());
            output_container.set(proj.output_container.clone());
            output_dir.set(proj.output_dir.clone());
            rotate_deg.set(proj.rotate_deg);
            flip_mode.set(proj.flip.clone());
            crop_mode.set(proj.crop_mode.clone());
            {
                let mut es = export_settings.write();
                es.aspect_ratio_crop = proj.crop_mode.clone();
                es.crop_position = proj.crop_position;
                es.custom_crop = proj.custom_crop.clone();
                es.color_grade = proj.color_grade.clone();
                if proj.color_grade.is_active() && es.mode != "accurate" {
                    es.mode = "accurate".to_string();
                    if es.audio_action == "copy" {
                        es.audio_action = "aac".to_string();
                    }
                }
            }
            current_project_path.set(Some(proj_path.clone()));

            let proj_name = Path::new(&proj_path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("project");

            let mut rec = recent_items.read().clone();
            add_recent_item_to_list(&proj_path, proj_name, true, &mut rec);
            recent_items.set(rec);

            // Restore exact saved timeline frame on player & timeline
            let seek_js = format!(
                r#"
                window.__pendingProjectSeek = {:.4};
                if (window.__hybridcutTimeline) {{
                    if (window.__hybridcutTimeline.resetForNewMedia) {{
                        window.__hybridcutTimeline.resetForNewMedia();
                    }}
                    window.__hybridcutTimeline.duration = {:.4};
                    window.__hybridcutTimeline.fps = {:.4};
                    if (window.__hybridcutTimeline.setInitialSeek) {{
                        window.__hybridcutTimeline.setInitialSeek({:.4});
                    }} else {{
                        window.__hybridcutTimeline.updateUiPlayhead({:.4});
                    }}
                }} else {{
                    var v = document.getElementById('hybridcut-video');
                    if (v) {{
                        if (v.readyState >= 1) {{
                            try {{ v.currentTime = {:.4}; }} catch(e) {{}}
                        }} else {{
                            var onReady = function() {{
                                try {{ v.currentTime = {:.4}; }} catch(e) {{}}
                                v.removeEventListener('loadedmetadata', onReady);
                                v.removeEventListener('canplay', onReady);
                            }};
                            v.addEventListener('loadedmetadata', onReady);
                            v.addEventListener('canplay', onReady);
                        }}
                    }}
                }}
                "#,
                target_time, dur, fps, target_time, target_time, target_time, target_time
            );
            let _ = dioxus::document::eval(&seek_js);

            if was_relinked {
                let p_path = proj_path.clone();
                let r_clone = recent_items.clone();
                let t_clone = toast.clone();
                let es_clone = export_settings.read().clone();
                let _ = save_project_file(
                    &p_path,
                    &proj.media_path,
                    target_time,
                    segments.read().clone(),
                    active_segment_id.read().clone(),
                    output_container.read().clone(),
                    output_dir.read().clone(),
                    *rotate_deg.read(),
                    flip_mode.read().clone(),
                    crop_mode.read().clone(),
                    es_clone.crop_position,
                    es_clone.custom_crop,
                    es_clone.color_grade.clone(),
                    r_clone,
                    t_clone,
                );
            }

            set_toast(format!("Opened project: {}", proj_name), false, toast);
        }
        Ok(Err(e)) => {
            eprintln!("Failed to probe project media: {}", e);
            alert_dialog.set(Some((
                "Failed to Probe Media".to_string(),
                format!("Could not probe media file '{}':\n\n{}", proj.media_path, e),
                None,
            )));
        }
        Err(e) => {
            eprintln!("Task execution error: {}", e);
            alert_dialog.set(Some((
                "Task Error".to_string(),
                format!("Task execution error while probing media:\n\n{}", e),
                None,
            )));
        }
    }
}

async fn load_project_file(
    proj_path: String,
    metadata: Signal<Option<VideoMetadata>>,
    current_time: Signal<f64>,
    is_playing: Signal<bool>,
    segments: Signal<Vec<Segment>>,
    active_segment_id: Signal<Option<String>>,
    current_project_path: Signal<Option<String>>,
    output_container: Signal<String>,
    output_dir: Signal<String>,
    rotate_deg: Signal<i32>,
    flip_mode: Signal<String>,
    crop_mode: Signal<String>,
    export_settings: Signal<ExportSettings>,
    recent_items: Signal<Vec<RecentItem>>,
    toast: Signal<Option<ToastNotification>>,
    mut alert_dialog: Signal<Option<(String, String, Option<String>)>>,
    mut missing_media_prompt: Signal<Option<MissingMediaPrompt>>,
) {
    let p_clone = proj_path.clone();
    let read_res = tokio::task::spawn_blocking(move || std::fs::read_to_string(&p_clone)).await;

    match read_res {
        Ok(Ok(content)) => match serde_json::from_str::<ProjectData>(&content) {
            Ok(mut proj) => {
                proj.normalize();

                // The project's video was made by appending files and the joined video is gone
                // (it lives in HybridCut's own folder and is removed on close): join them again.
                if let Some(sources) = proj.append_sources.clone().filter(|s| s.len() >= 2) {
                    if !Path::new(&proj.media_path).exists() {
                        if let Some(missing) = sources.iter().find(|p| !Path::new(p.as_str()).exists()) {
                            alert_dialog.set(Some((
                                "Could not rebuild the video".to_string(),
                                format!(
                                    "This project joins several videos, and one of them is missing:\n\n{}\n\nPut it back in that folder, then open the project again.",
                                    missing
                                ),
                                None,
                            )));
                            return;
                        }
                        let mut progress = APPEND_PROGRESS.signal();
                        let mut note = APPEND_NOTE.signal();
                        note.set("Checking the files...".to_string());
                        progress.set(Some(0.0));
                        let (b, o) = (sources[0].clone(), sources[1..].to_vec());
                        let (b2, o2) = (b.clone(), o.clone());
                        let check = tokio::task::spawn_blocking(move || crate::media::cutter::check_append(&b2, &o2)).await;
                        let reencode = match check {
                            Ok(Ok(None)) => {
                                note.set("Rebuilding this project's joined video. The files match, so it's joined without re-encoding.".to_string());
                                false
                            }
                            Ok(Ok(Some(why))) => {
                                note.set(format!("Rebuilding this project's joined video by re-encoding. {}.", why));
                                true
                            }
                            Ok(Err(e)) => {
                                progress.set(None);
                                alert_dialog.set(Some(("Could not rebuild the video".to_string(), e, None)));
                                return;
                            }
                            Err(e) => {
                                progress.set(None);
                                alert_dialog.set(Some(("Could not rebuild the video".to_string(), e.to_string(), None)));
                                return;
                            }
                        };
                        let settings = export_settings.read().clone();
                        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<f64>();
                        let handle = tokio::task::spawn_blocking(move || {
                            crate::media::cutter::append_videos(&b, &o, reencode, &settings, move |pct| {
                                let _ = tx.send(pct);
                            })
                        });
                        while let Some(pct) = rx.recv().await {
                            progress.set(Some(pct));
                        }
                        let res = handle.await;
                        progress.set(None);
                        match res {
                            Ok(Ok(r)) => proj.media_path = r.output_path,
                            Ok(Err(e)) => {
                                if e != "Job was cancelled" {
                                    alert_dialog.set(Some(("Could not rebuild the video".to_string(), e, None)));
                                }
                                return;
                            }
                            Err(e) => {
                                alert_dialog.set(Some(("Could not rebuild the video".to_string(), e.to_string(), None)));
                                return;
                            }
                        }
                    }
                }

                let original_media_path = proj.media_path.clone();

                let is_url = proj.media_path.starts_with("http://")
                    || proj.media_path.starts_with("https://");

                let mut resolved_media_path = proj.media_path.clone();
                let mut media_exists = is_url
                    || (!resolved_media_path.is_empty()
                        && Path::new(&resolved_media_path).exists());

                // Fallback: Check sibling files in the same directory as the project file (.hcut)
                if !media_exists && !is_url {
                    if let Some(proj_dir) = Path::new(&proj_path).parent() {
                        if let Some(file_name) = Path::new(&proj.media_path).file_name() {
                            let sibling = proj_dir.join(file_name);
                            if sibling.exists() {
                                resolved_media_path = sibling.to_string_lossy().to_string();
                                media_exists = true;
                            }
                        }
                        if !media_exists {
                            let rel_candidate = proj_dir.join(&proj.media_path);
                            if rel_candidate.exists() {
                                resolved_media_path = rel_candidate.to_string_lossy().to_string();
                                media_exists = true;
                            }
                        }
                    }
                }

                if !media_exists && !is_url {
                    let proj_name = Path::new(&proj_path)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("project")
                        .to_string();

                    missing_media_prompt.set(Some(MissingMediaPrompt {
                        proj_path: proj_path.clone(),
                        proj_name,
                        missing_media_path: original_media_path,
                        project_data: proj,
                    }));
                    return;
                }

                let was_relinked = resolved_media_path != original_media_path;
                proj.media_path = resolved_media_path;

                load_project_with_data(
                    proj_path,
                    proj,
                    was_relinked,
                    metadata,
                    current_time,
                    is_playing,
                    segments,
                    active_segment_id,
                    current_project_path,
                    output_container,
                    output_dir,
                    rotate_deg,
                    flip_mode,
                    crop_mode,
                    export_settings,
                    recent_items,
                    toast,
                    alert_dialog,
                )
                .await;
            }
            Err(e) => {
                eprintln!("Invalid project JSON: {}", e);
                alert_dialog.set(Some((
                    "Invalid Project File".to_string(),
                    format!("The project file contains invalid data and could not be loaded:\n\n{}", e),
                    None,
                )));
            }
        },
        Ok(Err(e)) => {
            eprintln!("Could not read project file: {}", e);
            alert_dialog.set(Some((
                "Could Not Read Project File".to_string(),
                format!("Failed to read project file:\n\n{}", e),
                None,
            )));
        }
        Err(e) => {
            eprintln!("Task execution error: {}", e);
            alert_dialog.set(Some((
                "Task Error".to_string(),
                format!("Task execution error while reading project file:\n\n{}", e),
                None,
            )));
        }
    }
}

/// Saves the project file and adds it to Recent.
#[allow(clippy::too_many_arguments)]
fn save_project_file(
    proj_path: &str,
    media_path: &str,
    current_time: f64,
    segments: Vec<Segment>,
    active_segment_id: Option<String>,
    output_container: String,
    output_dir: String,
    rotate_deg: i32,
    flip: String,
    crop_mode: String,
    crop_position: f64,
    custom_crop: Option<crate::state::CropRect>,
    color_grade: crate::state::ColorGradeSettings,
    recent_items: Signal<Vec<RecentItem>>,
    toast: Signal<Option<ToastNotification>>,
) -> bool {
    save_project_file_to(
        proj_path, media_path, current_time, segments, active_segment_id, output_container, output_dir,
        rotate_deg, flip, crop_mode, crop_position, custom_crop, color_grade, recent_items, toast, true,
    )
}

/// Saves the project file; `add_to_recent` false for autosave (the video is already in Recent).
#[allow(clippy::too_many_arguments)]
fn save_project_file_to(
    proj_path: &str,
    media_path: &str,
    current_time: f64,
    segments: Vec<Segment>,
    active_segment_id: Option<String>,
    output_container: String,
    output_dir: String,
    rotate_deg: i32,
    flip: String,
    crop_mode: String,
    crop_position: f64,
    custom_crop: Option<crate::state::CropRect>,
    color_grade: crate::state::ColorGradeSettings,
    mut recent_items: Signal<Vec<RecentItem>>,
    toast: Signal<Option<ToastNotification>>,
    add_to_recent: bool,
) -> bool {
    let fingerprint = project_fingerprint(
        &segments,
        rotate_deg,
        &flip,
        &crop_mode,
        crop_position,
        &custom_crop,
        &color_grade,
    );
    let mut exp = serde_json::Map::new();
    exp.insert("outputDirectory".to_string(), serde_json::Value::String(output_dir.clone()));
    exp.insert("outputContainer".to_string(), serde_json::Value::String(output_container.clone()));
    exp.insert("rotateDeg".to_string(), serde_json::json!(rotate_deg));
    exp.insert("flip".to_string(), serde_json::Value::String(flip.clone()));
    exp.insert("cropMode".to_string(), serde_json::Value::String(crop_mode.clone()));
    exp.insert("cropPosition".to_string(), serde_json::json!(crop_position));
    if let Some(ref cc) = custom_crop {
        exp.insert("customCrop".to_string(), serde_json::to_value(cc).unwrap_or(serde_json::Value::Null));
    }
    if color_grade.is_active() {
        exp.insert("colorGrade".to_string(), serde_json::to_value(&color_grade).unwrap_or(serde_json::Value::Null));
    }

    let proj = ProjectData {
        version: 1,
        media_path: media_path.to_string(),
        current_time,
        segments,
        active_segment_id,
        output_container,
        output_dir,
        rotate_deg,
        flip,
        crop_mode,
        crop_position,
        custom_crop,
        color_grade,
        export_settings: Some(serde_json::Value::Object(exp)),
        append_sources: crate::media::cutter::append_sources_for(media_path),
    };

    match serde_json::to_string_pretty(&proj) {
        Ok(json) => match std::fs::write(proj_path, json) {
            Ok(_) => {
                *SAVED_PROJECT_STATE.write() = Some(fingerprint);
                let name = Path::new(proj_path)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(proj_path);
                if add_to_recent {
                    let mut rec = recent_items.read().clone();
                    add_recent_item_to_list(proj_path, name, true, &mut rec);
                    recent_items.set(rec);
                }
                set_toast(format!("Project saved: {}", name), false, toast);
                #[cfg(target_os = "windows")]
                std::thread::spawn(|| {
                    crate::file_association::ensure_project_file_associations();
                });
                true
            }
            Err(e) => {
                set_toast(format!("Failed to write project file: {}", e), true, toast);
                false
            }
        },
        Err(e) => {
            set_toast(format!("Failed to serialize project: {}", e), true, toast);
            false
        }
    }
}

fn record_history_fn(
    segments: Signal<Vec<Segment>>,
    mut history_past: Signal<Vec<Vec<Segment>>>,
    mut history_future: Signal<Vec<Vec<Segment>>>,
) {
    let cur = segments.read().clone();
    let mut past = history_past.read().clone();
    if past.len() >= 50 {
        past.remove(0);
    }
    past.push(cur);
    history_past.set(past);
    history_future.set(Vec::new());
}

fn add_multiple_segments_fn(
    new_clips: Vec<Segment>,
    mut segments: Signal<Vec<Segment>>,
    mut active_segment_id: Signal<Option<String>>,
    mut selected_segment_ids: Signal<Vec<String>>,
    mut current_time: Signal<f64>,
    metadata: Signal<Option<VideoMetadata>>,
    history_past: Signal<Vec<Vec<Segment>>>,
    history_future: Signal<Vec<Vec<Segment>>>,
) {
    if new_clips.is_empty() {
        return;
    }
    record_history_fn(segments, history_past, history_future);
    let cur_segs = segments.read().clone();
    let dur = metadata.read().as_ref().map(|m| m.duration).unwrap_or(0.0);
    let is_full_video_clip = |s: &Segment| -> bool {
        dur > 0.0 && s.start <= 0.05 && s.end >= dur - 0.1
    };
    let remaining: Vec<Segment> = if cur_segs.len() == 1 && is_full_video_clip(&cur_segs[0]) {
        Vec::new()
    } else {
        cur_segs
    };
    let mut final_segs = remaining;
    let first_pasted_id = new_clips[0].id.clone();
    let first_pasted_start = new_clips[0].start;
    final_segs.extend(new_clips);
    active_segment_id.set(Some(first_pasted_id.clone()));
    selected_segment_ids.set(vec![first_pasted_id]);
    current_time.set(first_pasted_start);
    segments.set(final_segs);
}

fn open_file_dialog(
    metadata: Signal<Option<VideoMetadata>>,
    current_time: Signal<f64>,
    is_playing: Signal<bool>,
    segments: Signal<Vec<Segment>>,
    active_segment_id: Signal<Option<String>>,
    current_project_path: Signal<Option<String>>,
    output_container: Signal<String>,
    output_dir: Signal<String>,
    rotate_deg: Signal<i32>,
    flip_mode: Signal<String>,
    crop_mode: Signal<String>,
    export_settings: Signal<ExportSettings>,
    recent_items: Signal<Vec<RecentItem>>,
    toast: Signal<Option<ToastNotification>>,
    chapter_import_prompt: Signal<Option<ChapterImportPrompt>>,
    alert_dialog: Signal<Option<(String, String, Option<String>)>>,
    missing_media_prompt: Signal<Option<MissingMediaPrompt>>,
) {
    spawn(async move {
        let file = rfd::AsyncFileDialog::new()
            .add_filter(
                "Video / Media Files",
                &[
                    "mp4", "mkv", "avi", "mov", "wmv", "webm", "flv", "ts", "m4v", "prores",
                    "mp3", "wav", "aac", "m4a", "flac", "ogg", "opus",
                ],
            )
            .add_filter("HybridCut Project", &["hcut", "hybridcut", "json"])
            .add_filter("All Files", &["*"])
            .pick_file()
            .await;

        if let Some(handle) = file {
            let path_str = handle.path().to_string_lossy().to_string();
            let lower = path_str.to_lowercase();
            if lower.ends_with(".hcut") || lower.ends_with(".hybridcut") {
                load_project_file(
                    path_str,
                    metadata,
                    current_time,
                    is_playing,
                    segments,
                    active_segment_id,
                    current_project_path,
                    output_container,
                    output_dir,
                    rotate_deg,
                    flip_mode,
                    crop_mode,
                    export_settings,
                    recent_items,
                    toast,
                    alert_dialog,
                    missing_media_prompt,
                )
                .await;
            } else {
                load_video_path(
                    path_str,
                    metadata,
                    current_time,
                    is_playing,
                    segments,
                    active_segment_id,
                    current_project_path,
                    chapter_import_prompt,
                    recent_items,
                    toast,
                    alert_dialog,
                )
                .await;
            }
        }
    });
}

fn open_project_dialog(
    metadata: Signal<Option<VideoMetadata>>,
    current_time: Signal<f64>,
    is_playing: Signal<bool>,
    segments: Signal<Vec<Segment>>,
    active_segment_id: Signal<Option<String>>,
    current_project_path: Signal<Option<String>>,
    output_container: Signal<String>,
    output_dir: Signal<String>,
    rotate_deg: Signal<i32>,
    flip_mode: Signal<String>,
    crop_mode: Signal<String>,
    export_settings: Signal<ExportSettings>,
    recent_items: Signal<Vec<RecentItem>>,
    toast: Signal<Option<ToastNotification>>,
    alert_dialog: Signal<Option<(String, String, Option<String>)>>,
    missing_media_prompt: Signal<Option<MissingMediaPrompt>>,
) {
    spawn(async move {
        let file = rfd::AsyncFileDialog::new()
            .add_filter("HybridCut Project", &["hcut", "hybridcut", "json"])
            .add_filter("All Files", &["*"])
            .pick_file()
            .await;

        if let Some(handle) = file {
            let path_str = handle.path().to_string_lossy().to_string();
            load_project_file(
                path_str,
                metadata,
                current_time,
                is_playing,
                segments,
                active_segment_id,
                current_project_path,
                output_container,
                output_dir,
                rotate_deg,
                flip_mode,
                crop_mode,
                export_settings,
                recent_items,
                toast,
                alert_dialog,
                missing_media_prompt,
            )
            .await;
        }
    });
}

fn save_project_as_dialog(
    metadata: Signal<Option<VideoMetadata>>,
    current_time: Signal<f64>,
    segments: Signal<Vec<Segment>>,
    active_segment_id: Signal<Option<String>>,
    mut current_project_path: Signal<Option<String>>,
    output_container: Signal<String>,
    output_dir: Signal<String>,
    rotate_deg: Signal<i32>,
    flip_mode: Signal<String>,
    crop_mode: Signal<String>,
    export_settings: Signal<ExportSettings>,
    recent_items: Signal<Vec<RecentItem>>,
    toast: Signal<Option<ToastNotification>>,
) {
    let cur_meta = metadata.read().clone();
    if let Some(meta) = cur_meta {
        let es = export_settings.read().clone();
        spawn(async move {
            let default_name = {
                let p = Path::new(&meta.file_path);
                let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("project");
                format!("{}.hcut", stem)
            };

            let file = rfd::AsyncFileDialog::new()
                .add_filter("HybridCut Project", &["hcut", "hybridcut", "json"])
                .set_file_name(&default_name)
                .save_file()
                .await;

            if let Some(handle) = file {
                let path_str = handle.path().to_string_lossy().to_string();
                if save_project_file(
                    &path_str,
                    &meta.file_path,
                    *current_time.read(),
                    segments.read().clone(),
                    active_segment_id.read().clone(),
                    output_container.read().clone(),
                    output_dir.read().clone(),
                    *rotate_deg.read(),
                    flip_mode.read().clone(),
                    crop_mode.read().clone(),
                    es.crop_position,
                    es.custom_crop,
                    es.color_grade.clone(),
                    recent_items,
                    toast,
                ) {
                    current_project_path.set(Some(path_str));
                }
            }
        });
    }
}


fn update_active_segment(
    mut segments: Signal<Vec<Segment>>,
    active_segment_id: Signal<Option<String>>,
    history_past: Signal<Vec<Vec<Segment>>>,
    history_future: Signal<Vec<Vec<Segment>>>,
    mut is_dirty: Signal<bool>,
    new_start: f64,
    new_end: f64,
) {
    let act_id = active_segment_id.read().clone();
    if let Some(id) = act_id {
        record_history_fn(segments, history_past, history_future);
        let mut segs = segments.read().clone();
        if let Some(s) = segs.iter_mut().find(|s| s.id == id) {
            s.start = new_start;
            s.end = new_end;
        }
        segments.set(segs);
        is_dirty.set(true);
    }
}

fn reorder_segments_helper(
    from_idx: usize,
    to_idx: usize,
    mut segments: Signal<Vec<Segment>>,
    history_past: Signal<Vec<Vec<Segment>>>,
    history_future: Signal<Vec<Vec<Segment>>>,
    mut active_segment_id: Signal<Option<String>>,
    mut selected_segment_ids: Signal<Vec<String>>,
    mut current_time: Signal<f64>,
    mut is_dirty: Signal<bool>,
    duration: f64,
    fps: f64,
) {
    let segs_len = segments.read().len();
    if from_idx >= segs_len || to_idx >= segs_len || from_idx == to_idx {
        return;
    }
    let mut segs = segments.read().clone();
    let mut moved = segs.remove(from_idx);

    // The moved clip takes the free space at its new place: from the frame after the clip above it
    // (or frame 1) to the frame before the clip below it (or the end of the video). No free space
    // there: nothing moves.
    let frame = 1.0 / fps.max(1.0);
    let half = frame * 0.5;
    let raw_start = if to_idx > 0 { segs[to_idx - 1].end } else { 0.0 };
    let raw_end = if to_idx < segs.len() { segs[to_idx].start } else { duration };
    let new_start = ((raw_start / frame).round() * frame).max(0.0);
    let new_end = if duration - raw_end <= half { duration } else { (raw_end / frame).round() * frame };
    if new_end - new_start <= half {
        return;
    }
    record_history_fn(segments, history_past, history_future);
    moved.start = new_start;
    moved.end = new_end;
    moved.loop_start = None;
    moved.loop_end = None;
    segs.insert(to_idx, moved.clone());
    segments.set(segs.clone());
    active_segment_id.set(Some(moved.id.clone()));
    selected_segment_ids.set(vec![moved.id.clone()]);

    current_time.set(moved.start);
    is_dirty.set(true);
}

fn create_cut_job_from_state(
    meta: &VideoMetadata,
    settings: &ExportSettings,
    segs: &[Segment],
    default_export_dir: &str,
) -> CutJob {
    let effective_segs = if segs.is_empty() {
        vec![Segment {
            id: format!(
                "seg-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis()
            ),
            name: "Clip 1".to_string(),
            start: 0.0,
            end: if meta.duration > 0.0 { meta.duration } else { 1.0 },
            color: "#2dd4bf".to_string(),
            loop_start: None,
            loop_end: None,
            audio_muted: false,
        }]
    } else {
        segs.to_vec()
    };

    let total_dur: f64 = if settings.multi_cut_mode == "chapters" {
        meta.duration
    } else {
        effective_segs.iter().map(|s| (s.end - s.start).max(0.0)).sum()
    };

    let ext = if settings.output_container == "original" {
        Path::new(&meta.file_path)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("mp4")
    } else {
        &settings.output_container
    };

    let is_separate_job = matches!(settings.multi_cut_mode.as_str(), "separate" | "separate_merge");
    let first_seg = effective_segs.first();
    let out_name = crate::components::export_panel::resolve_clip_output_name(
        &settings.output_filename_pattern,
        &meta.file_name,
        0,
        effective_segs.len(),
        first_seg.map(|s| (s.start, s.end)),
        first_seg.map(|s| s.name.as_str()),
        is_separate_job && settings.use_clip_names,
    );

    let base_out_folder = if settings.save_in_source_dir {
        Path::new(&meta.file_path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| ".".to_string())
    } else if !settings.output_dir.is_empty() {
        settings.output_dir.clone()
    } else if !default_export_dir.is_empty() {
        default_export_dir.to_string()
    } else {
        Path::new(&meta.file_path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| ".".to_string())
    };
    let out_folder = if is_separate_job && settings.separate_in_subfolder {
        crate::media::cutter::separate_clips_output_dir(&base_out_folder, &meta.file_name, true)
    } else {
        base_out_folder
    };

    let out_path = Path::new(&out_folder)
        .join(format!("{}.{}", out_name, ext))
        .to_string_lossy()
        .to_string();

    let now_ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;

    // The export panel no longer offers loudness normalization; ignore a stale saved value.
    // (Quick Actions' Loudness step builds its own job and still uses it.)
    let mut settings = settings.clone();
    settings.normalize_audio = false;

    CutJob {
        id: format!("job-{}", now_ts),
        name: meta.file_name.clone(),
        status: "queued".to_string(),
        progress: 0.0,
        error: None,
        source_file: meta.file_path.clone(),
        output_file: out_path.clone(),
        output_files: vec![out_path],
        settings: settings.clone(),
        segments: effective_segs,
        concat: true,
        multi_cut_mode: Some(settings.multi_cut_mode.clone()),
        fps: 0.0,
        speed: "0x".to_string(),
        current_time: 0.0,
        total_duration: total_dur,
        command: None,
        is_reordered: None,
        created_at: now_ts,
        completed_at: None,
        metadata: Some(meta.clone()),
    }
}

fn process_next_queued_job(
    mut export_queue: Signal<Vec<CutJob>>,
    mut is_exporting: Signal<bool>,
    is_paused: Signal<bool>,
    mut when_done_action: Signal<String>,
    mut recent_cut_job: Signal<Option<CutJob>>,
    toast: Signal<Option<ToastNotification>>,
) {
    if *is_paused.read() {
        return;
    }
    let q = export_queue.read().clone();
    crate::media::taskbar::handle_queue_update(&q);
    if q.iter().any(|j| j.status == "running") {
        return;
    }
    let next_idx = q.iter().position(|j| j.status == "queued");
    let next_job = match next_idx {
        Some(idx) => q[idx].clone(),
        None => {
            let action = when_done_action.read().clone();
            if action != "doNothing" {
                when_done_action.set("doNothing".to_string());
                crate::media::notification::notify_export_complete(
                    "Queue Completed",
                    format!("All batch tasks finished. Executing When Done: {}", action),
                    None,
                );
                crate::state::execute_system_action(&action);
            }
            return;
        }
    };

    let mut updated_q = q.clone();
    updated_q[next_idx.unwrap()].status = "running".to_string();
    updated_q[next_idx.unwrap()].progress = 0.0;
    export_queue.set(updated_q.clone());
    crate::media::taskbar::handle_queue_update(&updated_q);
    is_exporting.set(true);

    let mut active_recent = next_job.clone();
    active_recent.status = "running".to_string();
    active_recent.progress = 0.0;
    recent_cut_job.set(Some(active_recent));

    let job_id = next_job.id.clone();
    let job_settings = next_job.settings.clone();
    let job_source = next_job.source_file.clone();
    let job_segs = next_job.segments.clone();
    let job_meta = next_job.metadata.clone().unwrap_or_else(|| {
        VideoMetadata {
            file_path: job_source.clone(),
            file_name: Path::new(&job_source)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&job_source)
                .to_string(),
            duration: next_job.total_duration,
            ..Default::default()
        }
    });

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<f64>();

    spawn(async move {
        let handle = tokio::task::spawn_blocking(move || {
            crate::media::cutter::execute_cut_job(
                &job_settings,
                &job_source,
                &job_segs,
                &job_meta,
                move |pct| {
                    let _ = tx.send(pct);
                },
            )
        });

        // Listen for live progress updates from FFmpeg
        while let Some(pct) = rx.recv().await {
            crate::media::taskbar::handle_job_progress(pct);
            let mut q_now = export_queue.cloned();
            if let Some(target) = q_now.iter_mut().find(|j| j.id == job_id) {
                target.progress = pct;
                export_queue.set(q_now);
            }
            let updated_rj = {
                let rj_opt = recent_cut_job.cloned();
                rj_opt.and_then(|mut rj| {
                    if rj.id == job_id {
                        rj.progress = pct;
                        Some(rj)
                    } else {
                        None
                    }
                })
            };
            if let Some(rj) = updated_rj {
                recent_cut_job.set(Some(rj));
            }
        }

        let res = handle.await;
        let mut q_now = export_queue.cloned();
        if let Some(target) = q_now.iter_mut().find(|j| j.id == job_id) {
            if target.status == "cancelled" || target.status == "queued" {
                // Job was cancelled or stopped by user while active
                crate::media::taskbar::handle_queue_update(&q_now);
            } else {
                match res {
                    Ok(Ok(files)) => {
                        target.status = "completed".to_string();
                        target.progress = 100.0;
                        if let Some(f) = files.first() {
                            target.output_file = f.clone();
                        }
                        target.completed_at = Some(
                            std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_secs(),
                        );
                        recent_cut_job.set(Some(target.clone()));
                        set_toast("Export completed".to_string(), false, toast);
                    }
                    Ok(Err(err)) => {
                        target.status = "failed".to_string();
                        target.error = Some(err.clone());
                        recent_cut_job.set(Some(target.clone()));
                        set_toast(format!("Export failed: {}", err), true, toast);
                    }
                    Err(e) => {
                        target.status = "failed".to_string();
                        let err_msg = e.to_string();
                        target.error = Some(err_msg.clone());
                        recent_cut_job.set(Some(target.clone()));
                        set_toast(format!("Export failed: {}", err_msg), true, toast);
                    }
                }
            }
        }
        export_queue.set(q_now.clone());
        crate::media::taskbar::handle_queue_update(&q_now);
        is_exporting.set(false);

        process_next_queued_job(
            export_queue,
            is_exporting,
            is_paused,
            when_done_action,
            recent_cut_job,
            toast,
        );
    });
}

/// Rotating with the output left on "Same as source" and an MKV/WebM/TS source: default the output
/// to MP4 so stream copy keeps working (its rotation note is read by nearly every player). A
/// container the user picked themselves is left alone; the export panel then forces a re-encode.
fn default_container_for_rotation(s: &mut ExportSettings, source_path: &str, deg: i32) {
    if deg == 0 || !(s.output_container == "original" || s.output_container.is_empty()) {
        return;
    }
    let src_ext = std::path::Path::new(source_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(src_ext.as_str(), "mkv" | "webm" | "ts") {
        s.output_container = "mp4".to_string();
    }
}

#[component]
pub fn App() -> Element {
    let mut metadata = use_signal(|| None::<VideoMetadata>);
    let mut current_time = use_signal(|| 0.0f64);
    let mut is_playing = use_signal(|| false);
    let mut volume = use_signal(|| 1.0f64);
    let mut is_muted = use_signal(|| false);
    let mut playback_rate = use_signal(|| 1.0f64);
    let mut rotate_deg = use_signal(|| 0i32);
    let mut flip_mode = use_signal(|| "none".to_string());
    let mut crop_mode = use_signal(|| "original".to_string());
    let mut is_sidebar_collapsed = use_signal(|| false);
    let mut is_dirty = use_signal(|| false);
    let mut is_dragging_over = use_signal(|| false);

    let mut segments = use_signal(Vec::<Segment>::new);
    let mut active_segment_id = use_signal(|| None::<String>);
    let mut selected_segment_ids = use_signal(Vec::<String>::new);
    let mut alert_dialog = use_signal(|| None::<(String, String, Option<String>)>);
    let mut chapter_import_prompt = use_signal(|| None::<ChapterImportPrompt>);
    let mut missing_media_prompt = use_signal(|| None::<MissingMediaPrompt>);
    let mut history_past = use_signal(Vec::<Vec<Segment>>::new);
    let mut history_future = use_signal(Vec::<Vec<Segment>>::new);
    let mut clip_clipboard = use_signal(Vec::<Segment>::new);

    let mut app_settings = use_signal(crate::state::load_settings);
    // Shortcuts changed in Settings take effect right away (assets/shortcuts.js).
    use_effect(move || {
        let pairs = shortcut_pairs(&CUSTOM_SHORTCUTS.read());
        let _ = dioxus::document::eval(&format!(
            "if (window.__hcSetShortcuts) window.__hcSetShortcuts({});",
            serde_json::to_string(&pairs).unwrap_or_else(|_| "[]".to_string())
        ));
    });
    let mut output_container = use_signal(|| "original".to_string());
    let mut output_dir = use_signal(|| app_settings.read().default_export_dir.clone());
    let mut export_settings = use_signal(|| {
        let mut es = ExportSettings::default();
        let presets = crate::state::load_presets();
        if let Some(def) = presets.iter().find(|p| p.is_default) {
            es = def.settings.clone();
        }
        if !app_settings.read().default_export_dir.is_empty() {
            es.output_dir = app_settings.read().default_export_dir.clone();
        }
        es
    });
    let mut encoders = use_signal(Vec::<crate::state::EncoderInfo>::new);
    let recent_cut_job = use_signal(|| None::<CutJob>);
    let mut is_exporting = use_signal(|| false);
    let mut active_modal = use_signal(|| ModalType::None);
    // Transient per-export toggle: reset whenever the Export modal is closed so it never sticks.
    let mut export_selected_only = use_signal(|| false);
    use_effect(move || {
        if *active_modal.read() != ModalType::Export && *export_selected_only.read() {
            export_selected_only.set(false);
        }
    });
    // Update dialog: None hidden, Some(None) manual check, Some(Some(info)) found at startup.
    let mut update_dialog = use_signal(|| None::<Option<crate::updater::UpdateInfo>>);
    let mut show_report_problem = use_signal(|| false);

    // Update check shortly after start. Auto update on: the new version downloads quietly and is
    // installed on the next start. Off: the update dialog asks.
    use_hook(move || {
        spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let Ok(Ok(Some(info))) = tokio::task::spawn_blocking(crate::updater::check_for_update).await else {
                return;
            };
            if app_settings.peek().auto_update && crate::updater::CAN_INSTALL {
                let already = crate::updater::pending_update().map(|(v, _)| v) == Some(info.version.clone());
                if !already {
                    let _ = tokio::task::spawn_blocking(move || crate::updater::download_update(&info, &|_| {})).await;
                }
            } else if update_dialog.peek().is_none() {
                update_dialog.set(Some(Some(info)));
            }
        });
    });
    let mut export_open_presets = use_signal(|| false);
    let mut settings_initial_tab = use_signal(|| crate::components::modals::settings_modal::SettingsTabId::General);

    let mut current_project_path = use_signal(|| None::<String>);

    // Setting "Chapters as clips": Always imports them, Never skips the question.
    use_effect(move || {
        let mode = app_settings.read().chapter_import.clone();
        if mode == "ask" {
            return;
        }
        let pending = chapter_import_prompt.read().clone();
        if let Some(prompt) = pending {
            chapter_import_prompt.set(None);
            if mode == "always" {
                import_chapters_as_clips(&prompt, segments, active_segment_id, selected_segment_ids, current_time);
            }
        }
    });

    // Set while an appended (joined) file replaces the open video: it is the same edit continued, so
    // its clips, edits and unsaved-changes state are kept instead of reset.
    let mut keep_edits_on_load = use_signal(|| false);
    let mut append_progress = APPEND_PROGRESS.signal();
    let mut append_note = APPEND_NOTE.signal();

    let mut recent_items = use_signal(load_recent_items);
    let toast = use_signal(|| None::<ToastNotification>);

    // Unsaved changes: the project differs from how it was last saved or opened. Any edit counts
    // (clips, undo/redo, tools, rotate/flip/crop, color), and undoing back to the saved state clears it.
    let current_project_state = use_memo(move || {
        let es = export_settings.read();
        project_fingerprint(
            &segments.read(),
            *rotate_deg.read(),
            &flip_mode.read(),
            &crop_mode.read(),
            es.crop_position,
            &es.custom_crop,
            &es.color_grade,
        )
    });
    // Another video or project opened (or saved under a new name): what is loaded counts as saved.
    let loaded_media_path = use_memo(move || metadata.read().as_ref().map(|m| m.file_path.clone()));
    use_effect(move || {
        let _ = loaded_media_path.read();
        let _ = current_project_path.read();
        if *keep_edits_on_load.peek() {
            return;
        }
        *SAVED_PROJECT_STATE.write() = None;
        spawn(async move {
            // Let the new clips and edits settle first.
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            if metadata.peek().is_some() {
                *SAVED_PROJECT_STATE.write() = Some(current_project_state.peek().clone());
            }
        });
    });
    use_effect(move || {
        let current = current_project_state.read();
        let dirty = match SAVED_PROJECT_STATE.read().as_ref() {
            Some(saved) => *saved != *current,
            None => false,
        };
        is_dirty.set(dirty);
    });
    use_effect(move || crate::state::set_unsaved_changes(*is_dirty.read()));

    // Saves the project now when autosave is on and something is unsaved. A video without a project
    // file gets one (named after the video, next to it or in the project folder from Settings).
    // Returns true when nothing is left unsaved.
    let mut save_now = move || -> bool {
        let Some(meta) = metadata.peek().clone() else { return true };
        let current = current_project_state.peek().clone();
        let dirty = SAVED_PROJECT_STATE.peek().as_ref().map(|saved| *saved != current).unwrap_or(false);
        if !dirty {
            return true;
        }
        let settings = app_settings.peek().clone();
        if !settings.autosave_enabled {
            return false;
        }
        let path = match current_project_path.peek().clone() {
            Some(p) => p,
            // A joined (appended) video sits in HybridCut's work folder: name its project after
            // the first original video instead.
            None => match crate::state::find_project_file(
                &crate::media::cutter::append_sources_for(&meta.file_path)
                    .and_then(|v| v.first().cloned())
                    .unwrap_or_else(|| meta.file_path.clone()),
                &settings,
            ) {
                Some((p, _)) => p.to_string_lossy().to_string(),
                None => return false,
            },
        };
        let es = export_settings.peek().clone();
        let ok = save_project_file_to(
            &path,
            &meta.file_path,
            *current_time.peek(),
            segments.peek().clone(),
            active_segment_id.peek().clone(),
            output_container.peek().clone(),
            output_dir.peek().clone(),
            *rotate_deg.peek(),
            flip_mode.peek().clone(),
            crop_mode.peek().clone(),
            es.crop_position,
            es.custom_crop,
            es.color_grade.clone(),
            recent_items,
            toast,
            false,
        );
        if ok && current_project_path.peek().as_deref() != Some(path.as_str()) {
            current_project_path.set(Some(path));
        }
        ok
    };

    let save_now_cb = use_callback(move |_: ()| {
        let mut save = save_now;
        save()
    });
    use_hook(move || *SAVE_OPEN_PROJECT.write() = Some(save_now_cb));

    // Autosave: 1 second after the last edit. The first edit of a video creates its project file.
    use_effect(move || {
        let state = current_project_state.read().clone();
        let dirty = *is_dirty.read();
        let enabled = app_settings.read().autosave_enabled;
        if !dirty || !enabled {
            return;
        }
        spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            // Edited again in the meantime: that newer edit saves a second later.
            if *current_project_state.peek() != state {
                return;
            }
            let mut save = save_now;
            save();
        });
    });

    // Opening a video loads its project file (see find_project_file), so its clips and edits come back.
    // A small notice says so, with "Start fresh" (summary of what came back).
    let mut restored_edits = use_signal(|| None::<String>);
    use_effect(move || {
        let media = loaded_media_path.read().clone();
        restored_edits.set(None);
        let Some(media) = media else { return };
        if current_project_path.peek().is_some() || *keep_edits_on_load.peek() {
            return;
        }
        let settings = app_settings.peek().clone();
        spawn(async move {
            let m = media.clone();
            let found = tokio::task::spawn_blocking(move || crate::state::find_project_file(&m, &settings))
                .await
                .ok()
                .flatten();
            let Some((path, Some(proj))) = found else { return };
            // Still the same video, and not opened as a project in the meantime.
            if loaded_media_path.peek().as_deref() != Some(media.as_str()) || current_project_path.peek().is_some() {
                return;
            }
            chapter_import_prompt.set(None);
            let active = proj.active_segment_id.clone().or_else(|| proj.segments.first().map(|s| s.id.clone()));
            segments.set(proj.segments.clone());
            active_segment_id.set(active.clone());
            selected_segment_ids.set(active.into_iter().collect());
            output_container.set(proj.output_container.clone());
            output_dir.set(proj.output_dir.clone());
            rotate_deg.set(proj.rotate_deg);
            flip_mode.set(proj.flip.clone());
            crop_mode.set(proj.crop_mode.clone());
            {
                let mut es = export_settings.write();
                es.aspect_ratio_crop = proj.crop_mode.clone();
                es.crop_position = proj.crop_position;
                es.custom_crop = proj.custom_crop.clone();
                es.color_grade = proj.color_grade.clone();
                if proj.color_grade.is_active() && es.mode != "accurate" {
                    es.mode = "accurate".to_string();
                    if es.audio_action == "copy" {
                        es.audio_action = "aac".to_string();
                    }
                }
            }
            current_project_path.set(Some(path.to_string_lossy().to_string()));

            let clips = proj.segments.len();
            let mut parts = vec![format!("{} {}", clips, if clips == 1 { "clip" } else { "clips" })];
            if proj.rotate_deg != 0 {
                parts.push(format!("rotated {}°", proj.rotate_deg));
            }
            if !proj.flip.is_empty() && proj.flip != "none" {
                parts.push("flipped".to_string());
            }
            if proj.crop_mode != "original" || proj.custom_crop.is_some() {
                parts.push("cropped".to_string());
            }
            if proj.color_grade.is_active() {
                parts.push("color adjusted".to_string());
            }
            restored_edits.set(Some(parts.join(" · ")));
        });
    });


    // Unsaved-changes question (in-app box). The window close button only hides the window
    // (main.rs): quit straight away, or bring the window back and ask.
    let mut show_close_confirm = use_signal(|| false);
    let mut show_close_video_confirm = use_signal(|| false);
    use_effect(move || {
        if *show_close_confirm.read() || *show_close_video_confirm.read() {
            crate::state::play_warning_sound();
        }
    });
    // Closing HybridCut. Autosave on: the last edits are saved and a short "Saved" note shows before
    // the window closes. Autosave off with unsaved changes: ask first.
    let mut saved_on_close = use_signal(|| None::<String>);
    let mut quit_app = move || {
        if saved_on_close.peek().is_some() {
            return;
        }
        let saved = save_now();
        let autosave = app_settings.peek().autosave_enabled;
        let project = current_project_path.peek().clone();
        if autosave && saved && metadata.peek().is_some() {
            if let Some(path) = project {
                let name = Path::new(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or(path);
                let w = dioxus::desktop::window();
                if w.is_minimized() {
                    w.set_minimized(false);
                }
                if !w.is_visible() {
                    w.set_visible(true);
                }
                saved_on_close.set(Some(name));
                spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(1300)).await;
                    crate::state::save_window_state(crate::state::is_window_maximized());
                    dioxus::desktop::window().close();
                });
                return;
            }
        }
        if saved || !crate::state::needs_close_confirm() {
            crate::state::save_window_state(crate::state::is_window_maximized());
            dioxus::desktop::window().close();
        } else {
            let w = dioxus::desktop::window();
            if w.is_minimized() {
                w.set_minimized(false);
            }
            if !w.is_visible() {
                w.set_visible(true);
            }
            w.set_focus();
            if !*show_close_confirm.peek() {
                show_close_confirm.set(true);
            }
        }
    };
    #[cfg(target_os = "windows")]
    {
        let mut quit_from_wm_close = quit_app;
        use_future(move || async move {
            use dioxus::desktop::tao::platform::windows::WindowExtWindows;
            let hwnd = dioxus::desktop::window().hwnd();
            let mut rx = crate::components::header::win_titlebar_dismiss::subscribe_close(hwnd);
            loop {
                match rx.recv().await {
                    Ok(()) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        quit_from_wm_close();
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }
    dioxus::desktop::use_wry_event_handler(move |event, _| {
        if let dioxus::desktop::tao::event::Event::WindowEvent { event, .. } = event {
            if let dioxus::desktop::tao::event::WindowEvent::Focused(focused) = event {
                crate::media::notification::set_window_focused(*focused);
            }
            match event {
                dioxus::desktop::tao::event::WindowEvent::CloseRequested => {
                    quit_app();
                }
                dioxus::desktop::tao::event::WindowEvent::Focused(false)
                | dioxus::desktop::tao::event::WindowEvent::Moved(_)
                | dioxus::desktop::tao::event::WindowEvent::Resized(_) => {
                    let _ = dioxus::document::eval(
                        "if (window.__hcHideContextMenu) window.__hcHideContextMenu();",
                    );
                }
                _ => {}
            }
        }
    });

    // Global native clipboard bridge for the right-click Cut/Copy/Paste input context menu.
    use_future(move || async move {
        let mut eval_channel = dioxus::document::eval(
            r#"
            window.__hcClipboardCopy = function(text) {
                dioxus.send({ type: "copy", text: String(text || "") });
            };
            window.__hcClipboardRequestPaste = function() {
                dioxus.send({ type: "paste" });
            };
            "#,
        );
        while let Ok(msg) = eval_channel.recv::<serde_json::Value>().await {
            match msg.get("type").and_then(|t| t.as_str()) {
                Some("copy") => {
                    if let Some(text) = msg.get("text").and_then(|t| t.as_str()) {
                        if let Ok(mut cb) = arboard::Clipboard::new() {
                            let _ = cb.set_text(text.to_string());
                        }
                    }
                }
                Some("paste") => {
                    let pasted = arboard::Clipboard::new()
                        .ok()
                        .and_then(|mut cb| cb.get_text().ok())
                        .unwrap_or_default();
                    let js = format!(
                        "if (window.__hcApplyClipboardPaste) window.__hcApplyClipboardPaste({});",
                        serde_json::to_string(&pasted).unwrap_or_else(|_| "\"\"".to_string())
                    );
                    let _ = dioxus::document::eval(&js);
                }
                _ => {}
            }
        }
    });

    // Hide the right-click context menu when clicking the native Windows titlebar / border.
    #[cfg(target_os = "windows")]
    {
        use_future(move || async move {
            use dioxus::desktop::tao::platform::windows::WindowExtWindows;
            let hwnd = dioxus::desktop::window().hwnd();
            let mut rx = crate::components::header::win_titlebar_dismiss::subscribe(hwnd);
            loop {
                match rx.recv().await {
                    Ok(()) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        let _ = dioxus::document::eval(
                            "if (window.__hcHideContextMenu) window.__hcHideContextMenu();",
                        );
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }
    let mut export_queue = use_signal(Vec::<CutJob>::new);

    // Joined (appended) videos live in HybridCut's own folder: delete one as soon as it's no longer
    // the open video (closed, another video opened, or appended to again), unless an export in the
    // queue still needs it. Leftovers from an earlier session are cleared at startup.
    use_hook(crate::media::cutter::clear_append_work_dir);
    let mut prev_media_path = use_signal(|| None::<String>);
    use_effect(move || {
        let cur = loaded_media_path.read().clone();
        let prev = prev_media_path.peek().clone();
        if prev != cur {
            if let Some(p) = prev {
                let needed_by_export = export_queue
                    .peek()
                    .iter()
                    .any(|j| j.source_file == p && (j.status == "queued" || j.status == "running"));
                if !needed_by_export {
                    crate::media::cutter::remove_append_work_file(&p);
                }
            }
            prev_media_path.set(cur);
        }
    });
    let mut is_queue_paused = use_signal(|| false);
    let when_done_action = use_signal(|| "doNothing".to_string());

    let mut is_vfr_banner_dismissed = use_signal(|| false);
    let mut detected_audio_channel_issue = use_signal(|| None::<crate::state::AudioChannelAnalysis>);
    let mut is_audio_channel_banner_dismissed = use_signal(|| false);

    // Automatic keyframe scan: when a video loads, its keyframes are read in the background (packet
    // index only, no decoding) so the export window can tell whether cuts fall on keyframes. Kept
    // apart from metadata.keyframes, which the Keyframes tool fills and the timeline draws.
    let mut keyframes_scanning = use_signal(|| false);
    let mut auto_keyframes = use_signal(|| None::<(String, Vec<f64>)>);
    let kf_scan_progress = use_signal(|| 0.0f64);
    let mut kf_scan_cancel = use_signal(|| std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let kf_scan_target = use_memo(move || {
        metadata.read().as_ref().and_then(|m| {
            let has_video = !m.video_codec.is_empty() && m.video_codec != "none";
            let is_url = m.file_path.starts_with("http://") || m.file_path.starts_with("https://");
            if has_video && !is_url {
                Some((m.file_path.clone(), m.duration))
            } else {
                None
            }
        })
    });
    use_effect(move || {
        let target = kf_scan_target();
        // Stop a scan still running for the previous video.
        kf_scan_cancel.peek().store(true, std::sync::atomic::Ordering::Relaxed);
        let Some((path, duration)) = target else {
            keyframes_scanning.set(false);
            auto_keyframes.set(None);
            return;
        };
        if auto_keyframes.peek().as_ref().map(|(p, _)| p == &path).unwrap_or(false) {
            keyframes_scanning.set(false);
            return;
        }
        let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        kf_scan_cancel.set(flag.clone());
        auto_keyframes.set(None);
        keyframes_scanning.set(true);
        let mut scanning = keyframes_scanning;
        let mut found = auto_keyframes;
        spawn(async move {
            // Let the first frame load before reading the whole file.
            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
            if flag.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            let result = crate::tools::keyframes::scan_keyframes(path.clone(), duration, flag.clone(), kf_scan_progress).await;
            if flag.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            if let Ok(list) = result {
                if !list.is_empty() {
                    found.set(Some((path, list)));
                }
            }
            scanning.set(false);
        });
    });

    // Another video opened (or the video closed): its edits must not carry over. Rotation, flip,
    // crop, colour, audio repair/sync, track choices, thumbnail, speed and undo history go back to
    // a fresh start, and the export mode/container/audio go back to the default preset (they may
    // have been switched automatically for the old video). Export folder, encoder and quality
    // choices are kept. Opening a project restores its own values instead (it sets the project path).
    use_effect(move || {
        let _ = loaded_media_path.read();
        if current_project_path.peek().is_some() || *keep_edits_on_load.peek() {
            return;
        }
        let base = {
            let presets = crate::state::load_presets();
            presets
                .iter()
                .find(|p| p.is_default)
                .map(|p| p.settings.clone())
                .unwrap_or_default()
        };
        let fresh = ExportSettings::default();
        let mut es = export_settings.peek().clone();
        es.mode = base.mode.clone();
        es.audio_action = base.audio_action.clone();
        es.output_container = base.output_container.clone();
        es.rotate_deg = 0;
        es.flip = "none".to_string();
        es.aspect_ratio_crop = "original".to_string();
        es.crop_position = fresh.crop_position;
        es.custom_crop = None;
        es.color_grade = fresh.color_grade.clone();
        es.audio_channel_repair = None;
        es.audio_sync_offset_ms = 0.0;
        es.selected_audio_track_indices = None;
        es.default_audio_track_index = None;
        es.selected_subtitle_track_indices = None;
        es.default_subtitle_track_index = None;
        es.embed_thumbnail = false;
        es.thumbnail_image_path = None;
        output_container.set(es.output_container.clone());
        export_settings.set(es);
        rotate_deg.set(0);
        flip_mode.set("none".to_string());
        crop_mode.set("original".to_string());
        playback_rate.set(1.0);
        history_past.set(Vec::new());
        history_future.set(Vec::new());
        is_vfr_banner_dismissed.set(false);
    });
    let mut snapshot_toast = use_signal(|| None::<crate::state::SnapshotToastData>);
    let mut ffmpeg_detection = use_signal(crate::media::bin_resolver::detect_binaries_fast);
    let mut thumbnails = use_signal(Vec::<ThumbnailItem>::new);
    let mut thumbnails_loading = use_signal(|| false);
    let mut waveform_url = use_signal(|| None::<String>);
    let mut waveform_loading = use_signal(|| false);
    let mut active_audio_track = use_signal(|| 0usize);
    let mut waveform_gen = use_signal(|| 0u64);

    // Memoize can_split so playhead time updates only trigger an App re-render when crossing segment boundaries
    let can_split_memo = use_memo(move || {
        let cur_split_time = *current_time.read();
        segments
            .read()
            .iter()
            .any(|s| cur_split_time > s.start + 0.05 && cur_split_time < s.end - 0.05)
    });

    // Reset thumbnails, waveform, and VFR warning dismissed state whenever loaded media changes
    use_effect(use_reactive((&metadata,), move |(metadata,)| {
        thumbnails.set(Vec::new());
        thumbnails_loading.set(false);
        waveform_url.set(None);
        waveform_loading.set(false);
        active_audio_track.set(0);
        let next_gen = *waveform_gen.peek() + 1;
        waveform_gen.set(next_gen);
        is_vfr_banner_dismissed.set(false);
        is_audio_channel_banner_dismissed.set(false);
        detected_audio_channel_issue.set(None);

        if let Some(ref meta) = *metadata.read() {
            if meta.is_vfr {
                // peek(), not read(): reading here subscribed this "new media loaded" effect to
                // export_settings, so every export change (e.g. picking an encoder) re-ran it and
                // brought back the dismissed VFR warning, cleared thumbnails/waveform, etc.
                let mut es = export_settings.peek().clone();
                if es.mode != "accurate" {
                    es.mode = "accurate".to_string();
                    if es.audio_action == "copy" {
                        es.audio_action = "aac".to_string();
                    }
                    export_settings.set(es);
                }
            }

            // Background single-channel audio detection (checks for left-only, right-only, or alternating sound)
            // Deferred briefly so initial video frame decode has exclusive CPU/disk priority
            if meta.has_audio {
                let bg_path = meta.file_path.clone();
                let check_path = bg_path.clone();
                let total_dur = Some(meta.duration);
                let mut bg_issue = detected_audio_channel_issue;
                let bg_meta = metadata;
                spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                    let still_loaded = bg_meta
                        .peek()
                        .as_ref()
                        .map(|m| m.file_path == bg_path)
                        .unwrap_or(false);
                    if !still_loaded {
                        return;
                    }
                    let analysis = tokio::task::spawn_blocking(move || {
                        crate::media::probe::detect_audio_channels(&check_path, total_dur)
                    })
                    .await
                    .ok()
                    .flatten();

                    if let Some(res) = analysis {
                        let current_loaded = bg_meta.peek().as_ref().map(|m| m.file_path.clone());
                        if current_loaded.as_deref() == Some(&bg_path) {
                            if res.status == "left_only" || res.status == "right_only" || res.status == "alternating" {
                                bg_issue.set(Some(res));
                            }
                        }
                    }
                });
            }
        }
    }));

    let handle_take_snapshot = {
        let metadata = metadata.clone();
        let current_time = current_time.clone();
        let mut snapshot_toast = snapshot_toast.clone();
        let mut alert_dialog = alert_dialog.clone();
        move || {
            let cur_meta = metadata.read().clone();
            if let Some(meta) = cur_meta {
                let target_time = *current_time.read();
                let v_path = meta.file_path.clone();
                spawn(async move {
                    let snap_settings = crate::state::load_settings();
                    let opts = crate::media::snapshot::FrameSnapshotOptions {
                        video_path: v_path,
                        time_sec: target_time,
                        format: Some(if snap_settings.snapshot_format == "jpg" { "jpg".to_string() } else { "png".to_string() }),
                        output_path: None,
                        copy_to_clipboard: Some(true),
                        jpeg_quality: Some(snap_settings.snapshot_jpeg_quality),
                    };
                    let res = tokio::task::spawn_blocking(move || {
                        crate::media::snapshot::capture_frame(opts)
                    })
                    .await;

                    match res {
                        Ok(Ok(snap_res)) => {
                            snapshot_toast.set(Some(crate::state::SnapshotToastData {
                                file_path: snap_res.output_path,
                                file_name: snap_res.file_name,
                                time_sec: Some(target_time),
                                file_size: Some(snap_res.file_size),
                                preview_data_url: snap_res.preview_data_url,
                            }));
                        }
                        Ok(Err(err)) => {
                            eprintln!("Failed to capture frame snapshot: {}", err);
                            alert_dialog.set(Some((
                                "Snapshot Failed".to_string(),
                                "Could not capture frame snapshot.".to_string(),
                                Some(err),
                            )));
                        }
                        Err(e) => {
                            eprintln!("Snapshot task panicked: {}", e);
                            alert_dialog.set(Some((
                                "Snapshot Failed".to_string(),
                                "Could not capture frame snapshot.".to_string(),
                                Some(format!("{}", e)),
                            )));
                        }
                    }
                });
            }
        }
    };

    // Center window on launch (if not maximized) & track maximization state
    use_hook(|| {
        crate::media::taskbar::init_taskbar_listener();

        // Offload heavy FFmpeg binary verification and hardware encoder probing to background threads
        spawn(async move {
            if let Ok(det) = tokio::task::spawn_blocking(crate::media::bin_resolver::detect_binaries).await {
                ffmpeg_detection.set(det);
            }
            if let Ok(enc) = tokio::task::spawn_blocking(crate::media::cutter::detect_available_encoders).await {
                encoders.set(enc);
            }
        });

        let was_maximized = crate::state::load_window_state().maximized;
        let w = dioxus::desktop::window();
        if was_maximized {
            w.set_maximized(true);
        } else {
            let center_window = || {
                let w = dioxus::desktop::window();
                let mon = w.current_monitor().or_else(|| w.primary_monitor());
                if let Some(monitor) = mon {
                    let screen_size = monitor.size();
                    let screen_pos = monitor.position();
                    let scale = monitor.scale_factor();
                    let win_w = (1280.0 * scale) as i32;
                    let win_h = (800.0 * scale) as i32;
                    let x = screen_pos.x + ((screen_size.width as i32 - win_w) / 2).max(0);
                    let y = screen_pos.y + ((screen_size.height as i32 - win_h) / 2).max(0);
                    w.set_inner_size(dioxus::desktop::LogicalSize::new(1280.0, 800.0));
                    w.set_outer_position(dioxus::desktop::tao::dpi::PhysicalPosition::new(x, y));
                }
            };

            center_window();
            spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                center_window();
            });
        }

        spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            let mut last_state = crate::state::is_window_maximized();
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
                let current = crate::state::is_window_maximized();
                if current != last_state {
                    crate::state::save_window_state(current);
                    last_state = current;
                }
            }
        });

        // Apply saved theme, accent color, and interface scale on startup
        spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(60)).await;
            let s = crate::state::load_settings();
            // Apply accent color + theme via JS
            let js = format!(
                "if (window.__applyAccentColor) window.__applyAccentColor({:?}); if (window.__setTheme) window.__setTheme({:?});",
                s.accent_color,
                s.theme
            );
            let _ = dioxus::document::eval(&js);
            // Apply zoom natively (no DOM overflow)
            dioxus::desktop::window().set_zoom_level(s.zoom_factor);
        });

        // Open file passed via command-line argument (e.g. double-click in Explorer or Open With)
        if let Some(arg) = std::env::args().nth(1) {
            let path = std::path::PathBuf::from(&arg);
            if path.exists() {
                let path_str = path.to_string_lossy().to_string();
                let lower = path_str.to_lowercase();
                spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                    if lower.ends_with(".hcut") || lower.ends_with(".hybridcut") {
                        load_project_file(
                            path_str,
                            metadata,
                            current_time,
                            is_playing,
                            segments,
                            active_segment_id,
                            current_project_path,
                            output_container,
                            output_dir,
                            rotate_deg,
                            flip_mode,
                            crop_mode,
                            export_settings,
                            recent_items,
                            toast,
                            alert_dialog,
                            missing_media_prompt,
                        )
                        .await;
                    } else {
                        load_video_path(
                            path_str,
                            metadata,
                            current_time,
                            is_playing,
                            segments,
                            active_segment_id,
                            current_project_path,
                            chapter_import_prompt,
                            recent_items,
                            toast,
                            alert_dialog,
                        )
                        .await;
                    }
                });
            }
        }
    });

    let on_toggle_play = move |_| {
        let js = r#"
        if (window.__hybridcutTimeline && window.__hybridcutTimeline.togglePlay) {
            window.__hybridcutTimeline.togglePlay();
        } else {
            var v = document.getElementById('hybridcut-video');
            if (v) {
                if (v.paused || v.ended) {
                    v.play().catch(function(){});
                } else {
                    v.pause();
                }
            }
        }
        "#;
        let _ = eval(js);
    };

    let on_step_frame = move |frames: i32| {
        let fps = metadata.read().as_ref().map(|m| m.fps).unwrap_or(30.0);
        let dur = metadata.read().as_ref().map(|m| m.duration).unwrap_or(1.0);
        let cur = *current_time.read();
        let frame_sec = 1.0 / fps.max(1.0);
        let target = ((cur + (frames as f64 * frame_sec)) / frame_sec).round() * frame_sec;
        let clamped = target.clamp(0.0, dur);
        current_time.set(clamped);

        let js = format!(
            "var v = document.getElementById('hybridcut-video'); if (v && !v.paused) {{ v.pause(); }} if (window.__hybridcutTimeline) {{ window.__hybridcutTimeline.activePlaySegment = null; window.__hybridcutTimeline.smoothSeek({:.4}, false); }}",
            clamped
        );
        let _ = eval(&js);
        is_playing.set(false);
    };

    let on_seek_relative = move |delta_sec: f64| {
        let dur = metadata.read().as_ref().map(|m| m.duration).unwrap_or(1.0);
        let cur = *current_time.read();
        let target = (cur + delta_sec).clamp(0.0, dur);
        current_time.set(target);

        let js = format!(
            "if (window.__hybridcutTimeline) {{ window.__hybridcutTimeline.activePlaySegment = null; window.__hybridcutTimeline.smoothSeek({:.4}, false); }}",
            target
        );
        let _ = eval(&js);
    };

    let on_seek = move |target: f64| {
        let dur = metadata.read().as_ref().map(|m| m.duration).unwrap_or(1.0);
        let clamped = target.clamp(0.0, dur);
        current_time.set(clamped);

        let js = format!(
            "if (window.__hybridcutTimeline) {{ window.__hybridcutTimeline.activePlaySegment = null; if (!window.__hybridcutTimeline.isDragging && !window.__hybridcutTimeline.isScrubbing) {{ window.__hybridcutTimeline.smoothSeek({:.4}, false); }} }}",
            clamped
        );
        let _ = eval(&js);
    };

    // Continuous Playback Time Update (does NOT reset video.currentTime to prevent stuttering)
    let on_time_update = move |target: f64| {
        let dur = metadata.read().as_ref().map(|m| m.duration).unwrap_or(1.0);
        let clamped = target.clamp(0.0, dur);
        current_time.set(clamped);
    };

    let on_playback_change = move |playing: bool| {
        is_playing.set(playing);
    };

    let on_request_thumbnails = move |_| {
        if *thumbnails_loading.read() || !thumbnails.read().is_empty() {
            return;
        }
        if let Some(ref meta) = *metadata.read() {
            let file_path = meta.file_path.clone();
            let duration = meta.duration;
            if file_path.is_empty() || duration <= 0.0 {
                return;
            }
            thumbnails_loading.set(true);
            spawn(async move {
                let items = crate::media::media_gen::generate_thumbnails(&file_path, duration, 20).await;
                thumbnails.set(items);
                thumbnails_loading.set(false);
            });
        }
    };

    let on_request_waveform = move |_| {
        if *waveform_loading.read() || waveform_url.read().is_some() {
            return;
        }
        if let Some(ref meta) = *metadata.read() {
            let file_path = meta.file_path.clone();
            if file_path.is_empty() || !meta.has_audio {
                return;
            }
            let track = *active_audio_track.read();
            let gen = *waveform_gen.peek() + 1;
            waveform_gen.set(gen);
            waveform_loading.set(true);
            spawn(async move {
                let wave = crate::media::media_gen::generate_waveform(&file_path, track).await;
                if *waveform_gen.peek() == gen {
                    waveform_url.set(wave);
                    waveform_loading.set(false);
                }
            });
        }
    };

    let on_change_audio_track = move |track: usize| {
        active_audio_track.set(track);
        // If the timeline waveform is already visible or loading, redraw it for the selected track.
        if waveform_url.read().is_some() || *waveform_loading.read() {
            if let Some(ref meta) = *metadata.read() {
                let file_path = meta.file_path.clone();
                if file_path.is_empty() || !meta.has_audio {
                    return;
                }
                let gen = *waveform_gen.peek() + 1;
                waveform_gen.set(gen);
                waveform_loading.set(true);
                spawn(async move {
                    let wave = crate::media::media_gen::generate_waveform(&file_path, track).await;
                    if *waveform_gen.peek() == gen {
                        waveform_url.set(wave);
                        waveform_loading.set(false);
                    }
                });
            }
        }
    };

    let on_jump_in = move |_| {
        let segs = segments.read();
        let target_seg = active_segment_id
            .read()
            .as_ref()
            .and_then(|id| segs.iter().find(|s| &s.id == id).cloned())
            .or_else(|| segs.first().cloned());
        if let Some(seg) = target_seg {
            let dur = metadata.read().as_ref().map(|m| m.duration).unwrap_or(1.0);
            let target = seg.start.clamp(0.0, dur);
            current_time.set(target);
            let js = format!(
                "if (window.__hybridcutTimeline) {{ window.__hybridcutTimeline.activePlaySegment = null; window.__hybridcutTimeline.smoothSeek({:.4}, false); }}",
                target
            );
            let _ = eval(&js);
        }
    };

    let on_jump_out = move |_| {
        let segs = segments.read();
        let target_seg = active_segment_id
            .read()
            .as_ref()
            .and_then(|id| segs.iter().find(|s| &s.id == id).cloned())
            .or_else(|| segs.first().cloned());
        if let Some(seg) = target_seg {
            let dur = metadata.read().as_ref().map(|m| m.duration).unwrap_or(1.0);
            let fps = metadata.read().as_ref().map(|m| m.fps).unwrap_or(30.0);
            let frame_sec = 1.0 / fps.max(1.0);
            // Show the clip's last frame (the clip ends one frame after it).
            let target = (seg.end - frame_sec).max(seg.start).clamp(0.0, dur);
            current_time.set(target);
            let js = format!(
                "if (window.__hybridcutTimeline) {{ window.__hybridcutTimeline.activePlaySegment = null; window.__hybridcutTimeline.smoothSeek({:.4}, false); }}",
                target
            );
            let _ = eval(&js);
        }
    };

    let on_set_in = move |_| {
        let cur = *current_time.read();
        let act_id = active_segment_id.read().clone();
        if let Some(id) = act_id {
            record_history_fn(segments, history_past, history_future);
            let fps = metadata.read().as_ref().map(|m| m.fps).unwrap_or(30.0);
            let frame_sec = 1.0 / fps.max(1.0);
            let snapped_cur = (cur / frame_sec).round() * frame_sec;
            let mut segs = segments.read().clone();
            if let Some(s) = segs.iter_mut().find(|s| s.id == id) {
                s.start = snapped_cur.min(s.end - frame_sec).max(0.0);
            }
            segments.set(segs);
            is_dirty.set(true);
        }
    };

    let on_set_out = move |_| {
        let cur = *current_time.read();
        let act_id = active_segment_id.read().clone();
        if let Some(id) = act_id {
            record_history_fn(segments, history_past, history_future);
            let fps = metadata.read().as_ref().map(|m| m.fps).unwrap_or(30.0);
            let dur = metadata.read().as_ref().map(|m| m.duration).unwrap_or(1.0);
            let frame_sec = 1.0 / fps.max(1.0);
            let snapped_cur = (cur / frame_sec).round() * frame_sec;
            let mut segs = segments.read().clone();
            if let Some(s) = segs.iter_mut().find(|s| s.id == id) {
                // The frame on screen becomes the clip's last frame.
                s.end = (snapped_cur + frame_sec).max(s.start + frame_sec).min(dur);
            }
            segments.set(segs);
            is_dirty.set(true);
        }
    };

    let on_undo = EventHandler::new(move |_| {
        let mut past = history_past.read().clone();
        if past.is_empty() {
            return;
        }
        let previous = past.pop().unwrap();
        history_past.set(past);

        let cur = segments.read().clone();
        let mut future = history_future.read().clone();
        if future.len() >= 50 {
            future.pop();
        }
        future.insert(0, cur);
        history_future.set(future);

        let act_id = active_segment_id.read().clone();
        if let Some(ref a) = act_id {
            if !previous.iter().any(|s| &s.id == a) {
                if let Some(first) = previous.first() {
                    active_segment_id.set(Some(first.id.clone()));
                    selected_segment_ids.set(vec![first.id.clone()]);
                } else {
                    active_segment_id.set(None);
                    selected_segment_ids.set(Vec::new());
                }
            }
        } else if let Some(first) = previous.first() {
            active_segment_id.set(Some(first.id.clone()));
            selected_segment_ids.set(vec![first.id.clone()]);
        }

        segments.set(previous);
    });

    let on_redo = EventHandler::new(move |_| {
        let mut future = history_future.read().clone();
        if future.is_empty() {
            return;
        }
        let next = future.remove(0);
        history_future.set(future);

        let cur = segments.read().clone();
        let mut past = history_past.read().clone();
        if past.len() >= 50 {
            past.remove(0);
        }
        past.push(cur);
        history_past.set(past);

        let act_id = active_segment_id.read().clone();
        if let Some(ref a) = act_id {
            if !next.iter().any(|s| &s.id == a) {
                if let Some(first) = next.first() {
                    active_segment_id.set(Some(first.id.clone()));
                    selected_segment_ids.set(vec![first.id.clone()]);
                } else {
                    active_segment_id.set(None);
                    selected_segment_ids.set(Vec::new());
                }
            }
        } else if let Some(first) = next.first() {
            active_segment_id.set(Some(first.id.clone()));
            selected_segment_ids.set(vec![first.id.clone()]);
        }

        segments.set(next);
    });

    let on_copy = EventHandler::new(move |_| {
        let cur_segs = segments.read().clone();
        if cur_segs.is_empty() {
            return;
        }
        let sel_ids = selected_segment_ids.read().clone();
        let selected_clips: Vec<Segment> = cur_segs.iter().filter(|s| sel_ids.contains(&s.id)).cloned().collect();
        let target_clips = if !selected_clips.is_empty() {
            selected_clips
        } else if let Some(ref act) = *active_segment_id.read() {
            cur_segs.iter().filter(|s| &s.id == act).cloned().collect()
        } else {
            vec![cur_segs[0].clone()]
        };
        if target_clips.is_empty() {
            return;
        }
        clip_clipboard.set(target_clips.clone());
        let text = target_clips
            .iter()
            .map(|c| format!("{:.3} {:.3}", c.start, c.end))
            .collect::<Vec<_>>()
            .join("\n");
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(text);
        }
    });

    let on_paste = EventHandler::new(move |_| {
        let meta = metadata.read().clone();
        if meta.is_none() {
            return;
        }
        let meta = meta.unwrap();

        let in_memory_clips = clip_clipboard.read().clone();
        if !in_memory_clips.is_empty() {
            let new_clips: Vec<Segment> = in_memory_clips
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let new_id = format!("seg-{}-{}-{}", fastrand::u64(..), i, fastrand::u32(..));
                    let name = if c.name.is_empty() {
                        "Clip (Copy)".to_string()
                    } else {
                        format!("{} (Copy)", c.name)
                    };
                    let mut s = c.clone();
                    s.id = new_id;
                    s.name = name;
                    s
                })
                .collect();
            add_multiple_segments_fn(
                new_clips,
                segments,
                active_segment_id,
                selected_segment_ids,
                current_time,
                metadata,
                history_past,
                history_future,
            );
            return;
        }

        // Read from system clipboard
        if let Ok(mut cb) = arboard::Clipboard::new() {
            if let Ok(text) = cb.get_text() {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    let lines: Vec<&str> = trimmed.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
                    let mut parsed = Vec::new();
                    let cur_count = segments.read().len();
                    for (i, line) in lines.iter().enumerate() {
                        let parts: Vec<&str> = line.split(|c: char| c.is_whitespace() || c == ',').filter(|s| !s.is_empty()).collect();
                        if parts.len() >= 2 {
                            if let (Ok(s), Ok(e)) = (parts[0].parse::<f64>(), parts[1].parse::<f64>()) {
                                if e > s {
                                    let start_clamped = s.clamp(0.0, meta.duration);
                                    let end_clamped = e.clamp(0.05, meta.duration);
                                    if end_clamped > start_clamped {
                                        let idx = cur_count + i + 1;
                                        let new_id = format!("seg-paste-{}-{}-{}", fastrand::u64(..), i, fastrand::u32(..));
                                        let new_seg = Segment::new(
                                            &new_id,
                                            &format!("Clip {}", idx),
                                            start_clamped,
                                            end_clamped,
                                            get_clip_color(idx - 1),
                                        );
                                        parsed.push(new_seg);
                                    }
                                }
                            }
                        }
                    }
                    if !parsed.is_empty() {
                        add_multiple_segments_fn(
                            parsed,
                            segments,
                            active_segment_id,
                            selected_segment_ids,
                            current_time,
                            metadata,
                            history_past,
                            history_future,
                        );
                    }
                }
            }
        }
    });

    let on_duplicate_clip = EventHandler::new(move |_| {
        if metadata.read().is_none() {
            return;
        }
        let cur_segs = segments.read().clone();
        if cur_segs.is_empty() {
            return;
        }
        let sel_ids = selected_segment_ids.read().clone();
        let selected_clips: Vec<Segment> = cur_segs.iter().filter(|s| sel_ids.contains(&s.id)).cloned().collect();
        let target_clips = if !selected_clips.is_empty() {
            selected_clips
        } else if let Some(ref act) = *active_segment_id.read() {
            cur_segs.iter().filter(|s| &s.id == act).cloned().collect()
        } else {
            vec![cur_segs[0].clone()]
        };
        if target_clips.is_empty() {
            return;
        }
        let new_clips: Vec<Segment> = target_clips
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let new_id = format!("seg-{}-{}-{}", fastrand::u64(..), i, fastrand::u32(..));
                let name = if c.name.is_empty() {
                    "Clip (Copy)".to_string()
                } else {
                    format!("{} (Copy)", c.name)
                };
                let mut s = c.clone();
                s.id = new_id;
                s.name = name;
                s
            })
            .collect();
        add_multiple_segments_fn(
            new_clips,
            segments,
            active_segment_id,
            selected_segment_ids,
            current_time,
            metadata,
            history_past,
            history_future,
        );
    });

    let on_split_at_playhead = EventHandler::new(move |_| {
        if metadata.read().is_none() {
            return;
        }
        let cur_time = *current_time.read();
        let cur_segs = segments.read().clone();
        if cur_segs.is_empty() {
            return;
        }

        let mut clip_index = None;
        if let Some(ref act_id) = *active_segment_id.read() {
            if let Some(pos) = cur_segs.iter().position(|s| &s.id == act_id) {
                let s = &cur_segs[pos];
                if cur_time > s.start + 0.05 && cur_time < s.end - 0.05 {
                    clip_index = Some(pos);
                }
            }
        }

        if clip_index.is_none() {
            clip_index = cur_segs.iter().position(|s| cur_time > s.start + 0.05 && cur_time < s.end - 0.05);
        }

        if let Some(idx) = clip_index {
            record_history_fn(segments, history_past, history_future);
            let target = cur_segs[idx].clone();
            let mut part1 = target.clone();
            part1.end = cur_time;

            let part2_id = format!("seg-{}-{}", fastrand::u64(..), fastrand::u32(..));
            let part2_name = format!("{} (Part 2)", target.name);
            let part2_color = get_clip_color(idx + 1).to_string();
            let part2 = Segment::new(
                &part2_id,
                &part2_name,
                cur_time,
                target.end,
                &part2_color,
            );

            let mut next_segs = cur_segs;
            next_segs.remove(idx);
            next_segs.insert(idx, part1);
            next_segs.insert(idx + 1, part2.clone());

            segments.set(next_segs);
            active_segment_id.set(Some(part2.id.clone()));
            selected_segment_ids.set(vec![part2.id]);
        }
    });

    let on_select_all = EventHandler::new(move |_| {
        let cur_segs = segments.read().clone();
        if !cur_segs.is_empty() {
            let all_ids = cur_segs.into_iter().map(|s| s.id).collect();
            selected_segment_ids.set(all_ids);
        }
    });

    let mut on_remove_multiple_segments = move |ids_to_remove: Vec<String>| {
        if ids_to_remove.is_empty() {
            return;
        }
        record_history_fn(segments, history_past, history_future);
        let cur_segs = segments.read().clone();
        let remaining: Vec<Segment> = cur_segs.into_iter().filter(|s| !ids_to_remove.contains(&s.id)).collect();
        if remaining.is_empty() {
            if let Some(ref meta) = *metadata.read() {
                let full_clip = Segment::new(
                    &format!("clip-{}", fastrand::u64(..)),
                    "Clip 1",
                    0.0,
                    meta.duration,
                    get_clip_color(0),
                );
                active_segment_id.set(Some(full_clip.id.clone()));
                selected_segment_ids.set(vec![full_clip.id.clone()]);
                current_time.set(0.0);
                segments.set(vec![full_clip]);
            } else {
                active_segment_id.set(None);
                selected_segment_ids.set(Vec::new());
                segments.set(Vec::new());
            }
        } else {
            let act_id = active_segment_id.read().clone();
            let mut cur_selected = selected_segment_ids.read().clone();
            cur_selected.retain(|id| !ids_to_remove.contains(id));

            if let Some(ref a) = act_id {
                if ids_to_remove.contains(a) {
                    let next_id = remaining[0].id.clone();
                    active_segment_id.set(Some(next_id.clone()));
                    selected_segment_ids.set(vec![next_id]);
                    current_time.set(remaining[0].start);
                } else {
                    selected_segment_ids.set(cur_selected);
                }
            } else {
                selected_segment_ids.set(cur_selected);
            }
            segments.set(remaining);
        }
    };

    let on_delete_segment = move |id: String| {
        on_remove_multiple_segments(vec![id]);
    };

    let on_add_segment = EventHandler::new(move |_| {
        if let Some(ref meta) = *metadata.read() {
            let dur = meta.duration.max(0.1);
            let cur = *current_time.read();
            let mut segs = segments.read().clone();

            // The uncovered part after the active clip, otherwise the first uncovered part of the
            // video. Nothing uncovered: clips already cover the whole video.
            let Some((new_start, new_end)) = crate::state::compute_new_segment_range(
                &segs,
                active_segment_id.read().as_deref(),
                cur,
                dur,
                meta.fps,
            ) else {
                return;
            };
            record_history_fn(segments, history_past, history_future);
            let next_idx = segs.len() + 1;
            let new_id = format!("seg-{}-{}", fastrand::u64(..), fastrand::u32(..));

            let new_seg = Segment::new(
                &new_id,
                &format!("Clip {}", next_idx),
                new_start,
                new_end,
                get_clip_color(next_idx - 1),
            );
            segs.push(new_seg);
            active_segment_id.set(Some(new_id.clone()));
            selected_segment_ids.set(vec![new_id]);
            segments.set(segs);
            is_dirty.set(true);
        }
    });

    let on_combine_selected_clips = move |_| {
        if metadata.read().is_none() {
            return;
        }
        let segs = segments.read().clone();
        if segs.len() <= 1 {
            return;
        }
        let sel = selected_segment_ids.read().clone();
        if sel.len() < 2 {
            alert_dialog.set(Some((
                "Combine Selected Clips".to_string(),
                "Select at least 2 clips to combine them.".to_string(),
                Some("Hold Ctrl and click the clips in the Clips list, then choose Combine Selected Clips again.".to_string()),
            )));
            return;
        }

        let clips_to_merge: Vec<Segment> = segs.iter().filter(|s| sel.contains(&s.id)).cloned().collect();
        if clips_to_merge.len() < 2 {
            return;
        }
        record_history_fn(segments, history_past, history_future);

        let min_start = clips_to_merge.iter().map(|s| s.start).fold(f64::INFINITY, f64::min);
        let max_end = clips_to_merge.iter().map(|s| s.end).fold(f64::NEG_INFINITY, f64::max);
        let first = &clips_to_merge[0];
        let combined_name = if first.name.contains("(Combined)") {
            first.name.clone()
        } else {
            format!("{} (Combined)", first.name)
        };
        let combined_color = first.color.clone();

        let new_id = format!("clip-{}-{}", fastrand::u64(..), fastrand::u32(..));
        let combined_seg = Segment::new(
            &new_id,
            &combined_name,
            min_start,
            max_end,
            &combined_color,
        );

        let mut new_segments = Vec::new();
        let mut placed = false;
        for seg in &segs {
            if sel.contains(&seg.id) {
                if !placed {
                    new_segments.push(combined_seg.clone());
                    placed = true;
                }
            } else {
                new_segments.push(seg.clone());
            }
        }

        active_segment_id.set(Some(new_id.clone()));
        selected_segment_ids.set(vec![new_id]);
        current_time.set(min_start);
        segments.set(new_segments);
    };

    let on_invert_clips = move |_| {
        if let Some(ref meta) = *metadata.read() {
            let total_duration = meta.duration;
            if total_duration <= 0.0 {
                return;
            }
            record_history_fn(segments, history_past, history_future);
            let segs = segments.read().clone();
            if segs.is_empty() {
                let full_clip = Segment::new(
                    &format!("clip-{}", fastrand::u64(..)),
                    "Clip 1",
                    0.0,
                    total_duration,
                    get_clip_color(0),
                );
                active_segment_id.set(Some(full_clip.id.clone()));
                selected_segment_ids.set(vec![full_clip.id.clone()]);
                segments.set(vec![full_clip]);
                return;
            }

            let mut sorted = segs;
            sorted.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));

            // Merge overlapping / touching segments
            let mut merged: Vec<(f64, f64)> = Vec::new();
            for seg in sorted {
                let s = seg.start.clamp(0.0, total_duration);
                let e = seg.end.clamp(0.0, total_duration);
                if s >= e {
                    continue;
                }
                if let Some(last) = merged.last_mut() {
                    if s <= last.1 + 0.005 {
                        last.1 = last.1.max(e);
                    } else {
                        merged.push((s, e));
                    }
                } else {
                    merged.push((s, e));
                }
            }

            // Invert ranges
            let mut inverted_ranges: Vec<(f64, f64)> = Vec::new();
            let mut cursor = 0.0;
            for (m_start, m_end) in merged {
                if m_start > cursor + 0.05 {
                    inverted_ranges.push((cursor, m_start));
                }
                cursor = cursor.max(m_end);
            }
            if cursor < total_duration - 0.05 {
                inverted_ranges.push((cursor, total_duration));
            }

            if inverted_ranges.is_empty() {
                return;
            }

            let new_clips: Vec<Segment> = inverted_ranges
                .into_iter()
                .enumerate()
                .map(|(idx, (s, e))| {
                    let id = format!("clip-{}-{}-{}", idx + 1, fastrand::u64(..), fastrand::u32(..));
                    Segment::new(
                        &id,
                        &format!("Clip {}", idx + 1),
                        s,
                        e,
                        get_clip_color(idx),
                    )
                })
                .collect();

            let first_id = new_clips[0].id.clone();
            let first_start = new_clips[0].start;
            active_segment_id.set(Some(first_id.clone()));
            selected_segment_ids.set(vec![first_id]);
            current_time.set(first_start);
            segments.set(new_clips);
        }
    };

    let on_sort_clips = move |_| {
        let mut segs = segments.read().clone();
        if segs.len() <= 1 {
            return;
        }
        record_history_fn(segments, history_past, history_future);
        segs.sort_by(|a, b| {
            if (a.start - b.start).abs() > 0.0001 {
                a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal)
            } else {
                a.end.partial_cmp(&b.end).unwrap_or(std::cmp::Ordering::Equal)
            }
        });

        // Renumber default-named clips ("Clip 1", "Clip 2" or "Segment 1"...) while preserving custom names
        for (idx, seg) in segs.iter_mut().enumerate() {
            let trimmed = seg.name.trim();
            let is_default_named = (trimmed.starts_with("Clip ") || trimmed.starts_with("Segment "))
                && trimmed.split_whitespace().nth(1).map_or(false, |n| n.chars().all(|c| c.is_ascii_digit()));
            if is_default_named {
                seg.name = format!("Clip {}", idx + 1);
            }
        }

        let first_id = segs[0].id.clone();
        let first_start = segs[0].start;
        active_segment_id.set(Some(first_id.clone()));
        selected_segment_ids.set(vec![first_id]);
        current_time.set(first_start);
        segments.set(segs);
    };

    let on_shuffle_clips = move |_| {
        let mut segs = segments.read().clone();
        if segs.len() <= 1 {
            return;
        }
        record_history_fn(segments, history_past, history_future);
        fastrand::shuffle(&mut segs);
        let first_id = segs[0].id.clone();
        active_segment_id.set(Some(first_id.clone()));
        selected_segment_ids.set(vec![first_id]);
        segments.set(segs);
    };

    let on_clear_all_clips = move |_| {
        if let Some(ref meta) = *metadata.read() {
            record_history_fn(segments, history_past, history_future);
            let full_clip = Segment::new(
                &format!("clip-{}", fastrand::u64(..)),
                "Clip 1",
                0.0,
                meta.duration,
                get_clip_color(0),
            );
            active_segment_id.set(Some(full_clip.id.clone()));
            selected_segment_ids.set(vec![full_clip.id.clone()]);
            current_time.set(0.0);
            segments.set(vec![full_clip]);
        }
    };

    let mut on_create_fixed_duration_clips = move |(duration_sec, scope): (f64, String)| {
        if let Some(ref meta) = *metadata.read() {
            if duration_sec <= 0.0 {
                return;
            }
            record_history_fn(segments, history_past, history_future);
            let segs = segments.read().clone();
            let act_id = active_segment_id.read().clone();
            let active_clip = segs.iter().find(|s| act_id.as_deref() == Some(&s.id)).or_else(|| segs.first()).cloned();
            let range_start = if scope == "active" {
                active_clip.as_ref().map(|c| c.start).unwrap_or(0.0)
            } else {
                0.0
            };
            let range_end = if scope == "active" {
                active_clip.as_ref().map(|c| c.end).unwrap_or(meta.duration)
            } else {
                meta.duration
            };
            if range_end <= range_start + 0.05 {
                return;
            }

            let mut generated = Vec::new();
            let mut cur = range_start;
            let mut idx = 1usize;
            while cur < range_end {
                let next = (cur + duration_sec).min(range_end);
                if next - cur > 0.05 {
                    let id = format!("clip-{}-{}-{}", idx, fastrand::u64(..), fastrand::u32(..));
                    generated.push(Segment::new(
                        &id,
                        &format!("Clip {}", idx),
                        cur,
                        next,
                        get_clip_color(idx - 1),
                    ));
                    idx += 1;
                }
                cur = next;
            }

            if generated.is_empty() {
                return;
            }

            let final_segments = if scope == "active" && active_clip.is_some() {
                let act = active_clip.unwrap();
                let mut result = Vec::new();
                for s in &segs {
                    if s.id == act.id {
                        result.extend(generated.clone());
                    } else {
                        result.push(s.clone());
                    }
                }
                result
            } else {
                generated.clone()
            };

            let first_id = generated[0].id.clone();
            let first_start = generated[0].start;
            active_segment_id.set(Some(first_id.clone()));
            selected_segment_ids.set(vec![first_id]);
            current_time.set(first_start);
            segments.set(final_segments);
        }
    };

    let on_create_num_clips = move |(num_clips, scope): (usize, String)| {
        if let Some(ref meta) = *metadata.read() {
            if num_clips < 2 {
                return;
            }
            record_history_fn(segments, history_past, history_future);
            let segs = segments.read().clone();
            let act_id = active_segment_id.read().clone();
            let active_clip = segs.iter().find(|s| act_id.as_deref() == Some(&s.id)).or_else(|| segs.first()).cloned();
            let range_start = if scope == "active" {
                active_clip.as_ref().map(|c| c.start).unwrap_or(0.0)
            } else {
                0.0
            };
            let range_end = if scope == "active" {
                active_clip.as_ref().map(|c| c.end).unwrap_or(meta.duration)
            } else {
                meta.duration
            };
            let total_d = range_end - range_start;
            if total_d <= 0.1 {
                return;
            }

            let step = total_d / (num_clips as f64);
            let mut generated = Vec::new();
            for i in 0..num_clips {
                let s = range_start + (i as f64) * step;
                let e = if i == num_clips - 1 { range_end } else { range_start + ((i + 1) as f64) * step };
                let id = format!("clip-{}-{}-{}", i + 1, fastrand::u64(..), fastrand::u32(..));
                generated.push(Segment::new(
                    &id,
                    &format!("Clip {}", i + 1),
                    s,
                    e,
                    get_clip_color(i),
                ));
            }

            let final_segments = if scope == "active" && active_clip.is_some() {
                let act = active_clip.unwrap();
                let mut result = Vec::new();
                for s in &segs {
                    if s.id == act.id {
                        result.extend(generated.clone());
                    } else {
                        result.push(s.clone());
                    }
                }
                result
            } else {
                generated.clone()
            };

            let first_id = generated[0].id.clone();
            let first_start = generated[0].start;
            active_segment_id.set(Some(first_id.clone()));
            selected_segment_ids.set(vec![first_id]);
            current_time.set(first_start);
            segments.set(final_segments);
        }
    };

    let on_create_byte_sized_clips = move |(target_bytes, scope): (f64, String)| {
        if let Some(ref meta) = *metadata.read() {
            if target_bytes <= 0.0 || meta.file_size == 0 || meta.duration <= 0.0 {
                return;
            }
            let bytes_per_second = (meta.file_size as f64) / meta.duration;
            let effective_bytes = target_bytes * 0.98; // 2% container safety buffer
            let duration_per_clip = (effective_bytes / bytes_per_second).max(0.2);
            on_create_fixed_duration_clips((duration_per_clip, scope));
        }
    };

    let on_create_random_clips = move |(count, min_dur, max_dur, avoid_overlap, sort_chronological): (usize, f64, f64, bool, bool)| {
        if let Some(ref meta) = *metadata.read() {
            if count == 0 || meta.duration <= 1.0 {
                return;
            }
            record_history_fn(segments, history_past, history_future);
            let total_d = meta.duration;
            let mut raw_clips: Vec<(f64, f64)> = Vec::new();
            let max_attempts = count * 200;
            let mut attempts = 0;

            while raw_clips.len() < count && attempts < max_attempts {
                attempts += 1;
                let dur = min_dur + fastrand::f64() * (max_dur - min_dur).max(0.0);
                let max_start = (total_d - dur).max(0.0);
                let start = fastrand::f64() * max_start;
                let end = (start + dur).min(total_d);

                if avoid_overlap {
                    let overlaps = raw_clips.iter().any(|(cs, ce)| cs.max(start) < ce.min(end));
                    if overlaps {
                        continue;
                    }
                }
                raw_clips.push((start, end));
            }

            if sort_chronological {
                raw_clips.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            }

            let mut generated = Vec::new();
            for (i, (s, e)) in raw_clips.into_iter().enumerate() {
                let id = format!("clip-{}-{}-{}", i + 1, fastrand::u64(..), fastrand::u32(..));
                generated.push(Segment::new(
                    &id,
                    &format!("Clip {}", i + 1),
                    s,
                    e,
                    get_clip_color(i),
                ));
            }

            if !generated.is_empty() {
                let first_id = generated[0].id.clone();
                let first_start = generated[0].start;
                active_segment_id.set(Some(first_id.clone()));
                selected_segment_ids.set(vec![first_id]);
                current_time.set(first_start);
                segments.set(generated);
            }
        }
    };

    let on_update_name = move |(id, name): (String, String)| {
        let mut segs = segments.read().clone();
        let changed = segs
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name != name)
            .unwrap_or(false);
        if !changed {
            return;
        }
        record_history_fn(segments, history_past, history_future);
        if let Some(s) = segs.iter_mut().find(|s| s.id == id) {
            s.name = name;
        }
        segments.set(segs);
        is_dirty.set(true);
    };

    let on_update_color = move |(id, color): (String, String)| {
        let mut segs = segments.read().clone();
        let changed = segs
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.color != color)
            .unwrap_or(false);
        if !changed {
            return;
        }
        record_history_fn(segments, history_past, history_future);
        if let Some(s) = segs.iter_mut().find(|s| s.id == id) {
            s.color = color;
        }
        segments.set(segs);
        is_dirty.set(true);
    };

    let on_toggle_audio_muted = move |id: String| {
        let mut segs = segments.read().clone();
        if !segs.iter().any(|s| s.id == id) {
            return;
        }
        record_history_fn(segments, history_past, history_future);
        if let Some(s) = segs.iter_mut().find(|s| s.id == id) {
            s.audio_muted = !s.audio_muted;
        }
        segments.set(segs);
        is_dirty.set(true);
    };

    let on_reorder_segment = move |(from_idx, to_idx): (usize, usize)| {
        reorder_segments_helper(
            from_idx,
            to_idx,
            segments,
            history_past,
            history_future,
            active_segment_id,
            selected_segment_ids,
            current_time,
            is_dirty,
            metadata.read().as_ref().map(|m| m.duration).unwrap_or(0.0),
            metadata.read().as_ref().map(|m| m.fps).unwrap_or(30.0),
        );
    };

    let on_move_segment = move |(idx, direction): (usize, i32)| {
        let target = idx as i32 + direction;
        if target >= 0 {
            reorder_segments_helper(
                idx,
                target as usize,
                segments,
                history_past,
                history_future,
                active_segment_id,
                selected_segment_ids,
                current_time,
                is_dirty,
                metadata.read().as_ref().map(|m| m.duration).unwrap_or(0.0),
                metadata.read().as_ref().map(|m| m.fps).unwrap_or(30.0),
            );
        }
    };

    let on_extend_segment = move |(id, seconds): (String, f64)| {
        if metadata.read().is_none() || !seconds.is_finite() || seconds <= 0.0 {
            return;
        }
        record_history_fn(segments, history_past, history_future);
        let mut segs = segments.read().clone();
        if let Some(seg) = segs.iter_mut().find(|s| s.id == id) {
            let new_end = seg.end + seconds;
            if seg.loop_start.is_none() {
                seg.loop_start = Some(seg.start);
            }
            if seg.loop_end.is_none() {
                seg.loop_end = Some(seg.end);
            }
            seg.end = new_end;
        }
        segments.set(segs);
        active_segment_id.set(Some(id));
        is_dirty.set(true);
    };

    let on_play_segment = move |id: String| {
        active_segment_id.set(Some(id.clone()));
        selected_segment_ids.set(vec![id.clone()]);
        let segs = segments.read().clone();
        if let Some(seg) = segs.iter().find(|s| s.id == id) {
            let start_pos = seg.start;
            let end_pos = seg.end;
            current_time.set(start_pos);
            is_playing.set(true);
            let js = format!(
                "if (window.__playClipSegment) {{ window.__playClipSegment({:.4}, {:.4}, {:?}); }} else {{ var v = document.getElementById('hybridcut-video'); if (v) {{ v.currentTime = {:.4}; v.play().catch(function(){{}}); }} }}",
                start_pos, end_pos, id, start_pos
            );
            let _ = eval(&js);
        }
    };

    let on_toggle_select_segment = move |(id, is_shift, is_ctrl): (String, bool, bool)| {
        let segs = segments.read().clone();
        if is_shift {
            let cur_selected = selected_segment_ids.read().clone();
            let last_id = cur_selected.last().cloned().or_else(|| active_segment_id.read().clone());
            let last_idx = last_id.as_ref().and_then(|lid| segs.iter().position(|s| &s.id == lid));
            let target_idx = segs.iter().position(|s| s.id == id);
            if let (Some(l_idx), Some(t_idx)) = (last_idx, target_idx) {
                let start = l_idx.min(t_idx);
                let end = l_idx.max(t_idx);
                let range_ids: Vec<String> = segs[start..=end].iter().map(|s| s.id.clone()).collect();
                selected_segment_ids.set(range_ids);
                active_segment_id.set(Some(id));
                return;
            }
        }
        if is_ctrl {
            let mut cur_selected = selected_segment_ids.read().clone();
            if let Some(pos) = cur_selected.iter().position(|x| x == &id) {
                cur_selected.remove(pos);
            } else {
                cur_selected.push(id.clone());
            }
            if !cur_selected.is_empty() {
                active_segment_id.set(Some(cur_selected.last().unwrap().clone()));
            }
            selected_segment_ids.set(cur_selected);
            return;
        }
        selected_segment_ids.set(vec![id.clone()]);
        active_segment_id.set(Some(id));
    };

    let on_open_video = move |_| {
        open_file_dialog(
            metadata,
            current_time,
            is_playing,
            segments,
            active_segment_id,
            current_project_path,
            output_container,
            output_dir,
            rotate_deg,
            flip_mode,
            crop_mode,
            export_settings,
            recent_items,
            toast,
            chapter_import_prompt,
            alert_dialog,
            missing_media_prompt,
        );
    };

    #[cfg(target_os = "linux")]
    use_hook(crate::linux_drop::watch_dragged_files);

    let handle_drag_over = move |e: DragEvent| {
        e.prevent_default();
        e.stop_propagation();
        is_dragging_over.set(true);
    };

    let handle_drag_leave = move |e: DragEvent| {
        e.prevent_default();
        e.stop_propagation();
        is_dragging_over.set(false);
    };

    let handle_drop = move |e: DragEvent| {
        e.prevent_default();
        e.stop_propagation();
        is_dragging_over.set(false);

        #[allow(unused_mut)]
        let mut files = e.files().map(|engine| engine.files()).unwrap_or_default();
        #[cfg(target_os = "linux")]
        if files.is_empty() {
            files = crate::linux_drop::take_dropped_files();
        }
        {
            if let Some(first_path) = files.first() {
                let full_path = first_path.clone();
                let lower = full_path.to_lowercase();
                if lower.ends_with(".hcut") || lower.ends_with(".hybridcut") {
                    spawn(async move {
                        load_project_file(
                            full_path,
                            metadata,
                            current_time,
                            is_playing,
                            segments,
                            active_segment_id,
                            current_project_path,
                            output_container,
                            output_dir,
                            rotate_deg,
                            flip_mode,
                            crop_mode,
                            export_settings,
                            recent_items,
                            toast,
                            alert_dialog,
                            missing_media_prompt,
                        )
                        .await;
                    });
                } else {
                    spawn(async move {
                        load_video_path(
                            full_path,
                            metadata,
                            current_time,
                            is_playing,
                            segments,
                            active_segment_id,
                            current_project_path,
                            chapter_import_prompt,
                            recent_items,
                            toast,
                            alert_dialog,
                        )
                        .await;
                    });
                }
            }
        }
    };

    let on_open_url = move |_| {
        active_modal.set(ModalType::OpenUrl);
    };

    let on_open_project = move |_| {
        open_project_dialog(
            metadata,
            current_time,
            is_playing,
            segments,
            active_segment_id,
            current_project_path,
            output_container,
            output_dir,
            rotate_deg,
            flip_mode,
            crop_mode,
            export_settings,
            recent_items,
            toast,
            alert_dialog,
            missing_media_prompt,
        );
    };

    let on_save_project = move |_| {
        if let Some(ref meta) = *metadata.read() {
            let cur_proj = current_project_path.read().clone();
            let es = export_settings.read().clone();
            if let Some(ref path) = cur_proj {
                let saved = save_project_file(
                    path,
                    &meta.file_path,
                    *current_time.read(),
                    segments.read().clone(),
                    active_segment_id.read().clone(),
                    output_container.read().clone(),
                    output_dir.read().clone(),
                    *rotate_deg.read(),
                    flip_mode.read().clone(),
                    crop_mode.read().clone(),
                    es.crop_position,
                    es.custom_crop,
                    es.color_grade.clone(),
                    recent_items,
                    toast,
                );
                if saved {
                    is_dirty.set(false);
                }
            } else {
                save_project_as_dialog(
                    metadata,
                    current_time,
                    segments,
                    active_segment_id,
                    current_project_path,
                    output_container,
                    output_dir,
                    rotate_deg,
                    flip_mode,
                    crop_mode,
                    export_settings,
                    recent_items,
                    toast,
                );
            }
        }
    };

    let on_save_project_as = move |_| {
        if metadata.read().is_some() {
            save_project_as_dialog(
                metadata,
                current_time,
                segments,
                active_segment_id,
                current_project_path,
                output_container,
                output_dir,
                rotate_deg,
                flip_mode,
                crop_mode,
                export_settings,
                recent_items,
                toast,
            );
        }
    };

    let on_open_recent_item = move |item: RecentItem| {
        if item.is_project {
            spawn(async move {
                load_project_file(
                    item.path,
                    metadata,
                    current_time,
                    is_playing,
                    segments,
                    active_segment_id,
                    current_project_path,
                    output_container,
                    output_dir,
                    rotate_deg,
                    flip_mode,
                    crop_mode,
                    export_settings,
                    recent_items,
                    toast,
                    alert_dialog,
                    missing_media_prompt,
                )
                .await;
            });
        } else {
            spawn(async move {
                load_video_path(
                    item.path,
                    metadata,
                    current_time,
                    is_playing,
                    segments,
                    active_segment_id,
                    current_project_path,
                    chapter_import_prompt,
                    recent_items,
                    toast,
                    alert_dialog,
                )
                .await;
            });
        }
    };

    let on_clear_recent_items = move |_| {
        recent_items.set(Vec::new());
        crate::state::save_recent_items(&[]);
        set_toast("Recent items cleared".to_string(), false, toast);
    };

    let on_add_to_queue = move |_| {
        if let Some(ref meta) = *metadata.read() {
            let all_segs = segments.read().clone();
            let segs = if *export_selected_only.read() {
                let sel_ids = selected_segment_ids.read().clone();
                let act_id = active_segment_id.read().clone();
                let filtered: Vec<Segment> = all_segs
                    .iter()
                    .filter(|s| sel_ids.contains(&s.id) || act_id.as_deref() == Some(s.id.as_str()))
                    .cloned()
                    .collect();
                if filtered.is_empty() { all_segs } else { filtered }
            } else {
                all_segs
            };
            export_selected_only.set(false);
            let mut s_read = export_settings.read().clone();
            s_read.rotate_deg = *rotate_deg.read();
            s_read.flip = flip_mode.read().clone();
            s_read.aspect_ratio_crop = crop_mode.read().clone();
            let def_dir = app_settings.read().default_export_dir.clone();
            let q_job = create_cut_job_from_state(meta, &s_read, &segs, &def_dir);

            let mut q = export_queue.read().clone();
            let clip_count = q_job.segments.len();
            q.push(q_job);
            export_queue.set(q);

            // Reset the output name to the default (the source's name)
            let mut s_reset = export_settings.read().clone();
            s_reset.output_filename_pattern = crate::components::export_panel::DEFAULT_OUTPUT_NAME.to_string();
            if s_read.aspect_ratio_crop == "black-borders" {
                crop_mode.set("original".to_string());
                s_reset.aspect_ratio_crop = "original".to_string();
                s_reset.custom_crop = None;
                s_reset.crop_position = 50.0;
            }
            export_settings.set(s_reset);

            active_modal.set(ModalType::Queue);

            set_toast(
                format!("Added {} clip(s) to export queue", clip_count),
                false,
                toast,
            );
        } else {
            set_toast("No media loaded to add to queue".to_string(), true, toast);
        }
    };

    let on_start_queue = move |_| {
        is_queue_paused.set(false);
        crate::media::cutter::resume_active_cut();
        crate::media::taskbar::set_resumed();
        process_next_queued_job(
            export_queue,
            is_exporting,
            is_queue_paused,
            when_done_action,
            recent_cut_job,
            toast,
        );
    };

    let on_pause_queue = move |_| {
        if *is_queue_paused.read() {
            is_queue_paused.set(false);
            crate::media::cutter::resume_active_cut();
            crate::media::taskbar::set_resumed();
            process_next_queued_job(
                export_queue,
                is_exporting,
                is_queue_paused,
                when_done_action,
                recent_cut_job,
                toast,
            );
        } else {
            is_queue_paused.set(true);
            crate::media::cutter::pause_active_cut();
            crate::media::taskbar::set_paused();
        }
    };

    let on_stop_queue = move |_| {
        is_queue_paused.set(true);
        crate::media::cutter::cancel_active_cut();
        let mut q = export_queue.read().clone();
        for j in q.iter_mut() {
            if j.status == "running" {
                j.status = "queued".to_string();
                j.progress = 0.0;
            }
        }
        export_queue.set(q);
        is_exporting.set(false);
        crate::media::taskbar::clear();
    };

    let on_cancel_job = move |id: String| {
        let mut q = export_queue.read().clone();
        let mut was_running = false;
        if let Some(target) = q.iter_mut().find(|j| j.id == id) {
            if target.status == "running" {
                was_running = true;
            }
            target.status = "cancelled".to_string();
        }
        export_queue.set(q.clone());
        crate::media::taskbar::handle_queue_update(&q);
        if was_running {
            crate::media::cutter::cancel_active_cut();
        }
        process_next_queued_job(
            export_queue,
            is_exporting,
            is_queue_paused,
            when_done_action,
            recent_cut_job,
            toast,
        );
    };

    let on_remove_job = move |id: String| {
        let mut q = export_queue.read().clone();
        let was_running = q.iter().any(|j| j.id == id && j.status == "running");
        q.retain(|j| j.id != id);
        export_queue.set(q.clone());
        crate::media::taskbar::handle_queue_update(&q);
        if was_running {
            crate::media::cutter::cancel_active_cut();
            process_next_queued_job(
                export_queue,
                is_exporting,
                is_queue_paused,
                when_done_action,
                recent_cut_job,
                toast,
            );
        }
    };

    let on_retry_job = move |id: String| {
        let mut q = export_queue.read().clone();
        if let Some(target) = q.iter_mut().find(|j| j.id == id) {
            target.status = "queued".to_string();
            target.progress = 0.0;
            target.error = None;
        }
        export_queue.set(q.clone());
        crate::media::taskbar::handle_queue_update(&q);
        if !*is_queue_paused.read() {
            process_next_queued_job(
                export_queue,
                is_exporting,
                is_queue_paused,
                when_done_action,
                recent_cut_job,
                toast,
            );
        }
    };

    let on_clear_completed = move |_| {
        let mut q = export_queue.read().clone();
        q.retain(|j| j.status != "completed");
        export_queue.set(q.clone());
        crate::media::taskbar::handle_queue_update(&q);
    };

    let on_clear_all = move |_| {
        let had_running = export_queue.read().iter().any(|j| j.status == "running");
        export_queue.set(Vec::new());
        if had_running {
            crate::media::cutter::cancel_active_cut();
            is_exporting.set(false);
        }
        crate::media::taskbar::clear();
    };

    let on_clear_selected = move |ids: Vec<String>| {
        let id_set: HashSet<String> = ids.into_iter().collect();
        let had_running = export_queue.read().iter().any(|j| id_set.contains(&j.id) && j.status == "running");
        let mut q = export_queue.read().clone();
        q.retain(|j| !id_set.contains(&j.id));
        export_queue.set(q.clone());
        crate::media::taskbar::handle_queue_update(&q);
        if had_running {
            crate::media::cutter::cancel_active_cut();
            process_next_queued_job(
                export_queue,
                is_exporting,
                is_queue_paused,
                when_done_action,
                recent_cut_job,
                toast,
            );
        }
    };

    let on_reset_selected = move |ids: Vec<String>| {
        let id_set: HashSet<String> = ids.into_iter().collect();
        let mut q = export_queue.read().clone();
        for j in q.iter_mut() {
            if id_set.contains(&j.id) && j.status != "running" {
                j.status = "queued".to_string();
                j.progress = 0.0;
                j.error = None;
            }
        }
        export_queue.set(q);
        if !*is_queue_paused.read() {
            process_next_queued_job(
                export_queue,
                is_exporting,
                is_queue_paused,
                when_done_action,
                recent_cut_job,
                toast,
            );
        }
    };

    let on_retry_failed = move |_| {
        let mut q = export_queue.read().clone();
        for j in q.iter_mut() {
            if j.status == "failed" {
                j.status = "queued".to_string();
                j.progress = 0.0;
                j.error = None;
            }
        }
        export_queue.set(q);
        if !*is_queue_paused.read() {
            process_next_queued_job(
                export_queue,
                is_exporting,
                is_queue_paused,
                when_done_action,
                recent_cut_job,
                toast,
            );
        }
    };

    let on_retry_all = move |_| {
        let mut q = export_queue.read().clone();
        for j in q.iter_mut() {
            if j.status != "running" {
                j.status = "queued".to_string();
                j.progress = 0.0;
                j.error = None;
            }
        }
        export_queue.set(q);
        if !*is_queue_paused.read() {
            process_next_queued_job(
                export_queue,
                is_exporting,
                is_queue_paused,
                when_done_action,
                recent_cut_job,
                toast,
            );
        }
    };

    let on_start_export = move |_| {
        if let Some(ref meta) = *metadata.read() {
            let all_segs = segments.read().clone();
            let segs = if *export_selected_only.read() {
                let sel_ids = selected_segment_ids.read().clone();
                let act_id = active_segment_id.read().clone();
                let filtered: Vec<Segment> = all_segs
                    .iter()
                    .filter(|s| sel_ids.contains(&s.id) || act_id.as_deref() == Some(s.id.as_str()))
                    .cloned()
                    .collect();
                if filtered.is_empty() { all_segs } else { filtered }
            } else {
                all_segs
            };
            export_selected_only.set(false);
            let mut s_read = export_settings.read().clone();
            s_read.rotate_deg = *rotate_deg.read();
            s_read.flip = flip_mode.read().clone();
            s_read.aspect_ratio_crop = crop_mode.read().clone();
            let def_dir = app_settings.read().default_export_dir.clone();
            let q_job = create_cut_job_from_state(meta, &s_read, &segs, &def_dir);

            let mut q = export_queue.read().clone();
            q.push(q_job);
            export_queue.set(q);

            // Reset the output name to the default (the source's name)
            let mut s_reset = export_settings.read().clone();
            s_reset.output_filename_pattern = crate::components::export_panel::DEFAULT_OUTPUT_NAME.to_string();
            if s_read.aspect_ratio_crop == "black-borders" {
                crop_mode.set("original".to_string());
                s_reset.aspect_ratio_crop = "original".to_string();
                s_reset.custom_crop = None;
                s_reset.crop_position = 50.0;
            }
            export_settings.set(s_reset);

            // Unpause and immediately start processing queue
            is_queue_paused.set(false);
            crate::media::cutter::resume_active_cut();
            crate::media::taskbar::set_resumed();

            // Switch to Queue modal so user sees active progress
            active_modal.set(ModalType::Queue);

            process_next_queued_job(
                export_queue,
                is_exporting,
                is_queue_paused,
                when_done_action,
                recent_cut_job,
                toast,
            );
        } else {
            set_toast("No media loaded to export".to_string(), true, toast);
        }
    };

    // Active segment computed (falls back to first segment)
    let active_seg = {
        let segs = segments.read();
        let act_id = active_segment_id.read();
        act_id.as_ref()
            .and_then(|id| segs.iter().find(|s| &s.id == id).cloned())
            .or_else(|| segs.first().cloned())
    };
    let effective_active_id = active_seg.as_ref().map(|s| s.id.clone());

    let total_cut_duration: f64 = segments.read().iter().map(|s| (s.end - s.start).max(0.0)).sum();
    let _total_cut_dur_str = format_compact_timecode(total_cut_duration);
    let seg_range = active_seg.as_ref().map(|s| (s.start, s.end));
    let seg_loop_end = active_seg.as_ref().and_then(|s| s.loop_end);

    let can_undo = !history_past.read().is_empty();
    let can_redo = !history_future.read().is_empty();
    let can_copy = !segments.read().is_empty();
    let can_paste = metadata.read().is_some();
    let can_split = *can_split_memo.read();
    let can_select_all = !segments.read().is_empty();

    let det = ffmpeg_detection.read().clone();
    if !det.has_ffmpeg || !det.has_ffprobe {
        return rsx! {
            MissingFfmpegScreen {
                detection: det,
                on_refresh: move |_| {
                    ffmpeg_detection.set(crate::media::bin_resolver::detect_binaries());
                },
                on_open_settings: move |_| {
                    settings_initial_tab.set(crate::components::modals::settings_modal::SettingsTabId::General);
                    active_modal.set(ModalType::Settings);
                },
                on_apply_custom_paths: move |(new_ffmpeg, new_ffprobe): (String, String)| {
                    let mut s = app_settings.read().clone();
                    s.custom_ffmpeg_path = new_ffmpeg;
                    s.custom_ffprobe_path = new_ffprobe;
                    app_settings.set(s.clone());
                    crate::state::save_settings(&s);
                    ffmpeg_detection.set(crate::media::bin_resolver::detect_binaries());
                },
            }

            if *active_modal.read() == ModalType::Settings {
                SettingsModal {
                    settings: app_settings.read().clone(),
                    initial_tab: *settings_initial_tab.read(),
                    on_save: move |new_settings: crate::state::AppSettings| {
                        app_settings.set(new_settings.clone());
                        crate::state::save_settings(&new_settings);
                        *CUSTOM_SHORTCUTS.write() = new_settings.shortcuts.clone();
                        crate::media::taskbar::set_enabled(new_settings.taskbar_progress_enabled);
                        crate::media::notification::set_enabled(new_settings.notifications_enabled);
                        let js = format!(
                            "if (window.__applyAccentColor) window.__applyAccentColor({:?}); if (window.__setTheme) window.__setTheme({:?});",
                            new_settings.accent_color,
                            new_settings.theme
                        );
                        let _ = dioxus::document::eval(&js);
                        dioxus::desktop::window().set_zoom_level(new_settings.zoom_factor);
                        ffmpeg_detection.set(crate::media::bin_resolver::detect_binaries());
                    },
                    on_close: move |_| active_modal.set(ModalType::None),
                }
            }
        };
    }

    // Interface size (View menu and Ctrl + Plus / Minus / 0): a step, or None to reset to 100%.
    let mut change_zoom = move |step: Option<f64>| {
        let mut s = app_settings.read().clone();
        s.zoom_factor = match step {
            Some(d) => (((s.zoom_factor + d) * 100.0).round() / 100.0).clamp(0.75, 1.6),
            None => 1.0,
        };
        dioxus::desktop::window().set_zoom_level(s.zoom_factor);
        crate::state::save_settings(&s);
        app_settings.set(s);
    };

    // File > Close Video: unloads the video and its clips.
    let mut close_video_now = move || {
        let _ = eval("var v = document.getElementById('hybridcut-video'); if (v) v.pause();");
        metadata.set(None);
        detected_audio_channel_issue.set(None);
        is_audio_channel_banner_dismissed.set(false);
        segments.set(Vec::new());
        active_segment_id.set(None);
        selected_segment_ids.set(Vec::new());
        current_time.set(0.0);
        is_playing.set(false);
        current_project_path.set(None);
        crate::media::command_log::clear_all_commands();
    };

    rsx! {
        div {
            class: "flex flex-col h-screen w-screen bg-zinc-950 text-zinc-100 overflow-hidden font-sans select-none outline-none relative",
            id: "hc-app",
            tabindex: "0",
            ondragover: handle_drag_over,
            ondragleave: handle_drag_leave,
            ondrop: handle_drop,
            onkeydown: move |evt: KeyboardEvent| {
                let ctrl = evt.modifiers().ctrl();
                let shift = evt.modifiers().shift();
                let alt = evt.modifiers().alt();
                let key_str = evt.key().to_string().to_lowercase();

                if ctrl && shift && key_str == "s" {
                    handle_take_snapshot();
                } else if ctrl && alt && key_str == "s" {
                    save_project_as_dialog(
                        metadata,
                        current_time,
                        segments,
                        active_segment_id,
                        current_project_path,
                        output_container,
                        output_dir,
                        rotate_deg,
                        flip_mode,
                        crop_mode,
                        export_settings,
                        recent_items,
                        toast,
                    );
                } else if ctrl && shift && key_str == "o" {
                    open_project_dialog(
                        metadata,
                        current_time,
                        is_playing,
                        segments,
                        active_segment_id,
                        current_project_path,
                        output_container,
                        output_dir,
                        rotate_deg,
                        flip_mode,
                        crop_mode,
                        export_settings,
                        recent_items,
                        toast,
                        alert_dialog,
                        missing_media_prompt,
                    );
                } else if ctrl && key_str == "o" {
                    open_file_dialog(
                        metadata,
                        current_time,
                        is_playing,
                        segments,
                        active_segment_id,
                        current_project_path,
                        output_container,
                        output_dir,
                        rotate_deg,
                        flip_mode,
                        crop_mode,
                        export_settings,
                        recent_items,
                        toast,
                        chapter_import_prompt,
                        alert_dialog,
                        missing_media_prompt,
                    );
                } else if ctrl && key_str == "u" {
                    active_modal.set(ModalType::OpenUrl);
                } else if ctrl && key_str == "s" {
                    if let Some(ref meta) = *metadata.read() {
                        let cur_proj = current_project_path.read().clone();
                        let es = export_settings.read().clone();
                        if let Some(ref path) = cur_proj {
                            let _ = save_project_file(
                                path,
                                &meta.file_path,
                                *current_time.read(),
                                segments.read().clone(),
                                active_segment_id.read().clone(),
                                output_container.read().clone(),
                                output_dir.read().clone(),
                                *rotate_deg.read(),
                                flip_mode.read().clone(),
                                crop_mode.read().clone(),
                                es.crop_position,
                                es.custom_crop,
                                es.color_grade.clone(),
                                recent_items,
                                toast,
                            );
                        } else {
                            save_project_as_dialog(
                                metadata,
                                current_time,
                                segments,
                                active_segment_id,
                                current_project_path,
                                output_container,
                                output_dir,
                                rotate_deg,
                                flip_mode,
                                crop_mode,
                                export_settings,
                                recent_items,
                                toast,
                            );
                        }
                    }
                } else if ctrl && (key_str == "+" || key_str == "=") {
                    // Ctrl + Plus (also = without Shift, and the numpad +): bigger interface.
                    evt.prevent_default();
                    change_zoom(Some(0.1));
                } else if ctrl && (key_str == "-" || key_str == "_") {
                    evt.prevent_default();
                    change_zoom(Some(-0.1));
                } else if ctrl && key_str == "0" {
                    evt.prevent_default();
                    change_zoom(None);
                } else if ctrl && alt && key_str == "d" {
                    if metadata.read().is_some() {
                        active_modal.set(ModalType::SilenceDetect);
                    }
                } else if ctrl && alt && key_str == "c" {
                    if metadata.read().is_some() {
                        active_modal.set(ModalType::SceneDetect);
                    }
                } else if ctrl && key_str == "j" {
                    let cur = *active_modal.read();
                    active_modal.set(if cur == ModalType::Queue { ModalType::None } else { ModalType::Queue });
                } else if ctrl && key_str == "e" {
                    active_modal.set(ModalType::Export);
                } else if ctrl && key_str == "," {
                    settings_initial_tab.set(crate::components::modals::settings_modal::SettingsTabId::General);
                    active_modal.set(ModalType::Settings);
                } else if ctrl && key_str == "l" {
                    let cur = *active_modal.read();
                    if cur == ModalType::CommandHistory {
                        active_modal.set(ModalType::None);
                    } else {
                        active_modal.set(ModalType::CommandHistory);
                    }
                } else if ctrl && !shift && key_str == "z" {
                    if *active_modal.read() == ModalType::None {
                        on_undo.call(());
                    }
                } else if (ctrl && key_str == "y") || (ctrl && shift && key_str == "z") {
                    if *active_modal.read() == ModalType::None {
                        on_redo.call(());
                    }
                } else if ctrl && key_str == "c" {
                    if *active_modal.read() == ModalType::None {
                        on_copy.call(());
                    }
                } else if ctrl && key_str == "v" {
                    if *active_modal.read() == ModalType::None {
                        on_paste.call(());
                    }
                } else if ctrl && key_str == "d" {
                    if *active_modal.read() == ModalType::None {
                        on_duplicate_clip.call(());
                    }
                } else if ctrl && key_str == "k" {
                    if *active_modal.read() == ModalType::None {
                        on_split_at_playhead.call(());
                    }
                } else if ctrl && key_str == "a" {
                    if *active_modal.read() == ModalType::None {
                        on_select_all.call(());
                    }
                } else if ctrl && key_str == "n" {
                    on_add_segment.call(());
                } else if ctrl && key_str == "b" {
                    let c = *is_sidebar_collapsed.read();
                    is_sidebar_collapsed.set(!c);
                } else if key_str == "delete" {
                    if metadata.read().is_some() && *active_modal.read() == ModalType::None {
                        active_modal.set(ModalType::RemoveClips);
                    }
                }
            },
            Header {
                metadata: metadata.read().clone(),
                current_project_path: current_project_path.read().clone(),
                recent_items: recent_items.read().clone(),
                queue_count: export_queue.read().len(),
                is_commands_open: *active_modal.read() == ModalType::CommandHistory,
                zoom_factor: app_settings.read().zoom_factor,
                theme: app_settings.read().theme.clone(),
                quick_export: rsx! {
                    QuickExport {
                        metadata: metadata.read().clone(),
                        settings: {
                            let mut s = export_settings.read().clone();
                            s.rotate_deg = *rotate_deg.read();
                            s.flip = flip_mode.read().clone();
                            s
                        },
                        crop_mode: crop_mode.read().clone(),
                        default_export_dir: app_settings.read().default_export_dir.clone(),
                        on_export: move |s: ExportSettings| {
                            // Same path as the Export window's Export button (queue + progress window).
                            export_settings.set(s);
                            let mut start = on_start_export;
                            start(());
                        },
                    }
                },
                on_open_file: on_open_video,
                on_append_video: move |_| {
                    let Some(meta) = metadata.read().clone() else { return; };
                    if meta.file_path.starts_with("http://") || meta.file_path.starts_with("https://") {
                        return;
                    }
                    if *is_exporting.read() || append_progress.read().is_some() {
                        alert_dialog.set(Some((
                            "Append video".to_string(),
                            "Wait for the current export to finish first.".to_string(),
                            None,
                        )));
                        return;
                    }
                    spawn(async move {
                        let picked = rfd::AsyncFileDialog::new()
                            .set_title("Append videos")
                            .add_filter("Video Files", &["mp4", "mkv", "mov", "m4v", "webm", "avi", "wmv", "flv", "ts", "mts", "m2ts"])
                            .add_filter("All Files", &["*"])
                            .pick_files()
                            .await;
                        let Some(picked) = picked else { return; };
                        let others: Vec<String> = picked.iter().map(|f| f.path().to_string_lossy().to_string()).collect();
                        if others.is_empty() {
                            return;
                        }
                        let base = meta.file_path.clone();

                        // Lossless when the files match, otherwise re-encode (and say why).
                        append_note.set("Checking the files...".to_string());
                        append_progress.set(Some(0.0));
                        let (b2, o2) = (base.clone(), others.clone());
                        let check = tokio::task::spawn_blocking(move || crate::media::cutter::check_append(&b2, &o2)).await;
                        let reencode = match check {
                            Ok(Ok(None)) => {
                                append_note.set("The files match, so they are joined without re-encoding.".to_string());
                                false
                            }
                            Ok(Ok(Some(why))) => {
                                append_note.set(format!("Re-encoding to join them. {}.", why));
                                true
                            }
                            Ok(Err(e)) => {
                                append_progress.set(None);
                                alert_dialog.set(Some(("Could not append".to_string(), e, None)));
                                return;
                            }
                            Err(e) => {
                                append_progress.set(None);
                                alert_dialog.set(Some(("Could not append".to_string(), e.to_string(), None)));
                                return;
                            }
                        };

                        let settings = export_settings.read().clone();
                        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<f64>();
                        let (b3, o3) = (base.clone(), others.clone());
                        let handle = tokio::task::spawn_blocking(move || {
                            crate::media::cutter::append_videos(&b3, &o3, reencode, &settings, move |p| {
                                let _ = tx.send(p);
                            })
                        });
                        while let Some(p) = rx.recv().await {
                            append_progress.set(Some(p));
                        }
                        let res = handle.await;
                        append_progress.set(None);
                        let result = match res {
                            Ok(Ok(r)) => r,
                            Ok(Err(e)) => {
                                if e != "Job was cancelled" {
                                    alert_dialog.set(Some(("Could not append".to_string(), e, None)));
                                }
                                return;
                            }
                            Err(e) => {
                                alert_dialog.set(Some(("Could not append".to_string(), e.to_string(), None)));
                                return;
                            }
                        };

                        // Open the joined file but keep this edit: one cut list.
                        let old_segments = segments.read().clone();
                        let old_duration = meta.duration;
                        let old_project = current_project_path.read().clone();
                        record_history_fn(segments, history_past, history_future);
                        keep_edits_on_load.set(true);
                        load_video_path(
                            result.output_path.clone(),
                            metadata,
                            current_time,
                            is_playing,
                            segments,
                            active_segment_id,
                            current_project_path,
                            chapter_import_prompt,
                            recent_items,
                            toast,
                            alert_dialog,
                        )
                        .await;
                        let loaded = metadata.read().as_ref().map(|m| m.file_path == result.output_path).unwrap_or(false);
                        if !loaded {
                            keep_edits_on_load.set(false);
                            return;
                        }
                        chapter_import_prompt.set(None);
                        let new_total = metadata
                            .read()
                            .as_ref()
                            .map(|m| m.duration)
                            .unwrap_or_else(|| result.part_durations.iter().sum());

                        let mut segs = old_segments;
                        // Nothing cut yet (one clip over the whole video): it grows to the joined video.
                        let untouched = segs.len() == 1 && segs[0].start <= 0.05 && (segs[0].end - old_duration).abs() <= 0.1;
                        let mut last_id = None;
                        if untouched || segs.is_empty() {
                            if segs.is_empty() {
                                segs.push(Segment::new("seg-1", "Clip 1", 0.0, new_total, get_clip_color(0)));
                            } else {
                                segs[0].end = new_total;
                            }
                            last_id = Some(segs[0].id.clone());
                        } else {
                            // Each appended video gets its own clip, named after the file.
                            let mut t = result.part_durations.first().copied().unwrap_or(old_duration);
                            for (path, d) in others.iter().zip(result.part_durations.iter().skip(1)) {
                                let start = t.min(new_total);
                                let end = (t + d).min(new_total);
                                t += d;
                                if end - start <= 0.01 {
                                    continue;
                                }
                                let name = std::path::Path::new(path)
                                    .file_stem()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("Appended")
                                    .to_string();
                                let id = format!("seg-{}-{}", fastrand::u64(..), fastrand::u32(..));
                                let color = get_clip_color(segs.len());
                                segs.push(Segment::new(&id, &name, start, end, color));
                                last_id = Some(id);
                            }
                        }
                        segments.set(segs);
                        if let Some(id) = last_id {
                            active_segment_id.set(Some(id.clone()));
                            selected_segment_ids.set(vec![id]);
                        }
                        current_project_path.set(old_project);
                        is_dirty.set(true);
                        spawn(async move {
                            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                            keep_edits_on_load.set(false);
                        });
                    });
                },
                on_open_url: on_open_url,
                on_open_project: on_open_project,
                on_save_project: on_save_project,
                on_save_project_as: on_save_project_as,
                on_open_recent_item: on_open_recent_item,
                on_clear_recent_items: on_clear_recent_items,
                on_add_to_queue: on_add_to_queue,
                on_open_queue: move |_| active_modal.set(ModalType::Queue),
                on_open_commands: move |_| {
                    let cur = *active_modal.read();
                    if cur == ModalType::CommandHistory {
                        active_modal.set(ModalType::None);
                    } else {
                        active_modal.set(ModalType::CommandHistory);
                    }
                },
                on_open_export: move |_| {
                    export_open_presets.set(false);
                    active_modal.set(ModalType::Export);
                },
                on_open_presets: move |_| {
                    export_open_presets.set(true);
                    active_modal.set(ModalType::Export);
                },
                on_open_settings: move |_| {
                    settings_initial_tab.set(crate::components::modals::settings_modal::SettingsTabId::General);
                    active_modal.set(ModalType::Settings);
                },
                on_open_help: move |t: HelpModalType| {
                    active_modal.set(ModalType::Help(t));
                },
                on_check_updates: move |_| update_dialog.set(Some(None)),
                on_report_problem: move |_| show_report_problem.set(true),
                on_add_clip: on_add_segment,
                on_combine_clips: on_combine_selected_clips,
                on_invert_clips: on_invert_clips,
                on_sort_clips: on_sort_clips,
                on_shuffle_clips: on_shuffle_clips,
                on_clear_all_clips: on_clear_all_clips,
                on_undo: on_undo,
                on_redo: on_redo,
                can_undo: can_undo,
                can_redo: can_redo,
                on_copy: on_copy,
                on_paste: on_paste,
                can_copy: can_copy,
                can_paste: can_paste,
                on_duplicate_clip: on_duplicate_clip,
                on_split_at_playhead: on_split_at_playhead,
                can_split: can_split,
                on_select_all: on_select_all,
                can_select_all: can_select_all,
                on_exit: move |_| quit_app(),
                on_close_video: move |_| {
                    // Autosave on: save and close. Off with unsaved changes: ask first.
                    if !save_now() && crate::state::needs_close_confirm() {
                        show_close_video_confirm.set(true);
                    } else {
                        close_video_now();
                    }
                },
                on_open_tool: move |t: ModalType| active_modal.set(t),
                on_zoom_in: move |_| change_zoom(Some(0.1)),
                on_zoom_out: move |_| change_zoom(Some(-0.1)),
                on_reset_zoom: move |_| change_zoom(None),
                on_set_zoom: move |factor: f64| {
                    let mut s = app_settings.read().clone();
                    let clamped = (factor * 100.0).round() / 100.0;
                    s.zoom_factor = clamped.max(0.75_f64).min(1.6_f64);
                    dioxus::desktop::window().set_zoom_level(s.zoom_factor);
                    crate::state::save_settings(&s);
                    app_settings.set(s);
                },
                on_set_theme: move |t: String| {
                    let mut s = app_settings.read().clone();
                    s.theme = t.clone();
                    let js = format!("if (window.__setTheme) window.__setTheme({:?});", t);
                    let _ = eval(&js);
                    crate::state::save_settings(&s);
                    app_settings.set(s);
                },
                on_toggle_theme: move |_| {
                    let mut s = app_settings.read().clone();
                    let next_theme = if s.theme == "light" { "dark" } else { "light" };
                    s.theme = next_theme.to_string();
                    let js = format!("if (window.__setTheme) window.__setTheme({:?});", s.theme);
                    let _ = eval(&js);
                    crate::state::save_settings(&s);
                    app_settings.set(s);
                },
            }

            if *is_dragging_over.read() {
                div {
                    class: "absolute inset-0 z-50 bg-teal-950/80 backdrop-blur-xs border-4 border-dashed border-teal-400 flex flex-col items-center justify-center pointer-events-none",
                    svg {
                        class: "w-16 h-16 text-teal-400 animate-bounce mb-3",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "currentColor",
                        stroke_width: "2",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        path { d: "M4 14.899A7 7 0 1 1 15.71 8h1.79a4.5 4.5 0 0 1 2.5 8.242" }
                        path { d: "M12 12v9" }
                        path { d: "m16 16-4-4-4 4" }
                    }
                    h2 { class: "text-xl font-semibold text-white", "Drop media to import" }
                    p { class: "text-sm text-teal-200", "File will be loaded into the workspace." }
                }
            }

            div { class: "flex flex-1 overflow-hidden relative",
                if metadata.read().is_none() {
                    div { class: "flex-1 flex flex-col items-center justify-center p-8 bg-zinc-950 overflow-y-auto",
                        div { class: "w-full max-w-4xl grid grid-cols-1 md:grid-cols-[1.1fr_0.9fr] border border-zinc-800 rounded-xl overflow-hidden shadow-2xl bg-[#18191d]",
                            section { class: "p-8 md:p-10 bg-[#15161a] border-b md:border-b-0 md:border-r border-zinc-800",
                                div {
                                    style: "width: 64px; height: 64px; border-radius: 16px; overflow: hidden; display: flex; align-items: center; justify-content: center; margin-bottom: 24px; box-shadow: 0 4px 16px rgba(166, 255, 18, 0.14);",
                                    img {
                                        style: "width: 100%; height: 100%; object-fit: cover; display: block; user-select: none; pointer-events: none;",
                                        src: "{crate::file_association::get_icon_data_url()}",
                                        alt: "HybridCut",
                                    }
                                }
                                h2 { class: "text-2xl font-semibold text-zinc-100",
                                    "Start a new edit"
                                }
                                p { class: "text-sm text-zinc-400 leading-relaxed mt-2 max-w-md",
                                    "Open a video file or project to begin."
                                }
                                div { class: "flex flex-wrap gap-2 mt-7",
                                    button {
                                        r#type: "button",
                                        class: "px-4 py-2.5 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md text-xs font-bold transition-colors flex items-center justify-center cursor-pointer shadow-md active:scale-95",
                                        onclick: move |_| on_open_video(()),
                                        span { "Open video" }
                                    }
                                    button {
                                        r#type: "button",
                                        class: "px-4 py-2.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-md text-xs font-semibold transition-colors flex items-center justify-center cursor-pointer",
                                        onclick: move |_| on_open_project(()),
                                        span { "Open project" }
                                    }
                                }
                            }

                            aside { class: "welcome-options p-8 md:p-10 flex flex-col justify-between",
                                div {
                                    p { class: "text-base font-semibold text-zinc-100", "Import options" }
                                    div { class: "mt-5 space-y-3",
                                        div { class: "p-4 bg-[#101115] border border-zinc-800 rounded-xl",
                                            p { class: "text-base font-semibold text-zinc-100", "Video file" }
                                            p { class: "text-sm text-zinc-400 leading-6 mt-1.5",
                                                "Drag a file into this window or choose Open video. Common formats and FFmpeg-compatible media are supported."
                                            }
                                        }
                                        div { class: "p-4 bg-[#101115] border border-zinc-800 rounded-xl",
                                            p { class: "text-base font-semibold text-zinc-100", "HybridCut project" }
                                            p { class: "text-sm text-zinc-400 leading-6 mt-1.5",
                                                "Restore a project to restore its source file, cut list, and editing state."
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                } else {
                    // Left Sidebar: CutList (Always in DOM to animate smoothly via CSS transitions)
                    CutList {
                        fps: metadata.read().as_ref().map(|m| m.fps).unwrap_or(30.0),
                        metadata: metadata.read().clone(),
                        segments: segments.read().clone(),
                        active_segment_id: effective_active_id.clone(),
                        selected_segment_ids: selected_segment_ids.read().clone(),
                        is_dirty: *is_dirty.read(),
                        is_collapsed: *is_sidebar_collapsed.read(),
                        on_select_segment: move |id: String| {
                            if active_segment_id.read().as_ref() != Some(&id) {
                                active_segment_id.set(Some(id.clone()));
                                selected_segment_ids.set(vec![id]);
                            }
                        },
                        on_toggle_select_segment: on_toggle_select_segment,
                        on_seek: on_seek,
                        on_add_segment: on_add_segment,
                        on_add_multiple_segments: move |new_segs: Vec<Segment>| {
                            add_multiple_segments_fn(
                                new_segs,
                                segments,
                                active_segment_id,
                                selected_segment_ids,
                                current_time,
                                metadata,
                                history_past,
                                history_future,
                            );
                            is_dirty.set(true);
                        },
                        on_sort_segments: on_sort_clips,
                        on_move_segment: on_move_segment,
                        on_reorder_segment: on_reorder_segment,
                        on_delete_segment: on_delete_segment,
                        on_update_name: on_update_name,
                        on_update_color: on_update_color,
                        on_toggle_audio_muted: on_toggle_audio_muted,
                        on_extend_segment: on_extend_segment,
                        on_play_segment: on_play_segment,
                        on_open_export: move |_| active_modal.set(ModalType::Export),
                        on_save_project: on_save_project,
                    }

                    button {
                        r#type: "button",
                        title: if *is_sidebar_collapsed.read() { "Show Cut List Sidebar (Ctrl+B)" } else { "Collapse Cut List Sidebar (Ctrl+B)" },
                        class: "absolute top-1/2 -translate-y-1/2 z-30 w-3.5 h-12 flex items-center justify-center bg-zinc-800/90 hover:bg-zinc-700 text-zinc-400 hover:text-teal-300 border border-l-0 border-zinc-700/80 rounded-r-md shadow-md cursor-pointer group sidebar-handle-transition",
                        style: if *is_sidebar_collapsed.read() { "left: 0px;" } else { "left: 320px;" },
                        onclick: move |_| {
                            let c = *is_sidebar_collapsed.read();
                            is_sidebar_collapsed.set(!c);
                        },
                        if *is_sidebar_collapsed.read() {
                            svg {
                                class: "w-3 h-3 group-hover:translate-x-0.5 transition-transform",
                                view_box: "0 0 24 24",
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "2",
                                polyline { points: "9 18 15 12 9 6" }
                            }
                        } else {
                            svg {
                                class: "w-3 h-3 group-hover:-translate-x-0.5 transition-transform",
                                view_box: "0 0 24 24",
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "2",
                                polyline { points: "15 18 9 12 15 6" }
                            }
                        }
                    }

                    div { class: "flex-1 flex flex-col min-w-0 p-3 gap-3 overflow-hidden bg-zinc-950",
                        div { class: "flex-1 min-h-[260px] min-h-0 flex flex-col overflow-hidden",
                            VideoPlayer {
                                metadata: metadata.read().clone(),
                                is_playing: *is_playing.read(),
                                volume: *volume.read(),
                                is_muted: *is_muted.read(),
                                playback_rate: *playback_rate.read(),
                                rotate_deg: *rotate_deg.read(),
                                flip: flip_mode.read().clone(),
                                crop_mode: crop_mode.read().clone(),
                                custom_crop: export_settings.read().custom_crop,
                                crop_position: export_settings.read().crop_position,
                                color_grade: export_settings.read().color_grade.clone(),
                                audio_channel_repair: export_settings.read().audio_channel_repair.clone(),
                                muted_ranges: segments
                                    .read()
                                    .iter()
                                    .filter(|s| s.audio_muted)
                                    .map(|s| (s.start, s.end))
                                    .collect::<Vec<(f64, f64)>>(),
                                cut_ranges: segments
                                    .read()
                                    .iter()
                                    .map(|s| (s.start, s.end))
                                    .collect::<Vec<(f64, f64)>>(),
                                on_change_audio_track: on_change_audio_track,
                                transport_left: rsx! {
                                    crate::components::playhead_hud::PlayheadHud {
                                        metadata: metadata.read().clone(),
                                        duration: metadata.read().as_ref().map(|m| m.duration).unwrap_or(1.0),
                                        fps: metadata.read().as_ref().map(|m| m.fps).unwrap_or(30.0),
                                        current_time: current_time,
                                        on_seek: on_seek,
                                    }
                                },
                                on_toggle_play: on_toggle_play,
                                on_step_frame: on_step_frame,
                                on_seek_relative: on_seek_relative,
                                on_jump_in: on_jump_in,
                                on_jump_out: on_jump_out,
                                on_set_in: on_set_in,
                                on_set_out: on_set_out,
                                on_toggle_mute: move |_| {
                                    let m = *is_muted.read();
                                    is_muted.set(!m);
                                    let js = format!(
                                        "var v = document.getElementById('hybridcut-video'); if (v) v.muted = {};",
                                        !m
                                    );
                                    let _ = eval(&js);
                                },
                                on_set_volume: move |v| {
                                    volume.set(v);
                                    is_muted.set(v == 0.0);
                                    let js = format!(
                                        "var v = document.getElementById('hybridcut-video'); if (v) {{ v.volume = {:.2}; v.muted = {}; }}",
                                        v, v == 0.0
                                    );
                                    let _ = eval(&js);
                                },
                                on_change_rate: move |r| {
                                    playback_rate.set(r);
                                    let js = format!(
                                        "var v = document.getElementById('hybridcut-video'); if (v) v.playbackRate = {:.2}; if (window.__hybridcutTimeline && window.__hybridcutTimeline.onPlaybackRateChanged) {{ window.__hybridcutTimeline.onPlaybackRateChanged({:.2}); }}",
                                        r, r
                                    );
                                    let _ = eval(&js);
                                },
                                on_change_rotate: move |deg| {
                                    rotate_deg.set(deg);
                                    let mut s = export_settings.read().clone();
                                    s.rotate_deg = deg;
                                    let src = metadata.read().as_ref().map(|m| m.file_path.clone()).unwrap_or_default();
                                    default_container_for_rotation(&mut s, &src, deg);
                                    output_container.set(s.output_container.clone());
                                    export_settings.set(s);
                                },
                                on_change_crop: move |c: String| {
                                    crop_mode.set(c.clone());
                                    let mut s = export_settings.read().clone();
                                    s.aspect_ratio_crop = c.clone();
                                    if c == "custom" && (s.custom_crop.is_none() || s.custom_crop.as_ref().map(|r| r.width <= 0.02 || r.height <= 0.02).unwrap_or(false)) {
                                        s.custom_crop = Some(crate::state::CropRect::default());
                                    }
                                    if c != "original" && s.mode != "accurate" {
                                        s.mode = "accurate".to_string();
                                        if s.audio_action == "copy" {
                                            s.audio_action = "aac".to_string();
                                        }
                                    }
                                    export_settings.set(s);
                                },
                                on_change_custom_crop: move |c: crate::state::CropRect| {
                                    let mut s = export_settings.read().clone();
                                    s.custom_crop = Some(c);
                                    s.aspect_ratio_crop = "custom".to_string();
                                    s.mode = "accurate".to_string();
                                    if s.audio_action == "copy" {
                                        s.audio_action = "aac".to_string();
                                    }
                                    export_settings.set(s);
                                    crop_mode.set("custom".to_string());
                                },
                                on_change_crop_pos: move |pos: f64| {
                                    let mut s = export_settings.read().clone();
                                    s.crop_position = pos;
                                    export_settings.set(s);
                                },
                                on_change_color_grade: move |cg: crate::state::ColorGradeSettings| {
                                    let mut s = export_settings.read().clone();
                                    let is_act = cg.is_active();
                                    s.color_grade = cg;
                                    if is_act && s.mode != "accurate" {
                                        s.mode = "accurate".to_string();
                                        if s.audio_action == "copy" {
                                            s.audio_action = "aac".to_string();
                                        }
                                    }
                                    export_settings.set(s);
                                    is_dirty.set(true);
                                },
                                 on_take_snapshot: {
                                    let handle_take_snapshot = handle_take_snapshot.clone();
                                    move |_| {
                                        handle_take_snapshot();
                                    }
                                },
                            }
                        }

                        div { class: "shrink-0",
                            Timeline {
                                metadata: metadata.read().clone(),
                                duration: metadata.read().as_ref().map(|m| m.duration).unwrap_or(1.0),
                                current_time: current_time,
                                fps: metadata.read().as_ref().map(|m| m.fps).unwrap_or(30.0),
                                segments: segments.read().clone(),
                                active_segment_id: effective_active_id.clone(),
                                on_seek: on_seek,
                                on_time_update: on_time_update,
                                on_select_segment: move |id: String| {
                                    if active_segment_id.read().as_ref() != Some(&id) {
                                        active_segment_id.set(Some(id.clone()));
                                        selected_segment_ids.set(vec![id]);
                                    }
                                },
                                on_update_segment: move |(s, e): (f64, f64)| {
                                    update_active_segment(segments, active_segment_id, history_past, history_future, is_dirty, s, e);
                                },
                                on_play_segment: on_play_segment,
                                on_reorder_segment: on_reorder_segment,
                                on_sort_segments: on_sort_clips,
                                on_toggle_play: on_toggle_play,
                                on_step_frame: on_step_frame,
                                on_seek_relative: on_seek_relative,
                                on_set_in: on_set_in,
                                on_set_out: on_set_out,
                                on_jump_in: on_jump_in,
                                on_jump_out: on_jump_out,
                                on_playback_change: on_playback_change,
                                thumbnails: thumbnails.read().clone(),
                                thumbnails_loading: *thumbnails_loading.read(),
                                on_request_thumbnails: on_request_thumbnails,
                                waveform_url: waveform_url.read().clone(),
                                waveform_loading: *waveform_loading.read(),
                                on_request_waveform: on_request_waveform,
                                // IN/OUT clip editor now sits in the timeline header row (saves a row)
                                header_center: rsx! {
                                    TimecodeDisplay {
                                        fps: metadata.read().as_ref().map(|m| m.fps).unwrap_or(30.0),
                                        duration: metadata.read().as_ref().map(|m| m.duration).unwrap_or(1.0),
                                        active_segment: active_seg.clone(),
                                        on_update_segment: move |(s, e)| update_active_segment(segments, active_segment_id, history_past, history_future, is_dirty, s, e),
                                        on_nudge_start: move |delta| {
                                            let fps = metadata.read().as_ref().map(|m| m.fps).unwrap_or(30.0);
                                            let frame_sec = 1.0 / fps;
                                            let act_id = active_segment_id.read().clone();
                                            if let Some(id) = act_id {
                                                let segs = segments.read();
                                                if let Some(s) = segs.iter().find(|s| s.id == id) {
                                                    let next = (s.start + (delta as f64 * frame_sec)).clamp(0.0, s.end - frame_sec);
                                                    update_active_segment(segments, active_segment_id, history_past, history_future, is_dirty, next, s.end);
                                                }
                                            }
                                        },
                                        on_nudge_end: move |delta| {
                                            let fps = metadata.read().as_ref().map(|m| m.fps).unwrap_or(30.0);
                                            let dur = metadata.read().as_ref().map(|m| m.duration).unwrap_or(1.0);
                                            let frame_sec = 1.0 / fps;
                                            let act_id = active_segment_id.read().clone();
                                            if let Some(id) = act_id {
                                                let segs = segments.read();
                                                if let Some(s) = segs.iter().find(|s| s.id == id) {
                                                    let next = (s.end + (delta as f64 * frame_sec)).clamp(s.start + frame_sec, dur);
                                                    update_active_segment(segments, active_segment_id, history_past, history_future, is_dirty, s.start, next);
                                                }
                                            }
                                        },
                                    }
                                },
                            }
                        }
                    }
                }
            }

            // Floating Warning Notifications Toast Stack (Slides in from right, auto-dismisses to right, manual dismiss)
            div {
                class: "fixed top-14 right-4 z-40 flex flex-col gap-2.5 max-w-md w-full pointer-events-none",
                aria_live: "polite",

                if let Some(ref meta) = *metadata.read() {
                    if meta.is_vfr && !*is_vfr_banner_dismissed.read() {
                        crate::components::vfr_warning_banner::VfrWarningBanner {
                            is_vfr: meta.is_vfr,
                            reason: meta.vfr_reason.clone(),
                            on_dismiss: move |_| is_vfr_banner_dismissed.set(true),
                        }
                    }
                }

                // Restored edits notice (a video's saved project was loaded)
                if let Some(summary) = restored_edits.read().clone() {
                    crate::components::warning_toast::WarningToast {
                        on_dismiss: move |_| restored_edits.set(None),
                        duration: 12000,
                        div { class: "flex items-start gap-2.5 min-w-0 pr-6",
                            svg {
                                class: "w-5 h-5 text-teal-400 shrink-0 mt-0.5",
                                view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                                path { d: "M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8" }
                                path { d: "M3 3v5h5" }
                                path { d: "M12 7v5l4 2" }
                            }
                            div { class: "min-w-0",
                                span { class: "font-semibold text-sm text-zinc-100", "Restored your previous edits" }
                                p { class: "text-xs text-zinc-400 mt-1", "{summary}" }
                                button {
                                    r#type: "button",
                                    onclick: move |_| {
                                        // Back to the untouched video: one clip, no picture edits.
                                        let dur = metadata.peek().as_ref().map(|m| m.duration).unwrap_or(0.0);
                                        segments.set(vec![Segment::new("seg-1", "Clip 1", 0.0, dur, get_clip_color(0))]);
                                        active_segment_id.set(Some("seg-1".to_string()));
                                        selected_segment_ids.set(vec!["seg-1".to_string()]);
                                        rotate_deg.set(0);
                                        flip_mode.set("none".to_string());
                                        crop_mode.set("original".to_string());
                                        let fresh = ExportSettings::default();
                                        let mut es = export_settings.peek().clone();
                                        es.rotate_deg = 0;
                                        es.flip = "none".to_string();
                                        es.aspect_ratio_crop = "original".to_string();
                                        es.crop_position = fresh.crop_position;
                                        es.custom_crop = None;
                                        es.color_grade = fresh.color_grade.clone();
                                        export_settings.set(es);
                                        history_past.set(Vec::new());
                                        history_future.set(Vec::new());
                                        restored_edits.set(None);
                                    },
                                    class: "mt-2 px-3 py-1 text-xs font-semibold rounded-md bg-zinc-800 hover:bg-zinc-700 text-zinc-200 cursor-pointer transition-colors",
                                    "Start fresh"
                                }
                            }
                        }
                    }
                }

                if let Some(ref snap_data) = *snapshot_toast.read() {
                    crate::components::snapshot_warning_toast::SnapshotWarningToast {
                        data: snap_data.clone(),
                        on_dismiss: move |_| snapshot_toast.set(None),
                    }
                }

                if let Some(ref issue) = *detected_audio_channel_issue.read() {
                    if !*is_audio_channel_banner_dismissed.read() {
                        crate::components::audio_channel_warning_banner::AudioChannelWarningBanner {
                            issue: issue.clone(),
                            on_dismiss: move |_| {
                                is_audio_channel_banner_dismissed.set(true);
                            },
                            on_apply_repair: move |mode: String| {
                                let mut es = export_settings.read().clone();
                                es.audio_channel_repair = Some(mode);
                                export_settings.set(es);
                                is_dirty.set(true);
                            },
                        }
                    }
                }
            }

            if *active_modal.read() == ModalType::Export {
                ExportModal {
                    metadata: metadata.read().clone(),
                    settings: export_settings.read().clone(),
                    default_export_dir: app_settings.read().default_export_dir.clone(),
                    on_change_settings: move |s: ExportSettings| {
                        output_container.set(s.output_container.clone());
                        output_dir.set(s.output_dir.clone());
                        export_settings.set(s);
                    },
                    encoders: encoders.read().clone(),
                    on_start_export: on_start_export,
                    on_add_to_queue: on_add_to_queue,
                    on_close: move |_| {
                        export_open_presets.set(false);
                        active_modal.set(ModalType::None);
                    },
                    recent_job: recent_cut_job.read().clone(),
                    segment_count: segments.read().len(),
                    segments: segments.read().clone(),
                    selected_segment_ids: {
                        let mut ids = selected_segment_ids.read().clone();
                        if let Some(ref act) = *active_segment_id.read() {
                            if !ids.contains(act) {
                                ids.push(act.clone());
                            }
                        }
                        ids
                    },
                    export_selected_only: *export_selected_only.read(),
                    on_toggle_selected_only: move |v: bool| export_selected_only.set(v),
                    current_time: *current_time.read(),
                    rotate_deg: *rotate_deg.read(),
                    crop_mode: crop_mode.read().clone(),
                    is_exporting: *is_exporting.read(),
                    initial_open_presets: *export_open_presets.read(),
                    scanned_keyframes: {
                        let cur_path = metadata.read().as_ref().map(|m| m.file_path.clone());
                        auto_keyframes
                            .read()
                            .as_ref()
                            .filter(|(p, _)| cur_path.as_deref() == Some(p.as_str()))
                            .map(|(_, k)| k.clone())
                            .unwrap_or_default()
                    },
                    keyframes_scanning: *keyframes_scanning.read(),
                }
            }

            if *active_modal.read() == ModalType::Settings {
                SettingsModal {
                    settings: app_settings.read().clone(),
                    initial_tab: *settings_initial_tab.read(),
                    on_save: move |new_settings: crate::state::AppSettings| {
                        let prev_default = app_settings.read().default_export_dir.clone();
                        app_settings.set(new_settings.clone());
                        crate::state::save_settings(&new_settings);
                        *CUSTOM_SHORTCUTS.write() = new_settings.shortcuts.clone();
                        crate::media::taskbar::set_enabled(new_settings.taskbar_progress_enabled);
                        crate::media::notification::set_enabled(new_settings.notifications_enabled);
                        let mut es = export_settings.read().clone();
                        if es.output_dir.is_empty() || es.output_dir == prev_default {
                            es.output_dir = new_settings.default_export_dir.clone();
                            output_dir.set(new_settings.default_export_dir.clone());
                            export_settings.set(es);
                        }
                        // Apply accent + theme via JS
                        let js = format!(
                            "if (window.__applyAccentColor) window.__applyAccentColor({:?}); if (window.__setTheme) window.__setTheme({:?});",
                            new_settings.accent_color,
                            new_settings.theme
                        );
                        let _ = dioxus::document::eval(&js);
                        // Apply zoom natively
                        dioxus::desktop::window().set_zoom_level(new_settings.zoom_factor);
                        ffmpeg_detection.set(crate::media::bin_resolver::detect_binaries());
                    },
                    on_close: move |_| active_modal.set(ModalType::None),
                }
            }

            if *show_report_problem.read() {
                ReportProblemModal { on_close: move |_| show_report_problem.set(false) }
            }

            // Tools > Batch Process Files: jobs go to the export queue
            if *active_modal.read() == ModalType::BatchProcess {
                BatchModal {
                    default_export_dir: app_settings.read().default_export_dir.clone(),
                    on_close: move |_| active_modal.set(ModalType::None),
                    on_add_jobs: move |(items, start_now): (Vec<crate::components::modals::batch_modal::BatchItem>, bool)| {
                        let def_dir = app_settings.read().default_export_dir.clone();
                        let mut q = export_queue.read().clone();
                        for (i, (meta, settings, segs)) in items.iter().enumerate() {
                            let mut job = create_cut_job_from_state(meta, settings, segs, &def_dir);
                            // Made in the same millisecond: keep ids unique.
                            job.id = format!("{}-{}", job.id, i);
                            q.push(job);
                        }
                        export_queue.set(q);
                        active_modal.set(ModalType::Queue);
                        if start_now {
                            is_queue_paused.set(false);
                            crate::media::cutter::resume_active_cut();
                            crate::media::taskbar::set_resumed();
                            process_next_queued_job(
                                export_queue,
                                is_exporting,
                                is_queue_paused,
                                when_done_action,
                                recent_cut_job,
                                toast,
                            );
                        }
                    },
                }
            }

            if *active_modal.read() == ModalType::ExportClipList {
                if let Some(ref meta) = *metadata.read() {
                    ExportClipListModal {
                        segments: segments.read().clone(),
                        fps: meta.fps,
                        video_name: meta.file_name.clone(),
                        on_close: move |_| active_modal.set(ModalType::None),
                    }
                }
            }

            // Update dialog (startup check or Help > Check for Updates)
            if let Some(found) = update_dialog.read().clone() {
                UpdateModal {
                    found: found,
                    on_close: move |_| update_dialog.set(None),
                }
            }

            if let ModalType::Help(help_type) = *active_modal.read() {
                HelpModal {
                    r#type: help_type,
                    shortcuts: app_settings.read().shortcuts.clone(),
                    on_configure_shortcuts: move |_| {
                        settings_initial_tab.set(crate::components::modals::settings_modal::SettingsTabId::Shortcuts);
                        active_modal.set(ModalType::Settings);
                    },
                    on_close: move |_| active_modal.set(ModalType::None),
                }
            }

            if *active_modal.read() == ModalType::OpenUrl {
                OpenUrlModal {
                    default_dir: if !output_dir.read().is_empty() {
                        Some(output_dir.read().clone())
                    } else if !app_settings.read().default_export_dir.is_empty() {
                        Some(app_settings.read().default_export_dir.clone())
                    } else {
                        None
                    },
                    on_submit: move |url: String| {
                        active_modal.set(ModalType::None);
                        spawn(async move {
                            load_video_path(
                                url,
                                metadata,
                                current_time,
                                is_playing,
                                segments,
                                active_segment_id,
                                current_project_path,
                                chapter_import_prompt,
                                recent_items,
                                toast,
                                alert_dialog,
                            )
                            .await;
                        });
                    },
                    on_close: move |_| active_modal.set(ModalType::None),
                }
            }

            if *active_modal.read() == ModalType::Queue {
                QueueModal {
                    jobs: export_queue,
                    is_paused: is_queue_paused,
                    when_done_action: when_done_action,
                    on_start_queue: on_start_queue,
                    on_pause_queue: on_pause_queue,
                    on_stop_queue: on_stop_queue,
                    on_cancel_job: on_cancel_job,
                    on_remove_job: on_remove_job,
                    on_retry_job: on_retry_job,
                    on_clear_completed: on_clear_completed,
                    on_clear_all: on_clear_all,
                    on_clear_selected: on_clear_selected,
                    on_reset_selected: on_reset_selected,
                    on_retry_failed: on_retry_failed,
                    on_retry_all: on_retry_all,
                    on_close: move |_| active_modal.set(ModalType::None),
                }
            }

            if *active_modal.read() == ModalType::QuickActions {
                if let Some(meta) = metadata.read().as_ref() {
                    QuickActionsModal {
                        metadata: meta.clone(),
                        current_timeline_segments: segments.read().clone(),
                        on_apply: move |(new_segs, rot_deg): (Vec<Segment>, i32)| {
                            if rot_deg != 0 {
                                rotate_deg.set(rot_deg);
                            }
                            if !new_segs.is_empty() {
                                if let Some(first) = new_segs.first() {
                                    active_segment_id.set(Some(first.id.clone()));
                                    current_time.set(first.start);
                                }
                                record_history_fn(segments, history_past, history_future);
                                segments.set(new_segs);
                            }
                            set_toast("Applied Quick Action results to timeline".to_string(), false, toast);
                        },
                        on_close: move |_| active_modal.set(ModalType::None),
                    }
                }
            }

            if *active_modal.read() == ModalType::SceneDetect {
                if let Some(meta) = metadata.read().as_ref() {
                    crate::tools::detection::SceneDetectModal {
                        video_path: meta.file_path.clone(),
                        video_duration: meta.duration,
                        on_apply: move |(new_segs, is_replace): (Vec<Segment>, bool)| {
                            record_history_fn(segments, history_past, history_future);
                            if let Some(first) = new_segs.first() {
                                active_segment_id.set(Some(first.id.clone()));
                                current_time.set(first.start);
                            }
                            if is_replace {
                                segments.set(new_segs);
                            } else {
                                let mut cur = segments.read().clone();
                                cur.extend(new_segs);
                                segments.set(cur);
                            }
                            set_toast("Applied detected scenes to timeline".to_string(), false, toast);
                        },
                        on_close: move |_| active_modal.set(ModalType::None),
                    }
                }
            }

            if *active_modal.read() == ModalType::SilenceDetect {
                if let Some(meta) = metadata.read().as_ref() {
                    crate::tools::detection::SilenceDetectModal {
                        video_path: meta.file_path.clone(),
                        video_duration: meta.duration,
                        on_apply: move |(new_segs, is_replace): (Vec<Segment>, bool)| {
                            record_history_fn(segments, history_past, history_future);
                            if let Some(first) = new_segs.first() {
                                active_segment_id.set(Some(first.id.clone()));
                                current_time.set(first.start);
                            }
                            if is_replace {
                                segments.set(new_segs);
                            } else {
                                let mut cur = segments.read().clone();
                                cur.extend(new_segs);
                                segments.set(cur);
                            }
                            set_toast("Applied speech clips to timeline".to_string(), false, toast);
                        },
                        on_close: move |_| active_modal.set(ModalType::None),
                    }
                }
            }

            // Keyframe Scan Modal: fills metadata.keyframes (timeline markers, export keyframe checks)
            if *active_modal.read() == ModalType::KeyframeScan {
                if let Some(meta) = metadata.read().as_ref() {
                    crate::tools::keyframes::KeyframeScanModal {
                        video_path: meta.file_path.clone(),
                        duration: meta.duration,
                        existing: meta.keyframes.clone(),
                        on_scanned: move |kfs: Vec<f64>| {
                            if let Some(m) = metadata.write().as_mut() {
                                m.keyframes = kfs;
                            }
                        },
                        on_close: move |_| active_modal.set(ModalType::None),
                    }
                }
            }

            if *active_modal.read() == ModalType::BlackFreezeDetect {
                if let Some(meta) = metadata.read().as_ref() {
                    crate::tools::detection::BlackFreezeDetectModal {
                        video_path: meta.file_path.clone(),
                        video_duration: meta.duration,
                        on_apply: move |new_segs: Vec<Segment>| {
                            record_history_fn(segments, history_past, history_future);
                            if let Some(first) = new_segs.first() {
                                active_segment_id.set(Some(first.id.clone()));
                                current_time.set(first.start);
                            }
                            // These clips replace the old ones: a clip left in the list would still
                            // cover the parts that were just removed.
                            segments.set(new_segs);
                            set_toast("Applied to the Clips list".to_string(), false, toast);
                        },
                        on_close: move |_| active_modal.set(ModalType::None),
                    }
                }
            }

            if *active_modal.read() == ModalType::AudioExtract {
                if let Some(meta) = metadata.read().as_ref() {
                    crate::tools::audio::AudioExtractModal {
                        video_path: meta.file_path.clone(),
                        metadata: Some(meta.clone()),
                        current_time: *current_time.read(),
                        active_segment_range: seg_range,
                        active_segment_loop_end: seg_loop_end,
                        on_close: move |_| active_modal.set(ModalType::None),
                    }
                }
            }

            if *active_modal.read() == ModalType::AudioSync {
                if let Some(meta) = metadata.read().as_ref() {
                    crate::tools::audio::AudioSyncModal {
                        video_path: meta.file_path.clone(),
                        metadata: Some(meta.clone()),
                        on_close: move |_| active_modal.set(ModalType::None),
                    }
                }
            }

            if *active_modal.read() == ModalType::ChannelRepair {
                if let Some(meta) = metadata.read().as_ref() {
                    crate::tools::audio::AudioChannelRepairModal {
                        video_path: meta.file_path.clone(),
                        metadata: Some(meta.clone()),
                        initial_analysis: detected_audio_channel_issue.read().clone(),
                        current_repair_mode: export_settings.read().audio_channel_repair.clone(),
                        on_apply: move |mode: Option<String>| {
                            let mut es = export_settings.read().clone();
                            es.audio_channel_repair = mode;
                            export_settings.set(es);
                            is_dirty.set(true);
                            active_modal.set(ModalType::None);
                        },
                        on_close: move |_| active_modal.set(ModalType::None),
                    }
                }
            }

            if *active_modal.read() == ModalType::AudioMux {
                if let Some(meta) = metadata.read().as_ref() {
                    crate::tools::audio::AudioMuxModal {
                        video_path: meta.file_path.clone(),
                        metadata: Some(meta.clone()),
                        on_close: move |_| active_modal.set(ModalType::None),
                    }
                }
            }

            if *active_modal.read() == ModalType::Loudness {
                if let Some(meta) = metadata.read().as_ref() {
                    crate::tools::audio::LoudnessModal {
                        video_path: meta.file_path.clone(),
                        metadata: Some(meta.clone()),
                        on_close: move |_| active_modal.set(ModalType::None),
                    }
                }
            }

            if *active_modal.read() == ModalType::GifMaker {
                if let Some(meta) = metadata.read().as_ref() {
                    crate::tools::video::GifMakerModal {
                        video_path: meta.file_path.clone(),
                        video_fps: meta.fps,
                        video_duration: meta.duration,
                        active_segment: active_seg.clone(),
                        default_export_dir: Some(app_settings.read().default_export_dir.clone()),
                        on_close: move |_| active_modal.set(ModalType::None),
                    }
                }
            }

            if *active_modal.read() == ModalType::VideoRotate {
                if let Some(meta) = metadata.read().as_ref() {
                    crate::tools::video::VideoRotateModal {
                        video_path: meta.file_path.clone(),
                        video_duration: meta.duration,
                        current_time: *current_time.read(),
                        existing_rotation: meta.rotation,
                        current_rotate_deg: *rotate_deg.read(),
                        current_flip: flip_mode.read().clone(),
                        on_apply: move |(degrees, flip_dir): (i32, String)| {
                            rotate_deg.set(degrees);
                            flip_mode.set(flip_dir.clone());
                            let mut s = export_settings.read().clone();
                            s.rotate_deg = degrees;
                            s.flip = flip_dir.clone();
                            let src = metadata.read().as_ref().map(|m| m.file_path.clone()).unwrap_or_default();
                            default_container_for_rotation(&mut s, &src, degrees);
                            output_container.set(s.output_container.clone());
                            if flip_dir != "none" && s.mode == "fast" {
                                s.mode = "accurate".to_string();
                                if s.audio_action == "copy" {
                                    s.audio_action = "aac".to_string();
                                }
                            }
                            export_settings.set(s);
                        },
                        on_close: move |_| active_modal.set(ModalType::None),
                    }
                }
            }

            if *active_modal.read() == ModalType::RemuxMerge {
                crate::tools::video::RemuxMergeModal {
                    video_path: metadata.read().as_ref().map(|m| m.file_path.clone()).unwrap_or_default(),
                    on_close: move |_| active_modal.set(ModalType::None),
                }
            }

            if *active_modal.read() == ModalType::MkvMultiplexer {
                crate::tools::video::MkvMultiplexerModal {
                    video_path: metadata.read().as_ref().map(|m| m.file_path.clone()).unwrap_or_default(),
                    metadata: metadata.read().clone(),
                    timeline_segments: segments.read().clone(),
                    on_close: move |_| active_modal.set(ModalType::None),
                }
            }

            if *active_modal.read() == ModalType::TrackExtract {
                if let Some(meta) = metadata.read().as_ref() {
                    crate::tools::video::TrackExtractorModal {
                        video_path: meta.file_path.clone(),
                        metadata: Some(meta.clone()),
                        on_close: move |_| active_modal.set(ModalType::None),
                    }
                }
            }

            if *active_modal.read() == ModalType::CommandHistory {
                CommandHistoryModal {
                    on_close: move |_| active_modal.set(ModalType::None),
                }
            }

            if *active_modal.read() == ModalType::CreateClips {
                if let Some(meta) = metadata.read().as_ref() {
                    ClipsModal {
                        metadata: meta.clone(),
                        segments: segments.read().clone(),
                        active_segment_id: effective_active_id.clone(),
                        on_close: move |_| active_modal.set(ModalType::None),
                        on_create_fixed_duration: on_create_fixed_duration_clips,
                        on_create_num_clips: on_create_num_clips,
                        on_create_byte_sized: on_create_byte_sized_clips,
                        on_create_random_clips: on_create_random_clips,
                    }
                }
            }

            if *active_modal.read() == ModalType::RemoveClips {
                RemoveClipsModal {
                    fps: metadata.read().as_ref().map(|m| m.fps).unwrap_or(30.0),
                    segments: segments.read().clone(),
                    active_segment_id: effective_active_id.clone(),
                    selected_segment_ids: selected_segment_ids.read().clone(),
                    on_close: move |_| active_modal.set(ModalType::None),
                    on_remove_segments: on_remove_multiple_segments,
                }
            }

            if let Some((ref title, ref msg, ref details)) = *alert_dialog.read() {
                ThemedAlertModal {
                    title: title.clone(),
                    message: msg.clone(),
                    details: details.clone(),
                    on_close: move |_| alert_dialog.set(None),
                }
            }

            if let Some(prompt) = missing_media_prompt.read().clone() {
                MissingMediaModal {
                    project_name: prompt.proj_name.clone(),
                    missing_media_path: prompt.missing_media_path.clone(),
                    on_cancel: move |_| missing_media_prompt.set(None),
                    on_locate: {
                        let prompt = prompt.clone();
                        move |_| {
                            let prompt = prompt.clone();
                            spawn(async move {
                                let missing_name = Path::new(&prompt.missing_media_path)
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or(&prompt.missing_media_path);

                                let dialog_title = format!("Locate Video: {}", missing_name);
                                let mut picker = rfd::AsyncFileDialog::new()
                                    .set_title(&dialog_title)
                                    .add_filter(
                                        "Video / Media Files",
                                        &[
                                            "mp4", "mkv", "avi", "mov", "wmv", "webm", "flv", "ts", "m4v",
                                            "prores", "mp3", "wav", "aac", "m4a", "flac", "ogg", "opus",
                                        ],
                                    )
                                    .add_filter("All Files", &["*"]);

                                if let Some(proj_dir) = Path::new(&prompt.proj_path).parent() {
                                    picker = picker.set_directory(proj_dir);
                                }

                                if let Some(handle) = picker.pick_file().await {
                                    let new_path = handle.path().to_string_lossy().to_string();
                                    missing_media_prompt.set(None);
                                    let mut updated_proj = prompt.project_data.clone();
                                    updated_proj.media_path = new_path;
                                    load_project_with_data(
                                        prompt.proj_path,
                                        updated_proj,
                                        true,
                                        metadata,
                                        current_time,
                                        is_playing,
                                        segments,
                                        active_segment_id,
                                        current_project_path,
                                        output_container,
                                        output_dir,
                                        rotate_deg,
                                        flip_mode,
                                        crop_mode,
                                        export_settings,
                                        recent_items,
                                        toast,
                                        alert_dialog,
                                    )
                                    .await;
                                }
                            });
                        }
                    },
                }
            }

            if let Some(p) = *append_progress.read() {
                AppendProgressModal {
                    progress: p,
                    note: append_note.read().clone(),
                    on_cancel: move |_| crate::media::cutter::cancel_active_cut(),
                }
            }

            if *show_close_confirm.read() {
                CloseConfirmModal {
                    on_confirm: move |_| {
                        show_close_confirm.set(false);
                        crate::state::save_window_state(crate::state::is_window_maximized());
                        dioxus::desktop::window().close();
                    },
                    on_cancel: move |_| show_close_confirm.set(false),
                }
            }

            // Closing with autosave on: where the edits were saved
            if let Some(name) = saved_on_close.read().clone() {
                div { class: "fixed inset-0 z-[100] flex items-center justify-center bg-black/50 p-4 select-none",
                    div { class: "bg-[#18191d] border border-zinc-800 rounded-lg shadow-2xl px-6 py-5 flex items-center gap-3",
                        style: "max-width: 420px;",
                        svg { class: "w-6 h-6 text-teal-400 shrink-0", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round",
                            circle { cx: "12", cy: "12", r: "10" }
                            path { d: "m9 12 2 2 4-4" }
                        }
                        div { class: "min-w-0",
                            p { class: "text-sm font-semibold text-zinc-100", "Your edits are saved" }
                            p { class: "text-[12px] text-zinc-400 mt-0.5 truncate", title: "{name}", "{name}" }
                        }
                    }
                }
            }

            if *show_close_video_confirm.read() {
                CloseConfirmModal {
                    closing_video: true,
                    on_confirm: move |_| {
                        show_close_video_confirm.set(false);
                        close_video_now();
                    },
                    on_cancel: move |_| show_close_video_confirm.set(false),
                }
            }

            if let Some(prompt) = chapter_import_prompt.read().clone() {
                if app_settings.read().chapter_import == "ask" {
                    ChapterImportModal {
                        chapter_count: prompt.chapters.len(),
                        on_import: move |_| {
                            let prompt = chapter_import_prompt.read().clone();
                            chapter_import_prompt.set(None);
                            if let Some(prompt) = prompt {
                                if import_chapters_as_clips(&prompt, segments, active_segment_id, selected_segment_ids, current_time) {
                                    is_dirty.set(true);
                                }
                            }
                        },
                        on_skip: move |_| chapter_import_prompt.set(None),
                    }
                }
            }

            if *active_modal.read() == ModalType::PasteRanges {
                if let Some(ref meta) = *metadata.read() {
                    crate::components::modals::paste_ranges_modal::PasteRangesModal {
                        metadata: meta.clone(),
                        on_close: move |_| active_modal.set(ModalType::None),
                        on_add_segments: move |new_segs: Vec<Segment>| {
                            add_multiple_segments_fn(
                                new_segs,
                                segments,
                                active_segment_id,
                                selected_segment_ids,
                                current_time,
                                metadata,
                                history_past,
                                history_future,
                            );
                            active_modal.set(ModalType::None);
                        },
                    }
                }
            }

        }
    }
}
