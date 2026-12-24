use crate::state::Segment;
use dioxus::prelude::*;

/// Ways to write the clip list. The two "Ranges" formats are the ones Paste Ranges reads back.
const FORMATS: [(&str, &str, &str); 5] = [
    ("ranges_time", "Ranges (timecodes)", "Paste back with Paste Ranges → Seconds / Timecodes."),
    ("ranges_frames", "Ranges (frame numbers)", "Paste back with Paste Ranges → Frame numbers."),
    ("list", "Timestamps with names", "Readable list: start - end and the clip name."),
    ("youtube", "YouTube chapters", "Chapter starts on the original video. YouTube needs the first chapter at 0:00, at least 3 chapters, each 10 seconds or longer."),
    ("csv", "CSV (spreadsheet)", "Name, start, end and duration, as timecodes and in seconds."),
];

/// HH:MM:SS.mmm, rounded to the millisecond.
fn tc_ms(sec: f64) -> String {
    let ms_total = (sec.max(0.0) * 1000.0).round() as u64;
    let (h, m, s, ms) = (ms_total / 3_600_000, (ms_total / 60_000) % 60, (ms_total / 1000) % 60, ms_total % 1000);
    format!("{:02}:{:02}:{:02}.{:03}", h, m, s, ms)
}

/// HH:MM:SS (whole seconds, rounded down).
fn tc_s(sec: f64) -> String {
    let t = sec.max(0.0).floor() as u64;
    format!("{:02}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
}

/// YouTube style: M:SS, or H:MM:SS from one hour on.
fn yt(sec: f64) -> String {
    let t = sec.max(0.0).floor() as u64;
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

pub fn format_clip_list(segments: &[Segment], fps: f64, format: &str) -> String {
    let fps = if fps > 0.0 { fps } else { 30.0 };
    match format {
        "ranges_frames" => segments
            .iter()
            // End frame is inclusive, as on the clip cards and in Paste Ranges.
            .map(|s| {
                let a = (s.start * fps).round() as i64;
                let b = ((s.end * fps).round() as i64 - 1).max(a);
                format!("{} {}", a, b)
            })
            .collect::<Vec<_>>()
            .join("\n"),
        "list" => segments
            .iter()
            .map(|s| format!("{} - {}  {}", tc_s(s.start), tc_s(s.end), s.name))
            .collect::<Vec<_>>()
            .join("\n"),
        "youtube" => {
            let mut sorted: Vec<&Segment> = segments.iter().collect();
            sorted.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
            let mut lines = Vec::new();
            if sorted.first().map(|s| s.start >= 1.0).unwrap_or(false) {
                lines.push("0:00 Start".to_string());
            }
            for s in sorted {
                lines.push(format!("{} {}", yt(s.start), s.name));
            }
            lines.join("\n")
        }
        "csv" => {
            let mut out = vec!["Name,Start,End,Duration,Start (s),End (s),Duration (s)".to_string()];
            for s in segments {
                let d = (s.end - s.start).max(0.0);
                out.push(format!(
                    "{},{},{},{},{:.3},{:.3},{:.3}",
                    csv_field(&s.name),
                    tc_ms(s.start),
                    tc_ms(s.end),
                    tc_ms(d),
                    s.start,
                    s.end,
                    d
                ));
            }
            out.join("\n")
        }
        _ => segments
            .iter()
            .map(|s| format!("{} {}", tc_ms(s.start), tc_ms(s.end)))
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// Clips > Copy Clip List: the clips as text in a chosen format, to copy or save.
#[component]
pub fn ExportClipListModal(segments: Vec<Segment>, fps: f64, video_name: String, on_close: EventHandler<()>) -> Element {
    let mut format = use_signal(|| "ranges_time".to_string());
    let mut copied = use_signal(|| false);

    let current = format.read().clone();
    let text = format_clip_list(&segments, fps, &current);
    let hint = FORMATS.iter().find(|f| f.0 == current).map(|f| f.2).unwrap_or("");
    let count = segments.len();

    let copy_text = text.clone();
    let on_copy = move |_| {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(copy_text.clone());
        }
        copied.set(true);
        spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(2000)).await;
            copied.set(false);
        });
    };

    let save_text = text.clone();
    let save_fmt = current.clone();
    let stem = std::path::Path::new(&video_name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "clips".to_string());
    let on_save = move |_| {
        let text = save_text.clone();
        let (ext, label) = if save_fmt == "csv" { ("csv", "CSV file") } else { ("txt", "Text file") };
        let name = format!("{} clips.{}", stem, ext);
        spawn(async move {
            if let Some(handle) = rfd::AsyncFileDialog::new()
                .add_filter(label, &[ext])
                .set_file_name(&name)
                .save_file()
                .await
            {
                let _ = std::fs::write(handle.path(), text);
            }
        });
    };

    let secondary = "px-4 py-1.5 text-xs font-medium text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer";
    let primary = "px-4 py-1.5 rounded-md text-xs font-semibold transition-colors bg-[#e2ff22] hover:bg-[#a7cb12] text-black cursor-pointer";

    rsx! {
        div {
            class: "fixed inset-0 z-[100] flex items-center justify-center bg-black/70 p-4 select-none",
            onclick: move |_| on_close.call(()),
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-lg w-full shadow-2xl overflow-hidden flex flex-col",
                style: "max-width: 640px; max-height: 82vh;",
                onclick: move |e| e.stop_propagation(),
                div { class: "px-6 py-4 border-b border-zinc-800",
                    h2 { class: "text-sm font-semibold text-zinc-100", "Copy clip list" }
                    p { class: "text-[12px] text-zinc-400 mt-1",
                        if count == 1 { "1 clip" } else { "{count} clips" }
                        ", in list order."
                    }
                }
                div { class: "px-6 py-4 overflow-y-auto space-y-3",
                    div { class: "flex flex-wrap gap-1.5",
                        for (id, label, _) in FORMATS.iter() {
                            button {
                                r#type: "button",
                                key: "{id}",
                                onclick: move |_| format.set(id.to_string()),
                                class: if current == *id {
                                    "px-3 py-1.5 text-xs font-semibold rounded-md border border-teal-500 text-zinc-100 bg-teal-500/10 cursor-pointer"
                                } else {
                                    "px-3 py-1.5 text-xs font-medium rounded-md border border-zinc-700 text-zinc-400 hover:text-zinc-100 cursor-pointer"
                                },
                                "{label}"
                            }
                        }
                    }
                    p { class: "text-[11px] text-zinc-500", "{hint}" }
                    pre {
                        class: "text-[11px] leading-relaxed font-mono text-zinc-300 bg-zinc-900 border border-zinc-800 rounded-md p-3 select-text max-h-64 overflow-y-auto",
                        style: "white-space: pre-wrap; word-break: break-word;",
                        "{text}"
                    }
                }
                footer { class: "px-6 py-3 border-t border-zinc-800 bg-[#141519] flex justify-end gap-2",
                    button { r#type: "button", onclick: move |_| on_close.call(()), class: "{secondary}", "Close" }
                    button { r#type: "button", onclick: on_save, class: "{secondary}", "Save..." }
                    button {
                        r#type: "button",
                        onclick: on_copy,
                        class: "{primary}",
                        if *copied.read() { "Copied" } else { "Copy" }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(name: &str, a: f64, b: f64) -> Segment {
        Segment::new(name, name, a, b, "")
    }

    #[test]
    fn ranges_round_trip_with_paste_ranges() {
        let s = vec![seg("Clip 1", 70.0, 150.0), seg("Clip 2", 3725.5, 3730.0)];
        assert_eq!(format_clip_list(&s, 25.0, "ranges_time"), "00:01:10.000 00:02:30.000\n01:02:05.500 01:02:10.000");
        // 25 fps: 70 s = frame 1750, end 150 s = frame 3750 exclusive -> 3749 inclusive
        assert_eq!(format_clip_list(&s, 25.0, "ranges_frames").lines().next().unwrap(), "1750 3749");
    }

    #[test]
    fn youtube_starts_at_zero_and_sorts() {
        let s = vec![seg("Second", 90.0, 120.0), seg("First", 15.0, 40.0)];
        assert_eq!(format_clip_list(&s, 30.0, "youtube"), "0:00 Start\n0:15 First\n1:30 Second");
    }

    #[test]
    fn csv_quotes_names() {
        let s = vec![seg("Intro, part \"A\"", 0.0, 1.5)];
        let out = format_clip_list(&s, 30.0, "csv");
        assert!(out.lines().nth(1).unwrap().starts_with("\"Intro, part \"\"A\"\"\",00:00:00.000,00:00:01.500,00:00:01.500,0.000,1.500,1.500"));
    }
}
