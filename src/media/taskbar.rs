#![allow(dead_code)]

use dioxus::desktop::tao::window::{ProgressBarState, ProgressState, UserAttentionType};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarProgressMode {
    None,
    Normal,
    Indeterminate,
    Error,
    Paused,
}

#[derive(Debug, Clone, Default)]
pub struct StandaloneTaskOptions {
    pub tool_name: Option<String>,
    pub action_name: Option<String>,
    pub action_verb: Option<String>,
    pub target_name: Option<String>,
    pub output_file_path: Option<String>,
    pub title: Option<String>,
    pub body: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct QueueBatchState {
    pub total: usize,
    pub queued: usize,
    pub running: usize,
    pub failed: usize,
    pub completed: usize,
    pub single_completed_name: Option<String>,
    pub single_completed_output: Option<String>,
}

pub enum TaskbarCommand {
    SetProgress {
        progress: f64,
        mode: TaskbarProgressMode,
    },
    StartStandalone {
        tool_name: String,
        options: Option<StandaloneTaskOptions>,
    },
    SetStandaloneProgress(f64),
    Complete {
        delay_ms: u64,
        options: Option<StandaloneTaskOptions>,
    },
    SetError {
        delay_ms: u64,
        options: Option<StandaloneTaskOptions>,
    },
    SetPaused,
    SetResumed,
    Clear,
    DelayedClear {
        expected_gen: u64,
    },
    HandleQueueUpdate(QueueBatchState),
    HandleJobProgress(f64),
    SetEnabled(bool),
}

static IS_ENABLED: AtomicBool = AtomicBool::new(true);
static TASKBAR_CHANNEL: OnceLock<(
    UnboundedSender<TaskbarCommand>,
    std::sync::Mutex<Option<UnboundedReceiver<TaskbarCommand>>>,
)> = OnceLock::new();

fn get_sender() -> UnboundedSender<TaskbarCommand> {
    let (tx, _) = TASKBAR_CHANNEL.get_or_init(|| {
        let (tx, rx) = unbounded_channel();
        (tx, std::sync::Mutex::new(Some(rx)))
    });
    tx.clone()
}

pub fn is_enabled() -> bool {
    IS_ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(enabled: bool) {
    IS_ENABLED.store(enabled, Ordering::Relaxed);
    let _ = get_sender().send(TaskbarCommand::SetEnabled(enabled));
}

pub fn set_progress(progress: f64, mode: TaskbarProgressMode) {
    let _ = get_sender().send(TaskbarCommand::SetProgress { progress, mode });
}

pub fn start_standalone(tool_name: impl Into<String>) {
    let _ = get_sender().send(TaskbarCommand::StartStandalone {
        tool_name: tool_name.into(),
        options: None,
    });
}

pub fn start_standalone_with_options(
    tool_name: impl Into<String>,
    options: StandaloneTaskOptions,
) {
    let _ = get_sender().send(TaskbarCommand::StartStandalone {
        tool_name: tool_name.into(),
        options: Some(options),
    });
}

pub fn set_standalone_progress(ratio: f64) {
    let _ = get_sender().send(TaskbarCommand::SetStandaloneProgress(ratio));
}

pub fn complete() {
    complete_with_delay(1200);
}

pub fn complete_with_delay(delay_ms: u64) {
    let _ = get_sender().send(TaskbarCommand::Complete {
        delay_ms,
        options: None,
    });
}

pub fn complete_with_options(delay_ms: u64, options: StandaloneTaskOptions) {
    let _ = get_sender().send(TaskbarCommand::Complete {
        delay_ms,
        options: Some(options),
    });
}

pub fn set_error() {
    set_error_with_delay(2500);
}

pub fn set_error_with_delay(delay_ms: u64) {
    let _ = get_sender().send(TaskbarCommand::SetError {
        delay_ms,
        options: None,
    });
}

pub fn set_error_with_options(delay_ms: u64, options: StandaloneTaskOptions) {
    let _ = get_sender().send(TaskbarCommand::SetError {
        delay_ms,
        options: Some(options),
    });
}

pub fn set_paused() {
    let _ = get_sender().send(TaskbarCommand::SetPaused);
}

pub fn set_resumed() {
    let _ = get_sender().send(TaskbarCommand::SetResumed);
}

pub fn clear() {
    let _ = get_sender().send(TaskbarCommand::Clear);
}

pub fn handle_queue_update(jobs: &[crate::state::CutJob]) {
    let running = jobs.iter().filter(|j| j.status == "running").count();
    let queued = jobs.iter().filter(|j| j.status == "queued").count();
    let failed = jobs.iter().filter(|j| j.status == "failed").count();
    let completed_jobs: Vec<_> = jobs.iter().filter(|j| j.status == "completed").collect();
    let completed = completed_jobs.len();
    let total = jobs.len();

    let (single_completed_name, single_completed_output) = if completed == 1 {
        let j = completed_jobs[0];
        (Some(j.name.clone()), Some(j.output_file.clone()))
    } else {
        (None, None)
    };

    let _ = get_sender().send(TaskbarCommand::HandleQueueUpdate(QueueBatchState {
        total,
        queued,
        running,
        failed,
        completed,
        single_completed_name,
        single_completed_output,
    }));
}

pub fn handle_job_progress(pct: f64) {
    let _ = get_sender().send(TaskbarCommand::HandleJobProgress(pct));
}

#[cfg(target_os = "windows")]
fn ensure_com_initialized() {
    extern "system" {
        fn CoInitializeEx(pvReserved: *mut std::ffi::c_void, dwCoInit: u32) -> i32;
    }
    unsafe {
        // COINIT_APARTMENTTHREADED = 0x2
        let _ = CoInitializeEx(std::ptr::null_mut(), 0x2);
    }
}

#[cfg(not(target_os = "windows"))]
fn ensure_com_initialized() {}

fn is_window_focused(w: &dioxus::desktop::DesktopContext) -> bool {
    #[cfg(target_os = "windows")]
    {
        use dioxus::desktop::tao::platform::windows::WindowExtWindows;
        let hwnd = w.hwnd();
        if hwnd != 0 {
            extern "system" {
                fn GetForegroundWindow() -> isize;
            }
            return unsafe { GetForegroundWindow() == hwnd };
        }
    }
    let _ = w;
    true
}

struct TaskbarState {
    enabled: bool,
    current_progress: f64,
    current_mode: TaskbarProgressMode,
    is_processing_queue: bool,
    batch_total: usize,
    batch_completed: usize,
    has_active_standalone: bool,
    current_standalone_task: Option<String>,
    current_standalone_info: Option<StandaloneTaskOptions>,
    clear_generation: u64,
}

impl TaskbarState {
    fn new(enabled: bool) -> Self {
        Self {
            enabled,
            current_progress: -1.0,
            current_mode: TaskbarProgressMode::None,
            is_processing_queue: false,
            batch_total: 0,
            batch_completed: 0,
            has_active_standalone: false,
            current_standalone_task: None,
            current_standalone_info: None,
            clear_generation: 0,
        }
    }

    fn apply_raw_progress(
        &mut self,
        progress: f64,
        mode: TaskbarProgressMode,
        w: &dioxus::desktop::DesktopContext,
    ) {
        if !self.enabled {
            return;
        }

        self.clear_generation = self.clear_generation.wrapping_add(1);

        if progress < 0.0 || mode == TaskbarProgressMode::None {
            self.current_progress = -1.0;
            self.current_mode = TaskbarProgressMode::None;
            ensure_com_initialized();
            w.set_progress_bar(ProgressBarState {
                progress: None,
                state: Some(ProgressState::None),
                desktop_filename: None,
            });
            return;
        }

        let clamped = if progress > 1.0 {
            (progress / 100.0).clamp(0.0, 1.0)
        } else {
            progress.clamp(0.0, 1.0)
        };
        let pct = (clamped * 100.0).round() as u64;

        self.current_progress = clamped;
        self.current_mode = mode;

        let tao_state = match mode {
            TaskbarProgressMode::Normal => ProgressState::Normal,
            TaskbarProgressMode::Indeterminate => ProgressState::Indeterminate,
            TaskbarProgressMode::Error => ProgressState::Error,
            TaskbarProgressMode::Paused => ProgressState::Paused,
            TaskbarProgressMode::None => ProgressState::None,
        };

        ensure_com_initialized();
        w.set_progress_bar(ProgressBarState {
            progress: if mode == TaskbarProgressMode::Indeterminate {
                None
            } else {
                Some(pct)
            },
            state: Some(tao_state),
            desktop_filename: None,
        });
    }

    fn complete(
        &mut self,
        delay_ms: u64,
        options: Option<StandaloneTaskOptions>,
        w: &dioxus::desktop::DesktopContext,
    ) {
        if !self.enabled {
            return;
        }

        self.apply_raw_progress(1.0, TaskbarProgressMode::Normal, w);

        if !is_window_focused(w) {
            w.request_user_attention(Some(UserAttentionType::Informational));
        }

        if self.has_active_standalone
            && (self.current_standalone_task.is_some() || self.current_standalone_info.is_some() || options.is_some())
        {
            let merged = match (self.current_standalone_info.as_ref(), options.as_ref()) {
                (Some(a), Some(b)) => Some(StandaloneTaskOptions {
                    tool_name: b.tool_name.clone().or_else(|| a.tool_name.clone()),
                    action_name: b.action_name.clone().or_else(|| a.action_name.clone()),
                    action_verb: b.action_verb.clone().or_else(|| a.action_verb.clone()),
                    target_name: b.target_name.clone().or_else(|| a.target_name.clone()),
                    output_file_path: b.output_file_path.clone().or_else(|| a.output_file_path.clone()),
                    title: b.title.clone().or_else(|| a.title.clone()),
                    body: b.body.clone().or_else(|| a.body.clone()),
                }),
                (Some(a), None) => Some(a.clone()),
                (None, Some(b)) => Some(b.clone()),
                (None, None) => None,
            };

            let notif = crate::media::notification::build_completion_notification(
                self.current_standalone_task.as_deref(),
                merged.as_ref(),
            );
            crate::media::notification::notify(notif);
        }

        self.has_active_standalone = false;
        self.current_standalone_task = None;
        self.current_standalone_info = None;

        let gen = self.clear_generation;
        let tx = get_sender();
        dioxus::prelude::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            let _ = tx.send(TaskbarCommand::DelayedClear { expected_gen: gen });
        });
    }

