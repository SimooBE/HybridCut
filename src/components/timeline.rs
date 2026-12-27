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
    keyframes: Vec<f64>,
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
    #[props(default)]
    header_center: Option<Element>,
) -> Element {
    let meta_ref = metadata.as_ref();
    let effective_duration = meta_ref.map(|m| m.duration).unwrap_or(duration).max(0.1);
    let effective_fps = meta_ref
        .map(|m| if m.fps > 0.0 { m.fps } else { 30.0 })
        .unwrap_or(if fps > 0.0 { fps } else { 30.0 });
    let peek_time = *current_time.peek();
    let mut zoom = use_signal(|| 1.0f64);
    let mut timeline_view = use_signal(|| "timeline".to_string());

    let is_reordered = is_clip_order_changed(&segments);
    let pieces = if is_reordered { timeline_pieces(&segments, effective_duration) } else { Vec::new() };
    let clip_positions: Vec<TimelineClipPosition> = if is_reordered {
        pieces.iter().filter(|p| !p.segment_id.is_empty()).cloned().collect()
    } else {
        compute_timeline_clip_positions(&segments, false)
    };
    let shows_order = is_reordered && *timeline_view.read() == "timeline";
    let playhead_place =
        if shows_order { place_on_timeline(&pieces, active_segment_id.as_deref(), peek_time) } else { peek_time };
    let active_range = segments
        .iter()
        .find(|s| Some(s.id.as_str()) == active_segment_id.as_deref())
        .map(|s| (s.start, s.end));
    let playhead_place = playhead_place + rest_of_last_frame(active_range, peek_time, effective_fps);
    let playhead_pct = ((playhead_place / effective_duration) * 100.0).clamp(0.0, 100.0);
    let order_js = if is_reordered { order_list(&pieces) } else { "[]".to_string() };
    let last_js_time = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(-1.0f64)));

    let cur_zoom = *zoom.read();
    let is_expanded = *timeline_view.read() == "thumbnails" || *timeline_view.read() == "waveform";
    let timeline_width = if *timeline_view.read() == "waveform" { cur_zoom.max(1.35) } else { cur_zoom };
    let zoom_pct = timeline_width * 100.0;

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

    use_effect(use_reactive((&effective_duration, &effective_fps), move |(d, f)| {
        let sync_js = format!(
            "if (window.__hybridcutTimeline) {{ window.__hybridcutTimeline.duration = {:.4}; window.__hybridcutTimeline.fps = {:.4}; }} const t = document.getElementById('timeline-track-container'); if (t) {{ t.dataset.duration = '{:.4}'; t.dataset.fps = '{:.4}'; }}",
            d, f, d, f
        );
        let _ = dioxus::document::eval(&sync_js);
    }));

    use_effect(use_reactive((&cur_zoom,), move |(z,)| {
        let t = *current_time.peek();
        let zoom_js = format!("if (window.__hybridcutTimeline) {{ window.__hybridcutTimeline.setZoom({:.2}, {:.4}); }}", z, t);
        let _ = dioxus::document::eval(&zoom_js);
    }));

    use_effect(use_reactive((&active_segment_id,), move |(act_id,)| {
        let id_val = act_id.as_deref().unwrap_or("");
        let sync_js = format!(
            "if (window.__hybridcutTimeline) {{ window.__hybridcutTimeline.setActiveSegment({:?}); }}",
            id_val
        );
        let _ = dioxus::document::eval(&sync_js);
    }));

    use_effect(use_reactive((&active_range, &effective_fps), move |(range, _fps)| {
        let range = range.map_or("null".to_string(), |(start, end)| format!("[{start:.5}, {end:.5}]"));
        let _ = dioxus::document::eval(&format!(
            "if (window.__hybridcutTimeline) window.__hybridcutTimeline.setActiveRange({range});"
        ));
    }));

    use_effect(use_reactive((&order_js, &shows_order), move |(order, mapped)| {
        let _ = dioxus::document::eval(&format!(
            "if (window.__hybridcutTimeline) window.__hybridcutTimeline.setOrder({order}, {mapped});"
        ));
    }));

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

                div { class: "flex items-center justify-center flex-1 mx-2 min-w-0",
                    if let Some(center) = header_center {
                        {center}
                    }
                }

                div { class: "flex items-center gap-1.5 shrink-0 min-w-[130px] justify-end",
                    {
                        let selected_zoom = (cur_zoom.round() as i32).clamp(1, 20);
                        rsx! {
                            svg {
                                class: "w-4 h-4 text-zinc-500 shrink-0",
                                view_box: "0 0 24 24",
                                fill: "none",
                                stroke: "currentColor",
                                stroke_width: "2",
                                circle { cx: "11", cy: "11", r: "7" }
                                line { x1: "20", y1: "20", x2: "16", y2: "16" }
                                line { x1: "11", y1: "8", x2: "11", y2: "14" }
                                line { x1: "8", y1: "11", x2: "14", y2: "11" }
                            }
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
                            order: if shows_order { pieces.clone() } else { Vec::new() },
                            on_seek: on_seek,
                            entry_mode: entry_mode.clone(),
                            active_segment: segments.iter().find(|s| active_segment_id.as_deref() == Some(&s.id)).cloned().or_else(|| segments.first().cloned()),
                            on_update_segment: on_update_segment,
                        }
                    }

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
                                let seg_color = crate::state::clip_css_color(&seg.color);
                                let seg_id = seg.id.clone();
                                let clip_name = if seg.name.is_empty() { format!("Clip {}", idx + 1) } else { seg.name.clone() };
                                let seg_title = format!("{} ({})", clip_name, format_timecode(pos.duration, false));

                                let min_width = if is_reordered || next_pos.is_some() { "0px" } else { "2px" };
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

fn timeline_pieces(segments: &[Segment], duration: f64) -> Vec<TimelineClipPosition> {
    let mut by_time: Vec<&Segment> = segments.iter().collect();
    by_time.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut empty_parts = Vec::new();
    let mut covered = 0.0f64;
    for seg in &by_time {
        empty_parts.push((covered, seg.start));
        covered = covered.max(seg.end);
    }
    empty_parts.push((covered, duration));

    let mut pieces = Vec::new();
    let mut place = 0.0;
    let mut add = |id: &str, start: f64, end: f64, index: usize| {
        if end - start < 0.005 && id.is_empty() {
            return;
        }
        let length = (end - start).max(0.0);
        pieces.push(TimelineClipPosition {
            segment_id: id.to_string(),
            index,
            timeline_start: place,
            timeline_end: place + length,
            duration: length,
            source_start: start,
            source_end: end,
        });
        place += length;
    };
    for (n, (start, end)) in empty_parts.iter().enumerate() {
        add("", *start, *end, n);
        if let Some(seg) = segments.get(n) {
            add(&seg.id, seg.start, seg.end, n);
        }
    }
    if place > duration && place > 0.0 {
        for p in &mut pieces {
            p.timeline_start *= duration / place;
            p.timeline_end *= duration / place;
        }
    }
    pieces
}

fn holds(p: &TimelineClipPosition, time: f64) -> bool {
    time >= p.source_start - 0.001 && time < p.source_end - 0.001
}

fn place_in_clip(p: &TimelineClipPosition, time: f64) -> f64 {
    let share = (time - p.source_start) / p.duration.max(0.001);
    p.timeline_start + share.clamp(0.0, 1.0) * (p.timeline_end - p.timeline_start)
}

fn rest_of_last_frame(range: Option<(f64, f64)>, time: f64, fps: f64) -> f64 {
    let frame = 1.0 / fps.max(1.0);
    match range {
        Some((start, end)) if end - start > frame * 1.5 && (end - frame - time).abs() < frame / 2.0 => end - time,
        _ => 0.0,
    }
}

fn place_on_timeline(positions: &[TimelineClipPosition], active: Option<&str>, time: f64) -> f64 {
    let distance = |p: &TimelineClipPosition| (p.source_start - time).max(time - p.source_end).max(0.0);
    positions
        .iter()
        .find(|p| Some(p.segment_id.as_str()) == active && holds(p, time))
        .or_else(|| positions.iter().find(|p| holds(p, time)))
        .or_else(|| positions.iter().min_by(|a, b| distance(a).total_cmp(&distance(b))))
        .map_or(time, |p| place_in_clip(p, time))
}

fn order_list(positions: &[TimelineClipPosition]) -> String {
    let clips: Vec<_> = positions
        .iter()
        .filter(|p| p.duration > 0.0)
        .map(|p| {
            serde_json::json!({
                "id": p.segment_id,
                "start": p.source_start,
                "end": p.source_end,
                "from": p.timeline_start,
                "width": p.timeline_end - p.timeline_start,
            })
        })
        .collect();
    serde_json::Value::Array(clips).to_string()
}

const MOST_MARKERS: usize = 8000;

#[component]
fn KeyframeMarkers(
    keyframes: Vec<f64>,
    duration: f64,
    order: Vec<TimelineClipPosition>,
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
            for (idx, &kf_time) in keyframes.iter().enumerate().step_by(keyframes.len() / MOST_MARKERS + 1) {
                {
                    let place = if order.is_empty() {
                        kf_time
                    } else {
                        order.iter().find(|p| holds(p, kf_time)).map_or(-1.0, |p| place_in_clip(p, kf_time))
                    };
                    let pct = (place / duration) * 100.0;
                    if pct >= 0.0 && pct <= 100.0 {
                        let tooltip = if is_keyframe_mode {
                            format!("Keyframe #{}: {} (Click to snap In/Out marker)", idx, format_timecode(kf_time, true))
                        } else {
                            format!("Keyframe: {}", format_timecode(kf_time, true))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn clips() -> Vec<Segment> {
        [("c", 18.0, 25.0), ("a", 0.0, 5.0), ("b", 7.0, 15.0)]
            .iter()
            .map(|(id, from, to)| Segment::new(id, id, *from, *to, "#fff"))
            .collect()
    }

    #[test]
    fn moved_clips_leave_the_empty_parts_alone() {
        let clips = clips();
        assert!(is_clip_order_changed(&clips));
        let pieces = timeline_pieces(&clips, 30.0);
        let spans: Vec<_> =
            pieces.iter().map(|p| (p.segment_id.as_str(), p.timeline_start, p.timeline_end, p.source_start)).collect();
        assert_eq!(
            spans,
            [
                ("c", 0.0, 7.0, 18.0),
                ("", 7.0, 9.0, 5.0),
                ("a", 9.0, 14.0, 0.0),
                ("", 14.0, 17.0, 15.0),
                ("b", 17.0, 25.0, 7.0),
                ("", 25.0, 30.0, 25.0),
            ]
        );
        assert_eq!(place_on_timeline(&pieces, None, 20.0), 2.0);
        assert_eq!(place_on_timeline(&pieces, None, 1.0), 10.0);
        assert_eq!(place_on_timeline(&pieces, None, 6.0), 8.0);
    }

    #[test]
    fn the_playhead_touches_the_out_point() {
        let clip = Some((1.0, 3.0));
        assert!((rest_of_last_frame(clip, 2.96, 25.0) - 0.04).abs() < 1e-9);
        assert_eq!(rest_of_last_frame(clip, 2.92, 25.0), 0.0);
        assert_eq!(rest_of_last_frame(clip, 3.0, 25.0), 0.0);
        assert_eq!(rest_of_last_frame(Some((1.0, 1.04)), 1.0, 25.0), 0.0);
    }

    #[test]
    fn repeated_clips_still_fit() {
        let mut clips = clips();
        clips.push(Segment::new("d", "d", 0.0, 25.0, "#fff"));
        let pieces = timeline_pieces(&clips, 30.0);
        assert!((pieces.last().unwrap().timeline_end - 30.0).abs() < 0.001);
    }
}
