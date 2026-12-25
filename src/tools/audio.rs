use dioxus::prelude::*;
use std::path::Path;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use crate::state::VideoMetadata;

use crate::tools::video::GifNumberStepper;

/// File extension for saving an audio stream without re-encoding ("Copy").
/// Each codec goes into a container that accepts it; anything unusual goes into Matroska audio.
fn audio_copy_ext(codec: &str) -> &'static str {
    match codec {
        "aac" | "alac" => "m4a",
        "mp3" => "mp3",
        "mp2" => "mp2",
        "ac3" => "ac3",
        "eac3" => "eac3",
        "dts" => "dts",
        "flac" => "flac",
        "opus" => "opus",
        "vorbis" => "ogg",
        c if c.starts_with("pcm_") => "wav",
        _ => "mka",
    }
}

#[component]
pub fn AudioExtractModal(
    video_path: String,
    metadata: Option<VideoMetadata>,
    current_time: f64,
    active_segment_range: Option<(f64, f64)>,
    // Out point of the active clip's own content when it was looped with "Loop clip".
    active_segment_loop_end: Option<f64>,
    on_close: EventHandler<()>,
) -> Element {
    let mut format = use_signal(|| "copy".to_string());
    let mut bitrate = use_signal(|| "320k".to_string());
    let mut scope = use_signal(|| {
        if active_segment_range.is_some() { "segment".to_string() } else { "full".to_string() }
    });
    let mut start_time = use_signal(|| {
        active_segment_range.map(|(s, _)| (s * 100.0).round() / 100.0).unwrap_or(0.0)
    });
    let mut end_time = use_signal(|| {
        active_segment_range
            .map(|(_, e)| (e * 100.0).round() / 100.0)
            .unwrap_or_else(|| metadata.as_ref().map(|m| m.duration).unwrap_or(10.0))
    });
    // Global stream indexes (ffprobe "index") of the audio tracks, with their codecs.
    let audio_tracks: Vec<(usize, String)> = metadata
        .as_ref()
        .map(|m| {
            m.streams
                .iter()
                .filter(|s| s.codec_type == "audio")
                .map(|s| (s.index, s.codec_name.to_lowercase()))
                .collect()
        })
        .unwrap_or_default();
    let first_audio_idx = audio_tracks.first().map(|(i, _)| *i);
    let mut stream_idx = use_signal(move || first_audio_idx.unwrap_or(0));
    let mut output_dir = use_signal(|| {
        Path::new(&video_path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default()
    });
    let mut custom_name = use_signal(|| {
        let p = Path::new(&video_path);
        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("audio");
        format!("{}_audio", stem)
    });

    let mut is_extracting = use_signal(|| false);
    let mut progress = use_signal(|| 0.0f64);
    let mut error_msg = use_signal(|| None::<String>);
    let mut success_path = use_signal(|| None::<String>);

    let total_dur = metadata.as_ref().map(|m| m.duration).unwrap_or(10.0);
    let v_path = video_path.clone();

    let resolved_start = if *scope.read() == "full" { 0.0 } else { *start_time.read() };
    let resolved_end = if *scope.read() == "full" { total_dur } else { *end_time.read() };
    let extract_duration = (resolved_end - resolved_start).max(0.0);

    let codec_of = {
        let tracks = audio_tracks.clone();
        move |idx: usize| -> String {
            tracks
                .iter()
                .find(|(i, _)| *i == idx)
                .map(|(_, c)| c.clone())
                .unwrap_or_else(|| "aac".to_string())
        }
    };
    let current_ext = match format.read().as_str() {
        "wav" => "wav",
        "flac" => "flac",
        "mp3" => "mp3",
        "aac" => "m4a",
        _ => audio_copy_ext(&codec_of(*stream_idx.read())),
    };

    let choose_dir = move |_| {
        spawn(async move {
            if let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await {
                output_dir.set(folder.path().to_string_lossy().to_string());
            }
        });
    };

    let start_extract = move |_| {
        let path = v_path.clone();
        let fmt = format.read().clone();
        let br = bitrate.read().clone();
        let sc = scope.read().clone();
        let s_time = *start_time.read();
        let e_time = *end_time.read();
        let s_idx = *stream_idx.read();
        let copy_codec = codec_of(s_idx);
        let has_track_list = first_audio_idx.is_some();
        let out_d = output_dir.read().clone();
        let out_name = custom_name.read().clone();
        let loop_end_opt = active_segment_loop_end;

        is_extracting.set(true);
        progress.set(0.0);
        crate::media::taskbar::start_standalone("Audio Extractor");
        error_msg.set(None);
        success_path.set(None);

        spawn(async move {
            let ext = match fmt.as_str() {
                "wav" => "wav",
                "flac" => "flac",
                "mp3" => "mp3",
                "aac" => "m4a",
                _ => audio_copy_ext(&copy_codec),
            };

            // Never overwrite: "name (2).ext", "name (3).ext"... if taken.
            let out_file = crate::media::cutter::free_output_path(&out_d, &out_name, ext);
            let out_file_str = out_file.to_string_lossy().to_string();

            // A looped clip: extract its own content once ([start, loop end)), then repeat it to
            // the clip's length. Encoded formats go through WAV so the repeats join without gaps.
            let looping = if sc != "full" {
                loop_end_opt.filter(|&le| le > s_time + 0.02 && e_time > le + 0.02)
            } else {
                None
            };
            let base_ext = if fmt == "copy" { ext } else { "wav" };
            let base_str = std::env::temp_dir()
                .join(format!("hybridcut_audio_loopbase_{}.{}", std::process::id(), base_ext))
                .to_string_lossy()
                .to_string();
            let step1_out = if looping.is_some() { base_str.clone() } else { out_file_str.clone() };
            let step1_end = looping.unwrap_or(e_time);

            let ffmpeg = crate::media::cutter::get_ffmpeg_path();
            let mut cmd = Command::new(&ffmpeg);

            #[cfg(windows)]
            {
                cmd.creation_flags(0x08000000);
            }

            let mut args = vec![
                "-y".to_string(),
                "-hide_banner".to_string(),
                "-stats_period".to_string(),
                "0.02".to_string(),
            ];

            // Copy: the range goes after -i. Before -i, ffmpeg seeks to the video keyframe before
            // the start, and with copy that extra audio would stay in the file. Re-encoding decodes,
            // so the faster input seek is exact there.
            let range = if sc != "full" {
                vec!["-ss".to_string(), format!("{:.3}", s_time), "-to".to_string(), format!("{:.3}", step1_end)]
            } else {
                Vec::new()
            };
            if fmt != "copy" {
                args.extend(range.iter().cloned());
            }

            args.push("-i".to_string());
            args.push(path.clone());
            if fmt == "copy" {
                args.extend(range.iter().cloned());
            }
            args.push("-vn".to_string());
            args.push("-map".to_string());
            // stream_idx is the global stream index of the chosen track.
            args.push(if has_track_list { format!("0:{}", s_idx) } else { "0:a:0".to_string() });

            // Encoder for the final file (for a looped clip, used when repeating).
            let final_codec: Vec<String> = match fmt.as_str() {
                "mp3" => vec!["-c:a".to_string(), "libmp3lame".to_string(), "-b:a".to_string(), br.clone()],
                "aac" => vec!["-c:a".to_string(), "aac".to_string(), "-b:a".to_string(), br.clone()],
                "flac" => vec!["-c:a".to_string(), "flac".to_string()],
                "wav" => vec!["-c:a".to_string(), "pcm_s16le".to_string()],
                // FLAC can't be repeated by stream copy; re-encoding FLAC is still lossless.
                _ if looping.is_some() && ext == "flac" => vec!["-c:a".to_string(), "flac".to_string()],
                _ => vec!["-c:a".to_string(), "copy".to_string()],
            };
            if looping.is_some() && fmt != "copy" {
                args.extend(["-c:a".to_string(), "pcm_s16le".to_string()]);
            } else if fmt == "copy" {
                args.extend(["-c:a".to_string(), "copy".to_string()]);
            } else {
                args.extend(final_codec.iter().cloned());
            }

            args.push(step1_out.clone());

            let tracked_id = crate::media::command_log::start_command(
                &format!("Extract Audio ({})", fmt.to_uppercase()),
                &ffmpeg.to_string_lossy(),
                &args,
                Some(out_file_str.clone()),
            );

            cmd.args(&args);
            cmd.stderr(Stdio::piped());

            match cmd.spawn() {
                Ok(mut child) => {
                    let stderr = child.stderr.take().unwrap();
                    let reader = BufReader::new(stderr);
                    let mut lines = reader.lines();

                    let effective_dur = if sc == "full" { total_dur } else { (step1_end - s_time).max(0.1) };

                    while let Ok(Some(line)) = lines.next_line().await {
                        if let Some(pos) = line.find("time=") {
                            let rest = &line[pos + 5..];
                            let t_str: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
                            let parts: Vec<&str> = t_str.split(':').collect();
                            if parts.len() == 3 {
                                if let (Ok(h), Ok(m), Ok(s)) = (
                                    parts[0].parse::<f64>(),
                                    parts[1].parse::<f64>(),
                                    parts[2].parse::<f64>(),
                                ) {
                                    let cur_sec = h * 3600.0 + m * 60.0 + s;
                                    let pct = (cur_sec / effective_dur * 100.0).clamp(0.0, 99.5);
                                    progress.set(pct);
                                    crate::media::taskbar::set_standalone_progress(pct / 100.0);
                                }
                            }
                        }
                    }

                    let mut step1_ok = matches!(child.wait().await, Ok(status) if status.success());
                    if step1_ok && looping.is_some() {
                        let mut a2 = vec![
                            "-y".to_string(),
                            "-hide_banner".to_string(),
                            "-stream_loop".to_string(),
                            "-1".to_string(),
                            "-i".to_string(),
                            base_str.clone(),
                            "-t".to_string(),
                            format!("{:.3}", e_time - s_time),
                            "-map".to_string(),
                            "0".to_string(),
                        ];
                        a2.extend(final_codec.iter().cloned());
                        a2.push(out_file_str.clone());
                        let mut cmd2 = Command::new(&ffmpeg);
                        #[cfg(windows)]
                        {
                            cmd2.creation_flags(0x08000000);
                        }
                        step1_ok = cmd2
                            .args(&a2)
                            .output()
                            .await
                            .map(|o| o.status.success())
                            .unwrap_or(false);
                    }
                    if looping.is_some() {
                        let _ = std::fs::remove_file(&base_str);
                    }
                    match step1_ok {
                        true => {
                            crate::media::command_log::complete_command(
                                &tracked_id,
                                Some(format!("Extracted to {}", out_file_str)),
                            );
                            progress.set(100.0);
                            crate::media::taskbar::complete();
                            is_extracting.set(false);
                            success_path.set(Some(out_file_str));
                        }
                        _ => {
                            crate::media::command_log::fail_command(&tracked_id, "Extraction failed", None);
                            crate::media::taskbar::set_error();
                            error_msg.set(Some("Extraction failed. Verify audio stream format.".to_string()));
                            is_extracting.set(false);
                        }
                    }
                }
                Err(e) => {
                    let err = format!("Could not spawn FFmpeg: {}", e);
                    crate::media::command_log::fail_command(&tracked_id, &err, None);
                    crate::media::taskbar::set_error();
                    error_msg.set(Some(err));
                    is_extracting.set(false);
                }
            }
        });
    };

    rsx! {
        div { class: "fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-4",
            div {
                class: "bg-[#18191d] border border-zinc-700/80 rounded-xl shadow-2xl w-full max-w-2xl overflow-hidden flex flex-col max-h-[90vh]",
                onclick: move |e| e.stop_propagation(),

                div { class: "flex items-center justify-between px-6 py-4 border-b border-zinc-800 shrink-0",
                    div {
                        h2 { class: "text-base font-semibold text-zinc-100", "Audio extraction" }
                        p { class: "text-xs text-zinc-400 mt-0.5", "Save an audio track as a separate file" }
                    }
                    button {
                        r#type: "button",
                        disabled: *is_extracting.read(),
                        onclick: move |_| on_close.call(()),
                        class: "p-2 text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-lg transition-colors cursor-pointer disabled:opacity-40",
                        svg { class: "w-5 h-5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "p-6 space-y-4 overflow-y-auto flex-1 min-h-0",

                    div { class: "bg-[#15161a] border border-zinc-800 rounded-xl p-5 space-y-4",
                        div { class: "grid grid-cols-2 gap-4",

                            div {
                                label { class: "block text-sm font-semibold text-zinc-100 mb-2", "Audio Format" }
                                select {
                                    disabled: *is_extracting.read(),
                                    value: "{format}",
                                    onchange: move |e| format.set(e.value()),
                                    class: "w-full bg-[#101115] border border-zinc-700/80 hover:border-zinc-600 rounded-lg px-3.5 py-2.5 text-sm text-zinc-100 focus:outline-none focus:border-teal-400 cursor-pointer transition-colors",
                                    option { value: "copy", "Original Codec" }
                                    option { value: "mp3", "MP3 (Universal Playback)" }
                                    option { value: "wav", "WAV (Uncompressed PCM Lossless)" }
                                    option { value: "aac", "AAC / M4A (Efficient Modern Audio)" }
                                    option { value: "flac", "FLAC (Lossless Compressed)" }
                                }
                            }

                            div {
                                label { class: "block text-sm font-semibold text-zinc-100 mb-2", "Export Range" }
                                select {
                                    disabled: *is_extracting.read(),
                                    value: "{scope}",
                                    onchange: move |e| {
                                        let v = e.value();
                                        match v.as_str() {
                                            "segment" => {
                                                if let Some((s, en)) = active_segment_range {
                                                    start_time.set((s * 100.0).round() / 100.0);
                                                    end_time.set((en * 100.0).round() / 100.0);
                                                }
                                            }
                                            "full" => {
                                                start_time.set(0.0);
                                                end_time.set((total_dur * 100.0).round() / 100.0);
                                            }
                                            _ => {}
                                        }
                                        scope.set(v);
                                    },
                                    class: "w-full bg-[#101115] border border-zinc-700/80 hover:border-zinc-600 rounded-lg px-3.5 py-2.5 text-sm text-zinc-100 focus:outline-none focus:border-teal-400 cursor-pointer transition-colors",
                                    option { value: "full", "Entire Video ({crate::time_utils::format_timecode(total_dur, false)})" }
                                    {
                                        let seg_label = if let Some((s, en)) = active_segment_range {
                                            format!("Active Clip ({} \u{2192} {})",
                                                crate::time_utils::format_timecode(s, false),
                                                crate::time_utils::format_timecode(en, false))
                                        } else {
                                            "Active Clip (No active clip)".to_string()
                                        };
                                        let seg_disabled = active_segment_range.is_none();
                                        rsx! {
                                            option { value: "segment", disabled: seg_disabled, "{seg_label}" }
                                        }
                                    }
                                    option { value: "custom", "Custom Range..." }
                                }
                            }
                        }

                        if *format.read() == "mp3" || *format.read() == "aac" {
                            div { class: "flex items-center justify-between bg-zinc-950/60 px-4 py-3 rounded-lg border border-zinc-800/80",
                                div { class: "flex items-center gap-2",
                                    svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                        line { x1: "4", y1: "21", x2: "4", y2: "14" }
                                        line { x1: "4", y1: "10", x2: "4", y2: "3" }
                                        line { x1: "12", y1: "21", x2: "12", y2: "12" }
                                        line { x1: "12", y1: "8", x2: "12", y2: "3" }
                                        line { x1: "20", y1: "21", x2: "20", y2: "16" }
                                        line { x1: "20", y1: "12", x2: "20", y2: "3" }
                                        line { x1: "1", y1: "14", x2: "7", y2: "14" }
                                        line { x1: "9", y1: "8", x2: "15", y2: "8" }
                                        line { x1: "17", y1: "16", x2: "23", y2: "16" }
                                    }
                                    span { class: "text-sm font-semibold text-zinc-200", "Audio Bitrate" }
                                }
                                div { class: "flex items-center gap-2",
                                    for br in ["320k", "256k", "192k", "128k"] {
                                        button {
                                            r#type: "button",
                                            disabled: *is_extracting.read(),
                                            onclick: move |_| bitrate.set(br.to_string()),
                                            class: if *bitrate.read() == br {
                                                "px-3 py-1.5 rounded-md text-xs font-bold transition cursor-pointer bg-zinc-800 border border-zinc-600 text-zinc-100"
                                            } else {
                                                "px-3 py-1.5 rounded-md text-xs font-semibold transition cursor-pointer bg-zinc-800/80 border border-transparent text-zinc-400 hover:text-zinc-200 hover:bg-zinc-700"
                                            },
                                            "{br}"
                                        }
                                    }
                                }
                            }
                        }

                        {
                            let audio_streams: Vec<_> = metadata.as_ref()
                                .map(|m| m.streams.iter().filter(|s| s.codec_type == "audio").cloned().collect())
                                .unwrap_or_default();
                            if audio_streams.len() > 1 {
                                rsx! {
                                    div { class: "bg-zinc-950/60 p-4 rounded-lg border border-zinc-800/80",
                                        label { class: "flex items-center gap-2 text-sm font-semibold text-zinc-100 mb-2.5",
                                            svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                polygon { points: "12 2 2 7 12 12 22 7 12 2" }
                                                polyline { points: "2 17 12 22 22 17" }
                                                polyline { points: "2 12 12 17 22 12" }
                                            }
                                            "Select Audio Track"
                                        }
                                        div { class: "grid grid-cols-2 gap-2.5",
                                            for st in audio_streams {
                                                {
                                                    let st_idx = st.index;
                                                    let codec_up = st.codec_name.to_uppercase();
                                                    let ch_label = match st.channels.unwrap_or(2) {
                                                        1 => "Mono".to_string(),
                                                        2 => "Stereo".to_string(),
                                                        6 => "5.1 Surround".to_string(),
                                                        n => format!("{} Ch", n),
                                                    };
                                                    let lang_label = st.language.as_deref()
                                                        .filter(|l| !l.is_empty() && *l != "und")
                                                        .map(|l| format!(" ({})", l))
                                                        .unwrap_or_default();
                                                    let is_sel = *stream_idx.read() == st_idx;
                                                    rsx! {
                                                        button {
                                                            r#type: "button",
                                                            disabled: *is_extracting.read(),
                                                            onclick: move |_| stream_idx.set(st_idx),
                                                            class: if is_sel {
                                                                "p-3 rounded-lg border text-left text-xs font-medium transition cursor-pointer bg-zinc-800 border-zinc-600 text-zinc-100"
                                                            } else {
                                                                "p-3 rounded-lg border text-left text-xs font-medium transition cursor-pointer bg-zinc-900 border-zinc-800 text-zinc-400 hover:text-zinc-200"
                                                            },
                                                            div { class: "font-bold text-sm text-zinc-100", "Track #{st_idx + 1} ({codec_up})" }
                                                            div { class: "text-xs text-zinc-400 mt-0.5", "{ch_label}{lang_label}" }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            } else {
                                rsx! {}
                            }
                        }

                        if *scope.read() != "full" {
                            div { class: "p-4 bg-zinc-950/70 rounded-lg border border-zinc-800/80 space-y-3",
                                div { class: "grid grid-cols-2 gap-4",
                                    div {
                                        div { class: "flex items-center justify-between mb-1.5",
                                            span { class: "text-xs font-semibold text-zinc-300", "Start Time" }
                                            button {
                                                r#type: "button",
                                                disabled: *is_extracting.read(),
                                                onclick: move |_| {
                                                    let v = ((current_time * 100.0).round() / 100.0)
                                                        .max(0.0)
                                                        .min((*end_time.peek() - 0.1).max(0.0));
                                                    start_time.set(v);
                                                    scope.set("custom".to_string());
                                                },
                                                class: "text-xs text-teal-400 hover:text-teal-300 font-medium transition cursor-pointer disabled:opacity-40",
                                                "Set to playhead ({crate::time_utils::format_timecode(current_time, false)})"
                                            }
                                        }
                                        GifNumberStepper {
                                            value: *start_time.read(),
                                            on_change: move |v| { start_time.set(v); scope.set("custom".to_string()); },
                                            min: 0.0,
                                            max: (*end_time.read() - 0.1).max(0.0),
                                            step: 0.1,
                                            decimals: 2,
                                            unit: "s".to_string(),
                                            disabled: *is_extracting.read(),
                                        }
                                    }
                                    div {
                                        div { class: "flex items-center justify-between mb-1.5",
                                            span { class: "text-xs font-semibold text-zinc-300", "End Time" }
                                            button {
                                                r#type: "button",
                                                disabled: *is_extracting.read(),
                                                onclick: move |_| {
                                                    let v = ((current_time * 100.0).round() / 100.0)
                                                        .max(*start_time.peek() + 0.1)
                                                        .min(total_dur);
                                                    end_time.set(v);
                                                    scope.set("custom".to_string());
                                                },
                                                class: "text-xs text-teal-400 hover:text-teal-300 font-medium transition cursor-pointer disabled:opacity-40",
                                                "Set to playhead ({crate::time_utils::format_timecode(current_time, false)})"
                                            }
                                        }
                                        GifNumberStepper {
                                            value: *end_time.read(),
                                            on_change: move |v| { end_time.set(v); scope.set("custom".to_string()); },
                                            min: *start_time.read() + 0.1,
                                            max: total_dur,
                                            step: 0.1,
                                            decimals: 2,
                                            unit: "s".to_string(),
                                            disabled: *is_extracting.read(),
                                        }
                                    }
                                }
                                div { class: "flex items-center justify-between pt-2 border-t border-zinc-800/60 text-xs text-zinc-300",
                                    span {
                                        "Selected Duration: "
                                        strong { class: "text-teal-300", "{extract_duration:.2}s" }
                                    }
                                    span { class: "text-zinc-500",
                                        "({crate::time_utils::format_timecode(resolved_start, false)} \u{2192} {crate::time_utils::format_timecode(resolved_end, false)})"
                                    }
                                }
                            }
                        }
                    }

                    div { class: "bg-[#15161a] border border-zinc-800 rounded-xl p-5 space-y-2.5",
                        div { class: "flex items-baseline justify-between",
                            label { class: "text-base font-semibold text-zinc-100", "Output Destination" }
                            span { class: "text-xs text-zinc-400", "Filename and folder" }
                        }
                        div { class: "flex items-center gap-2",
                            input {
                                r#type: "text",
                                value: "{custom_name}",
                                oninput: move |e| custom_name.set(e.value()),
                                disabled: *is_extracting.read(),
                                placeholder: "Filename...",
                                class: "flex-1 bg-[#101115] border border-zinc-700/80 rounded-lg px-3.5 py-2.5 text-sm text-zinc-100 focus:outline-none focus:border-teal-400",
                            }
                            span { class: "text-sm font-semibold text-zinc-300 px-3 py-2.5 bg-zinc-800/80 rounded-lg border border-zinc-700/50 shrink-0",
                                ".{current_ext}"
                            }
                            button {
                                r#type: "button",
                                onclick: choose_dir,
                                disabled: *is_extracting.read(),
                                class: "px-3.5 py-2.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-200 rounded-lg text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer border border-zinc-700/60 shrink-0",
                                "Browse..."
                            }
                        }
                        if !output_dir.read().is_empty() {
                            p { class: "text-xs text-zinc-400 truncate mt-1",
                                "Saving to: "
                                span { class: "text-zinc-200", "{output_dir}" }
                            }
                        }
                    }

                    if *is_extracting.read() {
                        div { class: "bg-zinc-950/80 p-4 rounded-xl border border-teal-500/30",
                            div { class: "space-y-1.5",
                                div { class: "flex justify-between text-xs text-zinc-400 mb-1",
                                    span {
                                        if *format.read() == "copy" { "Extracting Lossless Stream..." } else { "Transcoding Audio Stream..." }
                                    }
                                    span { "{progress.read().round() as u32}%" }
                                }
                                div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                                    div {
                                        class: "h-full rounded-full bg-teal-500 transition-all duration-300",
                                        style: "width: {progress.read():.1}%",
                                    }
                                }
                            }
                            div { class: "mt-3 flex justify-end",
                                button {
                                    r#type: "button",
                                    onclick: move |_| {
                                        is_extracting.set(false);
                                        error_msg.set(Some("Audio extraction was cancelled.".to_string()));
                                    },
                                    class: "px-3 py-1 bg-zinc-800 hover:bg-zinc-700 text-rose-300 text-xs rounded-lg transition font-medium border border-zinc-600 cursor-pointer",
                                    "Cancel Extraction"
                                }
                            }
                        }
                    }

                    if let Some(err) = error_msg.read().as_ref() {
                        div { class: "p-3.5 bg-[#101115] border border-zinc-800 rounded-xl flex items-start gap-3 text-rose-300 text-xs",
                            svg { class: "w-4 h-4 shrink-0 mt-0.5 text-rose-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                circle { cx: "12", cy: "12", r: "10" }
                                line { x1: "12", y1: "8", x2: "12", y2: "12" }
                                line { x1: "12", y1: "16", x2: "12.01", y2: "16" }
                            }
                            div { class: "flex-1 break-all", "{err}" }
                        }
                    }

                    if let Some(sp) = success_path.read().clone() {
                        if !*is_extracting.read() {
                            div { class: "p-4 bg-[#101115] border border-zinc-800 rounded-xl space-y-3",
                                div { class: "flex items-center justify-between",
                                    div { class: "flex items-center gap-2 text-emerald-400 font-bold text-sm",
                                        svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.5",
                                            path { d: "M22 11.08V12a10 10 0 1 1-5.93-9.14" }
                                            polyline { points: "22 4 12 14.01 9 11.01" }
                                        }
                                        "Audio Extracted Successfully!"
                                    }
                                }
                                p { class: "text-xs text-zinc-300 break-all bg-zinc-900/80 p-2.5 rounded-lg border border-zinc-800",
                                    "{sp}"
                                }
                                div { class: "flex items-center gap-2 justify-end",
                                    button {
                                        r#type: "button",
                                        onclick: {
                                            let path_to_open = sp.clone();
                                            move |_| {
                                                crate::state::show_item_in_folder(&path_to_open);
                                            }
                                        },
                                        class: "px-3.5 py-1.5 bg-zinc-800 hover:bg-zinc-700 text-zinc-100 hover:text-zinc-100 border border-zinc-600 hover:border-zinc-600 rounded-lg text-xs font-semibold flex items-center gap-1.5 transition cursor-pointer",
                                        "Open in Folder"
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "px-6 py-4 border-t border-zinc-800 bg-[#141519] flex items-center justify-between shrink-0",
                    div { class: "text-sm text-zinc-400",
                        "Extracting "
                        span { class: "text-zinc-100 font-semibold",
                            "{crate::time_utils::format_timecode(extract_duration, false)}"
                        }
                        " of audio ("
                        span { class: "uppercase", "{format}" }
                        ")"
                    }
                    div { class: "flex items-center gap-3",
                        button {
                            r#type: "button",
                            onclick: move |_| on_close.call(()),
                            disabled: *is_extracting.read(),
                            class: "px-4 py-2 text-sm font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer",
                            if success_path.read().is_some() { "Done" } else { "Cancel" }
                        }
                        button {
                            r#type: "button",
                            onclick: start_extract,
                            disabled: *is_extracting.read() || video_path.is_empty() || extract_duration <= 0.0,
                            class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black disabled:bg-zinc-800 disabled:text-zinc-600 disabled:border-zinc-700 disabled:opacity-40 disabled:cursor-not-allowed rounded-md text-sm font-bold transition active:scale-95 flex items-center gap-2 whitespace-nowrap cursor-pointer shadow-xs",
                            "Extract Audio"
                        }
                    }
                }
            }
        }
    }
}


/// Why the synced copy could not be saved, for the user: what happened, what to do about it, and
/// FFmpeg's text, only for errors HybridCut can't explain itself.
#[derive(Clone, Debug, PartialEq)]
struct SyncError {
    title: &'static str,
    advice: &'static str,
    output: String,
}

fn explain_sync_error(output: &str, source_exists: bool) -> SyncError {
    let (title, advice) = if !source_exists {
        ("The video was moved or deleted", "Open it again from its new place, then set the offset again.")
    } else if output.contains("matches no streams") {
        ("This video has no sound", "There is nothing to sync. Open a video that has sound.")
    } else if output.contains("No space left on device") {
        ("The disk is full", "Free some space on the disk where the video is, then click Apply again.")
    } else if output.contains("Permission denied")
        || output.contains("Read-only file system")
        || output.contains("Error opening output")
    {
        (
            "HybridCut can't save in this folder",
            "The synced copy is saved next to the original. Move the video to another folder, open it again, and click Apply.",
        )
    } else if output.contains("Invalid data found") || output.contains("moov atom not found") {
        ("This video is damaged or incomplete", "Copy or download the file again, then try the new one.")
    } else {
        return SyncError {
            title: "HybridCut couldn't save the synced video",
            advice: "",
            output: if output.is_empty() { "FFmpeg gave no reason.".to_string() } else { output.to_string() },
        };
    };
    SyncError { title, advice, output: String::new() }
}

#[component]
pub fn AudioSyncModal(
    video_path: String,
    metadata: Option<VideoMetadata>,
    on_close: EventHandler<()>,
) -> Element {
    let video_duration = metadata.as_ref().map(|m| m.duration).unwrap_or(0.0);

    let mut offset_ms     = use_signal(|| 0.0f64);
    let mut input_str     = use_signal(|| "0".to_string());
    let mut is_processing = use_signal(|| false);
    let mut success_msg   = use_signal(|| None::<String>);
    let mut sync_error    = use_signal(|| None::<SyncError>);
    let mut saved_path    = use_signal(String::new);

    let format_offset = |ms: f64| -> String {
        if ms == 0.0 { return "0".to_string(); }
        let raw = format!("{:.3}", ms / 1000.0);
        let t = raw.trim_end_matches('0').trim_end_matches('.');
        if t == "-0" { "0".to_string() } else { t.to_string() }
    };

    let apply_sync = {
        let video_path = video_path.clone();
        move |_| {
        let v_path = video_path.clone();
        let off = *offset_ms.read() / 1000.0;
        is_processing.set(true);
        success_msg.set(None);
        sync_error.set(None);
        spawn(async move {
            let p = Path::new(&v_path);
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("video");
            let ext  = p.extension().and_then(|s| s.to_str()).unwrap_or("mp4");
            let out  = crate::media::cutter::free_output_path_beside(p, &format!("{}_synced", stem), ext);
            let out_str = out.to_string_lossy().to_string();

            let ffmpeg = crate::media::cutter::get_ffmpeg_path();
            let mut args = ["-y", "-hide_banner", "-loglevel", "error"].map(String::from).to_vec();
            // Input 0 is the shifted copy. Subtitles follow the picture; attachments (fonts) are kept.
            if off > 0.0 {
                args.extend(["-itsoffset".to_string(), format!("{:.3}", off),
                    "-i".to_string(), v_path.clone(), "-i".to_string(), v_path.clone(),
                    "-map".to_string(), "1:V".to_string(), "-map".to_string(), "0:a".to_string(),
                    "-map".to_string(), "1:s?".to_string(), "-map".to_string(), "1:t?".to_string(),
                    "-c".to_string(), "copy".to_string()]);
            } else {
                args.extend(["-itsoffset".to_string(), format!("{:.3}", off.abs()),
                    "-i".to_string(), v_path.clone(), "-i".to_string(), v_path.clone(),
                    "-map".to_string(), "0:V".to_string(), "-map".to_string(), "1:a".to_string(),
                    "-map".to_string(), "0:s?".to_string(), "-map".to_string(), "1:t?".to_string(),
                    "-c".to_string(), "copy".to_string()]);
            }
            args.push(out_str.clone());

            let tracked_id = crate::media::command_log::start_command(
                "Fix Audio / Video Sync", &ffmpeg.to_string_lossy(), &args, Some(out_str.clone()),
            );
            let mut cmd = Command::new(&ffmpeg);
            #[cfg(windows)] { cmd.creation_flags(0x08000000); }
            cmd.args(&args);

            cmd.stdin(Stdio::null());

            let failure = match cmd.output().await {
                Ok(o) if o.status.success() => None,
                Ok(o) => Some(String::from_utf8_lossy(&o.stderr).trim().to_string()),
                Err(e) => Some(format!("Could not start FFmpeg: {}", e)),
            };
            match failure {
                None => {
                    crate::media::command_log::complete_command(&tracked_id, Some(format!("Saved to {}", out_str)));
                    saved_path.set(out_str.clone());
                    success_msg.set(Some(format!("Saved to {}", out_str)));
                }
                Some(output) => {
                    crate::media::command_log::fail_command(&tracked_id, if output.is_empty() { "FFmpeg failed" } else { &output }, None);
                    // Don't leave an unfinished file behind.
                    let _ = std::fs::remove_file(&out);
                    sync_error.set(Some(explain_sync_error(&output, p.exists())));
                }
            }
            // The result is below the video: scroll to it once it is there.
            let _ = dioxus::document::eval(
                "setTimeout(() => document.getElementById('hc-sync-result')?.scrollIntoView({ block: 'end', behavior: 'smooth' }), 100);",
            );
            is_processing.set(false);
        });
    }};

    let off_val  = *offset_ms.read();
    let off_str  = format_offset(off_val);
    let badge_cls = if off_val == 0.0 {
        "bg-zinc-800/80 text-zinc-400 border border-zinc-700/50"
    } else if off_val > 0.0 {
        "bg-zinc-800 text-zinc-100 border border-zinc-600"
    } else {
        "bg-zinc-800 text-amber-300 border border-zinc-600"
    };
    let badge_lbl = if off_val == 0.0 {
        "In Sync".to_string()
    } else if off_val > 0.0 {
        format!("+{}s Delayed", off_str)
    } else {
        format!("{}s Advanced", off_str)
    };
    let guide_color = if off_val > 0.0 { "text-teal-300" } else if off_val < 0.0 { "text-amber-300" } else { "text-zinc-400" };
    let guide_prefix = if off_val > 0.0 {
        format!("Audio delayed by +{}s: ", off_str)
    } else if off_val < 0.0 {
        format!("Audio advanced by {}s: ", format_offset(off_val.abs()))
    } else {
        String::new()
    };
    let guide_body = if off_val > 0.0 {
        "Audio starts later. Use this when sound plays before the mouth moves.".to_string()
    } else if off_val < 0.0 {
        "Audio starts earlier. Use this when sound plays after the mouth moves.".to_string()
    } else {
        "Offset: 0.00s".to_string()
    };
    let in_str = input_str.read().clone();

    // Build the video player HTML (entire player block as dangerous_inner_html)
    let vsrc = video_path.replace('\\', "/");
    let off_s = off_val / 1000.0;
    let dur   = if video_duration > 0.0 { video_duration } else { 100.0 };
    let badge_disp = if off_val > 0.0 { format!("+{}", off_str) } else { off_str.clone() };

    let player_html = format!(r##"
<div id="hc-sync-ui" style="display:flex;flex-direction:column;gap:12px;">
  <!-- hidden audio source with offset applied -->
  <video id="hc-sync-audio" src="file:///{vsrc}" preload="auto"
    style="position:fixed;top:-9999px;left:-9999px;width:1px;height:1px;"></video>

  <!-- muted video player -->
  <div style="position:relative;aspect-ratio:16/9;background:#000;border-radius:8px;overflow:hidden;border:1px solid #3f3f46;">
    <video id="hc-sync-video" src="file:///{vsrc}" muted preload="auto"
      style="width:100%;height:100%;object-fit:contain;"
      onended="window._hcSp=false;var b=document.getElementById('hc-pb');if(b)b.innerHTML=playIcon();"
      ontimeupdate="(function(){{
        var v=document.getElementById('hc-sync-video'),a=document.getElementById('hc-sync-audio'),sc=document.getElementById('hc-scrub'),ct=document.getElementById('hc-ct');
        if(!v)return;
        if(sc)sc.value=v.currentTime;
        if(ct)ct.textContent=tcFmt(v.currentTime);
        if(a&&window._hcSp){{var tgt=Math.max(0,v.currentTime-({off_s}));if(Math.abs(a.currentTime-tgt)>0.25)a.currentTime=tgt;}}
        if(window._hcLoop&&window._hcSp&&v.currentTime>=window._hcLoopStart+5)v.currentTime=window._hcLoopStart;
      }})();">
    </video>

    <!-- center play overlay (shown when paused) -->
    <div id="hc-overlay" onclick="hcTogglePlay()"
      style="position:absolute;inset:0;display:flex;align-items:center;justify-content:center;cursor:pointer;background:rgba(0,0,0,0.05);">
      <div id="hc-overlay-circle" style="width:56px;height:56px;border-radius:50%;background:rgb(var(--accent-500-rgb));display:flex;align-items:center;justify-content:center;box-shadow:0 4px 16px rgba(0,0,0,0.4);">
        <svg width="24" height="24" viewBox="0 0 24 24" fill="black"><polygon points="5 3 19 12 5 21 5 3"/></svg>
      </div>
    </div>

    <!-- sync badge overlay -->
    <div style="position:absolute;top:10px;left:10px;padding:4px 10px;background:rgba(0,0,0,0.75);backdrop-filter:blur(4px);border-radius:4px;border:1px solid rgba(63,63,70,0.6);font-family:monospace;font-size:11px;color:#d4d4d8;display:flex;align-items:center;gap:6px;pointer-events:none;">
      <span id="hc-dot" style="width:8px;height:8px;border-radius:50%;background:#71717a;display:inline-block;"></span>
      <span>Offset: {badge_disp}s</span>
    </div>
  </div>

  <!-- timeline scrubber -->
  <div style="display:flex;flex-direction:column;gap:4px;">
    <div style="display:flex;justify-content:space-between;font-family:monospace;font-size:11px;color:#a1a1aa;">
      <span id="hc-ct" style="color:#e4e4e7;">00:00:00.000</span>
      <span id="hc-dur" style="color:#71717a;">00:00:00.000</span>
    </div>
    <input id="hc-scrub" type="range" min="0" max="{dur}" step="0.033" value="0"
      oninput="var v=document.getElementById('hc-sync-video'),a=document.getElementById('hc-sync-audio');if(v){{v.currentTime=parseFloat(this.value);if(a)a.currentTime=Math.max(0,v.currentTime-({off_s}));}}"
      style="width:100%;height:6px;background:#27272a;border-radius:3px;appearance:none;cursor:pointer;accent-color:rgb(var(--accent-500-rgb));">
  </div>

  <!-- transport controls row -->
  <div style="display:flex;flex-wrap:wrap;align-items:center;justify-content:space-between;gap:8px;padding-top:4px;border-top:1px solid rgba(39,39,42,0.8);">
    <div style="display:flex;align-items:center;gap:4px;">
      <!-- << -5s -->
      <button type="button" onclick="var v=document.getElementById('hc-sync-video');if(v)v.currentTime=Math.max(0,v.currentTime-5);"
        title="Jump back 5 seconds"
        style="padding:6px;color:#a1a1aa;background:none;border:none;cursor:pointer;display:flex;border-radius:4px;" onmouseover="this.style.background='#27272a';this.style.color='#fff';" onmouseout="this.style.background='';this.style.color='#a1a1aa';">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="11 17 6 12 11 7"/><polyline points="18 17 13 12 18 7"/></svg>
      </button>
      <!-- < -1s -->
      <button type="button" onclick="var v=document.getElementById('hc-sync-video');if(v)v.currentTime=Math.max(0,v.currentTime-1);"
        title="Jump back 1 second"
        style="padding:6px;color:#a1a1aa;background:none;border:none;cursor:pointer;display:flex;border-radius:4px;" onmouseover="this.style.background='#27272a';this.style.color='#fff';" onmouseout="this.style.background='';this.style.color='#a1a1aa';">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="15 18 9 12 15 6"/></svg>
      </button>

      <!-- Play/Pause -->
      <button id="hc-pb" type="button" onclick="hcTogglePlay()"
        style="padding:6px 12px;background:rgb(var(--accent-500-rgb));color:var(--accent-fg,#000);border:none;border-radius:4px;font-size:12px;font-weight:700;display:flex;align-items:center;gap:6px;cursor:pointer;transition:background 0.15s;" onmouseover="this.style.filter='brightness(.88)';" onmouseout="this.style.filter='';">
        <svg width="14" height="14" viewBox="0 0 24 24" fill="black"><polygon points="5 3 19 12 5 21 5 3"/></svg><span>Play</span>
      </button>

      <!-- > +1s -->
      <button type="button" onclick="var v=document.getElementById('hc-sync-video');if(v)v.currentTime=Math.min(v.duration||999,v.currentTime+1);"
        title="Jump forward 1 second"
        style="padding:6px;color:#a1a1aa;background:none;border:none;cursor:pointer;display:flex;border-radius:4px;" onmouseover="this.style.background='#27272a';this.style.color='#fff';" onmouseout="this.style.background='';this.style.color='#a1a1aa';">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="9 18 15 12 9 6"/></svg>
      </button>
      <!-- >> +5s -->
      <button type="button" onclick="var v=document.getElementById('hc-sync-video');if(v)v.currentTime=Math.min(v.duration||999,v.currentTime+5);"
        title="Jump forward 5 seconds"
        style="padding:6px;color:#a1a1aa;background:none;border:none;cursor:pointer;display:flex;border-radius:4px;" onmouseover="this.style.background='#27272a';this.style.color='#fff';" onmouseout="this.style.background='';this.style.color='#a1a1aa';">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="13 17 18 12 13 7"/><polyline points="6 17 11 12 6 7"/></svg>
      </button>

      <!-- Loop 5s -->
      <button id="hc-loop" type="button" onclick="window._hcLoop=!window._hcLoop;var v=document.getElementById('hc-sync-video');if(window._hcLoop&&v)window._hcLoopStart=v.currentTime;this.style.background=window._hcLoop?'rgba(20,184,166,0.2)':'';this.style.color=window._hcLoop?'rgb(94,234,212)':'#a1a1aa';this.style.border=window._hcLoop?'1px solid rgba(20,184,166,0.4)':'1px solid transparent';"
        style="padding:4px 8px;border-radius:4px;font-size:11px;font-weight:500;color:#a1a1aa;background:none;border:1px solid transparent;cursor:pointer;display:flex;align-items:center;gap:4px;transition:all 0.15s;">
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polyline points="17 1 21 5 17 9"/><path d="M3 11V9a4 4 0 0 1 4-4h14"/><polyline points="7 23 3 19 7 15"/><path d="M21 13v2a4 4 0 0 1-4 4H3"/></svg>
        <span>Loop 5s</span>
      </button>
    </div>

    <!-- Volume & Speed -->
    <div style="display:flex;align-items:center;gap:12px;">
      <!-- Speed -->
      <div style="display:flex;align-items:center;gap:4px;background:#18181b;border:1px solid #27272a;border-radius:4px;padding:2px 6px;">
        <span style="font-size:10px;color:#71717a;font-family:monospace;text-transform:uppercase;">Speed</span>
        <button type="button" id="hc-spd-05" onclick="hcSetSpeed(0.5);"
          style="padding:2px 6px;border-radius:3px;font-size:10px;font-family:monospace;color:#a1a1aa;background:none;border:none;cursor:pointer;">0.5x</button>
        <button type="button" id="hc-spd-075" onclick="hcSetSpeed(0.75);"
          style="padding:2px 6px;border-radius:3px;font-size:10px;font-family:monospace;color:#a1a1aa;background:none;border:none;cursor:pointer;">0.75x</button>
        <button type="button" id="hc-spd-1" onclick="hcSetSpeed(1.0);"
          style="padding:2px 6px;border-radius:3px;font-size:10px;font-family:monospace;color:rgb(153,246,228);font-weight:bold;background:rgba(20,184,166,0.3);border:none;cursor:pointer;">1x</button>
      </div>
      <!-- Volume -->
      <div style="display:flex;align-items:center;gap:6px;">
        <button type="button" id="hc-mute" onclick="var a=document.getElementById('hc-sync-audio');if(a){{a.muted=!a.muted;this.innerHTML=a.muted?muteIcon():volIcon();}}"
          style="color:#a1a1aa;background:none;border:none;cursor:pointer;">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M19.07 4.93a10 10 0 0 1 0 14.14M15.54 8.46a5 5 0 0 1 0 7.07"/></svg>
        </button>
        <input type="range" min="0" max="1" step="0.05" value="1"
          oninput="var a=document.getElementById('hc-sync-audio');if(a){{a.volume=parseFloat(this.value);a.muted=parseFloat(this.value)===0;var b=document.getElementById('hc-mute');if(b)b.innerHTML=a.muted?muteIcon():volIcon();}}"
          style="width:64px;height:4px;background:#27272a;border-radius:2px;appearance:none;cursor:pointer;accent-color:rgb(var(--accent-500-rgb));">
      </div>
    </div>
  </div>
</div>

<script>
(function(){{
  window._hcSp=false;
  window._hcLoop=false;
  window._hcLoopStart=0;

  function playIcon(){{return '<svg width="14" height="14" viewBox="0 0 24 24" fill="black"><polygon points="5 3 19 12 5 21 5 3"/></svg><span>Play</span>';}}
  function pauseIcon(){{return '<svg width="14" height="14" viewBox="0 0 24 24" fill="black"><rect x="6" y="4" width="4" height="16"/><rect x="14" y="4" width="4" height="16"/></svg><span>Pause</span>';}}
  window.playIcon=playIcon; window.pauseIcon=pauseIcon;

  function muteIcon(){{return '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="rgb(248,113,113)" stroke-width="2"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><line x1="23" y1="9" x2="17" y2="15"/><line x1="17" y1="9" x2="23" y2="15"/></svg>';}}
  function volIcon(){{return '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M19.07 4.93a10 10 0 0 1 0 14.14M15.54 8.46a5 5 0 0 1 0 7.07"/></svg>';}}
  window.muteIcon=muteIcon; window.volIcon=volIcon;

  window.hcTogglePlay=function(){{
    var v=document.getElementById('hc-sync-video'),a=document.getElementById('hc-sync-audio'),pb=document.getElementById('hc-pb'),ov=document.getElementById('hc-overlay-circle'),dot=document.getElementById('hc-dot');
    if(!v||!a)return;
    if(window._hcSp){{
      v.pause();a.pause();window._hcSp=false;
      if(pb)pb.innerHTML=playIcon();
      if(ov)ov.style.display='flex';
      if(dot)dot.style.background='#71717a';
    }}else{{
      if(window._hcLoop)window._hcLoopStart=v.currentTime;
      var off={off_s};
      a.currentTime=Math.max(0,v.currentTime-off);
      Promise.all([v.play(),a.play()]).then(function(){{
        window._hcSp=true;
        if(pb)pb.innerHTML=pauseIcon();
        if(ov)ov.style.display='none';
        if(dot){{dot.style.background='#34d399';}}
      }}).catch(function(){{}});
    }}
  }};

  window.hcSetSpeed=function(r){{
    var v=document.getElementById('hc-sync-video'),a=document.getElementById('hc-sync-audio');
    if(v)v.playbackRate=r;if(a)a.playbackRate=r;
    ['hc-spd-05','hc-spd-075','hc-spd-1'].forEach(function(id){{
      var el=document.getElementById(id);
      if(el){{el.style.color='#a1a1aa';el.style.fontWeight='';el.style.background='none';}}
    }});
    var activeId=r===0.5?'hc-spd-05':r===0.75?'hc-spd-075':'hc-spd-1';
    var active=document.getElementById(activeId);
    if(active){{active.style.color='rgb(153,246,228)';active.style.fontWeight='bold';active.style.background='rgba(20,184,166,0.3)';}}
  }};

  function tcFmt(s){{
    var h=Math.floor(s/3600),m=Math.floor((s%3600)/60),sec=Math.floor(s%60),ms=Math.round((s%1)*1000);
    return (h<10?'0':'')+h+':'+(m<10?'0':'')+m+':'+(sec<10?'0':'')+sec+'.'+(ms<100?(ms<10?'00':'0'):'')+ms;
  }}
  window.tcFmt=tcFmt;
  // Set duration display when video metadata loads
  (function(){{
    var _v=document.getElementById('hc-sync-video');
    if(_v){{_v.addEventListener('loadedmetadata',function(){{var d=document.getElementById('hc-dur');if(d)d.textContent=tcFmt(this.duration||0);}});}}
  }})();
}})();
</script>
"##,
        vsrc = vsrc,
        off_s = off_s,
        dur = dur,
        badge_disp = badge_disp,
    );

    rsx! {
        div { class: "fixed inset-0 z-50 flex items-center justify-center bg-black/85 p-4",
            onclick: move |e| e.stop_propagation(),
            div { class: "bg-[#18191d] border border-zinc-800 rounded-xl max-w-5xl w-full shadow-2xl overflow-hidden flex flex-col max-h-[92vh]",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-6 py-4 border-b border-zinc-800 flex items-center justify-between shrink-0",
                    div {
                        h2 { class: "text-base font-semibold text-zinc-100", "Audio / Video Sync Fixer" }
                        p { class: "text-xs text-zinc-400 mt-0.5", "Adjust the time offset between video and audio streams." }
                    }
                    button { r#type: "button", onclick: move |_| on_close.call(()),
                        class: "p-2 text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-lg transition-colors cursor-pointer",
                        svg { class: "w-5 h-5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "overflow-y-auto flex-1 min-h-0",
                    div { class: "p-6 space-y-4",

                        div { class: "flex items-center gap-3",
                            div { class: "flex items-center gap-2 text-base font-semibold text-zinc-100 shrink-0",
                                svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    circle { cx: "12", cy: "12", r: "10" }
                                    polyline { points: "12 6 12 12 16 14" }
                                }
                                span { "Audio Sync Offset" }
                            }
                            div { class: "flex-1" }
                            span { class: "text-sm w-[170px] text-center px-3 py-1.5 rounded-lg font-semibold shrink-0 {badge_cls}",
                                "{badge_lbl}"
                            }
                            div { class: "flex-1" }
                            div { class: "flex items-center gap-2 shrink-0",
                                div { class: "flex items-center bg-[#101115] border border-zinc-700/80 rounded-lg overflow-hidden focus-within:border-teal-400 transition-colors",
                                    input { r#type: "text",
                                        value: "{in_str}",
                                        oninput: move |e| {
                                            let raw = e.value();
                                            input_str.set(raw.clone());
                                            let trimmed = raw.trim().to_string();
                                            if trimmed.is_empty() || trimmed == "-" || trimmed == "+" { return; }
                                            if let Ok(v) = trimmed.parse::<f64>() {
                                                offset_ms.set(v * 1000.0);
                                            }
                                        },
                                        onblur: move |_| {
                                            input_str.set(format_offset(off_val));
                                        },
                                        class: "w-24 px-3 py-2 text-base text-right font-semibold text-zinc-100 bg-transparent focus:outline-none",
                                    }
                                    span { class: "text-xs text-zinc-400 pr-2", "s" }
                                    div { class: "flex flex-col border-l border-zinc-700/80",
                                        button { r#type: "button",
                                            onclick: move |_| {
                                                let new_ms = ((off_val + 100.0) / 100.0).round() * 100.0;
                                                offset_ms.set(new_ms);
                                                input_str.set(format_offset(new_ms));
                                            },
                                            class: "px-1.5 py-0.5 text-zinc-400 hover:text-teal-300 hover:bg-zinc-800 transition cursor-pointer",
                                            svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                polyline { points: "18 15 12 9 6 15" }
                                            }
                                        }
                                        button { r#type: "button",
                                            onclick: move |_| {
                                                let new_ms = ((off_val - 100.0) / 100.0).round() * 100.0;
                                                offset_ms.set(new_ms);
                                                input_str.set(format_offset(new_ms));
                                            },
                                            class: "px-1.5 py-0.5 text-zinc-400 hover:text-amber-300 hover:bg-zinc-800 transition border-t border-zinc-700/80 cursor-pointer",
                                            svg { class: "w-3.5 h-3.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                polyline { points: "6 9 12 15 18 9" }
                                            }
                                        }
                                    }
                                }
                                if off_val != 0.0 {
                                    button { r#type: "button",
                                        onclick: move |_| { offset_ms.set(0.0); input_str.set("0".to_string()); },
                                        class: "p-2 text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-lg transition cursor-pointer",
                                        title: "Reset offset to 0",
                                        svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                            polyline { points: "1 4 1 10 7 10" }
                                            path { d: "M3.51 15a9 9 0 1 0 .49-3.51" }
                                        }
                                    }
                                }
                            }
                        }

                        div { dangerous_inner_html: "{player_html}" }

                        div { class: "text-xs text-zinc-300 bg-[#101115] p-3.5 rounded-lg border border-zinc-800 leading-relaxed",
                            if off_val != 0.0 {
                                span { class: "{guide_color}",
                                    strong { class: "font-semibold", "{guide_prefix}" }
                                    "{guide_body}"
                                }
                            } else {
                                span { class: "{guide_color}", "{guide_body}" }
                            }
                        }

                        if let Some(err) = sync_error.read().as_ref() {
                            div { id: "hc-sync-result", class: "p-4 bg-[#101115] border border-zinc-800 rounded-xl space-y-3 select-text",
                                p { class: "text-sm font-semibold text-rose-300", "{err.title}" }
                                if !err.advice.is_empty() {
                                    div { class: "space-y-1",
                                        p { class: "text-xs font-semibold text-zinc-400", "What to do" }
                                        p { class: "text-xs leading-relaxed text-zinc-200", "{err.advice}" }
                                    }
                                }
                                if !err.output.is_empty() {
                                    div { class: "max-h-48 overflow-y-auto border border-zinc-800 rounded-md p-3 font-mono text-[11px] leading-relaxed text-zinc-300 whitespace-pre-wrap break-words", "{err.output}" }
                                }
                            }
                        }

                        if let Some(msg) = success_msg.read().clone() {
                            div { id: "hc-sync-result", class: "p-4 bg-[#101115] border border-zinc-800 rounded-xl space-y-2",
                                div { class: "flex items-center gap-2 text-emerald-400 font-bold text-sm",
                                    svg { class: "w-4 h-4", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.5",
                                        path { d: "M22 11.08V12a10 10 0 1 1-5.93-9.14" }
                                        polyline { points: "22 4 12 14.01 9 11.01" }
                                    }
                                    "Sync Applied Successfully!"
                                }
                                p { class: "text-xs text-zinc-300 break-all bg-zinc-900/80 p-2.5 rounded-lg border border-zinc-800", "{msg}" }
                                button {
                                    r#type: "button",
                                    onclick: move |_| crate::state::show_item_in_folder(&saved_path.read()),
                                    class: "px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-lg font-medium text-xs border border-zinc-700 cursor-pointer",
                                    "Open Folder"
                                }
                            }
                        }
                    }
                }

                div { class: "px-6 py-4 border-t border-zinc-800 bg-[#141519] flex justify-between items-center gap-3 shrink-0",
                    div { class: "flex items-center gap-2 text-sm text-zinc-400",
                        svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            line { x1: "4", y1: "21", x2: "4", y2: "14" }
                            line { x1: "4", y1: "10", x2: "4", y2: "3" }
                            line { x1: "12", y1: "21", x2: "12", y2: "12" }
                            line { x1: "12", y1: "8", x2: "12", y2: "3" }
                            line { x1: "20", y1: "21", x2: "20", y2: "16" }
                            line { x1: "20", y1: "12", x2: "20", y2: "3" }
                            line { x1: "1", y1: "14", x2: "7", y2: "14" }
                            line { x1: "9", y1: "8", x2: "15", y2: "8" }
                            line { x1: "17", y1: "16", x2: "23", y2: "16" }
                        }
                        span { "Changes preview in real-time \u{00b7} Apply when sync sounds correct" }
                    }
                    div { class: "flex gap-2.5",
                        button { r#type: "button", onclick: move |_| on_close.call(()),
                            class: "px-4 py-2 text-sm font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                            "Cancel"
                        }
                        button { r#type: "button",
                            disabled: *is_processing.read() || off_val == 0.0,
                            onclick: apply_sync,
                            class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] disabled:bg-zinc-800 disabled:text-zinc-600 disabled:opacity-40 disabled:cursor-not-allowed rounded-md text-sm font-bold text-black flex gap-1.5 items-center transition-colors cursor-pointer shadow-xs",
                            if *is_processing.read() { "Applying..." } else { "Apply" }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Props, Clone, PartialEq)]
pub struct AudioChannelRepairModalProps {
    pub video_path: String,
    pub metadata: Option<VideoMetadata>,
    #[props(default)]
    pub initial_analysis: Option<crate::state::AudioChannelAnalysis>,
    #[props(default)]
    pub current_repair_mode: Option<String>,
    #[props(default)]
    pub on_apply: Option<EventHandler<Option<String>>>,
    pub on_close: EventHandler<()>,
}

#[component]
pub fn AudioChannelRepairModal(props: AudioChannelRepairModalProps) -> Element {
    let video_path = props.video_path.clone();
    let on_close = props.on_close;
    let on_apply = props.on_apply;

    let init_mode = props
        .current_repair_mode
        .clone()
        .or_else(|| {
            props
                .initial_analysis
                .as_ref()
                .and_then(|a| a.recommended_fix.clone())
        })
        .unwrap_or_else(|| "blend_both".to_string());

    // mode: blend_both | left_to_both | right_to_both | none
    let mut repair_mode = use_signal(|| init_mode);
    let mut is_processing = use_signal(|| false);
    let mut is_analyzing = use_signal(|| false);
    let mut status_msg = use_signal(|| None::<String>);
    let mut repair_error = use_signal(|| None::<String>);

    let init_l_db = props.initial_analysis.as_ref().and_then(|a| a.left_peak_db);
    let init_r_db = props.initial_analysis.as_ref().and_then(|a| a.right_peak_db);
    let init_sc = props
        .initial_analysis
        .as_ref()
        .and_then(|a| a.silent_channel.clone())
        .unwrap_or_else(|| "none".to_string());

    let mut left_peak_db = use_signal(|| init_l_db);
    let mut right_peak_db = use_signal(|| init_r_db);
    let mut silent_channel = use_signal(|| init_sc);

    // Run channel scan on mount if no initial analysis provided
    let has_initial = props.initial_analysis.is_some();
    let vp_for_scan = video_path.clone();
    let duration_for_scan = props.metadata.as_ref().map(|m| m.duration);
    use_effect(move || {
        if has_initial {
            return;
        }
        let vp = vp_for_scan.clone();
        if vp.is_empty() {
            return;
        }
        is_analyzing.set(true);
        let dur_opt = duration_for_scan;
        spawn(async move {
            let res = tokio::task::spawn_blocking(move || {
                crate::media::probe::detect_audio_channels(&vp, dur_opt)
            })
            .await
            .ok()
            .flatten();

            if let Some(analysis) = res {
                left_peak_db.set(analysis.left_peak_db);
                right_peak_db.set(analysis.right_peak_db);
                let sc = analysis.silent_channel.unwrap_or_else(|| "none".to_string());
                if sc == "left" {
                    repair_mode.set("right_to_both".to_string());
                } else if sc == "right" {
                    repair_mode.set("left_to_both".to_string());
                } else if let Some(rec) = analysis.recommended_fix {
                    if rec != "none" {
                        repair_mode.set(rec);
                    }
                }
                silent_channel.set(sc);
            }
            is_analyzing.set(false);
        });
    });

    let handle_apply_settings = {
        move |_| {
            let m = repair_mode.read().clone();
            if let Some(apply_cb) = on_apply {
                apply_cb.call(if m == "none" { None } else { Some(m) });
            }
            on_close.call(());
        }
    };

    let start_repair = move |_| {
        let path = video_path.clone();
        let m = repair_mode.read().clone();
        is_processing.set(true);
        repair_error.set(None);
        status_msg.set(None);

        spawn(async move {
            let p = Path::new(&path);
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("video");
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("mp4");
            let out = crate::media::cutter::free_output_path_beside(p, &format!("{}_repaired", stem), ext);
            let out_str = out.to_string_lossy().to_string();

            let filter = match m.as_str() {
                "left_to_both"  => "pan=stereo|c0=c0|c1=c0",
                "right_to_both" => "pan=stereo|c0=c1|c1=c1",
                "none"          => "",
                _               => "pan=stereo|c0=0.5*c0+0.5*c1|c1=0.5*c0+0.5*c1",
            };

            let ffmpeg = crate::media::cutter::get_ffmpeg_path();
            let mut args = vec![
                "-y".to_string(), "-hide_banner".to_string(),
                "-i".to_string(), path.clone(),
                "-c:v".to_string(), "copy".to_string(),
            ];
            if filter.is_empty() {
                args.extend(["-c:a".to_string(), "copy".to_string()]);
            } else {
                args.extend(["-af".to_string(), filter.to_string(), "-c:a".to_string(), "aac".to_string(), "-b:a".to_string(), "256k".to_string()]);
            }
            args.push(out_str.clone());

            let tracked_id = crate::media::command_log::start_command(
                "Repair Stereo Channel",
                &ffmpeg.to_string_lossy(),
                &args,
                Some(out_str.clone()),
            );

            let mut cmd = Command::new(&ffmpeg);
            #[cfg(windows)] { cmd.creation_flags(0x08000000); }
            cmd.args(&args);

            if let Ok(mut c) = cmd.spawn() {
                if let Ok(st) = c.wait().await {
                    if st.success() {
                        crate::media::command_log::complete_command(&tracked_id, Some(format!("Saved to {}", out_str)));
                        status_msg.set(Some(format!("Repaired file saved to {}", out_str)));
                    } else {
                        crate::media::command_log::fail_command(&tracked_id, "Audio repair process failed", None);
                        repair_error.set(Some("Repair process failed. Check the input file.".to_string()));
                    }
                } else {
                    crate::media::command_log::fail_command(&tracked_id, "Failed waiting on repair process", None);
                    repair_error.set(Some("Failed waiting for FFmpeg process.".to_string()));
                }
            } else {
                crate::media::command_log::fail_command(&tracked_id, "Failed to spawn FFmpeg process", None);
                repair_error.set(Some("Could not start FFmpeg.".to_string()));
            }
            is_processing.set(false);
        });
    };

    let analyzing = *is_analyzing.read();
    let sc = silent_channel.read().clone();
    let l_db = *left_peak_db.read();
    let r_db = *right_peak_db.read();

    let db_to_pct = |db: Option<f64>| -> u32 {
        match db {
            None => 0,
            Some(d) if d <= -60.0 => 0,
            Some(d) if d >= 0.0 => 100,
            Some(d) => ((d + 60.0) / 60.0 * 100.0).round() as u32,
        }
    };
    let format_db = |db: Option<f64>| -> String {
        db.map(|d| format!("{:.1} dB", d)).unwrap_or_else(|| "-".to_string())
    };

    let l_silent = sc == "left";
    let r_silent = sc == "right";
    let l_pct = if analyzing { 30 } else { db_to_pct(l_db) };
    let r_pct = if analyzing { 30 } else { db_to_pct(r_db) };
    let l_db_str = if analyzing { "Scanning".to_string() } else { format_db(l_db) };
    let r_db_str = if analyzing { "Scanning".to_string() } else { format_db(r_db) };
    let l_bar_cls = if l_silent { "h-full bg-zinc-700 transition-all" } else { "h-full bg-teal-500 transition-all" };
    let r_bar_cls = if r_silent { "h-full bg-zinc-700 transition-all" } else { "h-full bg-teal-500 transition-all" };
    let l_db_cls  = if l_silent { "text-xs font-medium text-zinc-600" } else { "text-xs font-medium text-zinc-100" };
    let r_db_cls  = if r_silent { "text-xs font-medium text-zinc-600" } else { "text-xs font-medium text-zinc-100" };
    let l_status  = if analyzing { "Analyzing signal\u{2026}" } else if l_silent { "No usable signal detected" } else { "Signal detected" };
    let r_status  = if analyzing { "Analyzing signal\u{2026}" } else if r_silent { "No usable signal detected" } else { "Signal detected" };
    let l_stat_cls = if l_silent { "text-xs mt-2 text-zinc-600" } else { "text-xs mt-2 text-teal-400" };
    let r_stat_cls = if r_silent { "text-xs mt-2 text-zinc-600" } else { "text-xs mt-2 text-teal-400" };
    let has_problem = sc == "left" || sc == "right";
    let info_title = if analyzing { "Reading the audio signal" }
        else if has_problem { if sc == "left" { "Left channel needs attention" } else { "Right channel needs attention" } }
        else { "Both channels contain audio" };
    let info_desc = if analyzing { "Channel levels will appear when the scan is complete." }
        else if has_problem { "Choose the repair method that best fits the source recording." }
        else { "Blend both channels if you want a balanced stereo result." };
    let l_pct_style = format!("width:{}%", l_pct);
    let r_pct_style = format!("width:{}%", r_pct);

    rsx! {
        div { class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4",
            onclick: move |e| e.stop_propagation(),
            div { class: "bg-[#18191d] border border-zinc-800 rounded-xl max-w-3xl w-full shadow-2xl overflow-hidden flex flex-col max-h-[90vh]",
                onclick: move |e| e.stop_propagation(),

                div { class: "px-6 py-4 border-b border-zinc-800 flex items-center justify-between shrink-0",
                    div {
                        h2 { class: "text-base font-semibold text-zinc-100", "Repair Stereo Channels" }
                        p { class: "text-xs text-zinc-400 mt-0.5", "Restore audio to both channels. Changes apply immediately to the player." }
                    }
                    button { r#type: "button", onclick: move |_| on_close.call(()),
                        class: "p-2 text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-lg transition-colors cursor-pointer",
                        svg { class: "w-5 h-5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "grid grid-cols-1 md:grid-cols-[1fr_1fr] overflow-y-auto flex-1 min-h-0",

                    section { class: "p-6 bg-[#15161a] border-b md:border-b-0 md:border-r border-zinc-800 space-y-5",
                        div {
                            h3 { class: "flex items-center gap-2 text-base font-semibold text-zinc-100",
                                svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    polyline { points: "22 12 18 12 15 21 9 3 6 12 2 12" }
                                }
                                "Channel health"
                            }
                            p { class: "text-sm text-zinc-400 mt-1", "HybridCut checks each stereo channel before repairing it." }
                        }

                        div { class: "grid grid-cols-2 gap-3",
                            div { class: "p-3.5 rounded-lg border border-zinc-800 bg-[#101115]",
                                div { class: "flex justify-between items-center",
                                    div {
                                        p { class: "text-sm font-semibold text-zinc-100", "Left" }
                                        p { class: "text-xs text-zinc-400 mt-0.5", "Channel L" }
                                    }
                                    span { class: "{l_db_cls}", "{l_db_str}" }
                                }
                                div { class: "h-1.5 bg-zinc-800 rounded-full overflow-hidden mt-4",
                                    div { class: "{l_bar_cls}", style: "{l_pct_style}" }
                                }
                                p { class: "{l_stat_cls}", "{l_status}" }
                            }
                            div { class: "p-3.5 rounded-lg border border-zinc-800 bg-[#101115]",
                                div { class: "flex justify-between items-center",
                                    div {
                                        p { class: "text-sm font-semibold text-zinc-100", "Right" }
                                        p { class: "text-xs text-zinc-400 mt-0.5", "Channel R" }
                                    }
                                    span { class: "{r_db_cls}", "{r_db_str}" }
                                }
                                div { class: "h-1.5 bg-zinc-800 rounded-full overflow-hidden mt-4",
                                    div { class: "{r_bar_cls}", style: "{r_pct_style}" }
                                }
                                p { class: "{r_stat_cls}", "{r_status}" }
                            }
                        }

                        div { class: "p-3.5 bg-teal-500/[0.05] border border-teal-500/15 rounded-lg",
                            div { class: "flex gap-2.5",
                                svg { class: "w-4 h-4 text-teal-400 shrink-0 mt-0.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    polygon { points: "11 5 6 9 2 9 2 15 6 15 11 19 11 5" }
                                    path { d: "M19.07 4.93a10 10 0 0 1 0 14.14M15.54 8.46a5 5 0 0 1 0 7.07" }
                                }
                                div {
                                    p { class: "text-sm font-semibold text-teal-100", "{info_title}" }
                                    p { class: "text-xs leading-relaxed text-zinc-400 mt-1", "{info_desc}" }
                                }
                            }
                        }

                        if let Some(err) = repair_error.read().as_ref() {
                            div { class: "p-3 bg-[#101115] border border-zinc-800 rounded-lg text-xs text-rose-300", "{err}" }
                        }
                        if let Some(msg) = status_msg.read().as_ref() {
                            div { class: "p-3 bg-[#101115] border border-zinc-800 rounded-lg text-xs text-zinc-200 break-all", "{msg}" }
                        }
                    }

                    section { class: "p-6 flex flex-col justify-between space-y-4",
                        div {
                            h3 { class: "flex items-center gap-2 text-base font-semibold text-zinc-100",
                                svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    polyline { points: "17 8 21 12 17 16" }
                                    polyline { points: "7 16 3 12 7 8" }
                                    line { x1: "3", y1: "12", x2: "21", y2: "12" }
                                }
                                "Repair method"
                            }
                            p { class: "text-sm text-zinc-400 mt-1", "Choose how the repaired stereo signal should be routed." }
                        }
                        div { class: "space-y-2",
                            for (mode_id, title, desc) in [
                                ("blend_both",    "Blend both channels",   "Safest option. Mix left and right equally into both ears."),
                                ("left_to_both",  "Copy left to both",     "Use the left channel as the source for stereo output."),
                                ("right_to_both", "Copy right to both",    "Use the right channel as the source for stereo output."),
                                ("none",          "Original stereo (Off)", "Keep original channels untouched."),
                            ] {
                                button { r#type: "button",
                                    onclick: move |_| repair_mode.set(mode_id.to_string()),
                                    class: if *repair_mode.read() == mode_id {
                                        "w-full p-3.5 rounded-lg border text-left transition-colors cursor-pointer bg-zinc-800 border-zinc-600"
                                    } else {
                                        "w-full p-3.5 rounded-lg border text-left transition-colors cursor-pointer bg-[#101115] border-zinc-800 hover:border-zinc-700"
                                    },
                                    div { class: "flex justify-between gap-3",
                                        p { class: "text-sm font-semibold text-zinc-100", "{title}" }
                                        if *repair_mode.read() == mode_id {
                                        }
                                    }
                                    p { class: "text-xs text-zinc-400 leading-relaxed mt-1", "{desc}" }
                                }
                            }
                        }
                        div { class: "text-xs text-zinc-400 pt-2",
                            "Audio is remapped in the player and on export \u{00b7} video stream is not re-encoded"
                        }
                    }
                }

                div { class: "px-6 py-4 border-t border-zinc-800 bg-[#141519] flex justify-between items-center gap-3 shrink-0",
                    button { r#type: "button",
                        onclick: move |_| repair_mode.set("none".to_string()),
                        class: "px-3.5 py-2 text-sm text-zinc-400 hover:text-zinc-200 rounded-md transition-colors flex items-center gap-1.5 cursor-pointer",
                        span { "Reset" }
                    }
                    div { class: "flex gap-2 items-center",
                        button { r#type: "button", onclick: move |_| on_close.call(()),
                            class: "px-4 py-2 text-sm font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition-colors cursor-pointer",
                            "Cancel"
                        }
                        if on_apply.is_some() {
                            button { r#type: "button",
                                disabled: analyzing,
                                onclick: handle_apply_settings,
                                class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md text-sm font-bold flex gap-1.5 items-center transition-colors cursor-pointer shadow-xs active:scale-95",
                                span { "Apply" }
                            }
                        } else {
                            button { r#type: "button",
                                disabled: *is_processing.read() || analyzing,
                                onclick: start_repair,
                                class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md text-sm font-bold flex gap-1.5 items-center transition-colors cursor-pointer shadow-xs active:scale-95",
                                span { if *is_processing.read() { "Repairing..." } else { "Apply" } }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Encoder for the added audio when the target container can't hold it as it is
/// (e.g. WAV or Vorbis into MP4, MP3 into WebM). None = copy.
fn mux_audio_encoder(out_file: &str, aud: &str) -> Option<(&'static str, &'static str)> {
    let ext_of = |p: &str| {
        std::path::Path::new(p)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    let out_ext = ext_of(out_file);
    let aud_ext = ext_of(aud);
    match out_ext.as_str() {
        "mp4" | "m4v" | "mov" => {
            if matches!(aud_ext.as_str(), "m4a" | "aac" | "mp3" | "ac3" | "eac3") { None } else { Some(("aac", "256k")) }
        }
        "webm" => {
            if matches!(aud_ext.as_str(), "opus" | "ogg" | "webm") { None } else { Some(("libopus", "192k")) }
        }
        "avi" => {
            if matches!(aud_ext.as_str(), "mp3" | "ac3" | "wav") { None } else { Some(("libmp3lame", "256k")) }
        }
        "ts" | "m2ts" => {
            if matches!(aud_ext.as_str(), "m4a" | "aac" | "mp3" | "ac3" | "eac3") { None } else { Some(("aac", "256k")) }
        }
        _ => None, // MKV holds everything
    }
}

/// `existing_audio`: number of audio tracks already in the video (the added track comes after them).
pub fn build_audio_mux_args(
    vp: &str,
    aud: &str,
    m: &str,
    off: i32,
    effective_duration: f64,
    out_file: &str,
    existing_audio: usize,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-stats_period".to_string(),
        "0.05".to_string(),
    ];

    // 1. Video input
    args.extend(["-i".to_string(), vp.to_string()]);

    // 2. Audio input (with offset applied to external audio input)
    if off != 0 {
        args.push("-itsoffset".to_string());
        args.push(format!("{:.3}", off as f64 / 1000.0));
    }

    args.extend(["-i".to_string(), aud.to_string()]);

    let encoder = mux_audio_encoder(out_file, aud);
    match m {
        "add_track" => {
            args.extend([
                "-map".to_string(), "0:V".to_string(),
                "-map".to_string(), "0:a?".to_string(),
                "-map".to_string(), "1:a".to_string(),
                "-map".to_string(), "0:s?".to_string(),
                "-c:v".to_string(), "copy".to_string(),
                "-c:a".to_string(), "copy".to_string(),
                "-c:s".to_string(), "copy".to_string(),
            ]);
            if let Some((enc, br)) = encoder {
                args.extend([
                    format!("-c:a:{}", existing_audio), enc.to_string(),
                    format!("-b:a:{}", existing_audio), br.to_string(),
                ]);
            }
        }
        _ => {
            // Default: "replace"
            args.extend([
                "-map".to_string(), "0:V".to_string(),
                "-map".to_string(), "1:a".to_string(),
                "-map".to_string(), "0:s?".to_string(),
                "-c:v".to_string(), "copy".to_string(),
                "-c:s".to_string(), "copy".to_string(),
            ]);
            match encoder {
                Some((enc, br)) => args.extend([
                    "-c:a".to_string(), enc.to_string(),
                    "-b:a".to_string(), br.to_string(),
                ]),
                None => args.extend(["-c:a".to_string(), "copy".to_string()]),
            }
        }
    }

    // Audio always finishes when video finishes (clean cut without freezing last frame)
    if effective_duration > 0.0 {
        args.push("-t".to_string());
        args.push(format!("{:.6}", effective_duration));
    } else {
        args.push("-shortest".to_string());
    }

    args.push(out_file.to_string());
    args
}

#[component]
pub fn AudioMuxModal(
    video_path: String,
    metadata: Option<VideoMetadata>,
    on_close: EventHandler<()>,
) -> Element {
    let video_duration = metadata.as_ref().map(|m| m.duration).unwrap_or(0.0);
    let default_dir = std::path::Path::new(&video_path)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let default_stem = std::path::Path::new(&video_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video")
        .to_string();
    let video_ext = std::path::Path::new(&video_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e))
        .unwrap_or_else(|| ".mp4".to_string());

    let mut detected_video_dur = use_signal(|| {
        if video_duration > 0.0 { video_duration } else { 0.0 }
    });
    let mut audio_path   = use_signal(|| None::<String>);
    let mut audio_duration = use_signal(|| None::<f64>);
    // mode: "replace" | "add_track"
    let mut mode         = use_signal(|| "replace".to_string());
    let mut offset_ms    = use_signal(|| 0i32);
    let mut output_dir   = use_signal(|| default_dir.clone());
    let mut custom_name  = use_signal(|| format!("{}_newaudio", default_stem));
    let mut is_processing = use_signal(|| false);
    let mut progress     = use_signal(|| 0.0f64);
    let mut error_msg    = use_signal(|| None::<String>);
    let mut result_path  = use_signal(|| None::<String>);
    let mut result_size  = use_signal(|| 0u64);

    use_effect({
        let vp = video_path.clone();
        move || {
            if *detected_video_dur.peek() <= 0.0 {
                let p = vp.clone();
                spawn(async move {
                    let dur = tokio::task::spawn_blocking(move || {
                        crate::media::probe::probe_video(&p).map(|res| res.duration).unwrap_or(0.0)
                    }).await.unwrap_or(0.0);
                    if dur > 0.0 {
                        detected_video_dur.set(dur);
                    }
                });
            }
        }
    });

    let pick_audio = move |_| {
        spawn(async move {
            if let Some(f) = rfd::AsyncFileDialog::new()
                .add_filter("Audio", &["mp3","wav","m4a","flac","aac","ogg","opus","wma"])
                .pick_file()
                .await
            {
                let path_str = f.path().to_string_lossy().to_string();
                audio_path.set(Some(path_str.clone()));
                error_msg.set(None);
                let dur = tokio::task::spawn_blocking({
                    let p = path_str.clone();
                    move || crate::media::probe::probe_video(&p).map(|res| res.duration).ok()
                }).await.ok().flatten();
                audio_duration.set(dur);
            }
        });
    };

    let choose_output_dir = move |_| {
        spawn(async move {
            if let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await {
                output_dir.set(folder.path().to_string_lossy().to_string());
            }
        });
    };

    let v_path  = video_path.clone();
    let v_ext   = video_ext.clone();

    let existing_audio = metadata
        .as_ref()
        .map(|m| m.streams.iter().filter(|s| s.codec_type == "audio").count())
        .unwrap_or(1);
    let start_mux = move |_| {
        let vp = v_path.clone();
        let ap = audio_path.read().clone();
        let m  = mode.read().clone();
        let off = *offset_ms.read();
        let out_d = output_dir.read().clone();
        let out_n = custom_name.read().clone();
        let ext   = v_ext.clone();
        let vid_dur = *detected_video_dur.read();

        let Some(aud) = ap else { return; };

        is_processing.set(true);
        error_msg.set(None);
        result_path.set(None);
        progress.set(0.0);
        crate::media::taskbar::start_standalone("Audio Muxer");

        spawn(async move {
            let out_file = crate::media::cutter::free_output_path(
                out_d.trim_end_matches(['/', '\\']),
                &out_n,
                ext.trim_start_matches('.'),
            )
            .to_string_lossy()
            .to_string();

            let effective_duration = if vid_dur > 0.0 {
                vid_dur
            } else {
                crate::media::probe::probe_video(&vp).map(|p| p.duration).unwrap_or(0.0)
            };

            let ffmpeg = crate::media::cutter::get_ffmpeg_path();
            let mut cmd = tokio::process::Command::new(&ffmpeg);
            #[cfg(windows)]
            { cmd.creation_flags(0x08000000); }

            let args = build_audio_mux_args(
                &vp,
                &aud,
                &m,
                off,
                effective_duration,
                &out_file,
                existing_audio,
            );

            let tracked_id = crate::media::command_log::start_command(
                "Audio Track Multiplexer",
                &ffmpeg.to_string_lossy(),
                &args,
                Some(out_file.clone()),
            );

            cmd.args(&args);
            cmd.stderr(std::process::Stdio::piped());

            use tokio::io::AsyncBufReadExt;

            match cmd.spawn() {
                Ok(mut child) => {
                    let stderr = child.stderr.take().unwrap();
                    let reader = tokio::io::BufReader::new(stderr);
                    let mut lines = reader.lines();
                    let mut stderr_lines = Vec::new();

                    while let Ok(Some(line)) = lines.next_line().await {
                        if let Some(pos) = line.find("time=") {
                            let rest = &line[pos + 5..];
                            let t: String = rest.chars().take_while(|c| !c.is_whitespace()).collect();
                            let parts: Vec<&str> = t.split(':').collect();
                            if parts.len() == 3 {
                                if let (Ok(h), Ok(min), Ok(s)) = (
                                    parts[0].parse::<f64>(),
                                    parts[1].parse::<f64>(),
                                    parts[2].parse::<f64>(),
                                ) {
                                    let secs = h * 3600.0 + min * 60.0 + s;
                                    let target_d = if effective_duration > 0.0 { effective_duration } else { vid_dur };
                                    if target_d > 0.0 {
                                        let pct = (secs / target_d * 99.0).clamp(1.0, 99.0);
                                        progress.set(pct);
                                        crate::media::taskbar::set_standalone_progress(pct / 100.0);
                                    }
                                }
                            }
                        } else if !line.trim().is_empty() {
                            if stderr_lines.len() >= 6 {
                                stderr_lines.remove(0);
                            }
                            stderr_lines.push(line);
                        }
                    }

                    match child.wait().await {
                        Ok(st) if st.success() => {
                            let fsize = std::fs::metadata(&out_file).map(|m| m.len()).unwrap_or(0);
                            crate::media::command_log::complete_command(
                                &tracked_id,
                                Some(format!("Muxed into {}", out_file)),
                            );
                            progress.set(100.0);
                            crate::media::taskbar::complete();
                            result_path.set(Some(out_file));
                            result_size.set(fsize);
                        }
                        _ => {
                            let err_detail = if !stderr_lines.is_empty() {
                                stderr_lines.join("\n")
                            } else {
                                "FFmpeg exited with an error during mux.".to_string()
                            };
                            crate::media::command_log::fail_command(&tracked_id, "Audio mux failed", Some(err_detail.clone()));
                            crate::media::taskbar::set_error();
                            error_msg.set(Some(err_detail));
                        }
                    }
                }
                Err(e) => {
                    let msg = format!("Could not spawn FFmpeg: {}", e);
                    crate::media::command_log::fail_command(&tracked_id, &msg, None);
                    crate::media::taskbar::set_error();
                    error_msg.set(Some(msg));
                }
            }

            is_processing.set(false);
        });
    };

    let format_filesize = |bytes: u64| -> String {
        if bytes < 1024 { format!("{} B", bytes) }
        else if bytes < 1_048_576 { format!("{:.1} KB", bytes as f64 / 1024.0) }
        else { format!("{:.2} MB", bytes as f64 / 1_048_576.0) }
    };

    let cur_mode    = mode.read().clone();
    let has_audio   = audio_path.read().is_some();
    let cur_offset  = *offset_ms.read();
    let prog_pct    = format!("{}%", progress.read().round() as u32);

    rsx! {
        div { class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4",
            div {
                class: "bg-[#18191d] border border-zinc-800 rounded-xl shadow-2xl w-full max-w-5xl overflow-hidden flex flex-col max-h-[90vh]",
                onclick: move |e| e.stop_propagation(),

                div { class: "flex items-center justify-between px-6 py-4 border-b border-zinc-800 shrink-0",
                    div {
                        h2 { class: "text-base font-semibold text-zinc-100", "Audio track editor" }
                        p { class: "text-xs text-zinc-400 mt-0.5", "Replace or add an external audio track to your video." }
                    }
                    button {
                        r#type: "button",
                        disabled: *is_processing.read(),
                        onclick: move |_| on_close.call(()),
                        class: "p-2 text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-lg transition-colors cursor-pointer disabled:opacity-40",
                        svg { class: "w-5 h-5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "grid grid-cols-1 md:grid-cols-[1.03fr_0.97fr] overflow-y-auto flex-1 min-h-0",

                    section { class: "p-6 bg-[#15161a] border-b md:border-b-0 md:border-r border-zinc-800 space-y-6",

                        div {
                            div { class: "flex items-center gap-2 text-base font-semibold text-zinc-100",
                                svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    path { d: "M9 18V5l12-2v13" }
                                    circle { cx: "6", cy: "18", r: "3" }
                                    circle { cx: "18", cy: "16", r: "3" }
                                }
                                "Source audio"
                            }
                            p { class: "text-sm text-zinc-400 mt-1", "Select the track you want to use with this video." }
                        }

                        if let Some(ref ap) = *audio_path.read() {
                            div { class: "p-4 bg-teal-500/[0.06] border border-teal-500/25 rounded-lg flex items-center gap-3",
                                div { class: "w-10 h-10 rounded-lg bg-[#101115] flex items-center justify-center shrink-0",
                                    svg { class: "w-5 h-5 text-teal-300", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                        path { d: "M9 18V5l12-2v13" }
                                        circle { cx: "6", cy: "18", r: "3" }
                                        circle { cx: "18", cy: "16", r: "3" }
                                    }
                                }
                                div { class: "min-w-0 flex-1",
                                    p { class: "text-sm font-semibold text-zinc-100 truncate",
                                        {ap.split(['/', '\\']).last().unwrap_or(ap.as_str())}
                                    }
                                    p { class: "text-xs text-zinc-400 truncate mt-0.5", "{ap}" }
                                    if let Some(ad) = *audio_duration.read() {
                                        div { class: "mt-1.5 flex items-center gap-1.5 text-xs",
                                            span { class: "text-zinc-400", "Duration: " span { class: "text-teal-300 font-bold", "{crate::time_utils::format_compact_timecode(ad)}" } }
                                        }
                                    }
                                }
                                button {
                                    r#type: "button",
                                    onclick: pick_audio,
                                    disabled: *is_processing.read(),
                                    class: "px-3 py-1.5 text-xs font-semibold text-zinc-300 hover:text-white bg-zinc-800 hover:bg-zinc-700 rounded-md transition-colors cursor-pointer",
                                    "Change"
                                }
                            }
                        } else {
                            button {
                                r#type: "button",
                                onclick: pick_audio,
                                disabled: *is_processing.read(),
                                class: "w-full min-h-[144px] border border-dashed border-zinc-700 hover:border-teal-500/60 bg-[#101115] hover:bg-teal-500/[0.04] rounded-lg flex flex-col items-center justify-center text-center px-6 transition-colors cursor-pointer",
                                span { class: "text-sm font-semibold text-zinc-100", "Choose an audio file" }
                                span { class: "text-xs text-zinc-400 mt-1", "MP3, WAV, M4A, FLAC, AAC, OGG and more" }
                            }
                        }

                        div { class: "space-y-2",
                            label { class: "block text-xs font-semibold text-zinc-400", "Audio action" }
                            select {
                                disabled: *is_processing.read(),
                                value: "{cur_mode}",
                                onchange: move |e| mode.set(e.value()),
                                class: "w-full bg-[#101115] border border-zinc-700/80 hover:border-zinc-600 rounded-lg px-3.5 py-2.5 text-sm text-zinc-100 focus:outline-none focus:border-teal-400 cursor-pointer transition-colors",
                                option { value: "replace", "Replace original audio" }
                                option { value: "add_track", "Add as secondary track" }
                            }
                            p { class: "text-xs text-zinc-400 leading-relaxed",
                                if cur_mode == "replace" {
                                    "Replaces the video's original audio track completely."
                                } else {
                                    "Keeps the original audio and adds the new audio as an additional track."
                                }
                            }
                        }

                        div { class: "p-4 bg-[#101115] border border-zinc-800 rounded-lg",
                            div { class: "flex items-center justify-between",
                                div { class: "flex items-center gap-2 text-sm font-semibold text-zinc-100",
                                    svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                        circle { cx: "12", cy: "12", r: "10" }
                                        polyline { points: "12 6 12 12 16 14" }
                                    }
                                    "Sync offset"
                                }
                                span { class: "text-sm font-bold text-zinc-200 bg-[#101115] px-2 py-0.5 rounded border border-zinc-800",
                                    if cur_offset > 0 { "+{cur_offset} ms" } else { "{cur_offset} ms" }
                                }
                            }
                            p { class: "text-xs text-zinc-400 mt-1", "Use this only if the new audio needs timing adjustment." }
                            input {
                                r#type: "range",
                                min: "-1000",
                                max: "1000",
                                step: "10",
                                value: "{cur_offset}",
                                oninput: move |e| { if let Ok(v) = e.value().parse::<i32>() { offset_ms.set(v); } },
                                class: "w-full h-1.5 bg-zinc-700 rounded-lg appearance-none cursor-pointer accent-teal-400 mt-3",
                            }
                            div { class: "flex justify-between mt-2",
                                button {
                                    r#type: "button",
                                    onclick: move |_| { let v = (*offset_ms.peek() - 50).max(-1000); offset_ms.set(v); },
                                    class: "text-xs text-zinc-400 hover:text-zinc-200 cursor-pointer",
                                    "\u{2212}50 ms"
                                }
                                button {
                                    r#type: "button",
                                    onclick: move |_| offset_ms.set(0),
                                    class: "text-xs text-zinc-400 hover:text-zinc-200 cursor-pointer",
                                    "Reset"
                                }
                                button {
                                    r#type: "button",
                                    onclick: move |_| { let v = (*offset_ms.peek() + 50).min(1000); offset_ms.set(v); },
                                    class: "text-xs text-zinc-400 hover:text-zinc-200 cursor-pointer",
                                    "+50 ms"
                                }
                            }
                        }
                    }

                    section { class: "p-6 flex flex-col space-y-6 min-h-[470px]",

                        div {
                            div { class: "flex items-center gap-2 text-base font-semibold text-zinc-100",
                                svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    path { d: "M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z" }
                                }
                                "Output"
                            }
                            p { class: "text-sm text-zinc-400 mt-1", "Name the finished video and choose where to save it." }
                        }

                        div { class: "space-y-2",
                            label { class: "text-xs font-semibold text-zinc-400", "File name" }
                            div { class: "flex gap-2",
                                input {
                                    r#type: "text",
                                    value: "{custom_name}",
                                    oninput: move |e| custom_name.set(e.value()),
                                    disabled: *is_processing.read(),
                                    placeholder: "Filename",
                                    class: "min-w-0 flex-1 bg-[#101115] border border-zinc-800 rounded-lg px-3.5 py-2 text-sm text-zinc-100 focus:outline-none focus:border-teal-400",
                                }
                                span { class: "px-3 py-2 bg-zinc-800 text-zinc-300 text-sm rounded-lg flex items-center font-semibold",
                                    "{video_ext}"
                                }
                            }
                        }

                        div { class: "p-4 bg-[#101115] border border-zinc-800 rounded-lg flex items-center gap-3",
                            svg { class: "w-4 h-4 text-teal-400 shrink-0", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                path { d: "M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z" }
                            }
                            div { class: "min-w-0 flex-1",
                                p { class: "text-sm font-semibold text-zinc-200", "Save location" }
                                p { class: "text-xs text-zinc-400 truncate mt-0.5",
                                    if output_dir.read().is_empty() { "No folder selected" } else { "{output_dir}" }
                                }
                            }
                            button {
                                r#type: "button",
                                onclick: choose_output_dir,
                                disabled: *is_processing.read(),
                                class: "px-3 py-1.5 text-xs font-semibold bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-md transition-colors cursor-pointer",
                                "Choose"
                            }
                        }

                        div { class: "border border-teal-500/15 bg-teal-500/[0.05] rounded-lg p-4 space-y-1",
                            p { class: "text-sm font-semibold text-teal-100", "Video stays lossless" }
                            p { class: "text-xs text-zinc-400 leading-relaxed",
                                "The original video stream is copied without re-encoding. Audio cleanly finishes at the exact moment the video ends."
                            }
                        }

                        if *is_processing.read() {
                            div { class: "p-4 bg-[#101115] border border-teal-500/25 rounded-lg",
                                div { class: "space-y-1.5",
                                    div { class: "flex justify-between text-xs text-zinc-400 mb-1",
                                        span { "Processing audio" }
                                        span { "{prog_pct}" }
                                    }
                                    div { class: "w-full h-3 bg-zinc-800 rounded-full overflow-hidden",
                                        div {
                                            class: "h-full rounded-full bg-teal-500 transition-all duration-300",
                                            style: "width: {prog_pct}",
                                        }
                                    }
                                }
                                button {
                                    r#type: "button",
                                    onclick: move |_| {
                                        is_processing.set(false);
                                        error_msg.set(Some("Audio processing was cancelled.".to_string()));
                                    },
                                    class: "mt-3 text-xs text-rose-300 hover:text-rose-200 cursor-pointer",
                                    "Cancel processing"
                                }
                            }
                        }

                        if let Some(err) = error_msg.read().as_ref() {
                            div { class: "p-3.5 bg-[#101115] border border-zinc-800 rounded-lg flex gap-2.5",
                                svg { class: "w-4 h-4 text-rose-300 shrink-0 mt-0.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                    circle { cx: "12", cy: "12", r: "10" }
                                    line { x1: "12", y1: "8", x2: "12", y2: "12" }
                                    line { x1: "12", y1: "16", x2: "12.01", y2: "16" }
                                }
                                p { class: "text-xs text-rose-200 break-all", "{err}" }
                            }
                        }

                        if let Some(rp) = result_path.read().clone() {
                            if !*is_processing.read() {
                                div { class: "p-4 bg-[#101115] border border-zinc-800 rounded-lg",
                                    div { class: "flex items-center justify-between",
                                        div { class: "flex items-center gap-2 text-sm font-semibold text-teal-200",
                                            svg { class: "w-4 h-4 text-teal-300", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.5",
                                                path { d: "M22 11.08V12a10 10 0 1 1-5.93-9.14" }
                                                polyline { points: "22 4 12 14.01 9 11.01" }
                                            }
                                            "Audio track saved"
                                        }
                                        span { class: "text-xs text-zinc-200 font-bold bg-[#101115] px-2 py-0.5 rounded",
                                            {format_filesize(*result_size.read())}
                                        }
                                    }
                                    p { class: "text-xs text-zinc-400 break-all mt-2 bg-zinc-900/60 p-2 rounded border border-zinc-800", "{rp}" }
                                    button {
                                        r#type: "button",
                                        onclick: {
                                            let path = rp.clone();
                                            move |_| {
                                                crate::state::show_item_in_folder(&path);
                                            }
                                        },
                                        class: "mt-3 text-xs font-semibold text-teal-300 hover:text-teal-100 flex gap-1.5 items-center cursor-pointer",
                                        "Show in folder"
                                    }
                                }
                            }
                        }

                        if !*is_processing.read() && result_path.read().is_none() && error_msg.read().is_none() {
                            div { class: "mt-auto flex-1 min-h-[100px] flex items-end",
                                p { class: "text-xs text-zinc-500", "Select an audio file, then choose how it should be used in the exported video." }
                            }
                        }
                    }
                }

                div { class: "px-6 py-4 border-t border-zinc-800 bg-[#141519] flex justify-between items-center gap-3 shrink-0",
                    span { class: "text-sm text-zinc-400",
                        if has_audio { "Audio file ready" } else { "Select an audio file to continue" }
                    }
                    div { class: "flex gap-2.5",
                        button {
                            r#type: "button",
                            onclick: move |_| on_close.call(()),
                            disabled: *is_processing.read(),
                            class: "px-4 py-2 text-sm font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md disabled:opacity-40 transition-colors cursor-pointer",
                            "Close"
                        }
                        button {
                            r#type: "button",
                            onclick: start_mux,
                            disabled: *is_processing.read() || !has_audio || video_path.is_empty(),
                            class: "px-5 py-2 text-sm font-bold bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md disabled:bg-zinc-800 disabled:text-zinc-600 disabled:opacity-40 disabled:cursor-not-allowed transition-colors flex items-center gap-1.5 cursor-pointer shadow-xs",
                            "Save video"
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn LoudnessModal(
    video_path: String,
    metadata: Option<VideoMetadata>,
    on_close: EventHandler<()>,
) -> Element {
    let mut standard     = use_signal(|| "youtube".to_string());
    let mut target_i     = use_signal(|| -14.0f64);
    let mut true_peak    = use_signal(|| -1.0f64);
    let mut lra          = use_signal(|| 11.0f64);
    let mut is_normalizing = use_signal(|| false);
    let mut status_msg   = use_signal(|| None::<String>);
    let mut saved_path   = use_signal(String::new);
    let mut ln_error     = use_signal(|| None::<String>);

    let src_rate_for_loudnorm: u32 = metadata
        .as_ref()
        .and_then(|m| m.streams.iter().find(|s| s.codec_type == "audio").and_then(|s| s.sample_rate))
        .filter(|r| *r > 0)
        .unwrap_or(48000);
    let start_loudnorm = move |_| {
        let v_path = video_path.clone();
        let i_val  = *target_i.read();
        let tp_val = *true_peak.read();
        let lra_val = *lra.read();
        is_normalizing.set(true);
        ln_error.set(None);
        status_msg.set(None);

        spawn(async move {
            let p = Path::new(&v_path);
            let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("video");
            let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("mp4");
            let out = crate::media::cutter::free_output_path_beside(p, &format!("{}_loudnorm", stem), ext);
            let out_str = out.to_string_lossy().to_string();

            // loudnorm outputs 192 kHz; resample back to the source rate.
            let src_rate = src_rate_for_loudnorm;
            let filter = format!("loudnorm=I={:.1}:TP={:.1}:LRA={:.1},aresample={}", i_val, tp_val, lra_val, src_rate);

            let ffmpeg = crate::media::cutter::get_ffmpeg_path();
            // Keep every track (all audio, subtitles, attachments); only the audio is re-encoded.
            // WebM only accepts Opus/Vorbis audio, so it gets Opus instead of AAC.
            // Audio-only files keep their own format (an .mp3 must stay MP3).
            let (a_codec, a_bitrate) = match ext.to_ascii_lowercase().as_str() {
                "webm" | "ogg" | "opus" => ("libopus", "192k"),
                "mp3" => ("libmp3lame", "256k"),
                "flac" => ("flac", ""),
                "wav" => ("pcm_s16le", ""),
                _ => ("aac", "256k"),
            };
            let mut args = vec![
                "-y".to_string(), "-hide_banner".to_string(),
                "-i".to_string(), v_path.clone(),
                "-map".to_string(), "0".to_string(),
                "-c".to_string(), "copy".to_string(),
                "-af".to_string(), filter,
                "-c:a".to_string(), a_codec.to_string(),
            ];
            // Lossless codecs (FLAC, WAV) take no bitrate.
            if !a_bitrate.is_empty() {
                args.extend(["-b:a".to_string(), a_bitrate.to_string()]);
            }
            args.push(out_str.clone());

            let tracked_id = crate::media::command_log::start_command(
                "Loudness Normalization",
                &ffmpeg.to_string_lossy(),
                &args,
                Some(out_str.clone()),
            );

            let mut cmd = Command::new(&ffmpeg);
            #[cfg(windows)] { cmd.creation_flags(0x08000000); }
            cmd.args(&args);

            if let Ok(mut c) = cmd.spawn() {
                if let Ok(st) = c.wait().await {
                    if st.success() {
                        crate::media::command_log::complete_command(&tracked_id, Some(format!("Normalized file saved to {}", out_str)));
                        saved_path.set(out_str.clone());
                        status_msg.set(Some(format!("Normalized file saved to {}", out_str)));
                    } else {
                        crate::media::command_log::fail_command(&tracked_id, "Audio normalization failed", None);
                        ln_error.set(Some("Loudness normalization failed.".to_string()));
                    }
                } else {
                    crate::media::command_log::fail_command(&tracked_id, "Failed waiting on loudness process", None);
                    ln_error.set(Some("Failed waiting for FFmpeg.".to_string()));
                }
            } else {
                crate::media::command_log::fail_command(&tracked_id, "Failed to spawn FFmpeg process", None);
                ln_error.set(Some("Could not start FFmpeg.".to_string()));
            }
            is_normalizing.set(false);
        });
    };

    let ti = *target_i.read();
    let tp = *true_peak.read();
    let lr = *lra.read();
    let std_str = standard.read().clone();
    let std_desc = match std_str.as_str() {
        "youtube"  => "General streaming and web video",
        "podcast"  => "Speech, podcast and audiobooks",
        "ebu_r128" => "EBU R128 European television delivery standard",
        "atsc"     => "ATSC A/85 US television delivery standard",
        _          => "Manual fine-tuning of loudness target, true peak, and LRA",
    };
    let show_reset = std_str != "youtube" || (ti - (-14.0)).abs() > 0.1;

    rsx! {
        div { class: "fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4",
            div { class: "bg-[#18191d] border border-zinc-700/80 rounded-xl shadow-2xl w-full max-w-2xl overflow-hidden flex flex-col max-h-[90vh]",
                onclick: move |e| e.stop_propagation(),

                div { class: "flex items-center justify-between px-6 py-4 border-b border-zinc-800 shrink-0",
                    div {
                        h2 { class: "text-base font-semibold text-zinc-100", "Normalize Loudness" }
                        p { class: "text-xs text-zinc-400 mt-0.5", "Consistent audio levels matching industry delivery standards" }
                    }
                    button { r#type: "button", onclick: move |_| on_close.call(()),
                        class: "p-2 text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-lg transition-colors cursor-pointer",
                        svg { class: "w-5 h-5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                            line { x1: "18", y1: "6", x2: "6", y2: "18" }
                            line { x1: "6", y1: "6", x2: "18", y2: "18" }
                        }
                    }
                }

                div { class: "p-6 space-y-6 overflow-y-auto flex-1 min-h-0",

                    div {
                        div { class: "flex items-baseline justify-between mb-2",
                            label { class: "text-base font-semibold text-zinc-100", "Delivery Target" }
                            span { class: "text-xs text-zinc-400", "Standard platform presets" }
                        }
                        select {
                            value: "{std_str}",
                            onchange: move |e| {
                                let val = e.value();
                                standard.set(val.clone());
                                match val.as_str() {
                                    "youtube"  => { target_i.set(-14.0); true_peak.set(-1.0); lra.set(11.0); }
                                    "podcast"  => { target_i.set(-16.0); true_peak.set(-1.0); lra.set(11.0); }
                                    "ebu_r128" => { target_i.set(-23.0); true_peak.set(-1.0); lra.set(7.0); }
                                    "atsc"     => { target_i.set(-24.0); true_peak.set(-2.0); lra.set(11.0); }
                                    _ => {}
                                }
                            },
                            class: "w-full bg-[#101115] border border-zinc-700/80 hover:border-zinc-600 rounded-lg px-3.5 py-2.5 text-sm text-zinc-100 focus:outline-none focus:border-teal-400 cursor-pointer transition-colors",
                            option { value: "youtube",  "Web & YouTube (-14 LUFS)" }
                            option { value: "podcast",  "Podcast & Speech (-16 LUFS)" }
                            option { value: "ebu_r128", "EU Broadcast (EBU R128 \u{00b7} -23 LUFS)" }
                            option { value: "atsc",     "US Broadcast (ATSC A/85 \u{00b7} -24 LUFS)" }
                            option { value: "custom",   "Custom Target..." }
                        }
                        p { class: "text-sm text-zinc-400 mt-2", "{std_desc}" }
                    }

                    div { class: "space-y-4 p-5 bg-[#121317] border border-zinc-800 rounded-lg",
                        div {
                            div { class: "flex justify-between items-center mb-2",
                                span { class: "text-sm font-semibold text-zinc-200 flex items-center gap-1.5",
                                    svg { class: "w-4 h-4 text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                        line { x1: "4", y1: "21", x2: "4", y2: "14" }
                                        line { x1: "4", y1: "10", x2: "4", y2: "3" }
                                        line { x1: "12", y1: "21", x2: "12", y2: "12" }
                                        line { x1: "12", y1: "8", x2: "12", y2: "3" }
                                        line { x1: "20", y1: "21", x2: "20", y2: "16" }
                                        line { x1: "20", y1: "12", x2: "20", y2: "3" }
                                        line { x1: "1", y1: "14", x2: "7", y2: "14" }
                                        line { x1: "9", y1: "8", x2: "15", y2: "8" }
                                        line { x1: "17", y1: "16", x2: "23", y2: "16" }
                                    }
                                    "Target Integrated Loudness"
                                }
                                span { class: "text-sm font-bold text-zinc-200 bg-[#101115] px-2.5 py-1 rounded border border-zinc-800",
                                    "{ti} LUFS"
                                }
                            }
                            input { r#type: "range", min: "-30", max: "-10", step: "1", value: "{ti}",
                                oninput: move |e| {
                                    if let Ok(v) = e.value().parse::<f64>() {
                                        target_i.set(v); standard.set("custom".to_string());
                                    }
                                },
                                class: "w-full h-2 bg-zinc-700 rounded-lg appearance-none cursor-pointer accent-teal-400",
                            }
                            div { class: "flex justify-between text-xs text-zinc-400 mt-1.5",
                                span { "-30 (Quietest)" }
                                span { "-24 (US TV)" }
                                span { "-23 (EU TV)" }
                                span { "-16 (Podcast)" }
                                span { "-14 (Web)" }
                                span { "-10 (Loudest)" }
                            }
                        }

                        div { class: "grid grid-cols-2 gap-4 pt-4 border-t border-zinc-800/80",
                            div {
                                div { class: "flex justify-between text-xs font-semibold text-zinc-300 mb-2",
                                    span { "True Peak Ceiling" }
                                    span { class: "font-semibold text-zinc-100", "{tp} dBTP" }
                                }
                                input { r#type: "range", min: "-5", max: "0", step: "0.5", value: "{tp}",
                                    oninput: move |e| {
                                        if let Ok(v) = e.value().parse::<f64>() {
                                            true_peak.set(v); standard.set("custom".to_string());
                                        }
                                    },
                                    class: "w-full h-1.5 bg-zinc-700 rounded-lg appearance-none cursor-pointer accent-teal-400",
                                }
                            }
                            div {
                                div { class: "flex justify-between text-xs font-semibold text-zinc-300 mb-2",
                                    span { "Loudness Range (LRA)" }
                                    span { class: "font-semibold text-zinc-100", "{lr} LU" }
                                }
                                input { r#type: "range", min: "1", max: "20", step: "1", value: "{lr}",
                                    oninput: move |e| {
                                        if let Ok(v) = e.value().parse::<f64>() {
                                            lra.set(v); standard.set("custom".to_string());
                                        }
                                    },
                                    class: "w-full h-1.5 bg-zinc-700 rounded-lg appearance-none cursor-pointer accent-teal-400",
                                }
                            }
                        }
                    }

                    if let Some(msg) = status_msg.read().as_ref() {
                        div { class: "p-4 bg-[#101115] border border-zinc-800 rounded-xl text-zinc-200 font-bold text-sm break-all", "{msg}" }
                        button {
                            r#type: "button",
                            onclick: move |_| crate::state::show_item_in_folder(&saved_path.read()),
                            class: "px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-lg font-medium text-xs border border-zinc-700 cursor-pointer",
                            "Open Folder"
                        }
                    } else {
                        div { class: "p-4 bg-[#101115] border border-zinc-800 rounded-lg flex items-start gap-3 text-sm text-zinc-200 leading-relaxed",
                            svg { class: "w-4 h-4 text-teal-400 shrink-0 mt-0.5", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                circle { cx: "12", cy: "12", r: "10" }
                                line { x1: "12", y1: "16", x2: "12", y2: "12" }
                                line { x1: "12", y1: "8", x2: "12.01", y2: "8" }
                            }
                            div { "Saves a normalized copy of the whole video next to the original, with \"_loudnorm\" added to its name. The video is copied as-is; only the audio is re-encoded." }
                        }
                    }

                    if let Some(err) = ln_error.read().as_ref() {
                        div { class: "p-3.5 bg-[#101115] border border-zinc-800 rounded-xl text-rose-300 text-xs", "{err}" }
                    }
                }

                div { class: "px-6 py-4 border-t border-zinc-800 bg-[#141519] flex items-center justify-between shrink-0",
                    div {
                        if show_reset {
                            button { r#type: "button",
                                onclick: move |_| {
                                    standard.set("youtube".to_string());
                                    target_i.set(-14.0); true_peak.set(-1.0); lra.set(11.0);
                                },
                                class: "px-3.5 py-2 text-sm text-zinc-400 hover:text-zinc-200 rounded-md transition flex items-center gap-1.5 cursor-pointer",
                                "Reset"
                            }
                        }
                    }
                    div { class: "flex items-center gap-3",
                        button { r#type: "button", onclick: move |_| on_close.call(()),
                            class: "px-4 py-2 text-sm font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer",
                            "Cancel"
                        }
                        button { r#type: "button", disabled: *is_normalizing.read(), onclick: start_loudnorm,
                            class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md text-sm font-bold transition active:scale-95 flex items-center gap-2 whitespace-nowrap cursor-pointer shadow-xs",
                            if *is_normalizing.read() { "Normalizing..." } else { "Save normalized copy" }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_audio_mux_args_replace_always_cuts_to_video() {
        let args = build_audio_mux_args(
            "video.mp4",
            "audio.mp3",
            "replace",
            0,
            12.5,
            "output.mp4",
            1,
        );

        assert!(args.contains(&"-i".to_string()));
        assert!(args.contains(&"video.mp4".to_string()));
        assert!(args.contains(&"audio.mp3".to_string()));
        assert!(args.contains(&"-t".to_string()));
        assert!(args.contains(&format!("{:.6}", 12.5)));
        assert_eq!(args.last().unwrap(), "output.mp4");
    }

    #[test]
    fn test_audio_mux_args_add_track() {
        let args = build_audio_mux_args(
            "video.mp4",
            "audio.mp3",
            "add_track",
            0,
            12.5,
            "output.mp4",
            1,
        );

        assert!(args.contains(&"0:a?".to_string()));
        assert!(args.contains(&"1:a".to_string()));
        assert!(args.contains(&"-t".to_string()));
        assert!(args.contains(&format!("{:.6}", 12.5)));
    }

    #[test]
    fn test_audio_mux_args_offset_ordering() {
        let args = build_audio_mux_args(
            "video.mp4",
            "audio.mp3",
            "replace",
            250,
            10.0,
            "output.mp4",
            1,
        );

        let vid_pos = args.iter().position(|a| a == "video.mp4").unwrap();
        let off_pos = args.iter().position(|a| a == "-itsoffset").unwrap();
        let aud_pos = args.iter().position(|a| a == "audio.mp3").unwrap();

        // -itsoffset must apply to the audio input, so it must be AFTER video.mp4 and BEFORE audio.mp3
        assert!(off_pos > vid_pos, "-itsoffset should come after video.mp4");
        assert!(off_pos < aud_pos, "-itsoffset should come before audio.mp3");
    }

    #[test]
    fn test_audio_mux_args_fallback_shortest_when_zero_duration() {
        let args = build_audio_mux_args(
            "video.mp4",
            "audio.mp3",
            "replace",
            0,
            0.0,
            "output.mp4",
            1,
        );

        assert!(args.contains(&"-shortest".to_string()));
        assert!(!args.contains(&"-t".to_string()));
    }
}

#[cfg(test)]
mod sync_error_tests {
    use super::*;

    #[test]
    fn test_sync_errors_say_what_happened() {
        for (output, title) in [
            ("Stream map '' matches no streams.\nError parsing options for output file a.mp4.", "This video has no sound"),
            ("[out#0/mp4 @ 0x1] Error writing trailer: No space left on device", "The disk is full"),
            ("[out#0/mp4 @ 0x1] Error opening output C:\\a.mp4: Permission denied", "HybridCut can't save in this folder"),
            ("[in#0 @ 0x1] Error opening input: Invalid data found when processing input", "This video is damaged or incomplete"),
        ] {
            let e = explain_sync_error(output, true);
            assert_eq!(e.title, title);
            assert!(!e.advice.is_empty() && e.output.is_empty());
        }
        assert_eq!(explain_sync_error("Error opening input: No such file or directory", false).title, "The video was moved or deleted");
        let unknown = explain_sync_error("Something new", true);
        assert_eq!(unknown.output, "Something new");
    }
}
