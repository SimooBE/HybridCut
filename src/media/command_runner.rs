//! Runs commands from the command history again (one command, or every step of an export), after
//! the user edited them. Only FFmpeg and ffprobe run, with HybridCut's own copies, and never through
//! a shell: a command is split into arguments and started directly, so `&&`, `|`, `>` and the like
//! are refused instead of doing anything.

use crate::media::command_log::{self, FfmpegCommandEntry, HelperFile};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq)]
pub struct RunStep {
    pub title: String,
    /// "ffmpeg" or "ffprobe"
    pub program: String,
    pub args: Vec<String>,
    pub helper_files: Vec<HelperFile>,
}

/// Splits a command line the way the history writes it: spaces separate arguments, "double
/// quotes" group them, and \" inside quotes is a quote. Refuses shell operators outside quotes.
pub fn parse_command(text: &str) -> Result<(String, Vec<String>), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("The command is empty.".to_string());
    }
    let mut tokens: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '\\' && chars.peek() == Some(&'"') {
                cur.push('"');
                chars.next();
            } else if c == '"' {
                in_quotes = false;
            } else {
                cur.push(c);
            }
            continue;
        }
        match c {
            '"' => {
                in_quotes = true;
                has_token = true;
            }
            ' ' | '\t' => {
                if has_token {
                    tokens.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            '\r' | '\n' => {
                return Err("Run one command at a time: the text has more than one line.".to_string());
            }
            '&' | '|' | ';' | '<' | '>' | '`' => {
                return Err(format!(
                    "\"{}\" isn't allowed: only a single FFmpeg or ffprobe command can run here.",
                    c
                ));
            }
            _ => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if in_quotes {
        return Err("A quote is not closed.".to_string());
    }
    if has_token {
        tokens.push(cur);
    }
    if tokens.is_empty() {
        return Err("The command is empty.".to_string());
    }
    let program = program_name(&tokens[0])
        .ok_or_else(|| "Only FFmpeg and ffprobe commands can run here.".to_string())?;
    Ok((program, tokens[1..].to_vec()))
}

/// "ffmpeg" / "ffprobe" for a program name or path (with or without .exe), else None.
fn program_name(first: &str) -> Option<String> {
    // Both slash kinds, so a Windows path also works on Mac and Linux.
    let base = first
        .trim_matches('"')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_lowercase();
    let base = base.strip_suffix(".exe").unwrap_or(&base).to_string();
    match base.as_str() {
        "ffmpeg" | "ffprobe" => Some(base),
        _ => None,
    }
}

/// The step for a history entry, using `edited` when the user changed the command.
pub fn step_from_entry(entry: &FfmpegCommandEntry, edited: Option<&str>) -> Result<RunStep, String> {
    let title = entry.tool_name.clone().unwrap_or_else(|| entry.tool.clone());
    let (program, args) = match edited {
        Some(text) if text.trim() != entry.command.trim() => parse_command(text)?,
        _ => {
            let program = entry
                .binary
                .as_deref()
                .and_then(program_name)
                .or_else(|| program_name(entry.command.split_whitespace().next().unwrap_or("")))
                .ok_or_else(|| "Only FFmpeg and ffprobe commands can run here.".to_string())?;
            (program, entry.args.clone())
        }
    };
    Ok(RunStep { title, program, args, helper_files: entry.helper_files.clone() })
}

/// The file a step writes: its last argument, unless that's an option or a pipe.
pub fn step_output(step: &RunStep) -> Option<String> {
    if step.program != "ffmpeg" {
        return None;
    }
    let last = step.args.last()?;
    let prev = step.args.len().checked_sub(2).and_then(|i| step.args.get(i));
    if last.starts_with('-') || last.starts_with("pipe:") || prev.map(|p| p.starts_with('-') && !is_flag(p)).unwrap_or(false) {
        return None;
    }
    Some(last.clone())
}

/// Options that take no value, so an argument after them is not their value.
fn is_flag(opt: &str) -> bool {
    matches!(opt, "-y" | "-n" | "-hide_banner" | "-an" | "-vn" | "-sn" | "-dn" | "-copyts" | "-shortest" | "-nostdin" | "-nostats")
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunCheck {
    /// Input files that don't exist and that no earlier step creates.
    pub missing: Vec<String>,
    /// The final output file, when it already exists (it will be replaced).
    pub overwrite: Option<String>,
}

/// Checks the steps before running them.
pub fn check_steps(steps: &[RunStep]) -> RunCheck {
    let mut created: Vec<String> = Vec::new();
    let mut check = RunCheck::default();
    for step in steps {
        for h in &step.helper_files {
            created.push(norm(&h.path));
        }
        let mut i = 0;
        while i < step.args.len() {
            if step.args[i] == "-i" {
                if let Some(input) = step.args.get(i + 1) {
                    let is_local = !input.contains("://") && !input.starts_with("pipe:") && input != "-";
                    let lavfi = i >= 2 && step.args[i - 2] == "-f" && step.args[i - 1] == "lavfi";
                    if is_local && !lavfi && !created.contains(&norm(input)) && !Path::new(input).exists() {
                        check.missing.push(input.clone());
                    }
                }
                i += 2;
            } else {
                i += 1;
            }
        }
        if let Some(out) = step_output(step) {
            created.push(norm(&out));
        }
    }
    if let Some(out) = steps.last().and_then(step_output) {
        if Path::new(&out).exists() {
            check.overwrite = Some(out);
        }
    }
    check
}

fn norm(p: &str) -> String {
    p.replace('/', "\\").to_lowercase()
}

/// Runs the steps in order and stops at the first failure. Each step shows in the command history
/// (grouped under `label`). Temporary files made along the way are removed afterwards; the final
/// output is kept. Returns the final output path, if any.
pub fn run_steps(label: &str, steps: Vec<RunStep>, stop: Arc<AtomicBool>) -> Result<Option<String>, String> {
    let _group = command_log::GroupGuard::begin(label.to_string());
    let temp_dir = norm(&std::env::temp_dir().to_string_lossy());
    let mut temp_files: Vec<PathBuf> = Vec::new();
    let final_output = steps.last().and_then(step_output);

    let result = (|| -> Result<Option<String>, String> {
        for step in &steps {
            if stop.load(Ordering::Relaxed) {
                return Err("Stopped.".to_string());
            }
            for h in &step.helper_files {
                let p = PathBuf::from(&h.path);
                if let Some(parent) = p.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                std::fs::write(&p, &h.content).map_err(|e| format!("Couldn't write {}: {}", h.path, e))?;
                command_log::note_helper_file(&p, &h.content);
                temp_files.push(p);
            }
            let output = step_output(step);
            if let Some(out) = output.as_ref() {
                if Some(out) != final_output.as_ref() && norm(out).starts_with(&temp_dir) {
                    temp_files.push(PathBuf::from(out));
                }
            }
            run_one(step, output, &stop)?;
        }
        Ok(final_output.clone())
    })();

    for f in temp_files {
        let _ = std::fs::remove_file(f);
    }
    result
}

fn run_one(step: &RunStep, output: Option<String>, stop: &Arc<AtomicBool>) -> Result<(), String> {
    let bin = crate::media::bin_resolver::resolve_binary(&step.program);
    let id = command_log::start_command(&step.title, &bin.to_string_lossy(), &step.args, output);
    let mut cmd = std::process::Command::new(&bin);
    cmd.args(&step.args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("Couldn't start {}: {}", step.program, e);
            command_log::fail_command(&id, &msg, None);
            return Err(msg);
        }
    };
    // Read the log on another thread so a full pipe never blocks FFmpeg.
    let mut stderr = child.stderr.take();
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(e) = stderr.as_mut() {
            let _ = e.read_to_string(&mut text);
        }
        text
    });
    let status = loop {
        if stop.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = reader.join();
            command_log::fail_command(&id, "Stopped.", None);
            return Err("Stopped.".to_string());
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(e) => {
                let msg = e.to_string();
                command_log::fail_command(&id, &msg, None);
                return Err(msg);
            }
        }
    };
    let log = reader.join().unwrap_or_default();
    if status.success() {
        command_log::complete_command(&id, None);
        Ok(())
    } else {
        let msg = if log.trim().is_empty() { format!("{} exited with {}", step.program, status) } else { log };
        command_log::fail_command(&id, &msg, None);
        Err(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_history_commands() {
        let (p, a) = parse_command(r#"ffmpeg -y -i "C:\My Videos\a b.mp4" -c copy "C:\out \"x\".mp4""#).unwrap();
        assert_eq!(p, "ffmpeg");
        assert_eq!(a, vec!["-y", "-i", r"C:\My Videos\a b.mp4", "-c", "copy", r#"C:\out "x".mp4"#]);
        let (p, _) = parse_command(r#""C:\tools\ffprobe.exe" -i x.mp4"#).unwrap();
        assert_eq!(p, "ffprobe");
    }

    #[test]
    fn refuses_shell_and_other_programs() {
        assert!(parse_command("ffmpeg -i a.mp4 b.mp4 && del a.mp4").is_err());
        assert!(parse_command("ffmpeg -i a.mp4 b.mp4 > log.txt").is_err());
        assert!(parse_command("cmd /c dir").is_err());
        assert!(parse_command("ffmpeg -i a.mp4\nffmpeg -i b.mp4").is_err());
        // Inside quotes they are just characters.
        assert!(parse_command(r#"ffmpeg -i "a & b.mp4" out.mp4"#).is_ok());
    }

    #[test]
    fn finds_output() {
        let s = RunStep {
            title: "t".into(),
            program: "ffmpeg".into(),
            args: vec!["-y".into(), "-i".into(), "a.mp4".into(), "-progress".into(), "pipe:1".into(), "out.mp4".into()],
            helper_files: vec![],
        };
        assert_eq!(step_output(&s), Some("out.mp4".into()));
    }
}
