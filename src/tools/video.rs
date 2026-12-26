use dioxus::prelude::*;
use std::path::Path;

use crate::tools::modal::{ToolModalShell, ToolProgressBar};

/// Why a remux failed, for the user: what happened and what to do about it. `output` is what FFmpeg
/// printed, only for errors HybridCut can't explain itself. Command History always has it.
#[derive(Clone, Debug, Default, PartialEq)]
struct RemuxError {
    title: String,
    output: String,
    advice: Option<String>,
}

impl From<String> for RemuxError {
    fn from(title: String) -> Self {
        RemuxError { title, ..Default::default() }
    }
}

/// FFmpeg writes video and sound that TS can't hold as "private data" and reports success, but no
/// player can use that file.
fn is_unusable_ts(output: &str) -> bool {
    output.contains("is muxed as a private data stream")
}

/// The codec that does not fit, from FFmpeg's message, and whether it is the video.
fn codec_that_does_not_fit(output: &str) -> Option<(String, bool)> {
    for line in output.lines() {
        if let Some((_, rest)) = line.split_once("Could not find tag for codec ") {
            let codec = rest.split_whitespace().next()?;
            return Some((codec.to_string(), rest.contains("in stream #0")));
        }
        if is_unusable_ts(line) {
            let codec = line.split_once("codec ")?.1.split(',').next()?.trim();
            return Some((codec.to_string(), line.contains("Stream 0,")));
        }
    }
    None
}

fn codec_label(codec: &str) -> String {
    match codec {
        "prores" => "ProRes".to_string(),
        "dnxhd" => "DNxHD".to_string(),
        "mjpeg" => "Motion JPEG".to_string(),
        "cfhd" => "CineForm".to_string(),
        "rawvideo" => "Uncompressed".to_string(),
        "truehd" => "TrueHD".to_string(),
        "vorbis" | "theora" | "opus" => codec[..1].to_uppercase() + &codec[1..],
        c if c.starts_with("pcm_") => "PCM".to_string(),
        c if c.starts_with("wma") => "WMA".to_string(),
        c => c.to_uppercase(),
    }
}

/// `works`: the containers this file does fit in.
fn explain_remux_error(output: &str, fmt: &str, works: &[&str]) -> RemuxError {
    let container = fmt.to_uppercase();
    let codec = codec_that_does_not_fit(output);
    let picture_subs = output.contains("text to text or bitmap to bitmap");
    let title = match &codec {
        Some((codec, video)) => format!(
            "{} {} can't go into {} without re-encoding",
            codec_label(codec),
            if *video { "video" } else { "sound" },
            container
        ),
        None if picture_subs => format!("The subtitles are pictures (DVD or Blu-ray), and {} can't hold those", container),
        None => format!("FFmpeg couldn't save this video as {}", container),
    };
    let choose = match works {
        [] => None,
        _ => Some(format!(
            "Choose {} as the container.",
            works.iter().map(|w| format!(".{}", w)).collect::<Vec<_>>().join(" or ")
        )),
    };
    let export = codec.as_ref().map(|(_, video)| {
        if *video {
            format!("{} the video in the Export window with Full re-encode.", if choose.is_some() { format!("If you need {}, export", container) } else { "Export".to_string() })
        } else {
            format!("{} the video in the Export window with Lossless: only the sound is converted.", if choose.is_some() { format!("If you need {}, export", container) } else { "Export".to_string() })
        }
    });
    let advice: Vec<String> = choose.into_iter().chain(export).collect();
    RemuxError {
        title,
        output: if codec.is_some() || picture_subs { String::new() } else { output.to_string() },
        advice: if advice.is_empty() { None } else { Some(advice.join(" ")) },
    }
}

/// The clear message for a failed export, when HybridCut knows the reason.
pub fn explain_export_error(output: &str, container: &str) -> Option<String> {
    let (codec, video) = codec_that_does_not_fit(output)?;
    let what = if video { "video" } else { "sound" };
    let instead = if container.eq_ignore_ascii_case("mkv") { "another format" } else { "MKV" };
    Some(format!(
        "{} {} can't go into {} without re-encoding. Choose {} as the format, or export with Full re-encode.",
        codec_label(&codec),
        what,
        container.to_uppercase(),
        instead
    ))
}