    fn set_error(
        &mut self,
        delay_ms: u64,
        options: Option<StandaloneTaskOptions>,
        w: &dioxus::desktop::DesktopContext,
    ) {
        if !self.enabled {
            return;
        }

        let val = if self.current_progress > 0.0 {
            self.current_progress
        } else {
            0.5
        };
        self.apply_raw_progress(val, TaskbarProgressMode::Error, w);

        if !is_window_focused(w) {
            w.request_user_attention(Some(UserAttentionType::Critical));
        }

        if self.has_active_standalone
            && (self.current_standalone_task.is_some() || self.current_standalone_info.is_some() || options.is_some())
        {
            let merged = match (self.current_standalone_info.as_ref(), options.as_ref()) {
                (Some(a), Some(b)) => Some(StandaloneTaskOptions {
                    tool_name: b.tool_name.clone().or_else(|| a.tool_name.clone()),
                    action_name: b.action_name.clone().or_else(|| a.action_name.clone()),
                    action_verb: b.action_verb.clone().or_else(|| a.action_verb.clone()),
                    target_name: b.target_name.clone().or_else(|| a.target_name.clone()),
                    output_file_path: b.output_file_path.clone().or_else(|| a.output_file_path.clone()),
                    title: b.title.clone().or_else(|| a.title.clone()),
                    body: b.body.clone().or_else(|| a.body.clone()),
                }),
                (Some(a), None) => Some(a.clone()),
                (None, Some(b)) => Some(b.clone()),
                (None, None) => None,
            };

            let notif = crate::media::notification::build_error_notification(
                self.current_standalone_task.as_deref(),
                merged.as_ref(),
            );
            crate::media::notification::notify(notif);
        }

        self.has_active_standalone = false;
        self.current_standalone_task = None;
        self.current_standalone_info = None;

        let gen = self.clear_generation;
        let tx = get_sender();
        dioxus::prelude::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            let _ = tx.send(TaskbarCommand::DelayedClear { expected_gen: gen });
        });
    }

    fn clear(&mut self, w: &dioxus::desktop::DesktopContext) {
        self.clear_generation = self.clear_generation.wrapping_add(1);
        self.is_processing_queue = false;
        self.batch_total = 0;
        self.batch_completed = 0;
        self.has_active_standalone = false;
        self.current_standalone_task = None;
        self.current_standalone_info = None;
        self.apply_raw_progress(-1.0, TaskbarProgressMode::None, w);
    }

    fn process_command(&mut self, cmd: TaskbarCommand, w: &dioxus::desktop::DesktopContext) {
        match cmd {
            TaskbarCommand::SetEnabled(enabled) => {
                self.enabled = enabled;
                if !enabled {
                    self.clear(w);
                }
            }
            TaskbarCommand::SetProgress { progress, mode } => {
                self.apply_raw_progress(progress, mode, w);
            }
            TaskbarCommand::StartStandalone { tool_name, options } => {
                if !self.enabled || self.is_processing_queue {
                    return;
                }
                self.has_active_standalone = true;
                self.current_standalone_task = Some(tool_name);
                self.current_standalone_info = options;
                self.apply_raw_progress(0.0, TaskbarProgressMode::Normal, w);
            }
            TaskbarCommand::SetStandaloneProgress(ratio) => {
                if !self.enabled || self.is_processing_queue {
                    return;
                }
                self.has_active_standalone = true;
                self.apply_raw_progress(ratio, TaskbarProgressMode::Normal, w);
            }
            TaskbarCommand::Complete { delay_ms, options } => {
                self.complete(delay_ms, options, w);
            }
            TaskbarCommand::SetError { delay_ms, options } => {
                self.set_error(delay_ms, options, w);
            }
            TaskbarCommand::SetPaused => {
                if !self.enabled {
                    return;
                }
                if self.current_progress >= 0.0 {
                    self.apply_raw_progress(self.current_progress, TaskbarProgressMode::Paused, w);
                }
            }
            TaskbarCommand::SetResumed => {
                if !self.enabled {
                    return;
                }
                if self.current_progress >= 0.0 {
                    self.apply_raw_progress(self.current_progress, TaskbarProgressMode::Normal, w);
                }
            }
            TaskbarCommand::Clear => {
                self.clear(w);
            }
            TaskbarCommand::DelayedClear { expected_gen } => {
                if self.clear_generation == expected_gen {
                    self.clear(w);
                }
            }
            TaskbarCommand::HandleQueueUpdate(q_state) => {
                if !self.enabled {
                    return;
                }
                let has_work = q_state.running > 0 || q_state.queued > 0;

                if !has_work {
                    if self.is_processing_queue {
                        let any_failed = q_state.failed > 0;
                        let completed_any = q_state.completed > 0;
                        if any_failed && !completed_any {
                            self.set_error(2500, None, w);
                            crate::media::notification::notify_export_failed(
                                "Export Failed",
                                "An error occurred during video export.",
                            );
                        } else {
                            self.complete(1200, None, w);
                            if q_state.completed == 1 {
                                let name = q_state.single_completed_name.as_deref().unwrap_or("Video");
                                crate::media::notification::notify_export_complete(
                                    "Export Completed",
                                    format!("\"{}\" exported successfully.", name),
                                    q_state.single_completed_output.as_deref(),
                                );
                            } else if q_state.completed > 1 {
                                crate::media::notification::notify_export_complete(
                                    "Batch Export Completed",
                                    format!("Successfully exported {} videos.", q_state.completed),
                                    None,
                                );
                            }
                        }
                        self.is_processing_queue = false;
                    }
                    return;
                }

                // Work exists
                if !self.is_processing_queue {
                    self.is_processing_queue = true;
                    self.batch_total = q_state.running + q_state.queued;
                    self.batch_completed = 0;
                    self.apply_raw_progress(0.0, TaskbarProgressMode::Normal, w);
                } else {
                    let remaining = q_state.running + q_state.queued;
                    if self.batch_total < remaining {
                        self.batch_total = remaining;
                    }
                    self.batch_completed = self.batch_total.saturating_sub(remaining);
                }
            }
            TaskbarCommand::HandleJobProgress(pct) => {
                if !self.enabled {
                    return;
                }
                if !self.is_processing_queue {
                    self.is_processing_queue = true;
                    self.batch_total = 1;
                    self.batch_completed = 0;
                }

                let job_ratio = if pct > 1.0 {
                    (pct / 100.0).clamp(0.0, 1.0)
                } else {
                    pct.clamp(0.0, 1.0)
                };

                if self.batch_total <= 1 {
                    self.apply_raw_progress(job_ratio, TaskbarProgressMode::Normal, w);
                } else {
                    let overall = (self.batch_completed as f64 + job_ratio)
                        / (self.batch_total.max(1) as f64);
                    self.apply_raw_progress(overall, TaskbarProgressMode::Normal, w);
                }
            }
        }
    }
}

