use gtk::prelude::*;
use std::sync::Mutex;

static DRAGGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn watch_dragged_files() {
    use dioxus::desktop::wry::WebViewExtUnix;
    let window = dioxus::desktop::window();
    window.webview.webview().connect_drag_data_received(|_, _, _, _, data, _, _| {
        let paths: Vec<String> = data.uris().iter().filter_map(|uri| path_from_uri(uri)).collect();
        if !paths.is_empty() {
            if let Ok(mut dragged) = DRAGGED.lock() {
                *dragged = paths;
            }
        }
    });
}

pub fn take_dropped_files() -> Vec<String> {
    DRAGGED.lock().map(|mut d| std::mem::take(&mut *d)).unwrap_or_default()
}

fn path_from_uri(uri: &str) -> Option<String> {
    let rest = uri.trim().strip_prefix("file://")?;
    let path = &rest[rest.find('/')?..];
    urlencoding::decode(path).ok().map(|p| p.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_file_uris() {
        assert_eq!(path_from_uri("file:///home/me/My%20video.mp4\r"), Some("/home/me/My video.mp4".into()));
        assert_eq!(path_from_uri("file://localhost/a/%C3%A9t%C3%A9.mkv"), Some("/a/\u{e9}t\u{e9}.mkv".into()));
        assert_eq!(path_from_uri("https://example.com/a.mp4"), None);
    }
}
