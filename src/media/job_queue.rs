#![allow(dead_code)]

use crate::state::{execute_system_action, CutJob, VideoMetadata};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QueueItem {
    pub job: CutJob,
    #[serde(default)]
    pub metadata: Option<VideoMetadata>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueExportData {
    #[serde(rename = "hybridCutQueueVersion", default = "default_version")]
    pub hybrid_cut_queue_version: u32,
    #[serde(rename = "exportedAt")]
    pub exported_at: String,
    pub items: Vec<QueueItem>,
}

fn default_version() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq)]
pub struct QueueState {
    pub is_paused: bool,
    pub when_done: String,
}

pub struct JobQueueManager {
    queue: Vec<QueueItem>,
    active_job_id: Option<String>,
    is_paused: bool,
    was_processing: bool,
    when_done_action: String,
}

impl Default for JobQueueManager {
    fn default() -> Self {
        Self::new()
    }
}

impl JobQueueManager {
    pub fn new() -> Self {
        Self {
            queue: Vec::new(),
            active_job_id: None,
            is_paused: false,
            was_processing: false,
            when_done_action: "doNothing".to_string(),
        }
    }

    pub fn get_jobs(&self) -> Vec<CutJob> {
        self.queue.iter().map(|item| item.job.clone()).collect()
    }

    pub fn get_raw_queue_items(&self) -> Vec<QueueItem> {
        self.queue.clone()
    }

    pub fn get_raw_queue_items_mut(&mut self) -> &mut Vec<QueueItem> {
        &mut self.queue
    }

    pub fn is_queue_paused(&self) -> bool {
        self.is_paused
    }

    pub fn get_when_done_action(&self) -> &str {
        &self.when_done_action
    }

    pub fn set_when_done_action(&mut self, action: &str) {
        self.when_done_action = action.to_string();
    }

    pub fn add_job(&mut self, job: CutJob, metadata: Option<VideoMetadata>, start_processing: bool) {
        self.queue.push(QueueItem { job, metadata });
        if start_processing {
            self.is_paused = false;
        }
    }

    pub fn start_queue(&mut self) {
        self.is_paused = false;
        crate::media::cutter::resume_active_cut();
    }

    pub fn pause_queue(&mut self) {
        self.is_paused = true;
        crate::media::cutter::pause_active_cut();
    }

    pub fn resume_queue(&mut self) {
        self.is_paused = false;
        crate::media::cutter::resume_active_cut();
    }

    pub fn stop_queue(&mut self) {
        self.is_paused = true;
        self.was_processing = false;
        if let Some(active_id) = self.active_job_id.take() {
            crate::media::cutter::cancel_active_cut();
            if let Some(item) = self.queue.iter_mut().find(|i| i.job.id == active_id) {
                item.job.status = "queued".to_string();
                item.job.progress = 0.0;
                item.job.current_time = 0.0;
            }
        } else {
            for item in self.queue.iter_mut() {
                if item.job.status == "running" {
                    crate::media::cutter::cancel_active_cut();
                    item.job.status = "queued".to_string();
                    item.job.progress = 0.0;
                    item.job.current_time = 0.0;
                }
            }
        }
    }

    pub fn cancel_job(&mut self, job_id: &str) {
        if self.active_job_id.as_deref() == Some(job_id) {
            crate::media::cutter::cancel_active_cut();
            self.active_job_id = None;
        }
        if let Some(item) = self.queue.iter_mut().find(|i| i.job.id == job_id) {
            item.job.status = "cancelled".to_string();
        }
    }

    pub fn remove_job(&mut self, job_id: &str) {
        if self.active_job_id.as_deref() == Some(job_id) {
            crate::media::cutter::cancel_active_cut();
            self.active_job_id = None;
        }
        self.queue.retain(|i| i.job.id != job_id);
    }

