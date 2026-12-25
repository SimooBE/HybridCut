use dioxus::prelude::*;
use crate::components::modals::settings_modal::types::{shortcut_label, with_shortcut};
use crate::state::{RecentItem, VideoMetadata};

#[cfg(target_os = "windows")]
pub mod win_titlebar_dismiss {
    use std::sync::OnceLock;
    use tokio::sync::broadcast;

    type SubclassProc = unsafe extern "system" fn(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: isize,
        uid_subclass: usize,
        ref_data: usize,
    ) -> isize;

    #[link(name = "comctl32")]
    extern "system" {
        fn SetWindowSubclass(
            hwnd: isize,
            pfn_subclass: SubclassProc,
            uid_subclass: usize,
            ref_data: usize,
        ) -> i32;
        fn RemoveWindowSubclass(
            hwnd: isize,
            pfn_subclass: SubclassProc,
            uid_subclass: usize,
        ) -> i32;
        fn DefSubclassProc(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
    }

    const MENU_DISMISS_SUBCLASS_ID: usize = 0x4843_4D4E;
    static NC_DISMISS_BUS: OnceLock<broadcast::Sender<()>> = OnceLock::new();
    static CLOSE_REQ_BUS: OnceLock<broadcast::Sender<()>> = OnceLock::new();

    fn bus() -> &'static broadcast::Sender<()> {
        NC_DISMISS_BUS.get_or_init(|| {
            let (tx, _) = broadcast::channel(16);
            tx
        })
    }

