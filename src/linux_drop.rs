//! Files dropped on the window, on Linux. WebKitGTK tells the page that something was dropped but
//! hides which file it was, so the paths are read from GTK, which receives them as well.

use gtk::prelude::*;
use std::sync::Mutex;

static DRAGGED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Call once, when the window exists.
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

/// The files of the drop that just happened.
pub fn take_dropped_files() -> Vec<String> {
    DRAGGED.lock().map(|mut d| std::mem::take(&mut *d)).unwrap_or_default()
}

/// "file:///home/me/My%20video.mp4" -> "/home/me/My video.mp4". Only files on this computer.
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