/// Remux & Merge, without re-encoding. One file: re-saved into the chosen container
/// ("name_remux.ext"). Several files: joined ("name_merged.ext"); they must match (codec, size,
/// frame rate, tracks). Each file is first re-saved into the same container with the same time units (files can count
/// time differently, and the concat step copies timestamps without converting them, which stretched
/// audio), then the parts are joined with every track kept. Returns the output path.
/// `on_progress` gets percent.
fn remux_merge_files(files: &[String], fmt: &str, on_progress: &dyn Fn(f64)) -> Result<String, RemuxError> {
    let first = files.first().ok_or_else(|| "No files to merge.".to_string())?;
    if files.len() > 1 {
        match crate::media::cutter::check_append(first, &files[1..]) {
            Ok(None) => {}
            Ok(Some(why)) => {
                return Err(format!("These files can't be joined without re-encoding: {}. Use Append Video with re-encode instead.", why).into());
            }
            Err(e) => return Err(e.into()),
        }
    }
    let ffmpeg = crate::media::cutter::get_ffmpeg_path();
    let lengths: Vec<f64> = files
        .iter()
        .map(|f| crate::media::probe::probe_video(f).map(|p| p.duration).unwrap_or(0.0))
        .collect();
    let length: f64 = lengths.iter().sum();
    // Joining reads everything twice: once to prepare the parts, once to join them.
    let work = if files.len() > 1 { length * 2.0 } else { length };
    // `done`: seconds of video finished by the commands before this one.
    let run = |title: &str, args: &[String], out: Option<String>, done: f64| -> Result<(), String> {
        let mut args = args.to_vec();
        if let Some(o) = out.as_deref() {
            crate::media::cutter::prepare_output_args(&mut args, o);
        }
        let args = &args[..];
        let id = crate::media::command_log::start_command(title, &ffmpeg.to_string_lossy(), args, out);
        let mut cmd = std::process::Command::new(&ffmpeg);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        cmd.args(["-nostdin", "-progress", "pipe:1"]).args(args);
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let result = cmd.spawn().and_then(|mut child| {
            // Read both at once: FFmpeg stops when one of them is full.
            let errors = child.stderr.take().map(|mut e| {
                std::thread::spawn(move || {
                    let mut text = Vec::new();
                    let _ = std::io::Read::read_to_end(&mut e, &mut text);
                    text
                })
            });
            if let Some(stdout) = child.stdout.take() {
                for line in std::io::BufRead::lines(std::io::BufReader::new(stdout)).map_while(Result::ok) {
                    if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok()) {
                        if work > 0.0 {
                            on_progress(((done + us / 1_000_000.0) / work * 100.0).clamp(0.0, 99.0));
                        }
                    }
                }
            }
            let status = child.wait()?;
            Ok((status, errors.and_then(|t| t.join().ok()).unwrap_or_default()))
        });
        match result {
            Ok((status, errors)) => {
                let err = String::from_utf8_lossy(&errors).trim().to_string();
                if status.success() && !is_unusable_ts(&err) {
                    crate::media::command_log::complete_command(&id, None);
                    return Ok(());
                }
                let err = if err.is_empty() { "FFmpeg failed".to_string() } else { err };
                crate::media::command_log::fail_command(&id, &err, None);
                Err(err)
            }
            Err(e) => {
                crate::media::command_log::fail_command(&id, &e.to_string(), None);
                Err(format!("Could not start FFmpeg: {}", e))
            }
        }
    };

    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let tmp = std::env::temp_dir();
    let part_ext = match fmt {
        "mkv" => "mkv",
        "ts" => "ts",
        "mov" => "mov",
        _ => "mp4",
    };
    // Re-saves one file into a container with every track kept. TS problems are only a warning.
    let remux_args_for = |f: &str, out: &str, part_ext: &str| -> Vec<String> {
        let mut args: Vec<String> = vec![
            "-y".into(), "-hide_banner".into(), "-loglevel".into(), if part_ext == "ts" { "warning" } else { "error" }.into(),
            "-i".into(), f.to_string(),
            "-map".into(), "0:V".into(),
            "-map".into(), "0:a?".into(),
        ];
        match part_ext {
            // MP4/MOV only hold text subtitles as mov_text; TS holds none of the usual ones.
            "mp4" | "mov" => args.extend(["-map".into(), "0:s?".into(), "-c".into(), "copy".into(), "-c:s".into(), "mov_text".into(),
                "-video_track_timescale".into(), "90000".into()]),
            "ts" => args.extend(["-c".into(), "copy".into()]),
            _ => args.extend(["-map".into(), "0:s?".into(), "-map".into(), "0:t?".into(), "-c".into(), "copy".into()]),
        }
        args.push(out.to_string());
        args
    };
    let remux_args = |f: &str, out: &str| remux_args_for(f, out, part_ext);
    // After an error: try half a second in the other containers, so only one that works is suggested.
    let explain = |f: &str, output: String| -> RemuxError {
        let works: Vec<&str> = ["mp4", "mov", "mkv"]
            .into_iter()
            .filter(|ext| *ext != fmt)
            .filter(|ext| {
                let test = tmp.join(format!("hybridcut_try_{}_{}.{}", std::process::id(), stamp, ext));
                let test_str = test.to_string_lossy().to_string();
                let mut args = remux_args_for(f, &test_str, ext);
                args.splice(args.len() - 1.., ["-t".to_string(), "0.5".to_string(), test_str]);
                let mut cmd = std::process::Command::new(&ffmpeg);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000);
                }
                let ok = cmd.args(&args).output().map(|o| o.status.success()).unwrap_or(false);
                let _ = std::fs::remove_file(&test);
                ok
            })
            .collect();
        explain_remux_error(&output, fmt, &works)
    };

    let first_p = Path::new(first);
    let dir = first_p.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| ".".to_string());
    let stem = first_p.file_stem().and_then(|s| s.to_str()).unwrap_or("video").to_string();

    // One file: a plain remux, nothing to join.
    if files.len() == 1 {
        let out = crate::media::cutter::free_output_path(&dir, &format!("{}_remux", stem), fmt);
        let out_str = out.to_string_lossy().to_string();
        let args = remux_args(first, &out_str);
        return match run("Remux", &args, Some(out_str.clone()), 0.0) {
            Ok(()) => Ok(out_str),
            Err(e) => {
                // FFmpeg leaves an empty or unusable file behind.
                let _ = std::fs::remove_file(&out);
                Err(explain(first, e))
            }
        };
    }

    let mut parts: Vec<std::path::PathBuf> = Vec::new();
    let cleanup = |parts: &[std::path::PathBuf], list: Option<&std::path::Path>| {
        for p in parts {
            let _ = std::fs::remove_file(p);
        }
        if let Some(l) = list {
            let _ = std::fs::remove_file(l);
        }
    };
    for (i, f) in files.iter().enumerate() {
        let part = tmp.join(format!("hybridcut_merge_{}_{}_{}.{}", std::process::id(), stamp, i, part_ext));
        let args = remux_args(f, &part.to_string_lossy());
        parts.push(part.clone());
        if let Err(e) = run("Remux & Merge (Prepare Part)", &args, None, lengths[..i].iter().sum()) {
            cleanup(&parts, None);
            let mut error = explain(f, e);
            error.title = format!("{}: {}", std::path::Path::new(f).file_name().and_then(|n| n.to_str()).unwrap_or(f), error.title);
            return Err(error);
        }
    }

    let list = tmp.join(format!("hybridcut_merge_{}_{}.txt", std::process::id(), stamp));
    let mut content = String::new();
    for p in &parts {
        let clean = p.to_string_lossy().replace('\\', "/").replace('\'', "'\\''");
        content.push_str(&format!("file '{}'\n", clean));
    }
    if let Err(e) = std::fs::write(&list, content) {
        cleanup(&parts, None);
        return Err(e.to_string().into());
    }

    let out = crate::media::cutter::free_output_path(&dir, &format!("{}_merged", stem), fmt);
    let out_str = out.to_string_lossy().to_string();
    let args: Vec<String> = vec![
        "-y".into(), "-hide_banner".into(), "-loglevel".into(), "error".into(),
        "-f".into(), "concat".into(), "-safe".into(), "0".into(),
        "-i".into(), list.to_string_lossy().to_string(),
        "-map".into(), "0".into(),
        "-c".into(), "copy".into(),
        out_str.clone(),
    ];
    let res = run(&format!("Remux & Merge ({} files)", files.len()), &args, Some(out_str.clone()), length);
    cleanup(&parts, Some(&list));
    match res {
        Ok(()) => Ok(out_str),
        Err(e) => {
            let _ = std::fs::remove_file(&out);
            Err(explain_remux_error(&e, fmt, &[]))
        }
    }
}