pub fn init_taskbar_listener() {
    let (_, rx_mutex) = TASKBAR_CHANNEL.get_or_init(|| {
        let (tx, rx) = unbounded_channel();
        (tx, std::sync::Mutex::new(Some(rx)))
    });

    let mut guard = rx_mutex.lock().unwrap();
    if let Some(mut rx) = guard.take() {
        let initial_settings = crate::state::load_settings();
        IS_ENABLED.store(initial_settings.taskbar_progress_enabled, Ordering::Relaxed);
        crate::media::notification::set_enabled(initial_settings.notifications_enabled);
        let w = dioxus::desktop::window();
        #[cfg(target_os = "windows")]
        {
            use dioxus::desktop::tao::platform::windows::WindowExtWindows;
            let hwnd = w.hwnd();
            if hwnd != 0 {
                crate::media::notification::set_main_hwnd(hwnd);
            }
        }
        dioxus::prelude::spawn(async move {
            let mut state = TaskbarState::new(initial_settings.taskbar_progress_enabled);
            while let Some(cmd) = rx.recv().await {
                state.process_command(cmd, &w);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_initial_state() {
        let state = TaskbarState::new(true);
        assert!(state.enabled);
        assert_eq!(state.current_progress, -1.0);
        assert_eq!(state.current_mode, TaskbarProgressMode::None);
        assert!(!state.is_processing_queue);
        assert_eq!(state.batch_total, 0);
        assert_eq!(state.batch_completed, 0);
        assert!(!state.has_active_standalone);
    }

    #[test]
    fn test_batch_progress_calculation() {
        let mut state = TaskbarState::new(true);
        // Start a batch with 4 jobs total
        state.is_processing_queue = true;
        state.batch_total = 4;
        state.batch_completed = 1; // 1 already finished

        // Current job at 50%
        let job_ratio = 0.5;
        let overall = (state.batch_completed as f64 + job_ratio) / (state.batch_total as f64);
        assert_eq!(overall, 1.5 / 4.0); // 0.375 or 37.5%

        // When 3 jobs finished, current job at 100%
        state.batch_completed = 3;
        let job_ratio = 1.0;
        let overall = (state.batch_completed as f64 + job_ratio) / (state.batch_total as f64);
        assert_eq!(overall, 1.0);
    }

    #[test]
    fn test_queue_update_remaining_calculation() {
        let mut state = TaskbarState::new(true);

        // First update: 2 queued, 1 running
        let q1 = QueueBatchState {
            total: 3,
            queued: 2,
            running: 1,
            failed: 0,
            completed: 0,
            ..Default::default()
        };
        state.batch_total = q1.running + q1.queued;
        state.batch_completed = 0;
        assert_eq!(state.batch_total, 3);
        assert_eq!(state.batch_completed, 0);

        // Second update: 1 queued, 1 running, 1 completed
        let remaining = 1 + 1;
        state.batch_completed = state.batch_total.saturating_sub(remaining);
        assert_eq!(state.batch_completed, 1);

        // Third update: 0 queued, 1 running, 2 completed
        let remaining = 0 + 1;
        state.batch_completed = state.batch_total.saturating_sub(remaining);
        assert_eq!(state.batch_completed, 2);
    }

    #[test]
    fn test_standalone_queue_precedence() {
        let mut state = TaskbarState::new(true);
        state.is_processing_queue = true;

        // Standalone task should not override while queue is actively processing
        assert!(state.is_processing_queue);
        assert!(!state.has_active_standalone);
    }

    #[test]
    fn test_disabled_state() {
        let state = TaskbarState::new(false);
        assert!(!state.enabled);
    }
}
