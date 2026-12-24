use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FfmpegCommandEntry {
    pub id: String,
    pub timestamp: u64,
    pub tool: String,
    #[serde(rename = "toolName", skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    pub command: String,
    pub args: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary: Option<String>,
    pub status: String, // "running", "completed", "failed"
    #[serde(rename = "durationMs", skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    #[serde(rename = "startTime", skip_serializing_if = "Option::is_none")]
    pub start_time: Option<u64>,
    #[serde(rename = "formattedTime")]
    pub formatted_time: String,
    #[serde(rename = "outputFile", skip_serializing_if = "Option::is_none")]
    pub output_file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(rename = "outputSummary", skip_serializing_if = "Option::is_none")]
    pub output_summary: Option<String>,
    /// Commands of one export share a group (see `GroupGuard`), so they can be shown and re-run together.
    #[serde(rename = "groupId", default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    #[serde(rename = "groupLabel", default, skip_serializing_if = "Option::is_none")]
    pub group_label: Option<String>,
    /// Files HybridCut wrote for this command (e.g. a concat list), so a re-run can write them again.
    #[serde(rename = "helperFiles", default, skip_serializing_if = "Vec::is_empty")]
    pub helper_files: Vec<HelperFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct HelperFile {
    pub path: String,
    pub content: String,
}