/// Remuxes every file on its own; one that fails does not stop the others. Returns the saved files
/// and the errors. `on_progress` gets percent of the whole job and which file it is on (from 1).
fn remux_each_file(files: &[String], fmt: &str, on_progress: &dyn Fn(f64, usize)) -> (Vec<String>, Vec<RemuxError>) {
    // A file whose length is unknown still counts a little, so the bar can't divide by zero.
    let lengths: Vec<f64> = files
        .iter()
        .map(|f| crate::media::probe::probe_video(f).map(|p| p.duration).unwrap_or(0.0).max(1.0))
        .collect();
    let total: f64 = lengths.iter().sum();
    let mut saved = Vec::new();
    let mut errors = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let done: f64 = lengths[..i].iter().sum();
        on_progress(done / total * 100.0, i + 1);
        match remux_merge_files(std::slice::from_ref(f), fmt, &|p| on_progress((done + lengths[i] * p / 100.0) / total * 100.0, i + 1)) {
            Ok(out) => saved.push(out),
            Err(mut e) => {
                e.title = format!("{}: {}", Path::new(f).file_name().and_then(|n| n.to_str()).unwrap_or(f), e.title);
                errors.push(e);
            }
        }
    }
    (saved, errors)
}

#[component]
pub fn RemuxMergeModal(
    video_path: String,
    on_close: EventHandler<()>,
) -> Element {
    let mut files = use_signal(|| {
        if !video_path.is_empty() {
            vec![video_path.clone()]
        } else {
            Vec::new()
        }
    });
    let mut out_format = use_signal(|| "mp4".to_string());
    // Only asked with 2 or more videos: one video can only be remuxed.
    let mut merge = use_signal(|| false);
    let mut is_working = use_signal(|| false);
    let mut work_label = use_signal(|| "Remuxing".to_string());
    let mut saved_paths = use_signal(Vec::<String>::new);
    let mut success_label = use_signal(String::new);
    let mut progress = use_signal(|| 0.0f64);
    let mut errors = use_signal(Vec::<RemuxError>::new);

    let add_files = move |_| {
        spawn(async move {
            if let Some(picked) = rfd::AsyncFileDialog::new()
                .add_filter("Videos", &["mp4", "mkv", "mov", "ts", "webm", "avi"])
                .pick_files()
                .await
            {
                let mut list = files.read().clone();
                for p in picked {
                    list.push(p.path().to_string_lossy().to_string());
                }
                files.set(list);
            }
        });
    };

    // With several videos the progress and the result can be below the edge of the window.
    let show_result = || {
        let _ = dioxus::document::eval(
            "setTimeout(() => document.getElementById('hc-remux-result')?.scrollIntoView({ block: 'nearest', behavior: 'smooth' }), 100);",
        );
    };

    let start = move |_| {
        let file_list = files.read().clone();
        let fmt = out_format.read().clone();
        if file_list.is_empty() {
            return;
        }
        let count = file_list.len();
        let join = count > 1 && *merge.read();

        is_working.set(true);
        work_label.set(if join { "Merging" } else { "Remuxing" }.to_string());
        progress.set(0.0);
        saved_paths.set(Vec::new());
        errors.set(Vec::new());
        show_result();

        spawn(async move {
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(f64, usize)>();
            let job = tokio::task::spawn_blocking(move || {
                let send = |p: f64, file: usize| {
                    let _ = tx.send((p, file));
                };
                if count > 1 && !join {
                    return remux_each_file(&file_list, &fmt, &send);
                }
                match remux_merge_files(&file_list, &fmt, &|p| send(p, 1)) {
                    Ok(out) => (vec![out], Vec::new()),
                    Err(e) => (Vec::new(), vec![e]),
                }
            });
            // Ends when the job is done and drops its sender.
            while let Some((p, file)) = rx.recv().await {
                progress.set(p);
                if count > 1 && !join {
                    work_label.set(format!("Remuxing {} of {}", file, count));
                }
            }
            let (saved, failed) = job.await.unwrap_or_else(|e| (Vec::new(), vec![e.to_string().into()]));
            success_label.set(match saved.len() {
                1 if join => "Merged into".to_string(),
                n if n == count => if n == 1 { "Saved as".to_string() } else { format!("Saved {} videos", n) },
                n => format!("Saved {} of {} videos", n, count),
            });
            saved_paths.set(saved);
            errors.set(failed);
            is_working.set(false);
            show_result();
        });
    };
    let single = files.read().len() <= 1;
    let joining = !single && *merge.read();
    let progress_label = if *progress.read() >= 99.0 { "Finishing".to_string() } else { work_label.read().clone() };
    rsx! {
        ToolModalShell {
            title: "Remux & Merge".to_string(),
            subtitle: "Change a video's container, or join several videos, without re-encoding".to_string(),
            on_close: on_close,
            body: rsx! {
                div { class: "space-y-2",
                    div { class: "flex items-center justify-between",
                        label { class: "text-sm font-semibold text-zinc-100", if single { "Video" } else { "Videos ({files.read().len()})" } }
                        button {
                            r#type: "button",
                            onclick: add_files,
                            class: "px-2.5 py-1 bg-zinc-800 hover:bg-zinc-700 text-teal-300 rounded-md text-xs font-semibold border border-zinc-700 cursor-pointer",
                            "+ Add Files"
                        }
                    }
                    div { class: "max-h-48 overflow-y-auto divide-y divide-zinc-800/80 border border-zinc-800 rounded-lg px-3 bg-[#101115]",
                        for (idx, f) in files.read().iter().enumerate() {
                            div { key: "{idx}", class: "flex items-center justify-between gap-2 py-2.5 text-sm text-zinc-200",
                                span { class: "truncate min-w-0 flex-1", title: "{f}",
                                    if !single { "{idx + 1}. " }
                                    {Path::new(f).file_name().and_then(|n| n.to_str()).unwrap_or(f).to_string()}
                                }
                                button {
                                    r#type: "button",
                                    title: "Remove",
                                    onclick: move |_| {
                                        let mut l = files.read().clone();
                                        if idx < l.len() {
                                            l.remove(idx);
                                            files.set(l);
                                        }
                                    },
                                    class: "text-zinc-500 hover:text-rose-300 p-1 cursor-pointer shrink-0",
                                    "\u{2715}"
                                }
                            }
                        }
                        if files.read().is_empty() {
                            p { class: "py-2.5 text-sm text-zinc-500", "No video added" }
                        }
                    }
                }

                div { class: "space-y-2",
                    label { class: "text-sm font-semibold text-zinc-100", "Container" }
                    div { class: "grid grid-cols-4 gap-2",
                        for fmt in ["mp4", "mkv", "mov", "ts"] {
                            button {
                                r#type: "button",
                                onclick: move |_| out_format.set(fmt.to_string()),
                                class: if *out_format.read() == fmt {
                                    "px-2.5 py-2 rounded-md border border-zinc-600 bg-zinc-800 text-zinc-100 text-sm font-semibold cursor-pointer"
                                } else {
                                    "px-2.5 py-2 rounded-md border border-zinc-800 text-zinc-400 bg-[#101115] text-sm cursor-pointer"
                                },
                                ".{fmt}"
                            }
                        }
                    }
                }

                if !single {
                    div { class: "space-y-2",
                        label { class: "text-sm font-semibold text-zinc-100", "Mode" }
                        div { class: "grid grid-cols-2 gap-2",
                            for (join, name) in [(false, "Remux each video"), (true, "Merge into one video")] {
                                button {
                                    r#type: "button",
                                    onclick: move |_| {
                                        merge.set(join);
                                        errors.set(Vec::new());
                                    },
                                    class: if *merge.read() == join {
                                        "px-2.5 py-2 rounded-md border border-zinc-600 bg-zinc-800 text-zinc-100 text-sm font-semibold cursor-pointer"
                                    } else {
                                        "px-2.5 py-2 rounded-md border border-zinc-800 text-zinc-400 bg-[#101115] text-sm cursor-pointer"
                                    },
                                    "{name}"
                                }
                            }
                        }
                    }
                }

                // Same height for the hint, the progress and the result, so the window does not jump.
                div { id: "hc-remux-result", class: "space-y-2", style: "min-height: 80px;",
                    if *is_working.read() {
                        ToolProgressBar {
                            progress: *progress.read(),
                            label: "{progress_label}",
                            detail: None,
                        }
                    } else if !saved_paths.read().is_empty() || !errors.read().is_empty() {
                        if let Some(saved) = saved_paths.read().first().cloned() {
                            div { class: "flex items-center justify-between gap-3 p-4 bg-[#101115] border border-zinc-800 rounded-lg",
                                div { class: "min-w-0",
                                    p { class: "text-xs font-semibold text-emerald-400", "{success_label}" }
                                    p { class: "text-sm text-zinc-200 truncate mt-0.5", title: saved_paths.read().join("\n"),
                                        {saved_paths.read().iter().map(|s| Path::new(s).file_name().and_then(|n| n.to_str()).unwrap_or(s).to_string()).collect::<Vec<_>>().join(", ")}
                                    }
                                }
                                button {
                                    r#type: "button",
                                    onclick: move |_| crate::state::show_item_in_folder(&saved),
                                    class: "px-4 py-2 bg-zinc-800 hover:bg-zinc-700 text-zinc-300 rounded-lg font-medium text-xs border border-zinc-700 cursor-pointer shrink-0",
                                    "Open Folder"
                                }
                            }
                        }
                        for (i, err) in errors.read().iter().enumerate() {
                            div { key: "{i}", class: "space-y-3 select-text p-4 bg-[#101115] border border-zinc-800 rounded-lg",
                                p { class: "text-sm font-semibold text-rose-300 break-words", "{err.title}" }
                                if let Some(advice) = err.advice.as_ref() {
                                    div { class: "space-y-1",
                                        p { class: "text-xs font-semibold text-zinc-400", "What to do" }
                                        p { class: "text-xs leading-relaxed text-zinc-200", "{advice}" }
                                    }
                                }
                                if !err.output.is_empty() {
                                    div { class: "space-y-1",
                                        p { class: "text-xs font-semibold text-zinc-400", "FFmpeg output" }
                                        div { class: "max-h-48 overflow-y-auto border border-zinc-800 rounded-md p-3 font-mono text-[11px] leading-relaxed text-zinc-300 whitespace-pre-wrap break-words", "{err.output}" }
                                    }
                                }
                            }
                        }
                    } else if single {
                        p { class: "text-xs leading-relaxed text-zinc-500", "Saves a copy next to the original. Add more files to remux or join them." }
                    } else if !joining {
                        p { class: "text-xs leading-relaxed text-zinc-500", "Saves a copy of each video next to its original. The videos don't have to match." }
                    } else {
                        p { class: "text-xs leading-relaxed text-zinc-500", "Joins the files into one video, in this order. They must have the same codec, size and frame rate." }
                    }
                }
            },
            footer: rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| on_close.call(()),
                    class: "px-4 py-2 text-sm font-semibold text-zinc-400 hover:text-white hover:bg-zinc-800 rounded-md transition cursor-pointer",
                    "Close"
                }
                button {
                    r#type: "button",
                    disabled: *is_working.read() || files.read().is_empty(),
                    onclick: start,
                    class: "px-5 py-2 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-md text-sm font-bold transition cursor-pointer disabled:opacity-40",
                    if *is_working.read() {
                        if work_label.read().starts_with("Merging") { "Merging..." } else { "Remuxing..." }
                    } else if joining {
                        "Merge"
                    } else {
                        "Remux"
                    }
                }
            },
        }
    }
}