    pub fn retry_failed(&mut self) -> usize {
        let mut count = 0;
        for item in self.queue.iter_mut() {
            if item.job.status == "failed" {
                item.job.status = "queued".to_string();
                item.job.progress = 0.0;
                item.job.current_time = 0.0;
                item.job.error = None;
                count += 1;
            }
        }
        count
    }

    pub fn reset_selected_jobs(&mut self, job_ids: &[String]) -> usize {
        let id_set: std::collections::HashSet<_> = job_ids.iter().collect();
        let mut count = 0;
        for item in self.queue.iter_mut() {
            if id_set.contains(&item.job.id) && item.job.status != "running" {
                item.job.status = "queued".to_string();
                item.job.progress = 0.0;
                item.job.current_time = 0.0;
                item.job.error = None;
                count += 1;
            }
        }
        count
    }

    pub fn retry_all_jobs(&mut self) -> usize {
        let mut count = 0;
        for item in self.queue.iter_mut() {
            if item.job.status != "running" {
                item.job.status = "queued".to_string();
                item.job.progress = 0.0;
                item.job.current_time = 0.0;
                item.job.error = None;
                count += 1;
            }
        }
        count
    }

    pub fn clear_completed(&mut self) -> usize {
        let before = self.queue.len();
        self.queue.retain(|i| i.job.status != "completed");
        before - self.queue.len()
    }

    pub fn clear_selected(&mut self, job_ids: &[String]) -> usize {
        let id_set: std::collections::HashSet<_> = job_ids.iter().collect();
        if let Some(ref active_id) = self.active_job_id {
            if id_set.contains(active_id) {
                crate::media::cutter::cancel_active_cut();
                self.active_job_id = None;
            }
        }
        let before = self.queue.len();
        self.queue.retain(|i| !id_set.contains(&i.job.id));
        before - self.queue.len()
    }

    pub fn clear_all(&mut self) {
        if self.active_job_id.is_some() {
            crate::media::cutter::cancel_active_cut();
            self.active_job_id = None;
        }
        self.queue.clear();
        self.was_processing = false;
    }

    pub fn reorder_jobs(&mut self, start_index: usize, end_index: usize) {
        reorder_items(&mut self.queue, start_index, end_index);
    }

    pub fn handle_progress_update(&mut self, job_id: &str, progress: f64, fps: f64, speed: &str, current_time: f64) {
        if let Some(item) = self.queue.iter_mut().find(|i| i.job.id == job_id) {
            item.job.progress = progress;
            item.job.fps = fps;
            item.job.speed = speed.to_string();
            item.job.current_time = current_time;
        }
    }

    pub fn export_queue(&self) -> Result<String, String> {
        export_queue_data(&self.queue)
    }

    pub fn import_queue(&mut self, json_bytes: &[u8]) -> Result<usize, String> {
        let imported = import_queue_items(json_bytes)?;
        let count = imported.len();
        self.queue.extend(imported);
        Ok(count)
    }

    pub fn execute_when_done(&mut self) {
        let action = std::mem::replace(&mut self.when_done_action, "doNothing".to_string());
        execute_system_action(&action);
    }
}

pub fn reorder_items<T>(items: &mut Vec<T>, start_index: usize, end_index: usize) {
    if start_index >= items.len() || end_index >= items.len() || start_index == end_index {
        return;
    }
    let moved = items.remove(start_index);
    items.insert(end_index, moved);
}

pub fn export_queue_data(items: &[QueueItem]) -> Result<String, String> {
    let now_iso = {
        let now_s = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let days = now_s / 86400;
        let z = days as i64 + 719468;
        let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
        let doe = (z - era * 146097) as u64;
        let yoe = (doe - doe / 1024 + doe / 1460 - doe / 36524) / 365;
        let y = yoe as i64 + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = if m <= 2 { y + 1 } else { y };
        let rem_s = now_s % 86400;
        let hh = rem_s / 3600;
        let mm = (rem_s % 3600) / 60;
        let ss = rem_s % 60;
        format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z", y, m, d, hh, mm, ss)
    };

    let data = QueueExportData {
        hybrid_cut_queue_version: 1,
        exported_at: now_iso,
        items: items.to_vec(),
    };

    serde_json::to_string_pretty(&data).map_err(|e| format!("Serialization error: {}", e))
}

