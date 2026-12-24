use dioxus::prelude::*;

#[derive(Props, Clone, PartialEq)]
pub struct WarningToastProps {
    pub on_dismiss: EventHandler<()>,
    #[props(default = 9000)]
    pub duration: u64,
    #[props(default = true)]
    pub auto_dismiss: bool,
    #[props(default = false)]
    pub pause_condition: bool,
    #[props(default = String::new())]
    pub class_name: String,
    pub children: Element,
}

/// Floating toast card: slides in, closes itself after `duration` (paused while hovered).
#[component]
pub fn WarningToast(props: WarningToastProps) -> Element {
    let has_entered = use_signal(|| false);
    let is_exiting = use_signal(|| false);
    let is_hovered = use_signal(|| false);
    let time_left = use_signal(|| props.duration as i64);

    // Slide-in animation trigger on mount
    use_effect(move || {
        spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(16)).await;
            let mut has_entered = has_entered;
            has_entered.set(true);
        });
    });

    let handle_dismiss = {
        let on_dismiss = props.on_dismiss;
        move || {
            let mut is_exiting = is_exiting;
            if *is_exiting.peek() {
                return;
            }
            is_exiting.set(true);
            spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(320)).await;
                on_dismiss.call(());
            });
        }
    };

    let is_paused = *is_hovered.read() || props.pause_condition;
    let is_exit = *is_exiting.read();
    let auto_dismiss = props.auto_dismiss;

    // Countdown timer logic (reactive to pause/exit state, using peek for time_left)
    use_future(move || {
        let handle_dismiss = handle_dismiss.clone();
        async move {
            if !auto_dismiss || is_paused || is_exit {
                return;
            }
            let step = 50u64;
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(step)).await;
                let current = *time_left.peek();
                let next = current - step as i64;
                if next <= 0 {
                    let mut time_left = time_left;
                    time_left.set(0);
                    handle_dismiss();
                    break;
                } else {
                    let mut time_left = time_left;
                    time_left.set(next);
                }
            }
        }
    });

    let anim_cls = if !*has_entered.read() || *is_exiting.read() {
        "translate-x-[115%] opacity-0 pointer-events-none"
    } else {
        "translate-x-0 opacity-100 pointer-events-auto"
    };

    rsx! {
        div {
            class: "relative w-full rounded-lg border border-zinc-800 bg-[#18191d] shadow-2xl transform transition-all duration-300 ease-out select-none {anim_cls} {props.class_name}",
            role: "alert",
            onmouseenter: move |_| {
                let mut is_hovered = is_hovered;
                is_hovered.set(true);
            },
            onmouseleave: move |_| {
                let mut is_hovered = is_hovered;
                is_hovered.set(false);
            },

            button {
                r#type: "button",
                title: "Dismiss",
                aria_label: "Dismiss",
                onclick: {
                    let handle_dismiss = handle_dismiss.clone();
                    move |_| handle_dismiss()
                },
                class: "absolute top-2.5 right-2.5 p-1 text-zinc-500 hover:text-zinc-100 hover:bg-zinc-800 rounded-md transition-colors cursor-pointer z-10",
                svg {
                    class: "w-4 h-4",
                    view_box: "0 0 24 24",
                    fill: "none",
                    stroke: "currentColor",
                    stroke_width: "2",
                    stroke_linecap: "round",
                    stroke_linejoin: "round",
                    line { x1: "18", y1: "6", x2: "6", y2: "18" }
                    line { x1: "6", y1: "6", x2: "18", y2: "18" }
                }
            }

            div { class: "p-4 pr-10",
                {props.children}
            }
        }
    }
}