fn parse_timestamp_ms(s: &str) -> Option<u64> {
    let clean = s.trim().trim_matches(|c| c == '[' || c == ']' || c == '(' || c == ')' || c == '{' || c == '}').replace(',', ".");
    let parts: Vec<&str> = clean.split(':').collect();
    match parts.len() {
        3 => {
            let h: f64 = parts[0].parse().ok()?;
            let m: f64 = parts[1].parse().ok()?;
            let sec: f64 = parts[2].parse().ok()?;
            Some(((h * 3600.0 + m * 60.0 + sec) * 1000.0).round() as u64)
        }
        2 => {
            let m: f64 = parts[0].parse().ok()?;
            let sec: f64 = parts[1].parse().ok()?;
            Some(((m * 60.0 + sec) * 1000.0).round() as u64)
        }
        _ => None,
    }
}

pub fn parse_chapter_content(raw_content: &str) -> Option<(usize, String)> {
    let content = raw_content.trim_start_matches('\u{feff}');

    // 1. Check for FFmpeg metadata (;FFMETADATA1 or [CHAPTER])
    let ff_chap_count = content
        .lines()
        .filter(|l| l.trim().eq_ignore_ascii_case("[CHAPTER]"))
        .count();
    if ff_chap_count > 0 {
        // Clean out any [STREAM] blocks so audio/video stream tags are never mapped into chapters
        let mut clean = String::from(";FFMETADATA1\n\n");
        let mut in_chapter = false;
        for line in content.lines() {
            let t = line.trim();
            if t.eq_ignore_ascii_case("[CHAPTER]") {
                in_chapter = true;
                clean.push_str("[CHAPTER]\n");
            } else if t.starts_with('[') {
                in_chapter = false;
            } else if in_chapter {
                clean.push_str(line);
                clean.push('\n');
            }
        }
        return Some((ff_chap_count, clean));
    }

    // 2. Check for OGM format (CHAPTER01=... CHAPTER01NAME=...)
    let mut ogm_times: std::collections::BTreeMap<u32, u64> = std::collections::BTreeMap::new();
    let mut ogm_names: std::collections::BTreeMap<u32, String> = std::collections::BTreeMap::new();
    for line in content.lines() {
        let t = line.trim();
        if let Some((k, v)) = t.split_once('=') {
            let ku = k.trim().to_ascii_uppercase();
            if ku.starts_with("CHAPTER") {
                if ku.ends_with("NAME") {
                    let num_str = ku.trim_start_matches("CHAPTER").trim_end_matches("NAME").trim();
                    if let Ok(n) = num_str.parse::<u32>() {
                        ogm_names.insert(n, v.trim().to_string());
                    }
                } else {
                    let num_str = ku.trim_start_matches("CHAPTER").trim();
                    if let Ok(n) = num_str.parse::<u32>() {
                        if let Some(ms) = parse_timestamp_ms(v.trim()) {
                            ogm_times.insert(n, ms);
                        }
                    }
                }
            }
        }
    }
    if !ogm_times.is_empty() {
        let mut entries: Vec<(u64, String)> = Vec::new();
        for (num, ms) in &ogm_times {
            let name = ogm_names.get(num).cloned().unwrap_or_else(|| format!("Chapter {}", num));
            entries.push((*ms, name));
        }
        entries.sort_by_key(|e| e.0);
        let mut out = String::from(";FFMETADATA1\n\n");
        let count = entries.len();
        for (i, (start_ms, title)) in entries.iter().enumerate() {
            let end_ms = if i + 1 < count {
                entries[i + 1].0
            } else {
                start_ms + 10_000
            };
            out.push_str(&format!(
                "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n\n",
                start_ms, end_ms, title
            ));
        }
        return Some((count, out));
    }

    // 3. Matroska XML chapters format (<ChapterAtom>, <ChapterTimeStart>, <ChapterString>)
    if content.contains("<ChapterAtom>") || content.contains("<ChapterTimeStart>") {
        let mut entries: Vec<(u64, String)> = Vec::new();
        let mut cur_time: Option<u64> = None;
        let mut cur_name: Option<String> = None;
        for line in content.lines() {
            let t = line.trim();
            if let Some(s) = t.strip_prefix("<ChapterTimeStart>").and_then(|r| r.strip_suffix("</ChapterTimeStart>")) {
                cur_time = parse_timestamp_ms(s);
            } else if let Some(s) = t.strip_prefix("<ChapterString>").and_then(|r| r.strip_suffix("</ChapterString>")) {
                cur_name = Some(s.to_string());
            } else if t.contains("</ChapterAtom>") {
                if let Some(time) = cur_time.take() {
                    let name = cur_name.take().unwrap_or_else(|| format!("Chapter {}", entries.len() + 1));
                    entries.push((time, name));
                }
            }
        }
        if !entries.is_empty() {
            entries.sort_by_key(|e| e.0);
            let mut out = String::from(";FFMETADATA1\n\n");
            let count = entries.len();
            for (i, (start_ms, title)) in entries.iter().enumerate() {
                let end_ms = if i + 1 < count {
                    entries[i + 1].0
                } else {
                    start_ms + 10_000
                };
                out.push_str(&format!(
                    "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n\n",
                    start_ms, end_ms, title
                ));
            }
            return Some((count, out));
        }
    }

    // 4. CUE Sheet format (TRACK 01 AUDIO, TITLE "...", INDEX 01 mm:ss:ff)
    if content.contains("INDEX 01") {
        let mut entries: Vec<(u64, String)> = Vec::new();
        let mut cur_title = String::new();
        for line in content.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("TITLE ") {
                cur_title = rest.trim().trim_matches('"').to_string();
            } else if let Some(rest) = t.strip_prefix("INDEX 01 ") {
                let time_str = rest.trim();
                let parts: Vec<&str> = time_str.split(':').collect();
                if parts.len() == 3 {
                    if let (Ok(m), Ok(s), Ok(f)) = (parts[0].parse::<f64>(), parts[1].parse::<f64>(), parts[2].parse::<f64>()) {
                        let ms = ((m * 60.0 + s + f / 75.0) * 1000.0).round() as u64;
                        let title = if cur_title.is_empty() {
                            format!("Chapter {}", entries.len() + 1)
                        } else {
                            cur_title.clone()
                        };
                        entries.push((ms, title));
                        cur_title.clear();
                    }
                }
            }
        }
        if !entries.is_empty() {
            entries.sort_by_key(|e| e.0);
            let mut out = String::from(";FFMETADATA1\n\n");
            let count = entries.len();
            for (i, (start_ms, title)) in entries.iter().enumerate() {
                let end_ms = if i + 1 < count {
                    entries[i + 1].0
                } else {
                    start_ms + 10_000
                };
                out.push_str(&format!(
                    "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n\n",
                    start_ms, end_ms, title
                ));
            }
            return Some((count, out));
        }
    }

    // 5. Timestamp-based plain text lines (e.g. "00:00:00 Intro", "00:02:15 - Part 1", "0:00 Intro", "Intro - 00:00")
    let mut entries: Vec<(u64, String)> = Vec::new();
    for line in content.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("//") {
            continue;
        }
        let words: Vec<&str> = t.split_whitespace().collect();
        if words.is_empty() { continue; }

        // Check if first word is a timestamp (e.g. "00:00:00 Intro" or "[00:00:00] Intro")
        if let Some(ms) = parse_timestamp_ms(words[0]) {
            let title = words[1..].join(" ").trim_start_matches(['-', ':', ' ']).trim().to_string();
            let final_title = if title.is_empty() { format!("Chapter {}", entries.len() + 1) } else { title };
            entries.push((ms, final_title));
            continue;
        }

        // Check if second word is a timestamp (e.g. "1. 00:00:00 Intro" or "1 - 00:00 Intro")
        if words.len() >= 2 {
            if let Some(ms) = parse_timestamp_ms(words[1]) {
                let title = words[2..].join(" ").trim_start_matches(['-', ':', ' ']).trim().to_string();
                let final_title = if title.is_empty() { format!("Chapter {}", entries.len() + 1) } else { title };
                entries.push((ms, final_title));
                continue;
            }
        }

        // Check if last word is a timestamp (e.g. "Intro 00:00:00" or "Intro - [00:02:15]")
        if let Some(last) = words.last() {
            if let Some(ms) = parse_timestamp_ms(last) {
                let title = words[..words.len() - 1].join(" ").trim_end_matches(['-', ':', ' ']).trim().to_string();
                let final_title = if title.is_empty() { format!("Chapter {}", entries.len() + 1) } else { title };
                entries.push((ms, final_title));
                continue;
            }
        }
    }
    if !entries.is_empty() {
        entries.sort_by_key(|e| e.0);
        let mut out = String::from(";FFMETADATA1\n\n");
        let count = entries.len();
        for (i, (start_ms, title)) in entries.iter().enumerate() {
            let end_ms = if i + 1 < count {
                entries[i + 1].0
            } else {
                start_ms + 10_000
            };
            out.push_str(&format!(
                "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n\n",
                start_ms, end_ms, title
            ));
        }
        return Some((count, out));
    }

    None
}

