use dioxus::prelude::*;
use crate::state::SnapshotToastData;
use super::warning_toast::WarningToast;

#[derive(Props, Clone, PartialEq)]
pub struct SnapshotWarningToastProps {
    pub data: SnapshotToastData,
    pub on_dismiss: EventHandler<()>,
}

/// Frame snapshot saved notification toast with thumbnail, filename, and Show in Folder button.
#[component]
pub fn SnapshotWarningToast(props: SnapshotWarningToastProps) -> Element {
    let file_path = props.data.file_path.clone();

    rsx! {
        WarningToast {
            on_dismiss: props.on_dismiss,
            duration: 7000,

            p { class: "text-sm font-semibold text-zinc-100", "Snapshot saved" }
            div { class: "flex items-center gap-3 mt-2.5",
                if let Some(ref preview) = props.data.preview_data_url {
                    img {
                        src: "{preview}",
                        alt: "Snapshot preview",
                        class: "w-14 h-9 object-cover rounded border border-zinc-800 bg-black shrink-0",
                    }
                }
                div {
                    class: "flex-1 min-w-0 text-xs text-zinc-400 truncate select-all",
                    title: "{props.data.file_name}",
                    "{props.data.file_name}"
                }
                button {
                    r#type: "button",
                    onclick: move |_| {
                        crate::state::show_item_in_folder(&file_path);
                    },
                    class: "px-3 py-1.5 text-xs font-medium rounded-md bg-zinc-800 hover:bg-zinc-700 text-zinc-200 transition-colors shrink-0 cursor-pointer",
                    title: "Open folder",
                    "Show file"
                }
            }
        }
    }
}
