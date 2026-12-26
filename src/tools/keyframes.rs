use dioxus::prelude::*;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

pub async fn scan_keyframes(
    path: String,
    duration: f64,
    cancel: Arc<AtomicBool>,
    mut progress: Signal<f64>,
) -> Result<Vec<f64>, String> {
    let ffprobe = crate::media::probe::get_ffprobe_path();
    let args: Vec<String> = vec![
        "-v".into(),
        "error".into(),
        "-select_streams".into(),
        "v:0".into(),
        "-show_entries".into(),
        "packet=pts_time,dts_time,flags:format=start_time".into(),
        "-of".into(),
        "compact=p=0".into(),
        path.clone(),
    ];
    let log_id = crate::media::command_log::start_command(
        "Scan Keyframes",
        &ffprobe.to_string_lossy(),
        &args,
        None,
    );

    let mut cmd = Command::new(&ffprobe);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x08000000);
    }
    cmd.args(&args);
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::null());
    cmd.kill_on_drop(true);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let err = format!("Could not start ffprobe: {}", e);
            crate::media::command_log::fail_command(&log_id, &err, None);
            return Err(err);
        }
    };
    let stdout = match child.stdout.take() {
        Some(s) => s,
        None => {
            crate::media::command_log::fail_command(&log_id, "No ffprobe output", None);
            return Err("ffprobe returned no output.".to_string());
        }
    };

    let mut lines = BufReader::new(stdout).lines();
    let mut keyframes: Vec<f64> = Vec::new();
    let mut file_start = 0.0f64;
    let mut last_report = 0.0f64;
    let report_step = (duration / 200.0).max(0.25);

    while let Ok(Some(line)) = lines.next_line().await {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill().await;
            crate::media::command_log::fail_command(&log_id, "Cancelled", None);
            return Ok(Vec::new());
        }
        let mut pts: Option<f64> = None;
        let mut dts: Option<f64> = None;
        let mut is_key = false;
        for field in line.split('|') {
            if let Some((k, v)) = field.split_once('=') {
                match k {
                    "pts_time" => pts = v.parse().ok(),
                    "dts_time" => dts = v.parse().ok(),
                    "flags" => is_key = v.contains('K'),
                    "start_time" => file_start = v.parse().unwrap_or(0.0),
                    _ => {}
                }
            }
        }
        if let Some(t) = pts.or(dts) {
            if is_key {
                keyframes.push(t);
            }
            if duration > 0.0 && t - last_report >= report_step && t >= file_start {
                last_report = t;
                progress.set((t / duration * 100.0).clamp(0.0, 99.0));
            }
        }
    }

    let status = child.wait().await;
    if cancel.load(Ordering::Relaxed) {
        crate::media::command_log::fail_command(&log_id, "Cancelled", None);
        return Ok(Vec::new());
    }
    match status {
        Ok(st) if st.success() => {}
        _ => {
            crate::media::command_log::fail_command(&log_id, "ffprobe failed", None);
            return Err("ffprobe could not read this file.".to_string());
        }
    }

    if file_start.abs() > 1e-6 {
        for k in keyframes.iter_mut() {
            *k = (*k - file_start).max(0.0);
        }
    }
    keyframes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    keyframes.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    if keyframes.is_empty() {
        crate::media::command_log::fail_command(&log_id, "No keyframes found", None);
        return Err("No keyframes found in the video stream.".to_string());
    }
    crate::media::command_log::complete_command(
        &log_id,
        Some(format!("{} keyframes", keyframes.len())),
    );
    progress.set(100.0);
    Ok(keyframes)
}