pub fn parse_chapter_file(path: &std::path::Path) -> Option<(usize, String)> {
    let bytes = std::fs::read(path).ok()?;
    let content = if bytes.starts_with(&[0xFF, 0xFE]) {
        // UTF-16 LE
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        // UTF-16 BE
        let u16s: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&u16s)
    } else {
        String::from_utf8_lossy(&bytes).to_string()
    };
    parse_chapter_content(&content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_chapter_ffmetadata() {
        let sample = ";FFMETADATA1\ntitle=Test Video\n\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=10000\ntitle=Intro\n\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=10000\nEND=25000\ntitle=Outro\n";
        let res = parse_chapter_content(sample);
        assert!(res.is_some());
        let (count, meta) = res.unwrap();
        assert_eq!(count, 2);
        assert!(meta.contains("[CHAPTER]"));
        assert!(meta.contains("title=Intro"));
    }

    #[test]
    fn test_parse_chapter_ogm() {
        let sample = "CHAPTER01=00:00:00.000\nCHAPTER01NAME=Opening\nCHAPTER02=00:01:30.500\nCHAPTER02NAME=Episode\n";
        let res = parse_chapter_content(sample);
        assert!(res.is_some());
        let (count, meta) = res.unwrap();
        assert_eq!(count, 2);
        assert!(meta.contains(";FFMETADATA1"));
        assert!(meta.contains("START=0"));
        assert!(meta.contains("title=Opening"));
        assert!(meta.contains("START=90500"));
        assert!(meta.contains("title=Episode"));
    }

    #[test]
    fn test_parse_chapter_timestamps() {
        let sample = "00:00:00 Intro\n01:15 - Main Feature\n02:30:10 Credits\n";
        let res = parse_chapter_content(sample);
        assert!(res.is_some());
        let (count, meta) = res.unwrap();
        assert_eq!(count, 3);
        assert!(meta.contains("title=Intro"));
        assert!(meta.contains("title=Main Feature"));
        assert!(meta.contains("title=Credits"));
    }

    #[test]
    fn test_parse_chapter_xml() {
        let sample = r#"
        <Chapters>
          <EditionEntry>
            <ChapterAtom>
              <ChapterTimeStart>00:00:00.000000000</ChapterTimeStart>
              <ChapterDisplay>
                <ChapterString>Part 1</ChapterString>
              </ChapterDisplay>
            </ChapterAtom>
            <ChapterAtom>
              <ChapterTimeStart>00:05:00.000000000</ChapterTimeStart>
              <ChapterDisplay>
                <ChapterString>Part 2</ChapterString>
              </ChapterDisplay>
            </ChapterAtom>
          </EditionEntry>
        </Chapters>
        "#;
        let res = parse_chapter_content(sample);
        assert!(res.is_some());
        let (count, meta) = res.unwrap();
        assert_eq!(count, 2);
        assert!(meta.contains("title=Part 1"));
        assert!(meta.contains("title=Part 2"));
    }
}

