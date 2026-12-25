//! Which frame the player shows at a time. Exports and saved frames use the same one, so the frame
//! you see is the frame you get.
//!
//! The player shows the last frame that started at or before the time (plus a millisecond, see
//! `_nativeSeekTime` in timeline.js), or the first frame when the video has not started yet. In
//! many MKV, TS and phone files the picture starts a little after the sound, so frames do not sit
//! on 0, 1/fps, 2/fps...

use std::collections::HashMap;
use std::process::Command;
use std::sync::Mutex;

/// Room for times that were rounded, in seconds.
const NUDGE: f64 = 0.001;

fn ffprobe(args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(super::bin_resolver::resolve_binary("ffprobe"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let out = cmd.args(["-v", "error"]).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).to_string())
}

/// The file's start time in seconds (ffprobe `format=start_time`), 0 when unknown.
pub fn file_start_time(path: &str) -> f64 {
    static KNOWN: Mutex<Option<HashMap<(String, u64, Option<std::time::SystemTime>), f64>>> = Mutex::new(None);
    let info = std::fs::metadata(path).ok();
    let key = (
        path.to_string(),
        info.as_ref().map(|m| m.len()).unwrap_or(0),
        info.and_then(|m| m.modified().ok()),
    );
    if let Ok(known) = KNOWN.lock() {
        if let Some(v) = known.as_ref().and_then(|k| k.get(&key)) {
            return *v;
        }
    }
    let start = ffprobe(&["-show_entries", "format=start_time", "-of", "csv=p=0", path])
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(0.0);
    if let Ok(mut known) = KNOWN.lock() {
        known.get_or_insert_with(HashMap::new).insert(key, start);
    }
    start
}

