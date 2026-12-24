pub fn format_timecode(seconds: f64, include_ms: bool) -> String {
    let safe_sec = if seconds.is_nan() || seconds < 0.0 { 0.0 } else { seconds };
    let total_seconds = safe_sec.floor() as u64;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let secs = total_seconds % 60;
    let millis = ((safe_sec - total_seconds as f64) * 1000.0).floor() as u64;

    if include_ms {
        format!("{:02}:{:02}:{:02}.{:03}", hours, minutes, secs, millis)
    } else {
        format!("{:02}:{:02}:{:02}", hours, minutes, secs)
    }
}

pub fn format_time(seconds: f64) -> String {
    format_timecode(seconds, false)
}

pub fn format_compact_timecode(seconds: f64) -> String {
    let safe_sec = if seconds.is_nan() || seconds < 0.0 { 0.0 } else { seconds };
    let total_seconds = safe_sec.floor() as u64;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let secs = total_seconds % 60;
    let millis = ((safe_sec - total_seconds as f64) * 1000.0).floor() as u64;

    if hours > 0 {
        format!("{:02}:{:02}:{:02}.{:03}", hours, minutes, secs, millis)
    } else if minutes > 0 {
        format!("{:02}:{:02}.{:03}", minutes, secs, millis)
    } else {
        format!("0:{:02}.{:03}", secs, millis)
    }
}

#[allow(dead_code)]
pub fn format_duration(seconds: f64) -> String {
    let safe_sec = if seconds.is_nan() || seconds < 0.0 { 0.0 } else { seconds };
    let total_seconds = safe_sec.floor() as u64;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let secs = total_seconds % 60;

    if hours > 0 {
        format!("{:02}:{:02}:{:02}", hours, minutes, secs)
    } else {
        format!("{:02}:{:02}", minutes, secs)
    }
}

#[allow(dead_code)]
pub fn format_time_with_frames(seconds: f64, fps: f64) -> String {
    let safe_sec = if seconds.is_nan() || seconds < 0.0 { 0.0 } else { seconds };
    let total_seconds = safe_sec.floor() as u64;
    let hours = total_seconds / 3600;
    let minutes = (total_seconds % 3600) / 60;
    let secs = total_seconds % 60;
    let frame = ((safe_sec - total_seconds as f64) * fps.max(1.0)).floor() as u64;

    format!("{:02}:{:02}:{:02}:{:02}", hours, minutes, secs, frame)
}

pub fn parse_timecode(input: &str, fps: f64) -> f64 {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return 0.0;
    }

    if let Ok(secs) = trimmed.parse::<f64>() {
        return secs;
    }

    let parts: Vec<&str> = trimmed.split(':').collect();
    match parts.len() {
        4 => {
            // HH:MM:SS:FF or HH:MM:SS:mmm
            let h = parts[0].parse::<f64>().unwrap_or(0.0);
            let m = parts[1].parse::<f64>().unwrap_or(0.0);
            let s = parts[2].parse::<f64>().unwrap_or(0.0);
            let last_str = parts[3].trim();
            let last_val = last_str.parse::<f64>().unwrap_or(0.0);
            let frac = if last_str.len() >= 3 {
                last_val / 1000.0
            } else {
                last_val / fps.max(1.0)
            };
            h * 3600.0 + m * 60.0 + s + frac
        }
        3 => {
            // HH:MM:SS or HH:MM:SS.mmm
            let h = parts[0].parse::<f64>().unwrap_or(0.0);
            let m = parts[1].parse::<f64>().unwrap_or(0.0);
            let s = parts[2].parse::<f64>().unwrap_or(0.0);
            h * 3600.0 + m * 60.0 + s
        }
        2 => {
            // MM:SS or MM:SS.mmm
            let m = parts[0].parse::<f64>().unwrap_or(0.0);
            let s = parts[1].parse::<f64>().unwrap_or(0.0);
            m * 60.0 + s
        }
        _ => 0.0,
    }
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes == 0 {
        return "0 B".to_string();
    }
    let k = 1024.0f64;
    let sizes = ["B", "KB", "MB", "GB", "TB"];
    let i = ((bytes as f64).ln() / k.ln()).floor() as usize;
    let i = i.min(sizes.len() - 1);
    let val = (bytes as f64) / k.powi(i as i32);
    format!("{:.1} {}", val, sizes[i])
}