    fn close_bus() -> &'static broadcast::Sender<()> {
        CLOSE_REQ_BUS.get_or_init(|| {
            let (tx, _) = broadcast::channel(8);
            tx
        })
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: isize,
        _uid_subclass: usize,
        _ref_data: usize,
    ) -> isize {
        const WM_CLOSE: u32 = 0x0010;
        const WM_NCDESTROY: u32 = 0x0082;
        const WM_NCLBUTTONDOWN: u32 = 0x00A1;
        const WM_NCRBUTTONDOWN: u32 = 0x00A4;
        const WM_NCMBUTTONDOWN: u32 = 0x00A7;
        const WM_SYSCOMMAND: u32 = 0x0112;
        const WM_ENTERSIZEMOVE: u32 = 0x0231;

        if msg == WM_CLOSE {
            if let Some(tx) = CLOSE_REQ_BUS.get() {
                if tx.receiver_count() > 0 {
                    let _ = bus().send(());
                    let _ = tx.send(());
                    // Handle close in Rust without letting Dioxus hide the window first (prevents flash).
                    return 0;
                }
            }
        } else if matches!(
            msg,
            WM_NCLBUTTONDOWN
                | WM_NCRBUTTONDOWN
                | WM_NCMBUTTONDOWN
                | WM_SYSCOMMAND
                | WM_ENTERSIZEMOVE
        ) {
            let _ = bus().send(());
        } else if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, subclass_proc, MENU_DISMISS_SUBCLASS_ID);
        }

        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    fn install(hwnd: isize) {
        if hwnd != 0 {
            unsafe {
                let _ = SetWindowSubclass(hwnd, subclass_proc, MENU_DISMISS_SUBCLASS_ID, 0);
            }
        }
    }

    /// Installs the window subclass (idempotent) and returns a receiver notified whenever
    /// the user clicks the native Windows titlebar/border or starts moving/resizing the window.
    pub fn subscribe(hwnd: isize) -> broadcast::Receiver<()> {
        let rx = bus().subscribe();
        install(hwnd);
        rx
    }

    /// Installs the window subclass (idempotent) and intercepts WM_CLOSE so the app can
    /// show an unsaved-changes prompt without the window hiding and flashing back.
    pub fn subscribe_close(hwnd: isize) -> broadcast::Receiver<()> {
        let rx = close_bus().subscribe();
        install(hwnd);
        rx
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OpenMenu {
    None,
    File,
    Edit,
    Clips,
    View,
    Tools,
    Help,
}

#[component]
pub fn Header(
    metadata: Option<VideoMetadata>,
    current_project_path: Option<String>,
    recent_items: Vec<RecentItem>,
    queue_count: usize,
    is_commands_open: bool,
    zoom_factor: f64,
    theme: String,
    on_open_file: EventHandler<()>,
    on_open_url: EventHandler<()>,
    on_append_video: EventHandler<()>,
    on_open_project: EventHandler<()>,
    on_save_project: EventHandler<()>,
    on_save_project_as: EventHandler<()>,
    on_open_recent_item: EventHandler<RecentItem>,
    on_clear_recent_items: EventHandler<()>,
    #[props(default)]
    #[allow(unused)]
    on_add_to_queue: EventHandler<()>,
    on_open_queue: EventHandler<()>,
    on_open_commands: EventHandler<()>,
    on_open_export: EventHandler<()>,
    #[props(default)]
    #[allow(unused)]
    on_open_presets: EventHandler<()>,
    on_open_settings: EventHandler<()>,
    on_add_clip: EventHandler<()>,
    #[props(default)]
    on_combine_clips: EventHandler<()>,
    #[props(default)]
    on_invert_clips: EventHandler<()>,
    #[props(default)]
    on_sort_clips: EventHandler<()>,
    #[props(default)]
    on_shuffle_clips: EventHandler<()>,
    #[props(default)]
    on_clear_all_clips: EventHandler<()>,
    #[props(default)]
    on_undo: EventHandler<()>,
    #[props(default)]
    on_redo: EventHandler<()>,
    #[props(default)]
    can_undo: bool,
    #[props(default)]
    can_redo: bool,
    #[props(default)]
    on_copy: EventHandler<()>,
    #[props(default)]
    on_paste: EventHandler<()>,
    #[props(default)]
    can_copy: bool,
    #[props(default)]
    can_paste: bool,
    #[props(default)]
    on_duplicate_clip: EventHandler<()>,
    #[props(default)]
    on_split_at_playhead: EventHandler<()>,
    #[props(default)]
    can_split: bool,
    #[props(default)]
    on_select_all: EventHandler<()>,
    #[props(default)]
    can_select_all: bool,
    on_close_video: EventHandler<()>,
    on_exit: EventHandler<()>,
    on_open_tool: EventHandler<crate::state::ModalType>,
    #[props(default)]
    on_open_help: EventHandler<crate::state::HelpModalType>,
    #[props(default)]
    on_check_updates: EventHandler<()>,
    #[props(default)]
    on_report_problem: EventHandler<()>,
    on_zoom_in: EventHandler<()>,
    on_zoom_out: EventHandler<()>,
    on_reset_zoom: EventHandler<()>,
    on_set_zoom: EventHandler<f64>,
    on_set_theme: EventHandler<String>,
    on_toggle_theme: EventHandler<()>,
    /// Quick Export button, shown left of the icon buttons.
    quick_export: Element,
) -> Element {
    let mut active_menu = use_signal(|| OpenMenu::None);
    let mut show_recent_submenu = use_signal(|| false);

    // Close open menus when clicking the native Windows titlebar / border, dragging/resizing,
    // or switching focus away from the window.
    dioxus::desktop::use_wry_event_handler(move |event, _| {
        if let dioxus::desktop::tao::event::Event::WindowEvent { event, .. } = event {
            let should_dismiss = matches!(
                event,
                dioxus::desktop::tao::event::WindowEvent::Focused(false)
                    | dioxus::desktop::tao::event::WindowEvent::Moved(_)
                    | dioxus::desktop::tao::event::WindowEvent::Resized(_)
            );
            if should_dismiss && *active_menu.read() != OpenMenu::None {
                show_recent_submenu.set(false);
                active_menu.set(OpenMenu::None);
            }
        }
    });

    #[cfg(target_os = "windows")]
    {
        use_future(move || async move {
            use dioxus::desktop::tao::platform::windows::WindowExtWindows;
            let hwnd = dioxus::desktop::window().hwnd();
            let mut rx = win_titlebar_dismiss::subscribe(hwnd);
            loop {
                match rx.recv().await {
                    Ok(()) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        if *active_menu.read() != OpenMenu::None {
                            show_recent_submenu.set(false);
                            active_menu.set(OpenMenu::None);
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    let has_file = metadata.is_some();
    // Export now lives in the bottom Export button (and Ctrl+E).
    let _ = &on_open_export;

    let mut toggle_menu = move |m: OpenMenu| {
        let cur = *active_menu.read();
        show_recent_submenu.set(false);
        if cur == m {
            active_menu.set(OpenMenu::None);
        } else {
            active_menu.set(m);
        }
    };

    let mut hover_menu = move |m: OpenMenu| {
        let cur = *active_menu.read();
        if cur != OpenMenu::None && cur != m {
            show_recent_submenu.set(false);
            active_menu.set(m);
        }
    };

    let mut close_menu = move |_| {
        show_recent_submenu.set(false);
        active_menu.set(OpenMenu::None);
    };

    let mut open_tool = move |t: crate::state::ModalType| {
        show_recent_submenu.set(false);
        active_menu.set(OpenMenu::None);
        on_open_tool.call(t);
    };

    rsx! {
        header {
            class: "h-14 bg-[#15161a] border-b border-zinc-800 px-4 flex items-center justify-between shrink-0 select-none text-base z-40 relative",

            // Transparent backdrop covering the whole screen to close open menus on click outside
            if *active_menu.read() != OpenMenu::None {
                div {
                    class: "fixed inset-0 z-40 bg-transparent",
                    onmousedown: move |_| close_menu(()),
                    onclick: move |_| close_menu(()),
                }
            }

            div {
                class: "app-menu-bar flex items-center gap-1 text-base font-medium relative z-50",
                onmousedown: move |_| {
                    if *active_menu.read() != OpenMenu::None {
                        close_menu(());
                    }
                },

                div {
                    class: "relative",
                    onmousedown: move |e| e.stop_propagation(),
                    button {
                        r#type: "button",
                        class: if *active_menu.read() == OpenMenu::File {
                            "px-3 py-1.5 rounded-md text-white bg-zinc-800 transition cursor-pointer"
                        } else {
                            "px-3 py-1.5 rounded-md text-zinc-300 hover:text-white hover:bg-zinc-800/60 transition cursor-pointer"
                        },
                        onclick: move |_| toggle_menu(OpenMenu::File),
                        onmouseenter: move |_| hover_menu(OpenMenu::File),
                        "File"
                    }

                    if *active_menu.read() == OpenMenu::File {
                        div { class: "absolute top-full left-0 mt-1 w-72 min-w-[280px] bg-zinc-900 border border-zinc-700 rounded-xl shadow-2xl py-0 text-[13px] text-zinc-200 z-50",
                            button {
                                r#type: "button",
                                class: "w-full flex items-center justify-between px-3.5 pt-2.5 pb-2 rounded-t-xl hover:bg-teal-500/15 hover:text-teal-200 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_open_file.call(());
                                },
                                span { "Open Video..." }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", {shortcut_label("open_file")} }
                            }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_open_url.call(());
                                },
                                span { "Open URL..." }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", {shortcut_label("open_url")} }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 disabled:cursor-not-allowed text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_append_video.call(());
                                },
                                span { "Append Video..." }
                            }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_open_project.call(());
                                },
                                span { "Open Project..." }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", {shortcut_label("open_project")} }
                            }

                            {
                                let recent_projects: Vec<_> = recent_items.iter().filter(|i| i.is_project).cloned().collect();
                                rsx! {
                                    div {
                                        class: "relative group-recent group/recent",
                                        button {
                                            r#type: "button",
                                            class: if *show_recent_submenu.read() {
                                                "group-recent-btn w-full flex items-center justify-between px-3.5 py-2 bg-zinc-800 text-white text-left transition cursor-pointer"
                                            } else {
                                                "group-recent-btn w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-zinc-200 text-left transition cursor-pointer"
                                            },
                                            onclick: move |_| {
                                                let s = *show_recent_submenu.read();
                                                show_recent_submenu.set(!s);
                                            },
                                            span { "Recent Projects" }
                                            svg { class: "w-3.5 h-3.5 text-zinc-400 group-hover/recent:text-white shrink-0", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                                                polyline { points: "9 18 15 12 9 6" }
                                            }
                                        }

                                        div {
                                            class: if *show_recent_submenu.read() {
                                                "recent-submenu-flyout is-open absolute top-0 left-full w-72 z-50 pointer-events-auto"
                                            } else {
                                                "recent-submenu-flyout absolute top-0 left-full w-72 z-50 pointer-events-auto"
                                            },
                                            div {
                                                class: "w-full overflow-y-auto bg-zinc-900 border border-zinc-700 rounded-xl shadow-2xl py-0 text-zinc-200",
                                                style: "max-height: min(560px, calc(100vh - 200px));",
                                                button {
                                                    r#type: "button",
                                                    disabled: recent_projects.is_empty(),
                                                    class: "w-full flex items-center px-3.5 pt-2 pb-1.5 rounded-t-xl hover:bg-red-600 hover:text-white text-zinc-300 text-left text-xs transition group/clear disabled:opacity-40 disabled:hover:bg-transparent disabled:hover:text-zinc-500 disabled:cursor-not-allowed cursor-pointer",
                                                    onclick: move |_| {
                                                        close_menu(());
                                                        on_clear_recent_items.call(());
                                                    },
                                                    span { "Clear" }
                                                }
                                                div { class: "h-px bg-zinc-700/80" }

                                                if recent_projects.is_empty() {
                                                    div { class: "px-4 py-2 pb-2.5 text-xs text-zinc-500 italic select-none rounded-b-xl",
                                                        "(Empty)"
                                                    }
                                                } else {
                                                    for (idx, rp) in recent_projects.iter().take(20).enumerate() {
                                                        {
                                                            let rp_clone = rp.clone();
                                                            let is_last = idx == recent_projects.len().min(20) - 1;
                                                            rsx! {
                                                                button {
                                                                    key: "{rp.path}",
                                                                    r#type: "button",
                                                                    class: if is_last {
                                                                        "w-full flex items-center gap-2.5 px-3.5 pt-1.5 pb-2.5 rounded-b-xl hover:bg-teal-500/15 hover:text-teal-200 text-left transition group/item cursor-pointer"
                                                                    } else {
                                                                        "w-full flex items-center gap-2.5 px-3.5 py-1.5 hover:bg-teal-500/15 hover:text-teal-200 text-left transition group/item cursor-pointer"
                                                                    },
                                                                    title: "{rp.path}",
                                                                    onclick: move |_| {
                                                                        close_menu(());
                                                                        on_open_recent_item.call(rp_clone.clone());
                                                                    },
                                                                    span { class: "text-[11px] text-zinc-500 group-hover/item:text-teal-200 font-mono w-4 text-right shrink-0",
                                                                        "{idx + 1}"
                                                                    }
                                                                    span { class: "truncate text-[13px] text-zinc-200 group-hover/item:text-white",
                                                                        "{rp.name}"
                                                                    }
                                                                }
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }

                            div { class: "h-px bg-zinc-800" }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 disabled:cursor-not-allowed text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_save_project.call(());
                                },
                                span { "Save Project" }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", {shortcut_label("save_project")} }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 disabled:cursor-not-allowed text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_save_project_as.call(());
                                },
                                span { "Save Project As..." }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", {shortcut_label("save_project_as")} }
                            }

                            if has_file {
                                div { class: "h-px bg-zinc-800" }
                                button {
                                    r#type: "button",
                                    class: "w-full flex items-center px-3.5 py-2 hover:bg-rose-600 hover:text-white text-left transition group cursor-pointer",
                                    onclick: move |_| {
                                        close_menu(());
                                        on_close_video.call(());
                                    },
                                    span { "Close Video" }
                                }
                            }

                            div { class: "h-px bg-zinc-800" }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center justify-between px-3.5 pt-2.5 pb-2.5 rounded-b-xl hover:bg-rose-600 hover:text-white text-left transition group cursor-pointer",
                                onclick: move |_| on_exit.call(()),
                                span { "Exit" }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-rose-100 font-mono shrink-0", "Alt+F4" }
                            }
                        }
                    }
                }

                div {
                    class: "relative",
                    onmousedown: move |e| e.stop_propagation(),
                    button {
                        r#type: "button",
                        class: if *active_menu.read() == OpenMenu::Edit {
                            "px-3 py-1.5 rounded-md text-white bg-zinc-800 transition cursor-pointer"
                        } else {
                            "px-3 py-1.5 rounded-md text-zinc-300 hover:text-white hover:bg-zinc-800/60 transition cursor-pointer"
                        },
                        onclick: move |_| toggle_menu(OpenMenu::Edit),
                        onmouseenter: move |_| hover_menu(OpenMenu::Edit),
                        "Edit"
                    }

                    if *active_menu.read() == OpenMenu::Edit {
                        div { class: "absolute top-full left-0 mt-1 w-64 min-w-[250px] bg-zinc-900 border border-zinc-700 rounded-xl shadow-2xl py-0 overflow-hidden text-[13px] text-zinc-200 z-50",
                            button {
                                r#type: "button",
                                disabled: !can_undo,
                                class: "w-full flex items-center justify-between px-3.5 pt-2.5 pb-2 rounded-t-xl hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 disabled:cursor-not-allowed text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_undo.call(());
                                },
                                span { "Undo" }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", {shortcut_label("undo")} }
                            }

                            button {
                                r#type: "button",
                                disabled: !can_redo,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 disabled:cursor-not-allowed text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_redo.call(());
                                },
                                span { "Redo" }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", {shortcut_label("redo")} }
                            }

                            div { class: "h-px bg-zinc-800" }

                            button {
                                r#type: "button",
                                disabled: !can_copy,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 disabled:cursor-not-allowed text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_copy.call(());
                                },
                                span { "Copy" }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", "Ctrl+C" }
                            }

                            button {
                                r#type: "button",
                                disabled: !can_paste,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 disabled:cursor-not-allowed text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_paste.call(());
                                },
                                span { "Paste" }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", "Ctrl+V" }
                            }

                            button {
                                r#type: "button",
                                disabled: !can_copy,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 disabled:cursor-not-allowed text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_duplicate_clip.call(());
                                },
                                span { "Duplicate Clip" }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", "Ctrl+D" }
                            }

                            button {
                                r#type: "button",
                                disabled: !can_split,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 disabled:cursor-not-allowed text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_split_at_playhead.call(());
                                },
                                span { "Split at Playhead" }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", "Ctrl+K" }
                            }

                            button {
                                r#type: "button",
                                disabled: !can_select_all,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 disabled:cursor-not-allowed text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_select_all.call(());
                                },
                                span { "Select All" }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", "Ctrl+A" }
                            }

                            div { class: "h-px bg-zinc-800" }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center justify-between px-3.5 pt-2.5 pb-2.5 rounded-b-xl hover:bg-teal-500/15 hover:text-teal-200 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_open_settings.call(());
                                },
                                span { "Settings..." }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", {shortcut_label("toggle_settings")} }
                            }
                        }
                    }
                }

                div {
                    class: "relative",
                    onmousedown: move |e| e.stop_propagation(),
                    button {
                        r#type: "button",
                        class: if *active_menu.read() == OpenMenu::Clips {
                            "px-3 py-1.5 rounded-md text-white bg-zinc-800 transition cursor-pointer"
                        } else {
                            "px-3 py-1.5 rounded-md text-zinc-300 hover:text-white hover:bg-zinc-800/60 transition cursor-pointer"
                        },
                        onclick: move |_| toggle_menu(OpenMenu::Clips),
                        onmouseenter: move |_| hover_menu(OpenMenu::Clips),
                        "Clips"
                    }

                    if *active_menu.read() == OpenMenu::Clips {
                        div { class: "absolute top-full left-0 mt-1 w-64 min-w-[260px] bg-zinc-900 border border-zinc-700 rounded-xl shadow-2xl py-0 overflow-hidden text-[13px] text-zinc-200 z-50",
                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 pt-2.5 pb-2 rounded-t-xl hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_add_clip.call(());
                                },
                                span { "Add Clip" }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", "Ctrl+N" }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    open_tool(crate::state::ModalType::CreateClips);
                                },
                                span { "Create Clips..." }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    open_tool(crate::state::ModalType::ExportClipList);
                                },
                                span { "Copy Clip List..." }
                            }

                            div { class: "h-px bg-zinc-800" }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_combine_clips.call(());
                                },
                                span { "Combine Selected Clips" }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_invert_clips.call(());
                                },
                                span { "Invert All Clips on Timeline" }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_sort_clips.call(());
                                },
                                span { "Sort Clips by Time" }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_shuffle_clips.call(());
                                },
                                span { "Shuffle Clips Order" }
                            }

                            div { class: "h-px bg-zinc-800" }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-rose-600 hover:text-white disabled:opacity-40 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    open_tool(crate::state::ModalType::RemoveClips);
                                },
                                span { "Remove Clips..." }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-rose-100 font-mono shrink-0", "Del" }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 pt-2.5 pb-2.5 rounded-b-xl hover:bg-rose-600 hover:text-white disabled:opacity-40 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_clear_all_clips.call(());
                                },
                                span { "Clear All Clips" }
                            }
                        }
                    }
                }


                div {
                    class: "relative",
                    onmousedown: move |e| e.stop_propagation(),
                    button {
                        r#type: "button",
                        class: if *active_menu.read() == OpenMenu::View {
                            "px-3 py-1.5 rounded-md text-white bg-zinc-800 transition cursor-pointer"
                        } else {
                            "px-3 py-1.5 rounded-md text-zinc-300 hover:text-white hover:bg-zinc-800/60 transition cursor-pointer"
                        },
                        onclick: move |_| toggle_menu(OpenMenu::View),
                        onmouseenter: move |_| hover_menu(OpenMenu::View),
                        "View"
                    }

                    if *active_menu.read() == OpenMenu::View {
                        div { class: "absolute top-full left-0 mt-1 w-72 min-w-[280px] bg-zinc-900 border border-zinc-700 rounded-xl shadow-2xl pt-1.5 pb-0 overflow-hidden text-[13px] text-zinc-200 z-50",
                            div { class: "px-3.5 py-1 text-[10px] font-bold uppercase tracking-wider text-zinc-500", "Theme" }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_set_theme.call("dark".to_string());
                                },
                                span { "Dark Mode" }
                                if theme == "dark" {
                                    span { class: "text-teal-400 font-bold", "✓" }
                                }
                            }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_set_theme.call("light".to_string());
                                },
                                span { "Light Mode" }
                                if theme == "light" {
                                    span { class: "text-teal-400 font-bold", "✓" }
                                }
                            }

                            div { class: "h-px bg-zinc-800" }

                            div { class: "px-3.5 pt-2 pb-1 text-[10px] font-bold uppercase tracking-wider text-zinc-500 flex items-center justify-between",
                                span { "Font Size / Layout Scale" }
                                span { class: "text-teal-400 font-mono font-semibold", "{(zoom_factor * 100.0).round() as i32}%" }
                            }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_zoom_in.call(());
                                },
                                span { "Zoom In (Bigger Font)" }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", {shortcut_label("zoom_in")} }
                            }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_zoom_out.call(());
                                },
                                span { "Zoom Out (Smaller Font)" }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", {shortcut_label("zoom_out")} }
                            }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_reset_zoom.call(());
                                },
                                span { "Reset Scale (100%)" }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", {shortcut_label("zoom_reset")} }
                            }

                            div { class: "px-2 py-1.5 grid grid-cols-5 gap-1 bg-zinc-950/60 rounded-lg mx-2.5 my-1 border border-zinc-800",
                                for (lbl, factor) in [("90%", 0.9f64), ("100%", 1.0), ("110%", 1.1), ("120%", 1.2), ("130%", 1.3)] {
                                    button {
                                        r#type: "button",
                                        key: "{lbl}",
                                        class: if (zoom_factor - factor).abs() < 0.02 {
                                            "py-1 rounded text-[11px] font-mono font-bold bg-teal-500/20 text-teal-300 border border-teal-500/40 shadow-xs cursor-pointer"
                                        } else {
                                            "py-1 rounded text-[11px] font-mono font-medium text-zinc-400 hover:text-white hover:bg-zinc-800 border border-transparent transition cursor-pointer"
                                        },
                                        onclick: move |_| {
                                            close_menu(());
                                            on_set_zoom.call(factor);
                                        },
                                        "{lbl}"
                                    }
                                }
                            }

                            div { class: "h-px bg-zinc-800" }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center justify-between px-3.5 pt-2.5 pb-2.5 rounded-b-xl hover:bg-teal-500/15 hover:text-teal-200 text-left transition group cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_open_commands.call(());
                                },
                                span { "FFmpeg Command History" }
                                span { class: "text-[11px] text-zinc-400 group-hover:text-teal-100 font-mono shrink-0", {shortcut_label("toggle_command_history")} }
                            }
                        }
                    }
                }

                div {
                    class: "relative",
                    onmousedown: move |e| e.stop_propagation(),
                    button {
                        r#type: "button",
                        class: if *active_menu.read() == OpenMenu::Tools {
                            "px-3 py-1.5 rounded-md text-white bg-zinc-800 transition cursor-pointer"
                        } else {
                            "px-3 py-1.5 rounded-md text-zinc-300 hover:text-white hover:bg-zinc-800/60 transition cursor-pointer"
                        },
                        onclick: move |_| toggle_menu(OpenMenu::Tools),
                        onmouseenter: move |_| hover_menu(OpenMenu::Tools),
                        "Tools"
                    }

                    if *active_menu.read() == OpenMenu::Tools {
                        div { class: "absolute top-full left-0 mt-1 min-w-[280px] bg-zinc-900 border border-zinc-700 rounded-xl shadow-2xl py-0 overflow-hidden text-[13px] text-zinc-200 z-50 whitespace-nowrap",
                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 pt-2.5 pb-2 rounded-t-xl hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::QuickActions),
                                span { "Quick Actions..." }
                            }
                            div { class: "h-px bg-zinc-800 my-0.5" }

                            // Batch Process Files (no video needs to be open)
                            button {
                                r#type: "button",
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::BatchProcess),
                                span { "Batch Process Files..." }
                            }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::Queue),
                                span { "Batch Queue Manager" }
                                if queue_count > 0 {
                                    span { class: "ml-2 px-1.5 bg-teal-500/20 text-teal-300 border border-teal-500/30 font-bold rounded-full text-[10px]",
                                        "{queue_count}"
                                    }
                                }
                            }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::RemuxMerge),
                                span { "Remux & Merge..." }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::SceneDetect),
                                span { "Scene Detection..." }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::SilenceDetect),
                                span { "Remove Silence..." }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::GifMaker),
                                span { "Export as GIF/WebP..." }
                            }

                            div { class: "h-px bg-zinc-800" }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::AudioExtract),
                                span { "Extract Audio..." }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::TrackExtract),
                                span { "Extract All Tracks..." }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::VideoRotate),
                                span { "Rotate & Flip Video..." }
                            }

                            div { class: "h-px bg-zinc-800" }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::MkvMultiplexer),
                                span { "Track Multiplexer..." }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::AudioMux),
                                span { "Audio Track Editor..." }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::Loudness),
                                span { "Normalize Audio Loudness (EBU R128)..." }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::ChannelRepair),
                                span { "Repair Stereo Channel..." }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::AudioSync),
                                span { "Fix Audio / Video Sync..." }
                            }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::BlackFreezeDetect),
                                span { "Detect Black & Freeze Frames..." }
                            }

                            div { class: "h-px bg-zinc-800" }

                            button {
                                r#type: "button",
                                disabled: !has_file,
                                class: "w-full flex items-center justify-between px-3.5 pt-2.5 pb-2.5 rounded-b-xl hover:bg-teal-500/15 hover:text-teal-200 disabled:opacity-40 text-left transition cursor-pointer",
                                onclick: move |_| open_tool(crate::state::ModalType::KeyframeScan),
                                span { "Scan Keyframes..." }
                            }
                        }
                    }
                }

                div {
                    class: "relative",
                    onmousedown: move |e| e.stop_propagation(),
                    button {
                        r#type: "button",
                        class: if *active_menu.read() == OpenMenu::Help {
                            "px-3 py-1.5 rounded-md text-white bg-zinc-800 transition cursor-pointer"
                        } else {
                            "px-3 py-1.5 rounded-md text-zinc-300 hover:text-white hover:bg-zinc-800/60 transition cursor-pointer"
                        },
                        onclick: move |_| toggle_menu(OpenMenu::Help),
                        onmouseenter: move |_| hover_menu(OpenMenu::Help),
                        "Help"
                    }

                    if *active_menu.read() == OpenMenu::Help {
                        div { class: "absolute top-full left-0 mt-1 w-64 min-w-[250px] bg-zinc-900 border border-zinc-700 rounded-xl shadow-2xl py-0 overflow-hidden text-[13px] text-zinc-200 z-50",
                            button {
                                r#type: "button",
                                class: "w-full flex items-center px-3.5 pt-2.5 pb-2 rounded-t-xl hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    crate::state::open_guide_page("README.md");
                                },
                                span { "How to Use HybridCut" }
                            }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    crate::state::open_guide_page("faq.md");
                                },
                                span { "FAQ" }
                            }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_open_help.call(crate::state::HelpModalType::Shortcuts);
                                },
                                span { "Keyboard Shortcuts" }
                            }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_report_problem.call(());
                                },
                                span { "Report a Problem..." }
                            }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center px-3.5 py-2 hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_check_updates.call(());
                                },
                                span { "Check for Updates..." }
                            }

                            button {
                                r#type: "button",
                                class: "w-full flex items-center px-3.5 pt-2 pb-2.5 rounded-b-xl hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer",
                                onclick: move |_| {
                                    close_menu(());
                                    on_open_help.call(crate::state::HelpModalType::About);
                                },
                                span { "About HybridCut" }
                            }
                        }
                    }
                }
            }

            if let Some(ref meta) = metadata {
                div { class: "flex items-center gap-2.5 min-w-0 max-w-md", title: "{meta.file_name}",
                    span { class: "w-1 h-1 rounded-full bg-teal-500 shrink-0" }
                    span { class: "text-[13px] font-medium text-zinc-300 truncate", "{meta.file_name}" }
                    span { class: "w-1 h-1 rounded-full bg-teal-500 shrink-0" }
                }
            }

            // Right: queue, command history, theme, settings (icon buttons).
            // Export and Quick Actions live in the bottom Export button and the Tools menu.
            div { class: "flex items-center gap-1",
                {quick_export}

                // Batch Queue (dot = jobs waiting)
                button {
                    r#type: "button",
                    class: "relative w-9 h-9 flex items-center justify-center hover:bg-zinc-800 text-zinc-400 hover:text-zinc-200 rounded-md transition cursor-pointer",
                    title: if queue_count > 0 { format!("Batch Queue ({} jobs)", queue_count) } else { "Batch Queue".to_string() },
                    onclick: move |_| on_open_queue.call(()),
                    svg {
                        class: "w-5 h-5",
                        view_box: "24 24 208 208",
                        // Queue: lines waiting in order, play triangle = running
                        g { fill: "none", stroke: "currentColor", stroke_width: "16", stroke_linecap: "round", stroke_linejoin: "round",
                            path { d: "M48 68H208M48 128H208M48 188H112" }
                        }
                        path { d: "M148 154V222L204 188Z", fill: "currentColor", stroke: "currentColor", stroke_width: "8", stroke_linejoin: "round" }
                    }
                    if queue_count > 0 {
                        span { class: "absolute top-0 right-0 w-2 h-2 rounded-full bg-teal-400 pointer-events-none" }
                    }
                }

                button {
                    r#type: "button",
                    class: if is_commands_open {
                        "w-9 h-9 flex items-center justify-center bg-zinc-800 text-zinc-100 rounded-md transition cursor-pointer"
                    } else {
                        "w-9 h-9 flex items-center justify-center hover:bg-zinc-800 text-zinc-400 hover:text-zinc-200 rounded-md transition cursor-pointer"
                    },
                    title: with_shortcut("FFmpeg Command History", "toggle_command_history"),
                    onclick: move |_| on_open_commands.call(()),
                    svg {
                        class: "w-5 h-5",
                        view_box: "0 0 36 36",
                        fill: "currentColor",
                        path { d: "M32,5H4A2,2,0,0,0,2,7V29a2,2,0,0,0,2,2H32a2,2,0,0,0,2-2V7A2,2,0,0,0,32,5ZM4,7H32V9.2H4ZM4,29V10.8H32V29Z" }
                        rect { x: "17", y: "23", width: "6", height: "2" }
                        polygon { points: "7 15.68 13.79 18.8 7 21.91 7 24.11 16.6 19.7 16.6 17.89 7 13.48 7 15.68" }
                    }
                }

                button {
                    r#type: "button",
                    class: "w-9 h-9 flex items-center justify-center hover:bg-zinc-800 text-zinc-400 hover:text-zinc-200 rounded-md transition cursor-pointer",
                    title: format!("Active theme: {}. Click to switch.", theme),
                    onclick: move |_| on_toggle_theme.call(()),
                    if theme == "light" {
                        svg {
                            class: "w-5 h-5",
                            view_box: "24 24 208 208",
                            g {
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "16",
                                stroke_linecap: "round",
                                stroke_linejoin: "round",
                                circle { cx: "128", cy: "128", r: "34" }
                                path { d: "M186.0 128.0L208.0 128.0M169.0 169.0L184.6 184.6M128.0 186.0L128.0 208.0M87.0 169.0L71.4 184.6M70.0 128.0L48.0 128.0M87.0 87.0L71.4 71.4M128.0 70.0L128.0 48.0M169.0 87.0L184.6 71.4" }
                            }
                        }
                    } else {
                        svg {
                            class: "w-5 h-5",
                            view_box: "24 24 208 208",
                            path {
                                d: "M128.1 52A76 76 0 1 0 202.2 144.6A60 60 0 1 1 128.1 52Z",
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "16",
                                stroke_linecap: "round",
                                stroke_linejoin: "round",
                            }
                        }
                    }
                }

                button {
                    r#type: "button",
                    class: "w-9 h-9 flex items-center justify-center hover:bg-zinc-800 text-zinc-400 hover:text-zinc-200 rounded-md transition cursor-pointer",
                    title: with_shortcut("Settings", "toggle_settings"),
                    onclick: move |_| on_open_settings.call(()),
                    svg {
                        class: "w-5 h-5",
                        view_box: "24 24 208 208",
                        path {
                            d: "M111.5 62.0 L113.1 43.3 L142.9 43.3 L144.5 62.0 L163.0 69.7 L177.3 57.6 L198.4 78.7 L186.3 93.0 L194.0 111.5 L212.7 113.1 L212.7 142.9 L194.0 144.5 L186.3 163.0 L198.4 177.3 L177.3 198.4 L163.0 186.3 L144.5 194.0 L142.9 212.7 L113.1 212.7 L111.5 194.0 L93.0 186.3 L78.7 198.4 L57.6 177.3 L69.7 163.0 L62.0 144.5 L43.3 142.9 L43.3 113.1 L62.0 111.5 L69.7 93.0 L57.6 78.7 L78.7 57.6 L93.0 69.7Z",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "10",
                            stroke_linejoin: "round",
                        }
                        circle { cx: "128", cy: "128", r: "26", fill: "none", stroke: "currentColor", stroke_width: "10" }
                    }
                }
            }
        }
    }
}
