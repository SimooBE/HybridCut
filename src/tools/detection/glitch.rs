use dioxus::prelude::*;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::state::Segment;
use crate::time_utils::format_time;

#[derive(Clone, PartialEq)]
pub struct GlitchItem {
    pub id: String,
    pub glitch_type: String, // "black" or "freeze"
    pub start: f64,
    pub end: f64,
    pub duration: f64,
}

#[component]
pub fn BlackFreezeDetectModal(
    video_path: String,
    video_duration: f64,
    on_apply: EventHandler<Vec<Segment>>, // the clips that replace the current ones
    on_close: EventHandler<()>,
) -> Element {
    let mut detect_black     = use_signal(|| true);
    let mut detect_freeze    = use_signal(|| true);
    let mut min_black_dur    = use_signal(|| 0.5f64);
    let mut black_threshold  = use_signal(|| 0.1f64);
    let mut min_freeze_dur   = use_signal(|| 0.1f64);
    let mut freeze_noise_db  = use_signal(|| -60i32);

    let mut is_scanning    = use_signal(|| false);
    let mut scan_progress  = use_signal(|| 0.0f64);
    let mut glitches       = use_signal(|| Vec::<GlitchItem>::new());
    let mut has_result     = use_signal(|| false);
    let mut scan_error     = use_signal(|| None::<String>);
    let mut applied_notice = use_signal(|| None::<String>);

    // Selection state (all selected by default after scan)
    let mut selected_ids   = use_signal(|| Vec::<String>::new());

    // Apply mode: "invert" = remove defects (keep clean), "extract" = keep only defects
    let mut apply_mode = use_signal(|| "invert".to_string());


    let v_dur = video_duration;

    let start_scan = {
        let video_path = video_path.clone();
        move |_| {
            let path = video_path.clone();
            let dur  = v_dur;
            let d_b  = *detect_black.read();
            let d_f  = *detect_freeze.read();
            let b_dur = *min_black_dur.read();
            let b_thr = *black_threshold.read();
            let f_dur = *min_freeze_dur.read();
            let f_db  = *freeze_noise_db.read();

            is_scanning.set(true);
            scan_progress.set(0.0);
            crate::media::taskbar::start_standalone("Glitch Detection");
            glitches.set(Vec::new());
            selected_ids.set(Vec::new());
            has_result.set(false);
            scan_error.set(None);
            applied_notice.set(None);

            spawn(async move {
                let ffmpeg = crate::media::cutter::get_ffmpeg_path();
                let mut cmd = Command::new(&ffmpeg);
                #[cfg(windows)] { cmd.creation_flags(0x08000000); }

                let mut filters = Vec::new();
                if d_b {
                    filters.push(format!("blackdetect=d={:.2}:pix_th={:.3}", b_dur, b_thr));
                }
                if d_f {
                    filters.push(format!("freezedetect=n={}dB:d={:.2}", f_db, f_dur));
                }
                if filters.is_empty() {
                    is_scanning.set(false);
                    return;
                }

                let filter_str = filters.join(",");
                let args = vec![
                    "-hide_banner".to_string(),
                    "-stats_period".to_string(), "0.01".to_string(),
                    "-i".to_string(), path.clone(),
                    "-vf".to_string(), filter_str,
                    "-f".to_string(), "null".to_string(),
                    "-".to_string(),
                ];

                let tracked_id = crate::media::command_log::start_command(
                    "Black & Freeze Detection",
                    &ffmpeg.to_string_lossy(),
                    &args,
                    None,
                );
                cmd.args(&args).stderr(Stdio::piped());

                if let Ok(mut child) = cmd.spawn() {
                    let stderr = child.stderr.take().unwrap();
                    let reader = BufReader::new(stderr);
                    let mut lines = reader.lines();
                    let mut list = Vec::<GlitchItem>::new();
                    let mut black_start: Option<f64> = None;
                    let mut freeze_start: Option<f64> = None;
                    let mut counter = 0usize;

                    while let Ok(Some(line)) = lines.next_line().await {
                        if let Some(pos) = line.find("black_start:") {
                            let rest = &line[pos + 12..].trim_start();
                            let s: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                            if let Ok(v) = s.parse::<f64>() { black_start = Some(v); }
                        }
                        if let Some(pos) = line.find("black_end:") {
                            let rest = &line[pos + 10..].trim_start();
                            let s: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                            if let Ok(e) = s.parse::<f64>() {
                                let start = black_start.unwrap_or(0.0);
                                if e > start {
                                    counter += 1;
                                    list.push(GlitchItem {
                                        id: format!("black-{}", counter),
                                        glitch_type: "black".to_string(),
                                        start, end: e, duration: e - start,
                                    });
                                }
                                black_start = None;
                            }
                        }
                        if let Some(pos) = line.find("freeze_start:") {
                            let rest = &line[pos + 13..].trim_start();
                            let s: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                            if let Ok(v) = s.parse::<f64>() { freeze_start = Some(v); }
                        }
                        if let Some(pos) = line.find("freeze_end:") {
                            let rest = &line[pos + 11..].trim_start();
                            let s: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                            if let Ok(e) = s.parse::<f64>() {
                                let start = freeze_start.unwrap_or(0.0);
                                if e > start {
                                    counter += 1;
                                    list.push(GlitchItem {
                                        id: format!("freeze-{}", counter),
                                        glitch_type: "freeze".to_string(),
                                        start, end: e, duration: e - start,
                                    });
                                }
                                freeze_start = None;
                            }
                        }
                        if let Some(pos) = line.find("time=") {
                            let rest = &line[pos + 5..];
                            let t_str: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
                            let parts: Vec<&str> = t_str.split(':').collect();
                            if parts.len() == 3 {
                                if let (Ok(h), Ok(m), Ok(s)) = (parts[0].parse::<f64>(), parts[1].parse::<f64>(), parts[2].parse::<f64>()) {
                                    let cur = h * 3600.0 + m * 60.0 + s;
                                    let pct = if dur > 0.0 { (cur / dur * 100.0).clamp(0.0, 99.5) } else { 0.0 };
                                    scan_progress.set(pct);
                                    crate::media::taskbar::set_standalone_progress(pct / 100.0);
                                }
                            }
                        }
                    }

                    list.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap());
                    let all_ids: Vec<String> = list.iter().map(|g| g.id.clone()).collect();
                    selected_ids.set(all_ids);
                    crate::media::command_log::complete_command(&tracked_id, Some(format!("Detected {} glitch(es)", list.len())));
                    glitches.set(list);
                    scan_progress.set(100.0);
                    crate::media::taskbar::complete();
                    has_result.set(true);
                    is_scanning.set(false);
                } else {
                    scan_error.set(Some("Failed to start FFmpeg process.".to_string()));
                    crate::media::taskbar::set_error();
                    is_scanning.set(false);
                }
            });
        }
    };

    let handle_apply = move |_| {
        let list = glitches.read().clone();
        let ids = selected_ids.read().clone();
        let mode = apply_mode.read().clone();
        let dur = v_dur;

        let selected: Vec<GlitchItem> = list.iter()
            .filter(|g| ids.contains(&g.id))
            .cloned()
            .collect();

        if selected.is_empty() { return; }

        let clip_colors = ["#f43f5e", "#f97316", "#eab308", "#22c55e", "#14b8a6", "#3b82f6", "#a855f7"];

        if mode == "extract" {
            // Keep only the detected defect regions
            let segs: Vec<Segment> = selected.iter().enumerate().map(|(i, item)| {
                Segment::new(
                    &format!("seg-defect-{}", i),
                    &format!("{} {}", if item.glitch_type == "black" { "Black gap" } else { "Frozen" }, i + 1),
                    (item.start * 1000.0).round() / 1000.0,
                    (item.end * 1000.0).round() / 1000.0,
                    clip_colors[i % clip_colors.len()],
                )
            }).collect();
            let count = segs.len();
            on_apply.call(segs);
            applied_notice.set(Some(format!("Your clips are now the {} detected scene(s).", count)));
        } else {
            // Invert: create clean clips between detected defects
            let mut gaps: Vec<(f64, f64)> = Vec::new();
            for item in &selected {
                if let Some(last) = gaps.last_mut() {
                    if item.start <= last.1 + 0.05 {
                        last.1 = last.1.max(item.end);
                        continue;
                    }
                }
                gaps.push((item.start, item.end));
            }
            let mut cursor = 0.0f64;
            let mut clean: Vec<Segment> = Vec::new();
            for (gs, ge) in &gaps {
                if *gs > cursor + 0.05 {
                    let idx = clean.len();
                    clean.push(Segment::new(
                        &format!("seg-clean-{}", idx),
                        &format!("Clean clip {}", idx + 1),
                        (cursor * 1000.0).round() / 1000.0,
                        (*gs * 1000.0).round() / 1000.0,
                        clip_colors[idx % clip_colors.len()],
                    ));
                }
                cursor = cursor.max(*ge);
            }
            if cursor < dur - 0.05 {
                let idx = clean.len();
                clean.push(Segment::new(
                    &format!("seg-clean-{}", idx),
                    &format!("Clean clip {}", idx + 1),
                    (cursor * 1000.0).round() / 1000.0,
                    (dur * 1000.0).round() / 1000.0,
                    clip_colors[idx % clip_colors.len()],
                ));
            }
            if !clean.is_empty() {
                let count = clean.len();
                on_apply.call(clean);
                applied_notice.set(Some(format!("Created {} clean timeline clip(s).", count)));
            }
        }
    };

    let scanning     = *is_scanning.read();
    let has_res      = *has_result.read();
    let progress_val = *scan_progress.read();
    let all_glitches = glitches.read().clone();
    let sel_ids      = selected_ids.read().clone();
    let mode_val     = apply_mode.read().clone();
    let d_black      = *detect_black.read();
    let d_freeze     = *detect_freeze.read();
    let b_dur_val    = *min_black_dur.read();
    let b_thr_val    = *black_threshold.read();
    let f_dur_val    = *min_freeze_dur.read();
    let f_db_val     = *freeze_noise_db.read();
    let err_val      = scan_error.read().clone();
    let notice_val   = applied_notice.read().clone();

    let black_count  = all_glitches.iter().filter(|g| g.glitch_type == "black").count();
    let freeze_count = all_glitches.iter().filter(|g| g.glitch_type == "freeze").count();
    let total_count  = all_glitches.len();
    let sel_count    = sel_ids.len();
    let all_selected = sel_count == total_count && total_count > 0;

    let dur_fmt = format_time(video_duration);
    let progress_pct = format!("{}%", progress_val.round() as u32);
    let bar_width    = format!("{}%", progress_val.min(100.0));

    let b_dur_disp  = format!("{:.1} s", b_dur_val);
    let b_thr_disp  = format!("{}%", (b_thr_val * 100.0).round() as i32);
    let f_dur_disp  = format!("{:.1} s", f_dur_val);
    let f_db_disp   = format!("{} dB", f_db_val);

    let apply_mode_desc = if mode_val == "invert" {
        "Create clean clips that exclude the selected defects."
    } else {
        "Create timeline clips from the selected defects only."
    };

    rsx! {
        div { class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4",
            onclick: move |_| {},
            div { class: "bg-[#18191d] border border-zinc-800 rounded-xl shadow-2xl w-full max-w-6xl overflow-hidden flex flex-col max-h-[90vh]",
                onclick: move |e| e.stop_propagation(),

                div { class: "flex justify-between items-center px-6 py-4 border-b border-zinc-800 shrink-0",
                    div {
                        h2 { class: "text-base font-semibold text-zinc-100", "Detect black & freeze frames" }
                        p { class: "text-xs text-zinc-400 mt-0.5", "Find blank gaps, frozen video, and dropped-frame sections before exporting." }
                    }
                    button { r#type: "button", onclick: move |_| on_close.call(()), disabled: scanning,
                        class: "p-2 text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-lg disabled:opacity-40 transition-colors cursor-pointer",
                        svg { class: "w-5 h-5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "grid grid-cols-1 md:grid-cols-[0.88fr_1.3fr] overflow-y-auto flex-1 min-h-0",

                    section { class: "p-6 bg-[#15161a] border-b md:border-b-0 md:border-r border-zinc-800 space-y-5",
                        div {
                            div { class: "flex items-center gap-2 text-base font-semibold text-zinc-100",
                                svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    path { d: "M3 7h18M3 12h18M3 17h18" }
                                }
                                " Scan rules"
                            }
                            p { class: "text-sm text-zinc-400 mt-1", "Set what Hybridcut should treat as a defect." }
                        }

                        div { class: if d_black { "p-4 rounded-lg border transition-colors bg-[#101115] border-zinc-800" } else { "p-4 rounded-lg border transition-colors bg-zinc-900/40 border-zinc-800/60 opacity-60" },
                            label { class: "flex gap-2.5 items-center text-sm font-semibold text-zinc-100 cursor-pointer",
                                input { r#type: "checkbox", checked: d_black,
                                    oninput: move |e| detect_black.set(e.value() == "true"),
                                    class: "w-4 h-4 accent-amber-500",
                                }
                                "Black frames and gaps"
                            }
                            if d_black {
                                div { class: "mt-4 space-y-4",
                                    div {
                                        div { class: "flex justify-between text-xs mb-2",
                                            span { class: "text-zinc-300 font-semibold", "Minimum duration" }
                                            span { class: "font-semibold text-zinc-100", "{b_dur_disp}" }
                                        }
                                        input { r#type: "range", min: "0.1", max: "3", step: "0.1",
                                            value: "{b_dur_val}",
                                            oninput: move |e| { if let Ok(v) = e.value().parse::<f64>() { min_black_dur.set(v); } },
                                            class: "w-full accent-teal-400 cursor-pointer",
                                        }
                                    }
                                    div {
                                        div { class: "flex justify-between text-xs mb-2",
                                            span { class: "text-zinc-300 font-semibold", "Black threshold" }
                                            span { class: "font-semibold text-zinc-100", "{b_thr_disp}" }
                                        }
                                        input { r#type: "range", min: "0.02", max: "0.25", step: "0.01",
                                            value: "{b_thr_val}",
                                            oninput: move |e| { if let Ok(v) = e.value().parse::<f64>() { black_threshold.set(v); } },
                                            class: "w-full accent-teal-400 cursor-pointer",
                                        }
                                    }
                                }
                            }
                        }

                        div { class: if d_freeze { "p-4 rounded-lg border transition-colors bg-[#101115] border-zinc-800" } else { "p-4 rounded-lg border transition-colors bg-zinc-900/40 border-zinc-800/60 opacity-60" },
                            label { class: "flex gap-2.5 items-center text-sm font-semibold text-zinc-100 cursor-pointer",
                                input { r#type: "checkbox", checked: d_freeze,
                                    oninput: move |e| detect_freeze.set(e.value() == "true"),
                                    class: "w-4 h-4 accent-cyan-500",
                                }
                                "Frozen or dropped video"
                            }
                            if d_freeze {
                                div { class: "mt-4 space-y-4",
                                    div {
                                        div { class: "flex justify-between text-xs mb-2",
                                            span { class: "text-zinc-300 font-semibold", "Minimum duration" }
                                            span { class: "font-semibold text-zinc-100", "{f_dur_disp}" }
                                        }
                                        input { r#type: "range", min: "0.1", max: "5", step: "0.1",
                                            value: "{f_dur_val}",
                                            oninput: move |e| { if let Ok(v) = e.value().parse::<f64>() { min_freeze_dur.set(v); } },
                                            class: "w-full accent-teal-400 cursor-pointer",
                                        }
                                    }
                                    div {
                                        div { class: "flex justify-between text-xs mb-2",
                                            span { class: "text-zinc-300 font-semibold", "Noise tolerance" }
                                            span { class: "font-semibold text-zinc-100", "{f_db_disp}" }
                                        }
                                        input { r#type: "range", min: "-70", max: "-20", step: "5",
                                            value: "{f_db_val}",
                                            oninput: move |e| { if let Ok(v) = e.value().parse::<i32>() { freeze_noise_db.set(v); } },
                                            class: "w-full accent-teal-400 cursor-pointer",
                                        }
                                    }
                                }
                            }
                        }
                    }

                    section { class: "p-6 flex flex-col min-h-[460px]",
                        div {
                            div { class: "flex gap-2 items-center text-base font-semibold text-zinc-100",
                                svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    line { x1: "10", y1: "6", x2: "21", y2: "6" }
                                    line { x1: "10", y1: "12", x2: "21", y2: "12" }
                                    line { x1: "10", y1: "18", x2: "21", y2: "18" }
                                    polyline { points: "3 6 4 7 6 5" }
                                    polyline { points: "3 12 4 13 6 11" }
                                    polyline { points: "3 18 4 19 6 17" }
                                }
                                " Scan results"
                            }
                            p { class: "text-sm text-zinc-400 mt-1 mb-5", "Review detected defects and choose how they should affect the timeline." }
                        }

                        if scanning {
                            div { class: "p-4 bg-[#101115] border border-teal-500/25 rounded-lg",
                                div { class: "flex justify-between text-xs text-zinc-400 mb-2",
                                    span { class: "text-teal-300 font-semibold", "Scanning video for defects" }
                                    span { "{progress_pct}" }
                                }
                                div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                                    div { class: "h-full rounded-full bg-teal-500 transition-all duration-300", style: "width: {bar_width}" }
                                }
                                button { r#type: "button",
                                    onclick: move |_| {
                                        is_scanning.set(false);
                                        scan_error.set(Some("Scan was cancelled".to_string()));
                                    },
                                    class: "mt-3 text-xs text-rose-300 hover:text-rose-200 cursor-pointer",
                                    "Cancel scan"
                                }
                            }
                        }

                        if let Some(ref err) = err_val {
                            div { class: "p-3.5 bg-[#101115] border border-zinc-800 rounded-lg flex gap-2.5",
                                svg { class: "w-4 h-4 text-rose-300 shrink-0 mt-0.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    circle { cx: "12", cy: "12", r: "10" }
                                    line { x1: "12", y1: "8", x2: "12", y2: "12" }
                                    line { x1: "12", y1: "16", x2: "12.01", y2: "16" }
                                }
                                p { class: "text-xs text-rose-200 break-all", "{err}" }
                            }
                        }

                        if let Some(ref notice) = notice_val {
                            div { class: "p-3 bg-[#101115] border border-zinc-800 rounded-lg flex gap-2 text-xs text-zinc-200",
                                svg { class: "w-4 h-4 shrink-0", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.5",
                                    polyline { points: "20 6 9 17 4 12" }
                                }
                                "{notice}"
                            }
                        }

                        if has_res && !scanning {
                            div { class: "flex-1 flex flex-col min-h-0",
                                div { class: "grid grid-cols-3 gap-2 mb-3",
                                    div { class: "p-3 bg-[#101115] border border-zinc-800 rounded-lg",
                                        p { class: "text-xs text-zinc-400 font-semibold", "Defects" }
                                        p { class: "text-base font-semibold text-zinc-100 mt-1", "{total_count}" }
                                    }
                                    div { class: "p-3 bg-[#101115] border border-zinc-800 rounded-lg",
                                        p { class: "text-xs text-zinc-400 font-semibold", "Black gaps" }
                                        p { class: "text-base font-semibold text-zinc-100 mt-1", "{black_count}" }
                                    }
                                    div { class: "p-3 bg-[#101115] border border-zinc-800 rounded-lg",
                                        p { class: "text-xs text-zinc-400 font-semibold", "Freezes" }
                                        p { class: "text-base font-semibold text-zinc-100 mt-1", "{freeze_count}" }
                                    }
                                }

                                if total_count > 0 {
                                    div { class: "flex justify-between items-center mb-2",
                                        label { class: "flex gap-2 text-sm text-zinc-300 font-medium items-center cursor-pointer",
                                            input { r#type: "checkbox", checked: all_selected,
                                                oninput: move |_| {
                                                    let g = glitches.read().clone();
                                                    if sel_ids.len() == g.len() {
                                                        selected_ids.set(Vec::new());
                                                    } else {
                                                        selected_ids.set(g.iter().map(|x| x.id.clone()).collect());
                                                    }
                                                },
                                                class: "accent-teal-500",
                                            }
                                            "Select all ({sel_count})"
                                        }
                                        span { class: "text-xs text-zinc-400", "Jump to any item to inspect it" }
                                    }

                                    div { class: "border border-zinc-800 rounded-lg overflow-y-auto divide-y divide-zinc-800 bg-[#101115] flex-1 min-h-[145px]",
                                        for item in all_glitches.iter() {
                                            {
                                                let item_id = item.id.clone();
                                                let is_selected = sel_ids.contains(&item.id);
                                                let start_fmt = format_time(item.start);
                                                let end_fmt = format_time(item.end);
                                                let dur_fmt_item = format!("{:.2}s", item.duration);
                                                let label = if item.glitch_type == "black" { "Black gap" } else { "Freeze" };
                                                let row_class = if is_selected {
                                                    "px-3.5 py-3 flex justify-between items-center gap-3"
                                                } else {
                                                    "px-3.5 py-3 flex justify-between items-center gap-3 opacity-45"
                                                };
                                                rsx! {
                                                    div { class: "{row_class}",
                                                        div { class: "flex gap-2.5 items-center min-w-0",
                                                            input { r#type: "checkbox", checked: is_selected,
                                                                oninput: move |_| {
                                                                    let mut ids = selected_ids.read().clone();
                                                                    if ids.contains(&item_id) {
                                                                        ids.retain(|x| x != &item_id);
                                                                    } else {
                                                                        ids.push(item_id.clone());
                                                                    }
                                                                    selected_ids.set(ids);
                                                                },
                                                                class: "accent-teal-500",
                                                            }
                                                            span { class: "text-sm font-medium text-zinc-200", "{label}" }
                                                            span { class: "text-sm text-zinc-300 whitespace-nowrap", "{start_fmt} - {end_fmt}" }
                                                        }
                                                        div { class: "flex gap-2 items-center",
                                                            span { class: "text-sm text-zinc-100 font-semibold", "{dur_fmt_item}" }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }

                                    div { class: "mt-3 p-3.5 bg-[#101115] border border-zinc-800 rounded-lg",
                                        div { class: "flex gap-2.5",
                                            select {
                                                value: "{mode_val}",
                                                oninput: move |e| apply_mode.set(e.value()),
                                                class: "flex-1 bg-zinc-900 border border-zinc-700/80 rounded-lg px-3.5 py-2 text-sm text-zinc-200 font-medium focus:outline-none focus:border-teal-400",
                                                option { value: "invert", "Remove detected scenes" }
                                                option { value: "extract", "Keep only detected scenes" }
                                            }
                                            button { r#type: "button",
                                                onclick: handle_apply,
                                                disabled: sel_count == 0,
                                                class: "px-4 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black text-sm font-bold rounded-md disabled:bg-zinc-800 disabled:text-zinc-600 disabled:opacity-40 disabled:cursor-not-allowed transition-colors flex gap-1.5 items-center cursor-pointer shadow-xs",
                                                "Apply"
                                            }
                                        }
                                        p { class: "text-xs text-zinc-400 mt-2", "{apply_mode_desc}" }
                                    }
                                } else {
                                    div { class: "flex-1 flex flex-col justify-center items-center text-center border border-zinc-800 rounded-lg bg-[#101115] px-8",
                                        svg { class: "w-7 h-7 text-teal-400 mb-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                            path { d: "M22 11.08V12a10 10 0 1 1-5.93-9.14" }
                                            polyline { points: "22 4 12 14.01 9 11.01" }
                                        }
                                        p { class: "text-base font-semibold text-zinc-200", "No defects found" }
                                        p { class: "text-xs text-zinc-400 mt-1", "Your video matches the current scan rules." }
                                    }
                                }
                            }
                        } else if !scanning && !has_res {
                            div { class: "flex-1 flex flex-col items-center justify-center text-center border border-dashed border-zinc-800 rounded-lg px-8",
                                svg { class: "w-6 h-6 text-zinc-400 mb-3", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    path { d: "M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z" }
                                    circle { cx: "12", cy: "12", r: "3" }
                                }
                                p { class: "text-base font-semibold text-zinc-200", "Ready to inspect video" }
                                p { class: "text-xs text-zinc-400 mt-1.5 max-w-[260px]", "Run a scan to find black gaps and frozen frames throughout the timeline." }
                            }
                        }
                    }
                }

                div { class: "px-6 py-4 border-t border-zinc-800 bg-[#141519] flex justify-between items-center gap-3 shrink-0",
                    span { class: "text-sm text-zinc-400", "Full video \u{00b7} {dur_fmt}" }
                    div { class: "flex gap-2.5",
                        button { r#type: "button", onclick: move |_| on_close.call(()), disabled: scanning,
                            class: "px-4 py-2 text-sm font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md disabled:opacity-40 transition-colors cursor-pointer",
                            if has_res { "Done" } else { "Cancel" }
                        }
                        button { r#type: "button",
                            onclick: start_scan,
                            disabled: scanning || video_path.is_empty() || (!d_black && !d_freeze),
                            class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md text-sm font-bold disabled:bg-zinc-800 disabled:text-zinc-600 disabled:opacity-40 disabled:cursor-not-allowed transition-colors flex gap-1.5 items-center cursor-pointer shadow-xs",
                            if has_res { "Re-scan" } else { "Start scan" }
                        }
                    }
                }
            }
        }
    }
}