thread_local! {
    static CURRENT_GROUP: std::cell::RefCell<Option<(String, String)>> = const { std::cell::RefCell::new(None) };
    static PENDING_HELPERS: std::cell::RefCell<Vec<HelperFile>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// While alive, commands started on this thread belong to one group (e.g. one export).
pub struct GroupGuard;

impl GroupGuard {
    pub fn begin(label: String) -> Self {
        let id = format!("grp-{}-{}", now_millis(), rand_suffix());
        CURRENT_GROUP.with(|g| *g.borrow_mut() = Some((id, label)));
        GroupGuard
    }
}

impl Drop for GroupGuard {
    fn drop(&mut self) {
        CURRENT_GROUP.with(|g| *g.borrow_mut() = None);
        PENDING_HELPERS.with(|p| p.borrow_mut().clear());
    }
}

/// Records a file HybridCut wrote for the next command started on this thread.
pub fn note_helper_file(path: &Path, content: &str) {
    PENDING_HELPERS.with(|p| {
        p.borrow_mut().push(HelperFile {
            path: path.to_string_lossy().to_string(),
            content: content.to_string(),
        })
    });
}

fn current_group() -> (Option<String>, Option<String>) {
    CURRENT_GROUP.with(|g| match g.borrow().as_ref() {
        Some((id, label)) => (Some(id.clone()), Some(label.clone())),
        None => (None, None),
    })
}

#[cfg(windows)]
pub fn get_local_time_string() -> String {
    #[repr(C)]
    struct SystemTimeWin {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    extern "system" {
        fn GetLocalTime(lp: *mut SystemTimeWin);
    }
    let mut st = SystemTimeWin {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    unsafe { GetLocalTime(&mut st) };
    let hour = st.hour;
    let am_pm = if hour >= 12 { "PM" } else { "AM" };
    let display_hour = if hour == 0 {
        12
    } else if hour > 12 {
        hour - 12
    } else {
        hour
    };
    format!("{}:{:02}:{:02} {}", display_hour, st.minute, st.second, am_pm)
}

#[cfg(not(windows))]
pub fn get_local_time_string() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let sec = now % 60;
    let min = (now / 60) % 60;
    let hour = (now / 3600) % 24;
    let am_pm = if hour >= 12 { "PM" } else { "AM" };
    let display_hour = if hour == 0 {
        12
    } else if hour > 12 {
        hour - 12
    } else {
        hour
    };
    format!("{}:{:02}:{:02} {}", display_hour, min, sec, am_pm)
}

pub fn format_ffmpeg_command(binary: &str, args: &[String]) -> String {
    let mut bin_name = "ffmpeg".to_string();
    if !binary.is_empty() {
        let p = Path::new(binary);
        let base = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if base.starts_with("ffprobe") {
            bin_name = "ffprobe".to_string();
        } else if base.starts_with("ffmpeg") {
            bin_name = "ffmpeg".to_string();
        } else if binary.contains(' ') && !binary.starts_with('"') {
            bin_name = format!("\"{}\"", binary);
        } else {
            bin_name = binary.to_string();
        }
    }

    let formatted_args: Vec<String> = args
        .iter()
        .map(|arg| {
            if arg.chars().any(|c| {
                matches!(
                    c,
                    ' ' | '\t'
                        | '\n'
                        | '"'
                        | '\''
                        | '$'
                        | '`'
                        | '\\'
                        | '*'
                        | '?'
                        | '#'
                        | '&'
                        | '|'
                        | ';'
                        | '>'
                        | '<'
                        | '~'
                        | '('
                        | ')'
                )
            }) {
                format!("\"{}\"", arg.replace('"', "\\\""))
            } else {
                arg.clone()
            }
        })
        .collect();

    if formatted_args.is_empty() {
        bin_name
    } else {
        format!("{} {}", bin_name, formatted_args.join(" "))
    }
}

struct CommandHistoryManager {
    commands: Vec<FfmpegCommandEntry>,
    start_times: HashMap<String, u64>,
}

impl CommandHistoryManager {
    fn new() -> Self {
        Self {
            commands: Vec::new(),
            start_times: HashMap::new(),
        }
    }
}

static COMMAND_HISTORY: OnceLock<Mutex<CommandHistoryManager>> = OnceLock::new();
static COMMAND_VERSION: AtomicU64 = AtomicU64::new(0);

fn get_manager() -> &'static Mutex<CommandHistoryManager> {
    COMMAND_HISTORY.get_or_init(|| Mutex::new(CommandHistoryManager::new()))
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn rand_suffix() -> String {
    static COUNTER: AtomicU32 = AtomicU32::new(100);
    let val = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{:x}", val)
}

pub fn start_command(
    tool: &str,
    binary: &str,
    args: &[String],
    output_file: Option<String>,
) -> String {
    let now = now_millis();
    let id = format!("cmd-{}-{}", now, rand_suffix());
    let full_command = format_ffmpeg_command(binary, args);
    let formatted_time = get_local_time_string();
    let (group_id, group_label) = current_group();
    let helper_files = PENDING_HELPERS.with(|p| std::mem::take(&mut *p.borrow_mut()));

    let entry = FfmpegCommandEntry {
        id: id.clone(),
        timestamp: now,
        tool: tool.to_string(),
        tool_name: Some(tool.to_string()),
        command: full_command,
        args: args.to_vec(),
        binary: if binary.is_empty() {
            None
        } else {
            Some(binary.to_string())
        },
        status: "running".to_string(),
        duration_ms: None,
        start_time: Some(now),
        formatted_time,
        output_file,
        error: None,
        output_summary: None,
        group_id,
        group_label,
        helper_files,
    };

    if let Ok(mut mgr) = get_manager().lock() {
        mgr.start_times.insert(id.clone(), now);
        mgr.commands.push(entry);
        if mgr.commands.len() > 200 {
            mgr.commands.remove(0);
        }
    }
    COMMAND_VERSION.fetch_add(1, Ordering::SeqCst);
    id
}

pub fn complete_command(id: &str, output_summary: Option<String>) {
    let now = now_millis();
    if let Ok(mut mgr) = get_manager().lock() {
        let start_time = mgr.start_times.remove(id);
        if let Some(entry) = mgr.commands.iter_mut().find(|c| c.id == id) {
            let start = start_time.unwrap_or(entry.timestamp);
            entry.duration_ms = Some(now.saturating_sub(start));
            entry.status = "completed".to_string();
            if let Some(summary) = output_summary {
                entry.output_summary = Some(summary);
            }
        }
    }
    COMMAND_VERSION.fetch_add(1, Ordering::SeqCst);
}

pub fn fail_command(id: &str, error: &str, output_summary: Option<String>) {
    let now = now_millis();
    if let Ok(mut mgr) = get_manager().lock() {
        let start_time = mgr.start_times.remove(id);
        if let Some(entry) = mgr.commands.iter_mut().find(|c| c.id == id) {
            let start = start_time.unwrap_or(entry.timestamp);
            entry.duration_ms = Some(now.saturating_sub(start));
            entry.status = "failed".to_string();
            let cleaned_error = crate::media::cutter::clean_ffmpeg_error(error);
            let short: String = cleaned_error.chars().take(2000).collect();
            crate::applog::log(&format!(
                "Command failed: {}\n  {}\n  {}",
                entry.tool_name.as_deref().unwrap_or(&entry.tool),
                entry.command,
                short.trim().replace('\n', "\n  ")
            ));
            entry.error = Some(cleaned_error);
            if let Some(summary) = output_summary {
                entry.output_summary = Some(crate::media::cutter::clean_ffmpeg_error(&summary));
            }
        }
    }
    COMMAND_VERSION.fetch_add(1, Ordering::SeqCst);
}

#[allow(dead_code)]
pub fn record_completed_command(
    tool: &str,
    binary: &str,
    args: &[String],
    duration_ms: u64,
    output_file: Option<String>,
    output_summary: Option<String>,
) -> String {
    let now = now_millis();
    let id = format!("cmd-{}-{}", now, rand_suffix());
    let full_command = format_ffmpeg_command(binary, args);
    let formatted_time = get_local_time_string();

    let entry = FfmpegCommandEntry {
        id: id.clone(),
        timestamp: now.saturating_sub(duration_ms),
        tool: tool.to_string(),
        tool_name: Some(tool.to_string()),
        command: full_command,
        args: args.to_vec(),
        binary: if binary.is_empty() {
            None
        } else {
            Some(binary.to_string())
        },
        status: "completed".to_string(),
        duration_ms: Some(duration_ms),
        start_time: Some(now.saturating_sub(duration_ms)),
        formatted_time,
        output_file,
        error: None,
        output_summary,
        group_id: current_group().0,
        group_label: current_group().1,
        helper_files: Vec::new(),
    };

    if let Ok(mut mgr) = get_manager().lock() {
        mgr.commands.push(entry);
        if mgr.commands.len() > 200 {
            mgr.commands.remove(0);
        }
    }
    COMMAND_VERSION.fetch_add(1, Ordering::SeqCst);
    id
}

pub fn get_all_commands() -> Vec<FfmpegCommandEntry> {
    if let Ok(mgr) = get_manager().lock() {
        let mut list = mgr.commands.clone();
        list.reverse();
        list
    } else {
        Vec::new()
    }
}

#[allow(dead_code)]
pub fn get_latest_command() -> Option<FfmpegCommandEntry> {
    if let Ok(mgr) = get_manager().lock() {
        mgr.commands.last().cloned()
    } else {
        None
    }
}

pub fn clear_all_commands() {
    if let Ok(mut mgr) = get_manager().lock() {
        mgr.commands.clear();
        mgr.start_times.clear();
    }
    COMMAND_VERSION.fetch_add(1, Ordering::SeqCst);
}

pub fn get_command_history_version() -> u64 {
    COMMAND_VERSION.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_ffmpeg_command() {
        let bin = "ffmpeg";
        let args = vec![
            "-ss".to_string(),
            "00:01:23.456".to_string(),
            "-i".to_string(),
            "C:\\Path With Space\\video.mp4".to_string(),
            "-c".to_string(),
            "copy".to_string(),
            "output.mp4".to_string(),
        ];
        let cmd = format_ffmpeg_command(bin, &args);
        assert!(cmd.contains("ffmpeg -ss 00:01:23.456 -i \"C:\\Path With Space\\video.mp4\" -c copy output.mp4"));
    }

    #[test]
    fn test_command_lifecycle() {
        clear_all_commands();
        assert_eq!(get_all_commands().len(), 0);

        let args = vec!["-i".to_string(), "input.mp4".to_string(), "out.mp4".to_string()];
        let id = start_command("Test Cut", "ffmpeg", &args, Some("out.mp4".to_string()));

        let list = get_all_commands();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, id);
        assert_eq!(list[0].tool, "Test Cut");
        assert_eq!(list[0].status, "running");

        complete_command(&id, Some("Exported out.mp4".to_string()));
        let list2 = get_all_commands();
        assert_eq!(list2.len(), 1);
        assert_eq!(list2[0].status, "completed");
        assert!(list2[0].duration_ms.is_some());
        assert_eq!(list2[0].output_summary, Some("Exported out.mp4".to_string()));

        let fail_id = start_command("Failing Tool", "ffmpeg", &args, None);
        fail_command(&fail_id, "Test error message", None);
        let list3 = get_all_commands();
        assert_eq!(list3.len(), 2);
        assert_eq!(list3[0].id, fail_id);
        assert_eq!(list3[0].status, "failed");
        assert_eq!(list3[0].error, Some("Test error message".to_string()));

        clear_all_commands();
        assert_eq!(get_all_commands().len(), 0);
    }
}