pub fn export_jobs_to_json(jobs: &[CutJob]) -> Result<String, String> {
    let items: Vec<QueueItem> = jobs
        .iter()
        .map(|j| QueueItem {
            job: j.clone(),
            metadata: j.metadata.clone(),
        })
        .collect();
    export_queue_data(&items)
}

pub fn import_queue_items(json_bytes: &[u8]) -> Result<Vec<QueueItem>, String> {
    let parsed: serde_json::Value =
        serde_json::from_slice(json_bytes).map_err(|e| format!("Invalid JSON format: {}", e))?;

    let raw_list = if let Some(items_arr) = parsed.get("items").and_then(|v| v.as_array()) {
        items_arr.clone()
    } else if let Some(arr) = parsed.as_array() {
        arr.clone()
    } else {
        return Err("JSON must contain an array of jobs or an 'items' array".to_string());
    };

    let mut result = Vec::new();
    let base_time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();

    for (idx, item_val) in raw_list.into_iter().enumerate() {
        let (job_val, meta_val) = if let Some(job_sub) = item_val.get("job") {
            (job_sub.clone(), item_val.get("metadata").cloned())
        } else {
            (item_val.clone(), None)
        };

        if let Ok(mut job) = serde_json::from_value::<CutJob>(job_val) {
            job.id = format!("job-{}-{}", base_time, idx);
            job.status = "queued".to_string();
            job.progress = 0.0;
            job.current_time = 0.0;
            job.error = None;

            let meta = if let Some(mv) = meta_val {
                serde_json::from_value::<VideoMetadata>(mv).ok()
            } else {
                job.metadata.clone()
            };

            if job.metadata.is_none() && meta.is_some() {
                job.metadata = meta.clone();
            }

            result.push(QueueItem { job, metadata: meta });
        }
    }

    Ok(result)
}