#[cfg(test)]
mod remux_tests {
    use super::*;

    #[test]
    fn test_remux_error_says_what_to_do() {
        let output = "[mp4 @ 0x1] Could not find tag for codec prores in stream #0, codec not currently supported in container\nError opening output files: Invalid argument";
        let e = explain_remux_error(output, "mp4", &["mov", "mkv"]);
        assert_eq!(e.title, "ProRes video can't go into MP4 without re-encoding");
        assert_eq!(e.advice.unwrap(), "Choose .mov or .mkv as the container. If you need MP4, export the video in the Export window with Full re-encode.");
        assert_eq!(e.output, ""); // explained, so no FFmpeg text

        let e = explain_remux_error("Could not find tag for codec wmav2 in stream #1, codec not", "mp4", &["mkv"]);
        assert_eq!(e.title, "WMA sound can't go into MP4 without re-encoding");
        assert!(e.advice.unwrap().contains("only the sound is converted"));

        let e = explain_remux_error("No space left on device", "mp4", &[]);
        assert_eq!(e.title, "FFmpeg couldn't save this video as MP4");
        assert_eq!(e.advice, None);
        assert_eq!(e.output, "No space left on device");
    }

    #[test]
    fn test_remux_catches_unusable_ts() {
        let output = "[mpegts @ 0x1] Stream 0, codec prores, is muxed as a private data stream and may not be recognized upon reading.";
        assert!(is_unusable_ts(output));
        assert_eq!(codec_that_does_not_fit(output), Some(("prores".to_string(), true)));
    }
}

#[cfg(test)]
mod export_error_tests {
    use super::explain_export_error;

    #[test]
    fn known_reasons_get_a_clear_message() {
        let log = "[mp4 @ 0x1] Could not find tag for codec prores in stream #0, codec not currently supported in container";
        let text = explain_export_error(log, "mp4").unwrap();
        assert!(text.starts_with("ProRes video can't go into MP4"), "{}", text);
        assert!(text.contains("Choose MKV"), "{}", text);
        assert_eq!(explain_export_error("No space left on device", "mp4"), None);
    }
}
