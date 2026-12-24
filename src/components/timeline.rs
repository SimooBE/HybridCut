use dioxus::prelude::*;
use crate::state::{
    compute_timeline_clip_positions, is_clip_order_changed, Segment, TimelineClipPosition,
    ThumbnailItem, VideoMetadata,
};
use crate::time_utils::format_timecode;

#[component]
pub fn Timeline(
    #[props(default)]
    metadata: Option<VideoMetadata>,
    #[props(default = 1.0)]
    duration: f64,
    current_time: Signal<f64>,
    #[props(default = 30.0)]
    fps: f64,
    segments: Vec<Segment>,
    active_segment_id: Option<String>,
    on_seek: EventHandler<f64>,
    #[props(default)]
    on_time_update: Option<EventHandler<f64>>,
    on_select_segment: EventHandler<String>,
    #[props(default)]
    on_update_segment: Option<EventHandler<(f64, f64)>>,
    #[props(default)]
    on_play_segment: Option<EventHandler<String>>,
    #[props(default)]
    on_sort_segments: Option<EventHandler<()>>,
    #[props(default)]
    on_reorder_segment: Option<EventHandler<(usize, usize)>>,
    #[props(default)]
    waveform_url: Option<String>,
    #[props(default = false)]
    waveform_loading: bool,
    #[props(default)]
    on_request_waveform: Option<EventHandler<()>>,
    #[props(default)]
    thumbnails: Vec<ThumbnailItem>,
    #[props(default = false)]
    thumbnails_loading: bool,
    #[props(default)]
    on_request_thumbnails: Option<EventHandler<()>>,
    #[props(default = false)]
    loading_media: bool,
    #[props(default)]
    snap_to_framerate: Option<bool>,
    #[props(default)]
    snap_to_keyframe: Option<bool>,
    #[props(default = "timecode".to_string())]
    entry_mode: String,
    #[props(default)]
    on_toggle_play: Option<EventHandler<()>>,
    #[props(default)]
    on_step_frame: Option<EventHandler<i32>>,
    #[props(default)]
    on_seek_relative: Option<EventHandler<f64>>,
    #[props(default)]
    on_set_in: Option<EventHandler<()>>,
    #[props(default)]
    on_set_out: Option<EventHandler<()>>,
    #[props(default)]
    on_jump_in: Option<EventHandler<()>>,
    #[props(default)]
    on_jump_out: Option<EventHandler<()>>,
    #[props(default)]
    on_playback_change: Option<EventHandler<bool>>,
    /// Content for the center of the header row (the IN/OUT clip editor).
    #[props(default)]
    header_center: Option<Element>,
) -> Element {
    let meta_ref = metadata.as_ref();
    let effective_duration = meta_ref.map(|m| m.duration).unwrap_or(duration).max(0.1);
    let effective_fps = meta_ref
        .map(|m| if m.fps > 0.0 { m.fps } else { 30.0 })
        .unwrap_or(if fps > 0.0 { fps } else { 30.0 });
    let peek_time = *current_time.peek();
    let playhead_pct = ((peek_time / effective_duration) * 100.0).clamp(0.0, 100.0);

    let is_reordered = is_clip_order_changed(&segments);
    let clip_positions = compute_timeline_clip_positions(&segments, is_reordered);

    let mut zoom = use_signal(|| 1.0f64);
    let mut timeline_view = use_signal(|| "timeline".to_string()); // "timeline", "thumbnails", "waveform"
    let last_js_time = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(-1.0f64)));

    let cur_zoom = *zoom.read();
    let is_expanded = *timeline_view.read() == "thumbnails" || *timeline_view.read() == "waveform";
    let timeline_width = if *timeline_view.read() == "waveform" { cur_zoom.max(1.35) } else { cur_zoom };
    let zoom_pct = timeline_width * 100.0;

    // Synchronize programmatic Rust current_time changes to JS playhead without VDOM re-renders
    {
        let last_js_time = last_js_time.clone();
        use_effect(move || {
            let t = *current_time.read();
            if (t - last_js_time.get()).abs() > 0.001 {
                let sync_js = format!(
                    "if (window.__hybridcutTimeline && !window.__hybridcutTimeline.isDragging && !window.__hybridcutTimeline.isScrubbing) {{ window.__hybridcutTimeline.updateUiPlayhead({:.4}); }}",
                    t
                );
                let _ = dioxus::document::eval(&sync_js);
            }
        });
    }

    // Synchronize current duration and fps to JS timeline controller whenever they change
    use_effect(use_reactive((&effective_duration, &effective_fps), move |(d, f)| {
        let sync_js = format!(
            "if (window.__hybridcutTimeline) {{ window.__hybridcutTimeline.duration = {:.4}; window.__hybridcutTimeline.fps = {:.4}; }} const t = document.getElementById('timeline-track-container'); if (t) {{ t.dataset.duration = '{:.4}'; t.dataset.fps = '{:.4}'; }}",
            d, f, d, f
        );
        let _ = dioxus::document::eval(&sync_js);
    }));

    // Synchronize zoom level to JS controller whenever changed externally
    use_effect(use_reactive((&cur_zoom,), move |(z,)| {
        let t = *current_time.peek();
        let zoom_js = format!("if (window.__hybridcutTimeline) {{ window.__hybridcutTimeline.setZoom({:.2}, {:.4}); }}", z, t);
        let _ = dioxus::document::eval(&zoom_js);
    }));

    // Synchronize active segment ID to JS timeline controller
    use_effect(use_reactive((&active_segment_id,), move |(act_id,)| {
        let id_val = act_id.as_deref().unwrap_or("");
        let sync_js = format!(
            "if (window.__hybridcutTimeline) {{ window.__hybridcutTimeline.activeSegmentId = {:?}; }}",
            id_val
        );
        let _ = dioxus::document::eval(&sync_js);
    }));

    // Bidirectional Dioxus <-> WebView2 JS bridge for 60FPS timeline interaction
    use_hook(|| {
        let on_seek = on_seek.clone();
        let on_time_update = on_time_update.clone();
        let on_select_segment = on_select_segment.clone();
        let on_play_segment = on_play_segment.clone();
        let on_reorder_segment = on_reorder_segment.clone();
        let on_toggle_play = on_toggle_play.clone();
        let on_step_frame = on_step_frame.clone();
        let on_seek_relative = on_seek_relative.clone();
        let on_set_in = on_set_in.clone();
        let on_set_out = on_set_out.clone();
        let on_jump_in = on_jump_in.clone();
        let on_jump_out = on_jump_out.clone();
        let on_playback_change = on_playback_change.clone();
        let mut zoom = zoom.clone();
        let last_js_time = last_js_time.clone();

        spawn(async move {
            let mut eval_channel = dioxus::document::eval(r#"
                window.__scaleWaveform = function(img) {
                    if (!img) return;
                    try {
                        var canvas = document.createElement('canvas');
                        canvas.width = img.naturalWidth;
                        canvas.height = img.naturalHeight;
                        var ctx = canvas.getContext('2d');
                        if (!ctx || !canvas.width || !canvas.height) return;
                        ctx.drawImage(img, 0, 0);
                        var pixels = ctx.getImageData(0, 0, canvas.width, canvas.height).data;
                        var first = canvas.height, last = -1;
                        for (var y = 0; y < canvas.height; y++) {
                            for (var x = 0; x < canvas.width; x += 2) {
                                var off = (y * canvas.width + x) * 4;
                                var r = pixels[off], g = pixels[off + 1], b = pixels[off + 2], a = pixels[off + 3];
                                var bright = Math.max(r, g, b), dark = Math.min(r, g, b);
                                if (a > 40 && bright - dark > 28) {
                                    first = Math.min(first, y);
                                    last = y;
                                    break;
                                }
                            }
                        }
                        if (last >= first) {
                            var sigH = (last - first + 1) / canvas.height;
                            var scale = Math.max(1, Math.min(4, 0.72 / sigH));
                            img.style.transform = 'scaleY(' + scale + ')';
                        }
                    } catch (e) {}
                };

                window.__sendTimelineSeek = function(time, isDragging) {
                    dioxus.send({ "type": "seek", "time": time });
                };
                window.__sendTimelineSelectSegment = function(id) {
                    dioxus.send({ "type": "select", "id": id });
                };
                window.__sendTimelinePlaySegment = function(id) {
                    dioxus.send({ "type": "play_segment", "id": id });
                };
                window.__sendTimelineReorderSegment = function(fromIdx, toIdx) {
                    dioxus.send({ "type": "reorder_segment", "from": fromIdx, "to": toIdx });
                };
                window.__sendTimelineTimeUpdate = function(time) {
                    dioxus.send({ "type": "timeupdate", "time": time });
                };
                window.__sendTimelineZoom = function(newZoom) {
                    dioxus.send({ "type": "zoom", "zoom": newZoom });
                };
                window.__sendTimelinePlayback = function(playing) {
                    dioxus.send({ "type": "playback", "playing": playing });
                };
                window.__sendTimelineTogglePlay = function() {
                    dioxus.send({ "type": "toggle_play" });
                };
                window.__sendTimelineStepFrame = function(frames) {
                    dioxus.send({ "type": "step_frame", "frames": frames });
                };
                window.__sendTimelineSeekRelative = function(delta) {
                    dioxus.send({ "type": "seek_relative", "delta": delta });
                };
                window.__sendTimelineSetIn = function() {
                    var t = (window.__hybridcutTimeline && typeof window.__hybridcutTimeline.getCurrentTime === 'function')
                        ? window.__hybridcutTimeline.getCurrentTime()
                        : null;
                    dioxus.send({ "type": "set_in", "time": t });
                };
                window.__sendTimelineSetOut = function() {
                    var t = (window.__hybridcutTimeline && typeof window.__hybridcutTimeline.getCurrentTime === 'function')
                        ? window.__hybridcutTimeline.getCurrentTime()
                        : null;
                    dioxus.send({ "type": "set_out", "time": t });
                };
                window.__sendTimelineJumpIn = function() {
                    dioxus.send({ "type": "jump_in" });
                };
                window.__sendTimelineJumpOut = function() {
                    dioxus.send({ "type": "jump_out" });
                };
                if (window.__hybridcutTimeline) {
                    window.__hybridcutTimeline.init();
                }
            "#);

            while let Ok(msg) = eval_channel.recv::<serde_json::Value>().await {
                if let Some(msg_type) = msg.get("type").and_then(|t| t.as_str()) {
                    match msg_type {
                        "seek" => {
                            if let Some(time) = msg.get("time").and_then(|t| t.as_f64()) {
                                last_js_time.set(time);
                                if let Some(ref h) = on_time_update {
                                    h.call(time);
                                } else {
                                    on_seek.call(time);
                                }
                            }
                        }
                        "timeupdate" => {
                            if let Some(time) = msg.get("time").and_then(|t| t.as_f64()) {
                                last_js_time.set(time);
                                if let Some(ref h) = on_time_update {
                                    h.call(time);
                                } else {
                                    on_seek.call(time);
                                }
                            }
                        }
                        "select" => {
                            if let Some(id) = msg.get("id").and_then(|s| s.as_str()) {
                                on_select_segment.call(id.to_string());
                            }
                        }
                        "play_segment" => {
                            if let Some(id) = msg.get("id").and_then(|s| s.as_str()) {
                                if let Some(ref h) = on_play_segment {
                                    h.call(id.to_string());
                                }
                            }
                        }
                        "reorder_segment" => {
                            let from = msg.get("from").and_then(|v| v.as_u64()).map(|v| v as usize);
                            let to = msg.get("to").and_then(|v| v.as_u64()).map(|v| v as usize);
                            if let (Some(f), Some(t)) = (from, to) {
                                if let Some(ref reorder) = on_reorder_segment {
                                    reorder.call((f, t));
                                }
                            }
                        }
                        "zoom" => {
                            if let Some(z) = msg.get("zoom").and_then(|v| v.as_f64()) {
                                zoom.set(z);
                            }
                        }
                        "playback" => {
                            if let Some(p) = msg.get("playing").and_then(|v| v.as_bool()) {
                                if let Some(ref h) = on_playback_change {
                                    h.call(p);
                                }
                            }
                        }
                        "toggle_play" => {
                            if let Some(ref h) = on_toggle_play {
                                h.call(());
                            }
                        }
                        "step_frame" => {
                            if let Some(f) = msg.get("frames").and_then(|v| v.as_i64()) {
                                if let Some(ref h) = on_step_frame {
                                    h.call(f as i32);
                                }
                            }
                        }
                        "seek_relative" => {
                            if let Some(d) = msg.get("delta").and_then(|v| v.as_f64()) {
                                if let Some(ref h) = on_seek_relative {
                                    h.call(d);
                                }
                            }
                        }
                        "set_in" => {
                            if let Some(time) = msg.get("time").and_then(|t| t.as_f64()) {
                                last_js_time.set(time);
                                if let Some(ref h) = on_time_update {
                                    h.call(time);
                                }
                            }
                            if let Some(ref h) = on_set_in {
                                h.call(());
                            }
                        }
                        "set_out" => {
                            if let Some(time) = msg.get("time").and_then(|t| t.as_f64()) {
                                last_js_time.set(time);
                                if let Some(ref h) = on_time_update {
                                    h.call(time);
                                }
                            }
                            if let Some(ref h) = on_set_out {
                                h.call(());
                            }
                        }
                        "jump_in" => {
                            if let Some(ref h) = on_jump_in {
                                h.call(());
                            }
                        }
                        "jump_out" => {
                            if let Some(ref h) = on_jump_out {
                                h.call(());
                            }
                        }
                        _ => {}
                    }
                }
            }
        });
    });

    let keyframes = meta_ref.map(|m| m.keyframes.clone()).unwrap_or_default();
    let has_keyframes = keyframes.len() > 1;

    let film_btn_class = if *timeline_view.read() == "thumbnails" {
        "p-1 rounded transition ml-1 bg-teal-600/30 text-teal-400 cursor-pointer"
    } else if thumbnails_loading {
        "p-1 rounded transition ml-1 bg-teal-600/30 text-teal-400 animate-pulse cursor-pointer"
    } else {
        "p-1 rounded transition ml-1 hover:bg-zinc-800 text-zinc-300 cursor-pointer"
    };

    let film_btn_title = if thumbnails_loading {
        "Generating Thumbnails..."
    } else if *timeline_view.read() == "thumbnails" {
        "Hide Thumbnails"
    } else {
        "Show Thumbnails"
    };

    let wave_btn_class = if *timeline_view.read() == "waveform" {
        "p-1 rounded transition ml-1 bg-teal-600/30 text-teal-400 hover:bg-teal-600/40 cursor-pointer"
    } else if waveform_loading {
        "p-1 rounded transition ml-1 bg-teal-600/30 text-teal-400 animate-pulse cursor-pointer"
    } else {
        "p-1 rounded transition ml-1 hover:bg-zinc-800 text-zinc-300 cursor-pointer"
    };

    let wave_btn_title = if waveform_loading {
        "Generating Waveform..."
    } else if *timeline_view.read() == "waveform" {
        "Hide Waveform"
    } else {
        "Show Waveform"
    };

    let track_height_class = if is_expanded {
        "relative h-40 bg-zinc-900/80 rounded-lg border border-zinc-800/80 overflow-hidden transition-[height] duration-200 ease-in-out cursor-pointer select-none"
    } else {
        "relative h-14 bg-zinc-900/80 rounded-lg border border-zinc-800/80 overflow-hidden transition-[height] duration-200 ease-in-out cursor-pointer select-none"
    };

    let is_zoomed = timeline_width > 1.05;
    let scroll_container_height = if is_expanded { "176px" } else { "72px" };
    let scroll_container_padding = if is_zoomed { "pt-2 pb-0" } else { "py-2" };
    let scroll_container_class = format!(
        "relative overflow-x-auto overflow-y-hidden px-3 {} bg-zinc-950 timeline-scroll-track select-none rounded-b-xl transition-[height] duration-200 ease-in-out{}",
        scroll_container_padding,
        if is_zoomed { " is-zoomed" } else { "" }
    );
    let scroll_container_style = format!(
        "height: {}; min-height: {}; max-height: {};",
        scroll_container_height, scroll_container_height, scroll_container_height
    );

    rsx! {
        div { class: "flex flex-col bg-zinc-950 border border-zinc-800 rounded-xl select-none shrink-0 w-full relative",
            div { class: "flex items-center justify-between px-3 py-1.5 bg-zinc-900 border-b border-zinc-800 text-xs text-zinc-400 rounded-t-xl",
                div { class: "flex items-center gap-2 shrink-0 min-w-[130px]",
                    if has_keyframes {
                        span { class: "text-[11px] text-zinc-500 font-medium",
                            "{keyframes.len()} Keyframes"
                        }
                    }
                }

                // Center: IN/OUT clip editor (passed in from app.rs). The playhead time/frame display
                // moved to the player's transport bar (PlayheadHud) to give the video more height.
                div { class: "flex items-center justify-center flex-1 mx-2 min-w-0",
                    if let Some(center) = header_center {
                        {center}
                    }
                }

                div { class: "flex items-center gap-1.5 shrink-0 min-w-[130px] justify-end",
                    // Zoom selector (same style as the player's speed selector)
                    {
                        let selected_zoom = (cur_zoom.round() as i32).clamp(1, 20);
                        rsx! {
                            select {
                                id: "timeline-zoom-select",
                                class: "main-tool-select bg-zinc-950 border border-zinc-700 text-zinc-300 text-xs rounded-md px-2 py-1 focus:outline-none focus:border-teal-500 cursor-pointer",
                                title: "Timeline Zoom Level",
                                value: "{selected_zoom}",
                                onchange: move |e| {
                                    if let Ok(z_val) = e.value().parse::<f64>() {
                                        zoom.set(z_val);
                                        let t = *current_time.peek();
                                        let _ = dioxus::document::eval(&format!(
                                            "if (window.__hybridcutTimeline) window.__hybridcutTimeline.setZoom({:.2}, {:.4});",
                                            z_val, t
                                        ));
                                    }
                                },
                                for z in 1..=20 {
                                    option { key: "{z}", value: "{z}", selected: z == selected_zoom, "{z}x" }
                                }
                            }
                        }
                    }

                    button {
                        r#type: "button",
                        class: "{film_btn_class}",
                        title: "{film_btn_title}",
                        onclick: move |_| {
                            if *timeline_view.read() == "thumbnails" {
                                timeline_view.set("timeline".to_string());
                            } else {
                                timeline_view.set("thumbnails".to_string());
                                if thumbnails.is_empty() && !thumbnails_loading {
                                    if let Some(ref req) = on_request_thumbnails {
                                        req.call(());
                                    }
                                }
                            }
                        },
                        svg {
                            class: "w-3.5 h-3.5",
                            view_box: "24 24 208 208",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "16",
                            stroke_linejoin: "round",
                            // Thumbnails: grid of video frames
                            rect { x: "50", y: "62", width: "60", height: "42", rx: "12" }
                            rect { x: "146", y: "62", width: "60", height: "42", rx: "12" }
                            rect { x: "50", y: "152", width: "60", height: "42", rx: "12" }
                            rect { x: "146", y: "152", width: "60", height: "42", rx: "12" }
                        }
                    }

                    button {
                        r#type: "button",
                        class: "{wave_btn_class}",
                        title: "{wave_btn_title}",
                        onclick: move |_| {
                            if *timeline_view.read() == "waveform" {
                                timeline_view.set("timeline".to_string());
                            } else {
                                timeline_view.set("waveform".to_string());
                                if waveform_url.is_none() && !waveform_loading {
                                    if let Some(ref req) = on_request_waveform {
                                        req.call(());
                                    }
                                }
                            }
                        },
                        svg {
                            class: "w-3.5 h-3.5",
                            view_box: "24 24 208 208",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "16",
                            stroke_linecap: "round",
                            path { d: "M52 112V144M90 80V176M128 48V208M166 76V180M204 108V148" }
                        }
                    }
                }
            }

            div {
                id: "timeline-scroll-container",
                class: "{scroll_container_class}",
                style: "{scroll_container_style}",
                div {
                    id: "timeline-track-container",
                    "data-duration": "{effective_duration:.4}",
                    "data-fps": "{effective_fps:.4}",
                    class: "{track_height_class}",
                    style: "width: {zoom_pct:.1}%; min-width: min(100%, 1200px);",

                    // Media Views: Waveform or Filmstrip (replaces normal clip segments view)
                    if *timeline_view.read() == "waveform" {
                        AudioWaveform {
                            waveform_url: waveform_url.clone(),
                            loading: waveform_loading || loading_media,
                        }
                    } else if *timeline_view.read() == "thumbnails" {
                        Filmstrip {
                            thumbnails: thumbnails.clone(),
                            loading: thumbnails_loading,
                        }
                    }

                    if has_keyframes {
                        KeyframeMarkers {
                            keyframes: keyframes.clone(),
                            duration: effective_duration,
                            on_seek: on_seek,
                            entry_mode: entry_mode.clone(),
                            active_segment: segments.iter().find(|s| active_segment_id.as_deref() == Some(&s.id)).cloned().or_else(|| segments.first().cloned()),
                            on_update_segment: on_update_segment,
                        }
                    }

                    // Render Cut Segments only in the normal timeline view
                    if *timeline_view.read() == "timeline" {
                        for (idx, seg) in segments.iter().enumerate() {
                            {
                                let pos = clip_positions.get(idx).cloned().unwrap_or(TimelineClipPosition {
                                    segment_id: seg.id.clone(),
                                    index: idx,
                                    timeline_start: seg.start,
                                    timeline_end: seg.end,
                                    duration: (seg.end - seg.start).max(0.0),
                                    source_start: seg.start,
                                    source_end: seg.end,
                                });

                                let start_pct = ((pos.timeline_start / effective_duration) * 100.0).clamp(0.0, 100.0);
                                let end_pct = ((pos.timeline_end / effective_duration) * 100.0).clamp(0.0, 100.0);

                                let next_pos = clip_positions.get(idx + 1);
                                let next_start_pct = if let Some(np) = next_pos {
                                    ((np.timeline_start / effective_duration) * 100.0).clamp(start_pct, 100.0)
                                } else {
                                    100.0
                                };

                                let raw_width_pct = (end_pct - start_pct).max(0.0);
                                let max_available_pct = (next_start_pct - start_pct).max(0.0);
                                let width_pct = raw_width_pct.min(max_available_pct);

                                let approx_px_width = width_pct * cur_zoom * 12.0;
                                let is_narrow = approx_px_width < 22.0;

                                let is_active = active_segment_id.as_deref() == Some(&seg.id);
                                let seg_color = if seg.color.is_empty() { "#14b8a6" } else { &seg.color };
                                let seg_id = seg.id.clone();
                                let clip_name = if seg.name.is_empty() { format!("Clip {}", idx + 1) } else { seg.name.clone() };
                                let seg_title = format!("{} ({})", clip_name, format_timecode(pos.duration, false));

                                let min_width = if is_reordered || next_pos.is_some() { "0px" } else { "2px" };
                                // Crisp, stroke-free flat fill: left and right edges sit on the exact
                                // In/Out pixel. Dark mode uses the bright palette; light mode uses the
                                // darker shades via `.hc-timeline-seg` CSS variables in style.css.
                                let segment_style = format!(
                                    "left: {:.3}%; width: {:.3}%; min-width: {}; --seg-color: {};",
                                    start_pct, width_pct, min_width, seg_color
                                );

                                let seg_class = if is_active {
                                    "hc-timeline-seg is-active absolute inset-y-0 transition-colors cursor-pointer hover:brightness-110"
                                } else {
                                    "hc-timeline-seg absolute inset-y-0 transition-colors cursor-pointer hover:brightness-125"
                                };

                                let clip_num = {
                                    let digits = seg.name.chars().filter(|c| c.is_ascii_digit()).collect::<String>();
                                    if let Ok(num) = digits.parse::<usize>() {
                                        format!("{}", num)
                                    } else {
                                        format!("{}", idx + 1)
                                    }
                                };

                                let badge_class = "absolute inset-0 flex items-center justify-center select-none pointer-events-none";
                                let badge_span_class = if is_active {
                                    "hc-seg-num text-[11px] font-extrabold font-mono leading-none scale-110"
                                } else {
                                    "hc-seg-num text-[11px] font-bold font-mono leading-none"
                                };

                                rsx! {
                                    div {
                                        key: "{seg.id}",
                                        id: "segment-{seg_id}",
                                        class: "{seg_class}",
                                        style: "{segment_style}",
                                        title: "{seg_title}",
                                        if !is_narrow {
                                            div {
                                                class: "{badge_class}",
                                                span {
                                                    class: "{badge_span_class}",
                                                    "{clip_num}"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div {
                        id: "timeline-playhead",
                        class: "absolute top-0 bottom-0 w-0.5 bg-rose-500 z-40 pointer-events-none -translate-x-1/2 will-change-[left]",
                        style: "left: {playhead_pct:.3}%;",
                        div { class: "w-3.5 h-3.5 bg-rose-500 rounded-b-sm -translate-x-[6px] shadow-md border border-rose-400 cursor-ew-resize pointer-events-auto" }
                    }
                }
            }
        }
    }
}

#[component]
fn KeyframeMarkers(
    keyframes: Vec<f64>,
    duration: f64,
    on_seek: EventHandler<f64>,
    entry_mode: String,
    active_segment: Option<Segment>,
    on_update_segment: Option<EventHandler<(f64, f64)>>,
) -> Element {
    if keyframes.is_empty() || duration <= 0.0 {
        return rsx! {};
    }
    let is_keyframe_mode = entry_mode == "keyframe";

    rsx! {
        div {
            class: "absolute inset-x-0 bottom-0 h-3 pointer-events-none",
            style: "z-index: 35;",
            for (idx, &kf_time) in keyframes.iter().enumerate() {
                {
                    let pct = (kf_time / duration) * 100.0;
                    if pct >= 0.0 && pct <= 100.0 {
                        let tooltip = if is_keyframe_mode {
                            format!("Keyframe #{}: {} (Click to snap In/Out marker)", idx, format_timecode(kf_time, true))
                        } else {
                            format!("Keyframe (I-Frame): {}", format_timecode(kf_time, true))
                        };
                        let marker_class = if is_keyframe_mode {
                            "w-1.5 h-3 bg-amber-400 hover:h-5 hover:w-2 hover:bg-amber-300"
                        } else {
                            "w-1 h-2.5 bg-amber-400/90 hover:h-4 hover:w-1.5 hover:bg-amber-300"
                        };
                        let act_seg = active_segment.clone();
                        let on_upd = on_update_segment.clone();

                        rsx! {
                            div {
                                key: "{idx}",
                                style: "left: {pct}%;",
                                title: "{tooltip}",
                                onclick: move |e: MouseEvent| {
                                    e.stop_propagation();
                                    on_seek.call(kf_time);
                                    if is_keyframe_mode {
                                        if let Some(ref seg) = act_seg {
                                            if let Some(ref upd) = on_upd {
                                                let dist_to_start = (kf_time - seg.start).abs();
                                                let dist_to_end = (kf_time - seg.end).abs();
                                                if dist_to_start <= dist_to_end {
                                                    let valid_in = kf_time.clamp(0.0, (seg.end - 0.05).max(0.0));
                                                    upd.call((valid_in, seg.end));
                                                } else {
                                                    let valid_out = kf_time.clamp(seg.start + 0.05, duration);
                                                    upd.call((seg.start, valid_out));
                                                }
                                            }
                                        }
                                    }
                                },
                                class: "absolute -bottom-0.5 -translate-x-1/2 rounded-sm pointer-events-auto cursor-pointer transition-all shadow-sm shadow-black/50 {marker_class}"
                            }
                        }
                    } else {
                        rsx! {}
                    }
                }
            }
        }
    }
}

#[component]
fn Filmstrip(thumbnails: Vec<ThumbnailItem>, loading: bool) -> Element {
    if loading && thumbnails.is_empty() {
        rsx! {
            div { class: "absolute inset-0 bg-zinc-900/60 flex items-center justify-center text-xs text-zinc-400 font-medium gap-2",
                svg { class: "w-4 h-4 animate-spin text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                    path { d: "M21 12a9 9 0 1 1-6.219-8.56" }
                }
                "Generating thumbnail filmstrip..."
            }
        }
    } else if thumbnails.is_empty() {
        rsx! {
            div { class: "absolute inset-0 flex items-center justify-center text-xs text-zinc-500 font-medium select-none pointer-events-none",
                "No thumbnails available"
            }
        }
    } else {
        rsx! {
            div { class: "absolute inset-0 flex overflow-hidden opacity-90 pointer-events-none select-none bg-zinc-950/40",
                for (idx, t) in thumbnails.iter().enumerate() {
                    div {
                        key: "{idx}",
                        class: "flex-1 h-full border-r border-zinc-900/40 relative overflow-hidden bg-zinc-900",
                        img {
                            src: "{t.data_url}",
                            alt: "",
                            class: "w-full h-full object-cover pointer-events-none",
                            loading: "lazy",
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn AudioWaveform(waveform_url: Option<String>, loading: bool) -> Element {
    use_effect(use_reactive((&waveform_url,), move |(url,)| {
        if url.is_some() {
            let _ = dioxus::document::eval(r#"
                setTimeout(function() {
                    var img = document.getElementById('hybridcut-waveform-img');
                    if (img && window.__scaleWaveform) {
                        if (img.complete) {
                            window.__scaleWaveform(img);
                        } else {
                            img.onload = function() { window.__scaleWaveform(img); };
                        }
                    }
                }, 50);
            "#);
        }
    }));

    if loading {
        rsx! {
            div { class: "absolute inset-0 bg-zinc-900/60 flex items-center justify-center text-xs text-zinc-400 font-medium gap-2",
                svg { class: "w-4 h-4 animate-spin text-teal-400", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                    path { d: "M21 12a9 9 0 1 1-6.219-8.56" }
                }
                "Generating waveform..."
            }
        }
    } else if let Some(url) = waveform_url {
        rsx! {
            div { class: "hc-waveform absolute inset-0 flex items-center overflow-hidden bg-zinc-950/40 pointer-events-none select-none opacity-90 mix-blend-screen",
                img {
                    id: "hybridcut-waveform-img",
                    src: "{url}",
                    alt: "Waveform",
                    class: "w-full h-full object-fill pointer-events-none transition-transform duration-300",
                }
            }
        }
    } else {
        rsx! {
            div { class: "absolute inset-0 flex items-center justify-center text-xs text-zinc-500 font-medium select-none pointer-events-none",
                "No waveform available"
            }
        }
    }
}