pub fn import_jobs_from_json(json_bytes: &[u8]) -> Result<Vec<CutJob>, String> {
    let items = import_queue_items(json_bytes)?;
    Ok(items.into_iter().map(|i| i.job).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{ExportSettings, Segment};

    fn make_test_job(id: &str, status: &str) -> CutJob {
        CutJob {
            id: id.to_string(),
            name: format!("Test Job {}", id),
            source_file: "C:/test/source.mp4".to_string(),
            output_file: format!("C:/test/out_{}.mp4", id),
            settings: ExportSettings::default(),
            segments: vec![Segment {
                id: "seg-1".to_string(),
                start: 0.0,
                end: 10.0,
                name: "Clip 1".to_string(),
                color: "#14b8a6".to_string(),
                loop_start: None,
                loop_end: None,
                audio_muted: false,
                speed: 1.0,
                smooth: false,
                zoom: None,
                blur: None,
                overlay: Vec::new(),
                overlay_picture: None,
            }],
            metadata: None,
            status: status.to_string(),
            progress: if status == "completed" { 100.0 } else { 0.0 },
            error: None,
            created_at: 1000,
            completed_at: None,
            total_duration: 10.0,
            command: None,
            is_reordered: Some(false),
            output_files: vec![format!("C:/test/out_{}.mp4", id)],
            concat: true,
            multi_cut_mode: None,
            fps: 30.0,
            speed: "1x".to_string(),
            current_time: 0.0,
        }
    }

    #[test]
    fn test_queue_lifecycle() {
        let mut qm = JobQueueManager::new();
        assert_eq!(qm.get_jobs().len(), 0);

        qm.add_job(make_test_job("1", "queued"), None, false);
        qm.add_job(make_test_job("2", "queued"), None, false);
        assert_eq!(qm.get_jobs().len(), 2);

        qm.reorder_jobs(0, 1);
        assert_eq!(qm.get_jobs()[0].id, "2");
        assert_eq!(qm.get_jobs()[1].id, "1");

        qm.start_queue();
        assert_eq!(qm.is_queue_paused(), false);

        qm.pause_queue();
        assert_eq!(qm.is_queue_paused(), true);
        assert!(crate::media::cutter::is_cut_paused());

        qm.resume_queue();
        assert_eq!(qm.is_queue_paused(), false);
        assert!(!crate::media::cutter::is_cut_paused());

        qm.cancel_job("2");
        assert_eq!(qm.get_jobs()[0].status, "cancelled");

        qm.get_raw_queue_items_mut()[0].job.status = "failed".to_string();
        let retried = qm.retry_failed();
        assert_eq!(retried, 1);
        assert_eq!(qm.get_jobs()[0].status, "queued");

        qm.get_raw_queue_items_mut()[0].job.status = "completed".to_string();
        let cleared = qm.clear_completed();
        assert_eq!(cleared, 1);
        assert_eq!(qm.get_jobs().len(), 1);

        qm.clear_all();
        assert_eq!(qm.get_jobs().len(), 0);
    }

    #[test]
    fn test_export_import_roundtrip() {
        let j1 = make_test_job("job-export-1", "completed");
        let jobs = vec![j1];
        let json_str = export_jobs_to_json(&jobs).expect("Failed to export");
        assert!(json_str.contains("hybridCutQueueVersion"));
        assert!(json_str.contains("items"));

        let imported = import_jobs_from_json(json_str.as_bytes()).expect("Failed to import");
        assert_eq!(imported.len(), 1);
        assert_eq!(imported[0].name, "Test Job job-export-1");
        assert_eq!(imported[0].status, "queued");
        assert_eq!(imported[0].progress, 0.0);
    }

    #[test]
    fn test_camelcase_json_compatibility() {
        let camel_json = r##"{
            "hybridCutQueueVersion": 1,
            "exportedAt": "2026-10-11T20:00:00.000Z",
            "items": [
                {
                    "job": {
                        "id": "job-1",
                        "name": "Export Test",
                        "sourceFile": "C:/videos/input.mp4",
                        "outputFile": "C:/videos/output.mp4",
                        "outputFiles": ["C:/videos/output.mp4"],
                        "settings": {
                            "mode": "fast-cut",
                            "videoEncoder": "copy",
                            "audioAction": "copy",
                            "container": "mp4",
                            "multiCutMode": false
                        },
                        "segments": [
                            {
                                "id": "seg-10",
                                "start": 5.0,
                                "end": 15.0,
                                "name": "Segment 1",
                                "color": "#00ffcc"
                            }
                        ],
                        "status": "failed",
                        "progress": 50,
                        "createdAt": 1700000000,
                        "totalDuration": 10.0,
                        "concat": true,
                        "fps": 60.0,
                        "speed": "2x"
                    }
                }
            ]
        }"##;

        let imported = import_jobs_from_json(camel_json.as_bytes()).expect("Failed to parse camelCase format");
        assert_eq!(imported.len(), 1);
        let job = &imported[0];
        assert_eq!(job.name, "Export Test");
        assert_eq!(job.source_file, "C:/videos/input.mp4");
        assert_eq!(job.output_file, "C:/videos/output.mp4");
        assert_eq!(job.settings.mode, "fast-cut");
        assert_eq!(job.settings.video_encoder, "copy");
        assert_eq!(job.segments.len(), 1);
        assert_eq!(job.segments[0].start, 5.0);
        assert_eq!(job.segments[0].end, 15.0);
        assert_eq!(job.status, "queued");
        assert_eq!(job.concat, true);
        assert_eq!(job.fps, 60.0);
        assert_eq!(job.speed, "2x");
    }
}