/// The frames from `before` seconds before each of `times`: when they start, counted from the file's
/// start, and whether they are keyframes. Sorted.
fn frames_near(path: &str, times: &[f64], before: f64) -> Vec<(f64, bool)> {
    let file_start = file_start_time(path);
    let mut found: Vec<(f64, bool)> = Vec::new();
    // The command line has a length limit.
    for part in times.chunks(200) {
        // ffprobe starts at the keyframe before each range.
        let ranges = part.iter().map(|t| {
            let at = t + file_start;
            format!("{:.6}%{:.6}", (at - before).max(0.0), (at + 0.5).max(0.5))
        });
        // The first frames too: in some recordings the picture starts seconds after the sound.
        let first = part.iter().any(|&t| t < 10.0).then(|| "%+#4".to_string());
        let ranges: Vec<String> = first.into_iter().chain(ranges).collect();
        let list = ffprobe(&[
            // AVI and VOB leave out the time of some frames.
            "-fflags",
            "+genpts",
            "-select_streams",
            "V:0",
            "-read_intervals",
            &ranges.join(","),
            "-show_entries",
            "packet=pts_time,flags",
            "-of",
            "csv=p=0",
            path,
        ]);
        found.extend(list.unwrap_or_default().lines().filter_map(|line| {
            let (time, flags) = line.split_once(',')?;
            Some((time.trim().parse::<f64>().ok()? - file_start, flags.contains('K')))
        }));
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.dedup();
    found
}

fn frame_times(path: &str, times: &[f64]) -> Vec<f64> {
    frames_near(path, times, 1.0).into_iter().map(|f| f.0).collect()
}

/// TS/VOB/MPG do not seek to a keyframe: how many seconds before `time` ffmpeg has to start reading
/// there. 0 for other files.
pub fn seek_pre_roll(path: &str, time: f64) -> f64 {
    let usual = super::server::seek_pre_roll(path, time);
    if usual <= 0.0 {
        return 0.0;
    }
    let keyframe = frames_near(path, &[time], 12.0).iter().rev().find(|f| f.1 && f.0 <= time).map(|f| f.0);
    keyframe.map_or(usual, |k| usual.max(time - k + 0.5)).min(time)
}

/// The frame shown at `time`, from a sorted list.
fn shown_in(frames: &[f64], time: f64) -> Option<f64> {
    let after = frames.partition_point(|&f| f <= time + NUDGE);
    frames.get(after.saturating_sub(1)).copied()
}

/// When the frame shown at `time` starts, or None when the file cannot be read.
pub fn shown_frame_time(path: &str, time: f64) -> Option<f64> {
    shown_in(&frame_times(path, &[time.max(0.0)]), time)
}

/// ffmpeg arguments for before `-i`, and the start of the `-vf` chain (empty or ending in a comma),
/// that make the first picture the one shown at `time`.
pub fn seek_to_shown_frame(path: &str, time: f64) -> (Vec<String>, String) {
    let seek = shown_frame_time(path, time).unwrap_or(time) - NUDGE / 2.0;
    if seek <= 0.0 {
        return (Vec::new(), String::new());
    }
    let pre_roll = seek_pre_roll(path, seek);
    let mut before = input_seek(seek - pre_roll);
    if pre_roll <= 0.0 && !before.is_empty() {
        return (before, String::new());
    }
    before.push("-copyts".to_string());
    (before, format!("{},", trim_from(path, seek, None)))
}

/// `-ss` for before `-i`. Nothing in the first second: reading from the start is as fast there, and
/// in many AVI files a seek skips the first keyframe, which gives gray pictures.
pub fn input_seek(time: f64) -> Vec<String> {
    if time < 1.0 {
        Vec::new()
    } else {
        vec!["-ss".to_string(), format!("{:.6}", time)]
    }
}

/// TS/VOB/MPG: ffmpeg counts their times from the first stream it uses, not from the file's start.
/// With `-copyts` the times stay as they are in the file, and this filter cuts at those.
/// `settb`: AVI counts in whole frames, which is too coarse for a cut point between two frames.
pub fn trim_from(path: &str, start: f64, end: Option<f64>) -> String {
    let file_start = file_start_time(path);
    let end = end.map(|e| format!(":end={:.6}", e + file_start)).unwrap_or_default();
    format!("settb=AVTB,trim=start={:.6}{},setpts=PTS-STARTPTS", start + file_start, end)
}

/// Moves clip times (start, end; the end is one frame after the Out frame) onto the video's real
/// frames: from the frame shown at the start up to and including the one shown at Out.
/// A clip up to `duration` (0 = unknown) keeps everything until the end of the file.
pub fn clip_ranges(path: &str, clips: &[(f64, f64)], fps: f64, duration: f64) -> Vec<(f64, f64)> {
    if fps <= 0.0 {
        return clips.to_vec();
    }
    let frame = 1.0 / fps;
    let times: Vec<f64> = clips.iter().flat_map(|&(s, e)| [s.max(0.0), e.max(0.0)]).collect();
    let frames = frame_times(path, &times);
    clips
        .iter()
        .map(|&(start, end)| {
            let (new_start, new_end) = clip_range(&frames, start, end, frame);
            if duration > 0.0 && end >= duration - 0.5 * frame {
                let last = frames.last().copied().unwrap_or(0.0);
                (new_start, end.max(last + frame))
            } else {
                (new_start, new_end)
            }
        })
        .collect()
}

/// For one ffmpeg command that reads the picture of a clip: the arguments for before `-i`, and the
/// filter that keeps exactly the clip's frames.
pub fn clip_input(path: &str, start: f64, end: f64, fps: f64, duration: f64) -> (Vec<String>, String) {
    let (start, end) = clip_ranges(path, &[(start, end)], fps, duration)[0];
    let seek = (start - NUDGE / 2.0).max(0.0);
    let pre_roll = seek_pre_roll(path, seek);
    let mut args = input_seek(seek - pre_roll);
    args.push("-copyts".to_string());
    (args, trim_from(path, seek, Some(end - NUDGE / 2.0)))
}

fn clip_range(frames: &[f64], start: f64, end: f64, frame: f64) -> (f64, f64) {
    let Some(first) = shown_in(frames, start) else { return (start, end) };
    // A frame that stays on screen for a long time (screen recordings) can start well before In,
    // and sound can start well before the picture: the clip still starts at In.
    let new_start = if (start - first).abs() < 1.5 * frame { first } else { start };
    let last = shown_in(frames, end - frame).unwrap_or(first).max(first);
    // The first frame after Out ends the clip. Usually that is `end` itself.
    let next = frames.get(frames.partition_point(|&f| f <= last + NUDGE / 2.0)).copied();
    let new_end = match next {
        Some(n) if n < end + 0.5 * frame => n,
        _ => end.max(last + frame),
    };
    if new_end > new_start { (new_start, new_end) } else { (start, end) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clip_covers_the_frames_shown() {
        let fps = 30.0;
        // Frames on the grid, then the same video starting 0.023 s after the sound.
        for (late, first, last) in [(0.0, 10, 20), (0.023, 9, 19), (0.046, 8, 18)] {
            let frames: Vec<f64> = (0..100).map(|n| late + n as f64 / fps).collect();
            let (s, e) = clip_range(&frames, 10.0 / fps, 21.0 / fps, 1.0 / fps);
            assert!((s - frames[first]).abs() < 1e-9, "start {s} with the video {late} late");
            assert!((e - frames[last + 1]).abs() < 1e-9, "end {e} with the video {late} late");
        }
    }

    #[test]
    fn test_typed_and_in_between_times_use_the_frame_shown() {
        let fps = 30.0;
        let frames: Vec<f64> = (0..200).map(|n| n as f64 / fps).collect();
        // 3.333 is frame 100 (3.33333), 3.35 is halfway through it.
        for start in [3.333, 100.0 / fps, 3.35] {
            let (s, _) = clip_range(&frames, start, 4.0, 1.0 / fps);
            assert!((s - frames[100]).abs() < 1e-9, "{start} gave {s}");
        }
    }

    #[test]
    fn test_clip_at_the_edges_of_the_file() {
        let fps = 25.0;
        let frames: Vec<f64> = (0..50).map(|n| 0.3 + n as f64 / fps).collect();
        // Before the first frame, the player shows the first frame. The sound before it stays.
        let (s, e) = clip_range(&frames, 0.0, 0.2, 1.0 / fps);
        assert!(s == 0.0 && (e - 0.34).abs() < 1e-9, "{s} {e}");
        // Up to the end of the file: the sound after the last frame stays.
        let (_, e) = clip_range(&frames, 1.0, 2.4, 1.0 / fps);
        assert!((e - 2.4).abs() < 1e-9, "{e}");
    }

    #[test]
    fn test_long_still_picture_does_not_move_the_start() {
        // Screen recording: nothing changes between 1 s and 5 s.
        let frames = [0.0, 1.0, 5.0, 5.04];
        let (s, _) = clip_range(&frames, 3.0, 5.04, 0.04);
        assert_eq!(s, 3.0);
    }
}
