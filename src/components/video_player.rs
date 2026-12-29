use dioxus::prelude::*;
use crate::state::VideoMetadata;

const FIT_TOOL_ROW: &str = r#"
    const row = document.getElementById('hc-tool-row');
    if (row) {
        const steps = [['less', 1060], ['small', 1000], ['rows', 830]];
        new ResizeObserver(() => {
            const width = row.clientWidth;
            document.documentElement.dataset.room = steps.filter(([, limit]) => width > 0 && width < limit).map(([name]) => name).join(' ');
        }).observe(row);
    }
"#;

#[component]
pub fn VideoPlayer(
    metadata: Option<VideoMetadata>,
    is_playing: bool,
    volume: f64,
    is_muted: bool,
    playback_rate: f64,
    rotate_deg: i32,
    #[props(default = "none".to_string())]
    flip: String,
    crop_mode: String,
    custom_crop: Option<crate::state::CropRect>,
    #[props(default = 50.0)]
    crop_position: f64,
    on_toggle_play: EventHandler<()>,
    on_step_frame: EventHandler<i32>,
    on_seek_relative: EventHandler<f64>,
    on_jump_in: EventHandler<()>,
    on_jump_out: EventHandler<()>,
    on_set_in: EventHandler<()>,
    on_set_out: EventHandler<()>,
    on_toggle_mute: EventHandler<()>,
    on_set_volume: EventHandler<f64>,
    on_save_volume: EventHandler<f64>,
    on_change_rate: EventHandler<f64>,
    on_change_rotate: EventHandler<i32>,
    on_change_crop: EventHandler<String>,
    #[props(default)]
    on_change_custom_crop: EventHandler<crate::state::CropRect>,
    #[props(default)]
    on_change_crop_pos: EventHandler<f64>,
    #[props(default)]
    color_grade: crate::state::ColorGradeSettings,
    #[props(default)]
    on_change_color_grade: EventHandler<crate::state::ColorGradeSettings>,
    on_take_snapshot: EventHandler<()>,
    #[props(default)]
    audio_channel_repair: Option<String>,
    #[props(default)]
    transport_left: Option<Element>,
    #[props(default)]
    muted_ranges: Vec<(f64, f64)>,
    #[props(default)]
    clip_speeds: Vec<(f64, f64, f64)>,
    #[props(default)]
    clip_zooms: Vec<(String, f64, f64, crate::state::ClipZoom)>,
    #[props(default)]
    clip_blurs: Vec<(String, f64, f64, crate::state::ClipBlur)>,
    #[props(default)]
    clip_overlays: Vec<(String, f64, f64, Vec<crate::state::OverlayItem>)>,
    #[props(default)]
    tool_bar: Option<Element>,
    #[props(default)]
    is_blur_on: bool,
    #[props(default)]
    is_overlay_on: bool,
    #[props(default)]
    on_toggle_blur: EventHandler<()>,
    #[props(default)]
    on_toggle_overlay: EventHandler<()>,
    #[props(default)]
    cut_ranges: Vec<(f64, f64)>,
    #[props(default)]
    on_change_audio_track: EventHandler<usize>,
) -> Element {
    let repair_file = metadata.as_ref().map(|m| m.file_path.clone()).unwrap_or_default();

    let mut audio_track_sel = use_signal(|| (String::new(), 0usize));
    let mut subtitle_sel = use_signal(|| (String::new(), None::<usize>));
    let mut show_tracks_popover = use_signal(|| false);
    let mut skip_gaps_sel = use_signal(|| (String::new(), false));
    let audio_track_n = {
        let sel = audio_track_sel.read();
        if sel.0 == repair_file { sel.1 } else { 0 }
    };
    let subtitle_n: Option<usize> = {
        let sel = subtitle_sel.read();
        if sel.0 == repair_file { sel.1 } else { None }
    };
    let skip_gaps_on = {
        let sel = skip_gaps_sel.read();
        sel.0 == repair_file && sel.1 && !cut_ranges.is_empty()
    };
    use_effect(use_reactive((&repair_file,), move |_| {
        show_tracks_popover.set(false);
    }));
    dioxus::desktop::use_wry_event_handler(move |event, _| {
        if let dioxus::desktop::tao::event::Event::WindowEvent { event, .. } = event {
            let should_dismiss = matches!(
                event,
                dioxus::desktop::tao::event::WindowEvent::Focused(false)
                    | dioxus::desktop::tao::event::WindowEvent::Moved(_)
                    | dioxus::desktop::tao::event::WindowEvent::Resized(_)
            );
            if should_dismiss && *show_tracks_popover.read() {
                show_tracks_popover.set(false);
            }
        }
    });
    #[cfg(target_os = "windows")]
    {
        use_future(move || async move {
            use dioxus::desktop::tao::platform::windows::WindowExtWindows;
            let hwnd = dioxus::desktop::window().hwnd();
            let mut rx = crate::components::header::win_titlebar_dismiss::subscribe(hwnd);
            loop {
                match rx.recv().await {
                    Ok(()) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        if *show_tracks_popover.read() {
                            show_tracks_popover.set(false);
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }
    use_effect(use_reactive((&skip_gaps_on, &cut_ranges, &repair_file), move |(enabled, ranges, _)| {
        let ranges_js = format!(
            "[{}]",
            ranges
                .iter()
                .filter(|(s, e)| e > s)
                .map(|(s, e)| format!("[{:.4},{:.4}]", s, e))
                .collect::<Vec<_>>()
                .join(",")
        );
        let _ = dioxus::document::eval(&format!(
            "if (window.__hybridcutTimeline && window.__hybridcutTimeline.setSkipGaps) window.__hybridcutTimeline.setSkipGaps({}, {});",
            if enabled { "true" } else { "false" },
            ranges_js
        ));
    }));
    use_effect(use_reactive((&audio_track_n, &repair_file), move |(n, _)| {
        let _ = dioxus::document::eval(&format!(
            "if (window.__hybridcutTimeline && window.__hybridcutTimeline.setAudioTrack) window.__hybridcutTimeline.setAudioTrack({});",
            n
        ));
    }));
    let (audio_choices, subtitle_choices): (Vec<(usize, String)>, Vec<(usize, String)>) = {
        let mut audio = Vec::new();
        let mut subs = Vec::new();
        if let Some(ref m) = metadata {
            let mut sub_pos = 0usize;
            for st in m.streams.iter() {
                let lang = st
                    .language
                    .as_deref()
                    .filter(|l| !l.is_empty() && *l != "und")
                    .map(|l| format!(" · {}", l.to_uppercase()))
                    .unwrap_or_default();
                let clean_title = st
                    .title
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| {
                        !t.is_empty()
                            && !matches!(
                                t.to_ascii_lowercase().as_str(),
                                "stereo"
                                    | "mono"
                                    | "5.1"
                                    | "7.1"
                                    | "surround"
                                    | "soundhandler"
                                    | "soundhandle"
                                    | "core media audio"
                            )
                    });
                if st.codec_type == "audio" {
                    let n = audio.len();
                    let ch = match st.channels {
                        Some(1) => " · Mono",
                        Some(2) => " · Stereo",
                        Some(6) => " · 5.1",
                        Some(8) => " · 7.1",
                        _ => "",
                    };
                    let mut label = format!("Audio {}{} · {}{}", n + 1, lang, st.codec_name.to_uppercase(), ch);
                    if let Some(t) = clean_title {
                        if !label.to_ascii_lowercase().contains(&t.to_ascii_lowercase()) {
                            label.push_str(&format!(" · {}", t));
                        }
                    }
                    audio.push((n, label));
                } else if st.codec_type == "subtitle" {
                    if matches!(st.codec_name.as_str(), "subrip" | "srt" | "ass" | "ssa" | "mov_text" | "webvtt" | "text") {
                        let mut label = format!("Subtitles {}{}", subs.len() + 1, lang);
                        if let Some(t) = clean_title {
                            if !label.to_ascii_lowercase().contains(&t.to_ascii_lowercase()) {
                                label.push_str(&format!(" · {}", t));
                            }
                        }
                        subs.push((sub_pos, label));
                    }
                    sub_pos += 1;
                }
            }
        }
        (audio, subs)
    };
    let server_port_subs = crate::media::server::SERVER_PORT.load(std::sync::atomic::Ordering::Relaxed);
    let subtitle_url: Option<String> = match (subtitle_n, metadata.as_ref()) {
        (Some(n), Some(m)) => Some(format!(
            "http://127.0.0.1:{}/subs?path={}&track={}",
            server_port_subs,
            urlencoding::encode(&m.file_path),
            n
        )),
        _ => None,
    };
    use_effect(use_reactive((&subtitle_url,), move |(url,)| {
        let arg = match url {
            Some(u) => format!("{:?}", u),
            None => "null".to_string(),
        };
        let _ = dioxus::document::eval(&format!(
            "if (window.__hybridcutTimeline && window.__hybridcutTimeline.setSubtitleUrl) window.__hybridcutTimeline.setSubtitleUrl({});",
            arg
        ));
    }));
    use_effect(use_reactive((&audio_channel_repair, &repair_file, &muted_ranges), move |(repair, _file, ranges)| {
        let mode_str = repair.unwrap_or_else(|| "none".to_string());
        let ranges_js = format!(
            "[{}]",
            ranges
                .iter()
                .filter(|(s, e)| e > s)
                .map(|(s, e)| format!("[{:.3},{:.3}]", s, e))
                .collect::<Vec<_>>()
                .join(",")
        );
        let js = format!(
            r#"
            (function() {{
                window.__hcAudioRepairMode = {:?};
                window.__hcMutedRanges = {};
                if (!window.__hcApplyAudioRepair) {{
                    window.__hcApplyAudioRepair = function() {{
                        var mode = window.__hcAudioRepairMode || 'none';
                        var needed = (mode !== 'none') || (window.__hcMutedRanges || []).length > 0;
                        var els = [document.getElementById('hybridcut-video'), document.getElementById('hybridcut-audio-sidecar')];
                        els.forEach(function(el) {{
                            if (!el) return;
                            if (!needed && !el._hcGains) return;
                            if (!el._hcGains) {{
                                try {{
                                    var Ctx = window.AudioContext || window.webkitAudioContext;
                                    var ctx = window.__hcAudioCtx || (window.__hcAudioCtx = new Ctx());
                                    var source = ctx.createMediaElementSource(el);
                                    var splitter = ctx.createChannelSplitter(2);
                                    var merger = ctx.createChannelMerger(2);
                                    var gLL = ctx.createGain(), gLR = ctx.createGain();
                                    var gRL = ctx.createGain(), gRR = ctx.createGain();
                                    var clipMute = ctx.createGain();
                                    var toStereo = ctx.createGain();
                                    toStereo.channelCount = 2;
                                    toStereo.channelCountMode = 'explicit';
                                    source.connect(toStereo);
                                    toStereo.connect(splitter);
                                    splitter.connect(gLL, 0);
                                    splitter.connect(gLR, 0);
                                    splitter.connect(gRL, 1);
                                    splitter.connect(gRR, 1);
                                    gLL.connect(merger, 0, 0);
                                    gRL.connect(merger, 0, 0);
                                    gLR.connect(merger, 0, 1);
                                    gRR.connect(merger, 0, 1);
                                    merger.connect(clipMute);
                                    clipMute.connect(ctx.destination);
                                    el._hcGains = {{ ll: gLL, lr: gLR, rl: gRL, rr: gRR }};
                                    el._hcClipMute = clipMute;
                                    el._hcClipMuteTarget = 1;
                                    el.addEventListener('play', function() {{
                                        if (ctx.state === 'suspended') ctx.resume().catch(function(){{}});
                                    }});
                                }} catch (e) {{
                                    console.warn('Audio routing setup error:', e);
                                    return;
                                }}
                            }}
                            if (window.__hcAudioCtx && window.__hcAudioCtx.state === 'suspended') {{
                                window.__hcAudioCtx.resume().catch(function(){{}});
                            }}
                            var g = el._hcGains;
                            if (mode === 'left_to_both') {{
                                g.ll.gain.value = 1.0; g.lr.gain.value = 1.0; g.rl.gain.value = 0.0; g.rr.gain.value = 0.0;
                            }} else if (mode === 'right_to_both') {{
                                g.ll.gain.value = 0.0; g.lr.gain.value = 0.0; g.rl.gain.value = 1.0; g.rr.gain.value = 1.0;
                            }} else if (mode === 'blend_both' || mode === 'downmix_mono' || mode === 'auto') {{
                                g.ll.gain.value = 0.5; g.lr.gain.value = 0.5; g.rl.gain.value = 0.5; g.rr.gain.value = 0.5;
                            }} else {{
                                g.ll.gain.value = 1.0; g.lr.gain.value = 0.0; g.rl.gain.value = 0.0; g.rr.gain.value = 1.0;
                            }}
                        }});
                        if (needed && !window.__hcClipMuteLoop) {{
                            window.__hcClipMuteLoop = true;
                            var tick = function() {{
                                var v = document.getElementById('hybridcut-video');
                                var r = window.__hcMutedRanges || [];
                                var t = v ? v.currentTime : -1;
                                var inside = false;
                                for (var i = 0; i < r.length; i++) {{
                                    if (t >= r[i][0] && t < r[i][1]) {{ inside = true; break; }}
                                }}
                                var target = inside ? 0 : 1;
                                var ctx = window.__hcAudioCtx;
                                [v, document.getElementById('hybridcut-audio-sidecar')].forEach(function(el) {{
                                    if (el && el._hcClipMute && ctx && el._hcClipMuteTarget !== target) {{
                                        el._hcClipMute.gain.setTargetAtTime(target, ctx.currentTime, 0.005);
                                        el._hcClipMuteTarget = target;
                                    }}
                                }});
                                requestAnimationFrame(tick);
                            }};
                            requestAnimationFrame(tick);
                        }}
                    }};
                }}
                window.__hcApplyAudioRepair();
            }})();
            "#,
            mode_str, ranges_js
        );
        let _ = dioxus::document::eval(&js);
    }));

    let mut show_volume_slider = use_signal(|| false);
    let mut is_hovered = use_signal(|| false);
    let mut is_dragging_volume = use_signal(|| false);
    let mut is_flashing = use_signal(|| false);
    let mut visual_angle = use_signal(|| rotate_deg);
    let mut last_prop_deg = use_signal(|| rotate_deg);

    let mut show_color_panel = use_signal(|| false);
    let mut split_wipe_enabled = use_signal(|| false);
    use_effect(use_reactive((&repair_file,), move |_| {
        show_color_panel.set(false);
        split_wipe_enabled.set(false);
    }));

    let mut black_border_crop = use_signal(|| None::<crate::state::CropRect>);
    let mut is_detecting_black_borders = use_signal(|| false);
    let mut is_no_borders = use_signal(|| false);

    use_effect(use_reactive((&crop_mode, &metadata), move |(cm, meta)| {
        if cm == "black-borders" {
            if let Some(m) = meta {
                is_detecting_black_borders.set(true);
                black_border_crop.set(None);
                is_no_borders.set(false);
                let file_path = m.file_path.clone();
                let w = m.width;
                let h = m.height;
                let d = m.duration;
                spawn(async move {
                    let crop_res = tokio::task::spawn_blocking(move || {
                        crate::media::cutter::detect_black_border_crop(&file_path, w, h, d)
                    }).await.unwrap_or(None);

                    is_detecting_black_borders.set(false);
                    if let Some(c) = crop_res {
                        black_border_crop.set(Some(c));
                        is_no_borders.set(false);
                    } else {
                        black_border_crop.set(None);
                        is_no_borders.set(true);
                    }
                });
            }
        } else {
            is_detecting_black_borders.set(false);
            black_border_crop.set(None);
            is_no_borders.set(false);
        }
    }));

    use_hook(|| {
        let on_change_custom_crop = on_change_custom_crop.clone();
        let on_change_crop_pos = on_change_crop_pos.clone();
        let on_change_crop = on_change_crop.clone();
        let on_change_color_grade = on_change_color_grade.clone();
        spawn(async move {
            let mut eval_channel = dioxus::document::eval(r#"
                window.__sendCustomCrop = function(crop) {
                    dioxus.send({ "type": "custom_crop", "crop": crop });
                };
                window.__sendCropPosition = function(pos) {
                    dioxus.send({ "type": "crop_position", "position": pos });
                };
                window.__sendCropMode = function(mode) {
                    dioxus.send({ "type": "crop_mode", "mode": mode });
                };
                window.__sendColorGrade = function(grade) {
                    dioxus.send({ "type": "color_grade", "grade": grade });
                };
                if (window.__hybridcutCrop) {
                    window.__hybridcutCrop.init();
                }
                if (window.__hybridcutColor) {
                    window.__hybridcutColor.init();
                }
            "#);
            while let Ok(msg) = eval_channel.recv::<serde_json::Value>().await {
                if let Some(msg_type) = msg.get("type").and_then(|t| t.as_str()) {
                    match msg_type {
                        "custom_crop" => {
                            if let Some(c) = msg.get("crop") {
                                if let Ok(rect) = serde_json::from_value::<crate::state::CropRect>(c.clone()) {
                                    on_change_custom_crop.call(rect);
                                }
                            }
                        }
                        "crop_position" => {
                            if let Some(pos) = msg.get("position").and_then(|p| p.as_f64()) {
                                on_change_crop_pos.call(pos);
                            }
                        }
                        "crop_mode" => {
                            if let Some(m) = msg.get("mode").and_then(|v| v.as_str()) {
                                on_change_crop.call(m.to_string());
                            }
                        }
                        "color_grade" => {
                            if let Some(g) = msg.get("grade") {
                                if let Ok(parsed) = serde_json::from_value::<crate::state::ColorGradeSettings>(g.clone()) {
                                    on_change_color_grade.call(parsed);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        });
    });

    use_effect(use_reactive(
        (
            &color_grade,
            &split_wipe_enabled,
            &show_color_panel,
            &metadata,
        ),
        move |(cg, wipe, panel_open, _meta)| {
            let grade_json = serde_json::to_string(&cg).unwrap_or_else(|_| "{}".to_string());
            let js = format!(
                r#"if (window.__hybridcutColor) {{
                    window.__hybridcutColor.setGradeState({{
                        grade: {},
                        splitEnabled: {},
                        splitWipe: {},
                        panelOpen: {}
                    }});
                }}"#,
                grade_json,
                *wipe.read(),
                *wipe.read(),
                *panel_open.read(),
            );
            let _ = dioxus::document::eval(&js);
        },
    ));

    let orientation = (rotate_deg, flip.clone());
    use_effect(use_reactive((&crop_mode, &custom_crop, &crop_position, &black_border_crop, &is_detecting_black_borders, &is_no_borders, &metadata, &orientation),
        move |(cm, cc, cp, bbc, is_det, is_no, meta, (deg, flip))| {
            let js_custom = if let Some(c) = cc {
                format!(r#"{{"x":{:.6},"y":{:.6},"width":{:.6},"height":{:.6}}}"#, c.x, c.y, c.width, c.height)
            } else {
                r#"{"x":0.1,"y":0.1,"width":0.8,"height":0.8}"#.to_string()
            };
            let js_bbc = if let Some(c) = bbc.read().as_ref().map(|c| c.oriented(deg, &flip)) {
                format!(r#"{{"x":{:.6},"y":{:.6},"width":{:.6},"height":{:.6}}}"#, c.x, c.y, c.width, c.height)
            } else {
                "null".to_string()
            };
            let (vw, vh) = if let Some(m) = meta {
                (m.width, m.height)
            } else {
                (1920, 1080)
            };
            let js = format!(
                r#"if (window.__hybridcutCrop) {{
                    window.__hybridcutCrop.setCropState({{
                        mode: {:?},
                        customCrop: {},
                        cropPosition: {:.2},
                        blackBorderCrop: {},
                        isDetecting: {},
                        isNoBorders: {},
                        videoWidth: {},
                        videoHeight: {},
                        rotation: {},
                        flip: {:?}
                    }});
                }}"#,
                cm, js_custom, cp, js_bbc, *is_det.read(), *is_no.read(), vw, vh, deg, flip
            );
            let _ = dioxus::document::eval(&js);
        }
    ));

    use_effect(use_reactive((&crop_mode, &custom_crop, &crop_position, &black_border_crop, &metadata, &orientation),
        move |(mode, custom_crop, crop_position, borders, meta, (rotate_deg, flip))| {
            let Some(meta) = meta else { return };
            let borders = borders.read().as_ref().map(|c| c.oriented(rotate_deg, &flip));
            let (aspect_ratio_crop, custom_crop) = match (mode.as_str(), borders) {
                ("black-borders", Some(crop)) => ("custom".to_string(), Some(crop)),
                ("black-borders", None) => ("original".to_string(), None),
                _ => (mode, custom_crop),
            };
            let edits = crate::state::ExportSettings { aspect_ratio_crop, custom_crop, crop_position, rotate_deg, flip, ..Default::default() };
            let frame = serde_json::to_string(&crate::media::cutter::output_frame(&edits, &meta)).unwrap_or_default();
            let port = crate::media::server::SERVER_PORT.load(std::sync::atomic::Ordering::Relaxed);
            let _ = dioxus::document::eval(&format!(
                "if (window.__hybridcutOverlay) window.__hybridcutOverlay.setFrame({frame}, {port});"
            ));
        }
    ));

    use_effect(move || {
        let _ = dioxus::document::eval(FIT_TOOL_ROW);
    });

    use_effect(use_reactive((&clip_overlays, &metadata), move |(overlays, _meta)| {
        let list: Vec<_> = overlays
            .iter()
            .map(|(id, start, end, items)| serde_json::json!({ "id": id, "start": start, "end": end, "overlay": items }))
            .collect();
        let _ = dioxus::document::eval(&format!(
            "if (window.__hybridcutOverlay) window.__hybridcutOverlay.setClips({});",
            serde_json::Value::Array(list)
        ));
    }));

    use_effect(use_reactive((&rotate_deg,), move |(deg,)| {
        if *last_prop_deg.read() != deg {
            last_prop_deg.set(deg);
            if visual_angle.read().rem_euclid(360) != deg.rem_euclid(360) {
                visual_angle.set(deg);
            }
        }
    }));

    use_effect(use_reactive((&clip_speeds, &metadata), move |(speeds, _meta)| {
        let list = speeds.iter().map(|(s, e, r)| format!("[{s:.3},{e:.3},{r:.3}]")).collect::<Vec<_>>().join(",");
        let _ = dioxus::document::eval(&format!(
            "if (window.__hybridcutTimeline && window.__hybridcutTimeline.setClipSpeeds) window.__hybridcutTimeline.setClipSpeeds([{list}]);"
        ));
    }));

    use_effect(use_reactive((&clip_zooms, &metadata), move |(zooms, _meta)| {
        let list: Vec<_> = zooms
            .iter()
            .map(|(id, start, end, z)| serde_json::json!({ "id": id, "start": start, "end": end, "area": z }))
            .collect();
        let _ = dioxus::document::eval(&format!(
            "if (window.__hybridcutZoom) window.__hybridcutZoom.setClips({});",
            serde_json::Value::Array(list)
        ));
    }));

    use_effect(use_reactive((&clip_blurs, &metadata), move |(blurs, _meta)| {
        let list: Vec<_> = blurs
            .iter()
            .map(|(id, start, end, blur)| serde_json::json!({ "id": id, "start": start, "end": end, "blur": blur }))
            .collect();
        let _ = dioxus::document::eval(&format!(
            "if (window.__hybridcutBlur) window.__hybridcutBlur.setClips({});",
            serde_json::Value::Array(list)
        ));
    }));

    use_effect(use_reactive((&volume, &is_muted, &playback_rate, &metadata), move |(vol, muted, rate, _meta)| {
        let js = format!(
            r#"var v = document.getElementById('hybridcut-video');
            var vol = {:.2};
            var mute = {};
            if (v) {{
                try {{
                    if (v.dataset && v.dataset.audioSidecar === '1') {{
                        v._sidecarVolume = vol;
                        v._sidecarMuted = mute;
                        v.muted = true;
                        var a = document.getElementById('hybridcut-audio-sidecar');
                        if (a) {{ a.volume = vol; a.muted = mute; }}
                    }} else {{
                        v.volume = vol;
                        v.muted = mute;
                    }}
                    v.playbackRate = {:.2};
                }} catch(e) {{}}
            }}
            if (window.__hybridcutTimeline && window.__hybridcutTimeline.onPlaybackRateChanged) {{
                window.__hybridcutTimeline.onPlaybackRateChanged({:.2});
            }}
            if (window.__hybridcutOverlay) window.__hybridcutOverlay.setVolume(vol, mute);"#,
            vol.clamp(0.0, 1.0),
            muted || vol == 0.0,
            rate,
            rate
        );
        let _ = dioxus::document::eval(&js);
    }));

    let vol_display = if is_muted { 0 } else { (volume * 100.0).round() as i64 };

    let server_port = crate::media::server::SERVER_PORT.load(std::sync::atomic::Ordering::Relaxed);
    let (stream_url, data_file_path, data_has_video, data_has_audio, data_audio_codec, data_audio_sidecar, data_scrub_frames) = if let Some(ref meta) = metadata {
        let has_vid = meta.video_codec != "none" && !meta.video_codec.is_empty();
        let has_vid_flag = if has_vid { "1" } else { "0" };
        let has_aud_flag = if meta.has_audio { "1" } else { "0" };
        let ext = std::path::Path::new(&meta.file_path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let vcodec = meta.video_codec.to_ascii_lowercase();
        let acodec = meta.audio_codec.to_ascii_lowercase();
        let v_pix_fmt = meta
            .streams
            .iter()
            .find(|s| s.codec_type == "video")
            .and_then(|s| s.pix_fmt.clone())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let native_container = matches!(ext.as_str(), "mkv" | "webm" | "mp4" | "m4v" | "mov");
        let mp4_family = matches!(ext.as_str(), "mp4" | "m4v" | "mov");
        let native_video = match vcodec.as_str() {
            "h264" => v_pix_fmt.is_empty() || v_pix_fmt == "yuv420p" || v_pix_fmt == "yuvj420p",
            "vp8" | "vp9" | "av1" => true,
            "hevc" => true,
            _ => false,
        };
        let native_audio = !meta.has_audio
            || matches!(acodec.as_str(), "aac" | "mp3" | "opus" | "vorbis" | "flac");
        let play_natively = has_vid && native_container && native_video;
        let audio_sidecar = play_natively && (!native_audio || audio_track_n > 0);
        let use_live_stream = !play_natively
            && (has_vid
                || meta.is_non_native
                || meta.audio_codec.eq_ignore_ascii_case("aac"));
        let url = if meta.file_path.starts_with("http://") || meta.file_path.starts_with("https://") {
            meta.file_path.clone()
        } else if use_live_stream {
            format!(
                "http://127.0.0.1:{}/stream?path={}&video={}&audio={}",
                server_port,
                urlencoding::encode(&meta.file_path),
                has_vid_flag,
                has_aud_flag
            )
        } else {
            format!(
                "http://127.0.0.1:{}/file?path={}",
                server_port,
                urlencoding::encode(&meta.file_path)
            )
        };
        (
            url,
            meta.file_path.clone(),
            if has_vid { "true" } else { "false" },
            has_aud_flag,
            meta.audio_codec.to_lowercase(),
            if audio_sidecar { "1" } else { "0" },
            if play_natively && mp4_family { "1" } else { "0" },
        )
    } else {
        (String::new(), String::new(), "false", "0", String::new(), "0", "0")
    };

    let cur_vis = *visual_angle.read();
    let norm_deg = cur_vis.rem_euclid(360);
    let is_rotated_90_or_270 = norm_deg == 90 || norm_deg == 270;
    let has_orientation = norm_deg != 0 || (flip != "none" && !flip.is_empty());
    let repair_label: Option<String> = match audio_channel_repair.as_deref() {
        None | Some("none") | Some("") => None,
        Some("blend_both") => Some("Mix both".to_string()),
        Some("left_to_both") => Some("Left on both".to_string()),
        Some("right_to_both") => Some("Right on both".to_string()),
        Some(other) => Some(other.to_string()),
    };

    let flip_for_crop = flip.clone();
    let orientation_transform = {
        let mut parts = Vec::new();
        if flip == "horizontal" || flip == "hflip" {
            parts.push("scaleX(-1)".to_string());
        } else if flip == "vertical" || flip == "vflip" {
            parts.push("scaleY(-1)".to_string());
        }
        parts.push(format!("rotate({}deg)", cur_vis));
        parts.join(" ")
    };

    let orientation_style = if is_rotated_90_or_270 {
        format!(
            "width: var(--container-h, 100%); height: var(--container-w, 100%); transform: {}; transform-origin: center center; position: relative; display: flex; align-items: center; justify-content: center; transition: transform 0.2s ease-out;",
            orientation_transform
        )
    } else {
        format!(
            "width: 100%; height: 100%; transform: {}; transform-origin: center center; position: relative; display: flex; align-items: center; justify-content: center; transition: transform 0.2s ease-out;",
            orientation_transform
        )
    };

    rsx! {
        div { class: "relative flex-1 min-h-0 bg-black flex flex-col items-center justify-center overflow-hidden select-none w-full h-full",
            div {
                id: "hybridcut-canvas-container",
                class: "relative w-full flex-1 min-h-[280px] bg-black flex items-center justify-center overflow-hidden cursor-pointer",
                onclick: move |_| on_toggle_play.call(()),
                onmounted: move |_| {
                    let js = r#"
                        var c = document.getElementById('hybridcut-canvas-container');
                        if (c) {
                            var update = function() {
                                var w = c.clientWidth;
                                var h = c.clientHeight;
                                if (w > 0 && h > 0) {
                                    c.style.setProperty('--container-w', w + 'px');
                                    c.style.setProperty('--container-h', h + 'px');
                                }
                            };
                            update();
                            if (window.ResizeObserver && !c._hasObserver) {
                                c._hasObserver = true;
                                var ro = new ResizeObserver(function(entries) {
                                    for (var i = 0; i < entries.length; i++) {
                                        var cr = entries[i].contentRect;
                                        if (cr.width > 0 && cr.height > 0) {
                                            c.style.setProperty('--container-w', cr.width + 'px');
                                            c.style.setProperty('--container-h', cr.height + 'px');
                                        }
                                    }
                                });
                                ro.observe(c);
                            }
                        }
                    "#;
                    let _ = dioxus::document::eval(js);
                },

                if metadata.is_some() && (has_orientation || color_grade.is_active() || repair_label.is_some()) {
                    div { class: "absolute top-3 left-3 px-2 py-1 bg-zinc-950/70 rounded text-xs text-zinc-200 z-20 pointer-events-none flex items-center gap-2",
                        if has_orientation {
                            span {
                                if norm_deg != 0 {
                                    "Rotated {norm_deg}°"
                                }
                                if flip != "none" && !flip.is_empty() {
                                    if norm_deg != 0 {
                                        " · {flip} flip"
                                    } else {
                                        "{flip} flip"
                                    }
                                }
                            }
                        }
                        if color_grade.is_active() {
                            span { "Color: {color_grade.summary_badge()}" }
                        }
                        if let Some(ref lbl) = repair_label {
                            span { "Audio: {lbl}" }
                        }
                    }
                }

                if *is_flashing.read() {
                    div { class: "absolute inset-0 bg-white/40 pointer-events-none z-30 transition-opacity duration-300" }
                }

                if let Some(ref meta) = metadata {
                    div { class: "absolute inset-0 flex items-center justify-center pointer-events-none overflow-hidden",
                        div {
                            id: "hybridcut-subs",
                            style: "position: absolute; left: 0; right: 0; bottom: 7%; z-index: 30; padding: 0 6%; text-align: center; white-space: pre-line; color: #fff; font-size: clamp(14px, 2.8vh, 30px); line-height: 1.3; font-weight: 600; text-shadow: 0 0 4px #000, 0 0 2px #000, 1px 1px 2px #000; pointer-events: none;",
                        }
                        div {
                            id: "hybridcut-video-orient",
                            style: "{orientation_style}",
                            div {
                                id: "hybridcut-zoom-frame",
                                style: "position: relative; width: 100%; height: 100%;",
                                div {
                                    id: "hybridcut-zoom-layer",
                                    style: "position: relative; width: 100%; height: 100%;",
                                    video {
                                        key: "{stream_url}",
                                        id: "hybridcut-video",
                                        crossorigin: "anonymous",
                                        class: "relative z-10 w-full h-full object-contain cursor-pointer select-none block pointer-events-auto",
                                        src: "{stream_url}",
                                        "data-file-path": "{data_file_path}",
                                        "data-has-video": "{data_has_video}",
                                        "data-has-audio": "{data_has_audio}",
                                        "data-audio-codec": "{data_audio_codec}",
                                        "data-audio-sidecar": "{data_audio_sidecar}",
                                        "data-audio-track": "{audio_track_n}",
                                        "data-scrub-frames": "{data_scrub_frames}",
                                        muted: data_audio_sidecar == "1",
                                        "data-port": "{server_port}",
                                        playsinline: true,
                                        autoplay: false,
                                        preload: "auto",
                                        controls: false,
                                        onplay: move |_| {
                                            let _ = dioxus::document::eval("if (window.__sendTimelinePlayback) window.__sendTimelinePlayback(true);");
                                        },
                                        onpause: move |_| {
                                            let _ = dioxus::document::eval(r#"
                                                var v = document.getElementById('hybridcut-video');
                                                if (v && (v._shouldAutoPlay || v._pausedForScrub || !v.paused)) {
                                                } else if (window.__sendTimelinePlayback) {
                                                    window.__sendTimelinePlayback(false);
                                                }
                                            "#);
                                        },
                                        onended: move |_| {
                                            let _ = dioxus::document::eval(r#"
                                                var v = document.getElementById('hybridcut-video');
                                                if (v && (v._shouldAutoPlay || v._timelineBound)) {
                                                } else {
                                                    if (window.__hybridcutTimeline) {
                                                        window.__hybridcutTimeline.activePlaySegment = null;
                                                    }
                                                    if (window.__sendTimelinePlayback) {
                                                        window.__sendTimelinePlayback(false);
                                                    }
                                                }
                                            "#);
                                        },
                                        onloadeddata: move |_| {
                                            let js = r#"
                                                var v = document.getElementById('hybridcut-video');
                                                if (!v || !v.seeking) {
                                                    if (window.__hybridcutTimeline && window.__hybridcutTimeline.hideInitialPoster) {
                                                        if (!window.__hybridcutTimeline._streamReloading && !window.__hybridcutTimeline._streamReloadTimer && typeof window.__hybridcutTimeline._pendingSeek !== 'number' && typeof window.__pendingProjectSeek !== 'number') {
                                                            window.__hybridcutTimeline.hideInitialPoster();
                                                        }
                                                    } else {
                                                        var ip = document.getElementById('hybridcut-initial-poster');
                                                        if (ip) ip.style.display = 'none';
                                                    }
                                                }
                                            "#;
                                            let _ = dioxus::document::eval(js);
                                        },
                                        onloadedmetadata: move |_| {
                                            let js = r#"
                                                var v = document.getElementById('hybridcut-video');
                                                if (window.__hybridcutTimeline) {
                                                    window.__hybridcutTimeline.bindVideo();
                                                } else if (typeof window.__pendingProjectSeek === 'number' && v) {
                                                    var target = window.__pendingProjectSeek;
                                                    window.__pendingProjectSeek = null;
                                                    try { v.currentTime = target; } catch(e) {}
                                                }
                                            "#;
                                            let _ = dioxus::document::eval(js);
                                        },
                                    }
                                    if let Some(ref poster_url) = meta.initial_poster {
                                        img {
                                            key: "{stream_url}",
                                            id: "hybridcut-initial-poster",
                                            src: "{poster_url}",
                                            class: "absolute inset-0 w-full h-full object-contain pointer-events-none z-10",
                                        }
                                    }
                                    canvas {
                                        id: "hybridcut-freeze-canvas",
                                        class: "absolute inset-0 w-full h-full object-contain pointer-events-none z-10",
                                        style: "display: none;",
                                    }
                                    canvas {
                                        id: "hybridcut-color-canvas",
                                        class: "absolute inset-0 w-full h-full object-contain pointer-events-none z-20",
                                        style: "display: none;",
                                    }
                                    div {
                                        id: "hybridcut-blur-layer",
                                        style: "position: absolute; z-index: 26; pointer-events: none;",
                                    }
                                }
                            }
                        }
                        div {
                            id: "hybridcut-overlay-layer",
                            style: "position: absolute; z-index: 28; pointer-events: none; display: none;",
                        }
                    }
                }
            }

            if let Some(ref bar) = tool_bar {
                {bar.clone()}
            }

            div {
                id: "hc-tool-row",
                class: "w-full h-14 px-4 bg-zinc-900 border-t border-zinc-800 flex items-center justify-between gap-4 shrink-0 z-20",
                div { class: "flex-1 min-w-0 flex items-center gap-2",
                    if let Some(left) = transport_left {
                        {left}
                    }
                }

                div { class: "flex items-center gap-1 shrink-0 select-none",
                    button {
                        r#type: "button",
                        class: "w-9 h-9 flex items-center justify-center text-teal-400 hover:text-teal-300 hover:bg-zinc-800 rounded-lg transition active:scale-95 cursor-pointer",
                        title: "Jump to In (Shift+I)",
                        onclick: move |_| on_jump_in.call(()),
                        svg {
                            class: "w-5 h-5",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            line { x1: "6", y1: "4", x2: "6", y2: "20", stroke_width: "2", stroke_linecap: "round" }
                            path { d: "M18 6L11 12L18 18V6Z", fill: "currentColor" }
                        }
                    }

                    button {
                        r#type: "button",
                        class: "w-9 h-9 flex items-center justify-center text-teal-400 hover:text-teal-300 hover:bg-zinc-800 rounded-lg transition active:scale-95 cursor-pointer",
                        title: crate::components::modals::settings_modal::types::with_shortcut("Set In Point", "set_in_point"),
                        onclick: move |_| on_set_in.call(()),
                        svg {
                            class: "w-5 h-5",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            path {
                                d: "M10 4H8C6.9 4 6 4.9 6 6V18C6 19.1 6.9 20 8 20H10",
                                stroke_width: "2",
                                stroke_linecap: "round",
                                stroke_linejoin: "round",
                            }
                            path { d: "M13 9L18 12L13 15V9Z", fill: "currentColor" }
                        }
                    }

                    div { class: "h-6 w-px bg-zinc-800 mx-1" }

                    button {
                        r#type: "button",
                        class: "w-9 h-9 flex items-center justify-center text-zinc-300 hover:text-white hover:bg-zinc-800 rounded-lg transition active:scale-95 cursor-pointer",
                        title: "Seek Back 5s (Shift+Left or J)",
                        onclick: move |_| on_seek_relative.call(-5.0),
                        svg {
                            class: "w-5 h-5",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            polyline { points: "11 17 6 12 11 7" }
                            polyline { points: "18 17 13 12 18 7" }
                        }
                    }

                    button {
                        r#type: "button",
                        class: "w-9 h-9 flex items-center justify-center text-zinc-300 hover:text-white hover:bg-zinc-800 rounded-lg transition active:scale-95 cursor-pointer",
                        title: "Previous Frame (Hotkey: ,)",
                        onclick: move |_| on_step_frame.call(-1),
                        svg {
                            class: "w-5 h-5",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            polyline { points: "15 18 9 12 15 6" }
                        }
                    }

                    button {
                        id: "hybridcut-play-pause-btn",
                        r#type: "button",
                        class: "w-12 h-9 bg-[#e2ff22] hover:bg-[#a7cb12] text-black rounded-lg font-semibold shadow-sm flex items-center justify-center mx-1 cursor-pointer shrink-0 select-none",
                        title: "Play / Pause (Space / K)",
                        onclick: move |_| on_toggle_play.call(()),
                        if is_playing {
                            svg {
                                class: "w-4 h-4 fill-current",
                                view_box: "0 0 24 24",
                                rect { x: "6", y: "4", width: "4", height: "16" }
                                rect { x: "14", y: "4", width: "4", height: "16" }
                            }
                        } else {
                            svg {
                                class: "w-4 h-4 fill-current ml-0.5",
                                view_box: "0 0 24 24",
                                polygon { points: "5 3 19 12 5 21 5 3" }
                            }
                        }
                    }

                    button {
                        r#type: "button",
                        class: "w-9 h-9 flex items-center justify-center text-zinc-300 hover:text-white hover:bg-zinc-800 rounded-lg transition active:scale-95 cursor-pointer",
                        title: "Next Frame (Hotkey: .)",
                        onclick: move |_| on_step_frame.call(1),
                        svg {
                            class: "w-5 h-5",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            polyline { points: "9 18 15 12 9 6" }
                        }
                    }

                    button {
                        r#type: "button",
                        class: "w-9 h-9 flex items-center justify-center text-zinc-300 hover:text-white hover:bg-zinc-800 rounded-lg transition active:scale-95 cursor-pointer",
                        title: "Seek Forward 5s (Shift+Right or L)",
                        onclick: move |_| on_seek_relative.call(5.0),
                        svg {
                            class: "w-5 h-5",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "2",
                            polyline { points: "13 17 18 12 13 7" }
                            polyline { points: "6 17 11 12 6 7" }
                        }
                    }

                    div { class: "h-6 w-px bg-zinc-800 mx-1" }

                    button {
                        r#type: "button",
                        class: "w-9 h-9 flex items-center justify-center text-teal-400 hover:text-teal-300 hover:bg-zinc-800 rounded-lg transition active:scale-95 cursor-pointer",
                        title: crate::components::modals::settings_modal::types::with_shortcut("Set Out Point", "set_out_point"),
                        onclick: move |_| on_set_out.call(()),
                        svg {
                            class: "w-5 h-5",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            path {
                                d: "M14 4H16C17.1 4 18 4.9 18 6V18C18 19.1 17.1 20 16 20H14",
                                stroke_width: "2",
                                stroke_linecap: "round",
                                stroke_linejoin: "round",
                            }
                            path { d: "M11 9L6 12L11 15V9Z", fill: "currentColor" }
                        }
                    }

                    button {
                        r#type: "button",
                        class: "w-9 h-9 flex items-center justify-center text-teal-400 hover:text-teal-300 hover:bg-zinc-800 rounded-lg transition active:scale-95 cursor-pointer",
                        title: "Jump to Out (Shift+O)",
                        onclick: move |_| on_jump_out.call(()),
                        svg {
                            class: "w-5 h-5",
                            view_box: "0 0 24 24",
                            fill: "none",
                            stroke: "currentColor",
                            line { x1: "18", y1: "4", x2: "18", y2: "20", stroke_width: "2", stroke_linecap: "round" }
                            path { d: "M6 6L13 12L6 18V6Z", fill: "currentColor" }
                        }
                    }

                    div { class: "h-6 w-px bg-zinc-800 mx-1" }

                    div {
                        class: "relative flex items-center",
                        onmouseenter: move |_| {
                            is_hovered.set(true);
                            show_volume_slider.set(true);
                        },
                        onmouseleave: move |_| {
                            is_hovered.set(false);
                            if !*is_dragging_volume.read() {
                                show_volume_slider.set(false);
                            }
                        },
                        button {
                            r#type: "button",
                            class: "w-9 h-9 flex items-center justify-center text-teal-400 hover:text-teal-300 hover:bg-zinc-800 rounded-lg transition cursor-pointer",
                            title: "Volume (Click to mute/unmute)",
                            onclick: move |_| on_toggle_mute.call(()),
                            if is_muted || volume == 0.0 {
                                svg {
                                    class: "w-5 h-5 text-rose-400",
                                    view_box: "0 0 24 24",
                                    fill: "none",
                                    stroke: "currentColor",
                                    stroke_width: "2",
                                    polygon { points: "11 5 6 9 2 9 2 15 6 15 11 19 11 5" }
                                    line { x1: "23", y1: "9", x2: "17", y2: "15" }
                                    line { x1: "17", y1: "9", x2: "23", y2: "15" }
                                }
                            } else {
                                svg {
                                    class: "w-5 h-5",
                                    view_box: "0 0 24 24",
                                    fill: "none",
                                    stroke: "currentColor",
                                    stroke_width: "2",
                                    polygon { points: "11 5 6 9 2 9 2 15 6 15 11 19 11 5" }
                                    path { d: "M15.54 8.46a5 5 0 0 1 0 7.07" }
                                    path { d: "M19.07 4.93a10 10 0 0 1 0 14.14" }
                                }
                            }
                        }

                        if *show_volume_slider.read() || *is_dragging_volume.read() {
                            div {
                                class: "absolute bottom-full left-1/2 -translate-x-1/2 pb-2.5 z-50 select-none",
                                onmouseenter: move |_| {
                                    is_hovered.set(true);
                                    show_volume_slider.set(true);
                                },
                                div {
                                    class: "p-2.5 bg-zinc-900/95 backdrop-blur-md border border-zinc-700/80 rounded-xl shadow-2xl flex flex-col items-center gap-1.5",
                                    span { class: "text-[13px] font-mono text-teal-400 font-bold tracking-tight",
                                        "{vol_display}%"
                                    }
                                    div { class: "h-24 w-8 flex items-center justify-center py-1",
                                        input {
                                            r#type: "range",
                                            min: "0",
                                            max: "1",
                                            step: "0.05",
                                            value: if is_muted { "0" } else { "{volume}" },
                                            class: "w-20 h-1.5 bg-zinc-700 rounded-lg appearance-none cursor-pointer accent-teal-400 -rotate-90 origin-center",
                                            style: "background-image: linear-gradient(rgb(var(--accent-400-rgb)), rgb(var(--accent-400-rgb))); background-size: {vol_display}% 100%; background-repeat: no-repeat;",
                                            onpointerdown: move |_| is_dragging_volume.set(true),
                                            onpointerup: move |_| {
                                                is_dragging_volume.set(false);
                                                if !*is_hovered.read() {
                                                    show_volume_slider.set(false);
                                                }
                                            },
                                            oninput: move |e| {
                                                if let Ok(v) = e.value().parse::<f64>() {
                                                    on_set_volume.call(v);
                                                }
                                            },
                                            onchange: move |e| {
                                                if let Ok(v) = e.value().parse::<f64>() {
                                                    on_save_volume.call(v);
                                                }
                                            },
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                div { class: "main-tool-controls flex-1 min-w-0 flex items-center justify-end gap-2",
                    {
                        let has_cuts = !cut_ranges.is_empty();
                        let file_for_skip = repair_file.clone();
                        rsx! {
                            button {
                                r#type: "button",
                                disabled: !has_cuts,
                                class: if skip_gaps_on {
                                    "relative w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs active:scale-95 bg-teal-500/20 text-teal-300 border-teal-500/50 hover:bg-teal-500/30"
                                } else {
                                    "relative w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs active:scale-95 bg-zinc-950 text-zinc-400 hover:text-zinc-200 border-zinc-700 hover:bg-zinc-800 disabled:opacity-40 disabled:cursor-not-allowed"
                                },
                                title: if skip_gaps_on {
                                    "Play Cuts Only: ON (Skipping excluded gaps. Click to play full timeline)"
                                } else {
                                    "Play Cuts Only (Skip excluded gaps during playback)"
                                },
                                aria_label: "Play Cuts Only",
                                onclick: move |e| {
                                    e.stop_propagation();
                                    let next = !skip_gaps_on;
                                    skip_gaps_sel.set((file_for_skip.clone(), next));
                                },
                                svg {
                                    class: "w-5 h-5 shrink-0 pointer-events-none",
                                    view_box: "24 24 208 208",
                                    g {
                                        fill: "none",
                                        stroke: "currentColor",
                                        stroke_width: "16",
                                        stroke_linecap: "round",
                                        stroke_linejoin: "round",
                                        path { d: "M76 52H44V204H76" }
                                        path { d: "M180 52H212V204H180" }
                                    }
                                    path {
                                        d: "M100 90V166L160 128Z",
                                        fill: "currentColor",
                                        stroke: "currentColor",
                                        stroke_width: "12",
                                        stroke_linejoin: "round",
                                    }
                                }
                            }
                        }
                    }

                    if audio_choices.len() > 1 || !subtitle_choices.is_empty() {
                        {
                            let tracks_open = *show_tracks_popover.read();
                            let has_custom_track = audio_track_n > 0 || subtitle_n.is_some();
                            let tracks_title = match (audio_choices.len() > 1, !subtitle_choices.is_empty()) {
                                (true, true) => "Audio & Subtitle Tracks",
                                (true, false) => "Audio Tracks",
                                (false, true) => "Subtitles",
                                _ => "Tracks",
                            };
                            let file_for_audio = repair_file.clone();
                            let file_for_sub = repair_file.clone();
                            let file_for_sub_off = repair_file.clone();
                            rsx! {
                                div { class: "relative",
                                    if tracks_open {
                                        div {
                                            class: "fixed inset-0 z-50 bg-transparent",
                                            onmousedown: move |e| {
                                                e.stop_propagation();
                                                show_tracks_popover.set(false);
                                            },
                                            onclick: move |e| {
                                                e.stop_propagation();
                                                show_tracks_popover.set(false);
                                            },
                                        }
                                    }
                                    button {
                                        r#type: "button",
                                        class: if tracks_open || has_custom_track {
                                            "relative w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs active:scale-95 bg-teal-500/20 text-teal-300 border-teal-500/50 hover:bg-teal-500/30 z-50"
                                        } else {
                                            "relative w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs active:scale-95 bg-zinc-950 text-zinc-400 hover:text-zinc-200 border-zinc-700 hover:bg-zinc-800 z-50"
                                        },
                                        title: "{tracks_title}",
                                        aria_label: "{tracks_title}",
                                        onclick: move |e| {
                                            e.stop_propagation();
                                            let cur = *show_tracks_popover.read();
                                            show_tracks_popover.set(!cur);
                                        },
                                        svg {
                                            class: "w-5 h-5 shrink-0 pointer-events-none",
                                            view_box: "24 24 208 208",
                                            fill: "currentColor",
                                            rect { x: "44", y: "52", width: "168", height: "36", rx: "18" }
                                            rect { x: "44", y: "110", width: "88", height: "36", rx: "18" }
                                            rect { x: "148", y: "110", width: "64", height: "36", rx: "18" }
                                            rect { x: "44", y: "168", width: "52", height: "36", rx: "18" }
                                            rect { x: "112", y: "168", width: "100", height: "36", rx: "18" }
                                        }
                                    }

                                    if tracks_open {
                                        div {
                                            class: "absolute bottom-full right-0 mb-2 w-64 max-h-64 overflow-y-auto bg-zinc-900 border border-zinc-700 rounded-xl shadow-2xl py-1 text-[12px] text-zinc-200 z-50 select-none",
                                            onclick: move |e| e.stop_propagation(),

                                            if audio_choices.len() > 1 {
                                                div { class: "px-3 py-1 text-[10px] font-bold uppercase tracking-wider text-zinc-500",
                                                    "Audio Track"
                                                }
                                                for (n, label) in audio_choices.iter().cloned() {
                                                    button {
                                                        key: "aud-{n}",
                                                        r#type: "button",
                                                        title: "{label}",
                                                        class: "w-full flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer whitespace-nowrap",
                                                        onclick: {
                                                            let file = file_for_audio.clone();
                                                            move |_| {
                                                                audio_track_sel.set((file.clone(), n));
                                                                on_change_audio_track.call(n);
                                                                show_tracks_popover.set(false);
                                                            }
                                                        },
                                                        span { class: "truncate", "{label}" }
                                                        if n == audio_track_n {
                                                            span { class: "text-teal-400 font-bold shrink-0", "✓" }
                                                        }
                                                    }
                                                }
                                            }

                                            if audio_choices.len() > 1 && !subtitle_choices.is_empty() {
                                                div { class: "h-px bg-zinc-800 my-1" }
                                            }

                                            if !subtitle_choices.is_empty() {
                                                div { class: "px-3 py-1 text-[10px] font-bold uppercase tracking-wider text-zinc-500",
                                                    "Subtitles"
                                                }
                                                button {
                                                    r#type: "button",
                                                    class: "w-full flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer whitespace-nowrap",
                                                    onclick: move |_| {
                                                        subtitle_sel.set((file_for_sub_off.clone(), None));
                                                        show_tracks_popover.set(false);
                                                    },
                                                    span { class: "truncate", "Off" }
                                                    if subtitle_n.is_none() {
                                                        span { class: "text-teal-400 font-bold shrink-0", "✓" }
                                                    }
                                                }
                                                for (n, label) in subtitle_choices.iter().cloned() {
                                                    button {
                                                        key: "sub-{n}",
                                                        r#type: "button",
                                                        title: "{label}",
                                                        class: "w-full flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-teal-500/15 hover:text-teal-200 text-left transition cursor-pointer whitespace-nowrap",
                                                        onclick: {
                                                            let file = file_for_sub.clone();
                                                            move |_| {
                                                                subtitle_sel.set((file.clone(), Some(n)));
                                                                show_tracks_popover.set(false);
                                                            }
                                                        },
                                                        span { class: "truncate", "{label}" }
                                                        if subtitle_n == Some(n) {
                                                            span { class: "text-teal-400 font-bold shrink-0", "✓" }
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

                    select {
                        class: "main-tool-select bg-zinc-950 border border-zinc-700 text-zinc-300 text-xs rounded-md px-2 py-1 focus:outline-none focus:border-teal-500 cursor-pointer",
                        title: "Playback Speed",
                        value: "{playback_rate}",
                        onchange: move |e| {
                            if let Ok(r) = e.value().parse::<f64>() {
                                on_change_rate.call(r);
                            }
                        },
                        option { value: "0.25", "0.25x" }
                        option { value: "0.5", "0.5x" }
                        option { value: "1", "1.0x" }
                        option { value: "1.5", "1.5x" }
                        option { value: "2", "2.0x" }
                    }

                    {
                        let crop_title = match crop_mode.as_str() {
                            "custom" => "Crop: Custom (Drag to Select)",
                            "black-borders" => "Crop: Remove Black Borders (Auto)",
                            "9:16" => "Crop: 9:16 (Vertical)",
                            "1:1" => "Crop: 1:1 (Square)",
                            "4:5" => "Crop: 4:5 (Portrait)",
                            _ => "Crop / Social Reframe Preview (Click to select aspect ratio)",
                        };
                        rsx! {
                            div {
                                class: if crop_mode != "original" {
                                    "relative w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs bg-teal-500/20 text-teal-300 border-teal-500/50 hover:bg-teal-500/30"
                                } else {
                                    "relative w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs bg-zinc-950 text-zinc-400 hover:text-zinc-200 border-zinc-700 hover:bg-zinc-800"
                                },
                                title: "{crop_title}",
                                svg {
                                    class: "w-5 h-5 pointer-events-none",
                                    view_box: "24 24 208 208",
                                    fill: "none",
                                    stroke: "currentColor",
                                    stroke_width: "16",
                                    stroke_linecap: "round",
                                    stroke_linejoin: "round",
                                    path { d: "M76 44V180H212M44 76H180V212" }
                                }
                                select {
                                    class: "main-tool-select absolute inset-0 w-full h-full opacity-0 cursor-pointer",
                                    title: "{crop_title}",
                                    value: "{crop_mode}",
                                    onchange: move |e| {
                                        let val = e.value();
                                        if val == "custom" && crop_mode == "black-borders" {
                                            if let Some(bb_crop) = *black_border_crop.read() {
                                                on_change_custom_crop.call(bb_crop.oriented(rotate_deg, &flip_for_crop));
                                            }
                                        }
                                        on_change_crop.call(val);
                                    },
                                    option { value: "original", class: "bg-zinc-900 text-zinc-200", "Original (Full)" }
                                    option { value: "custom", class: "bg-zinc-900 text-teal-300", "Custom (Drag to Select)" }
                                    option { value: "black-borders", class: "bg-zinc-900 text-teal-300", "Remove Black Borders (Auto)" }
                                    option { value: "9:16", class: "bg-zinc-900 text-teal-300", "9:16 (Vertical)" }
                                    option { value: "1:1", class: "bg-zinc-900 text-teal-300", "1:1 (Square)" }
                                    option { value: "4:5", class: "bg-zinc-900 text-teal-300", "4:5 (Portrait)" }
                                }
                            }
                        }
                    }

                    button {
                        r#type: "button",
                        disabled: cut_ranges.is_empty(),
                        class: if is_blur_on {
                            "relative w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs active:scale-95 bg-teal-500/20 text-teal-300 border-teal-500/50 hover:bg-teal-500/30"
                        } else {
                            "relative w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs active:scale-95 bg-zinc-950 text-zinc-400 hover:text-zinc-200 border-zinc-700 hover:bg-zinc-800 disabled:opacity-40 disabled:cursor-not-allowed"
                        },
                        title: "Blur an Area",
                        aria_label: "Blur an Area",
                        onclick: move |e| {
                            e.stop_propagation();
                            on_toggle_blur.call(());
                        },
                        svg {
                            class: "w-5 h-5 shrink-0 pointer-events-none",
                            view_box: "24 24 208 208",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "16",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                            path { d: "M200 148A72 72 0 0 1 56 148C56 84 128 40 128 40S200 84 200 148Z" }
                            path { d: "M164 150A36 36 0 0 1 134 184" }
                        }
                    }

                    button {
                        r#type: "button",
                        disabled: cut_ranges.is_empty(),
                        class: if is_overlay_on {
                            "relative w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs active:scale-95 bg-teal-500/20 text-teal-300 border-teal-500/50 hover:bg-teal-500/30"
                        } else {
                            "relative w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs active:scale-95 bg-zinc-950 text-zinc-400 hover:text-zinc-200 border-zinc-700 hover:bg-zinc-800 disabled:opacity-40 disabled:cursor-not-allowed"
                        },
                        title: "Overlay: Text, Images and Videos",
                        aria_label: "Overlay: Text, Images and Videos",
                        onclick: move |e| {
                            e.stop_propagation();
                            on_toggle_overlay.call(());
                        },
                        svg {
                            class: "w-5 h-5 shrink-0 pointer-events-none",
                            view_box: "24 24 208 208",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "16",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                            path { d: "M216 112V64A8 8 0 0 0 208 56H48A8 8 0 0 0 40 64V192A8 8 0 0 0 48 200H100" }
                            rect { x: "136", y: "144", width: "80", height: "56", rx: "8", fill: "currentColor" }
                        }
                    }

                    button {
                        r#type: "button",
                        class: if *show_color_panel.read() {
                            "relative w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs active:scale-95 bg-teal-500/20 text-teal-300 border-teal-500/50 hover:bg-teal-500/30"
                        } else {
                            if color_grade.is_active() {
                                "relative w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs active:scale-95 bg-teal-500/15 text-teal-300 border-teal-500/40 hover:bg-teal-500/25"
                            } else {
                                "relative w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs active:scale-95 bg-zinc-950 text-zinc-400 hover:text-zinc-200 border-zinc-700 hover:bg-zinc-800"
                            }
                        },
                        title: if color_grade.is_active() {
                            format!("Color Correction ({})", color_grade.summary_badge())
                        } else {
                            "Color Correction".to_string()
                        },
                        aria_label: "Color Correction",
                        onclick: move |e| {
                            e.stop_propagation();
                            let open = *show_color_panel.read();
                            let next_open = !open;
                            show_color_panel.set(next_open);
                            if !next_open {
                                split_wipe_enabled.set(false);
                            }
                        },
                        svg {
                            class: "w-5 h-5 shrink-0 pointer-events-none",
                            view_box: "24 24 208 208",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "16",
                            stroke_linecap: "round",
                            path { d: "M48 72H136M192 72H208M48 128H64M120 128H208M48 184H112M168 184H208" }
                            circle { cx: "164", cy: "72", r: "20" }
                            circle { cx: "92", cy: "128", r: "20" }
                            circle { cx: "140", cy: "184", r: "20" }
                        }
                    }

                    button {
                        r#type: "button",
                        class: if norm_deg != 0 {
                            "w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs active:scale-90 bg-teal-500/20 text-teal-300 border-teal-500/50 hover:bg-teal-500/30"
                        } else {
                            "w-7 h-7 flex items-center justify-center rounded-lg transition cursor-pointer border shadow-xs active:scale-90 bg-zinc-950 text-zinc-400 hover:text-zinc-200 border-zinc-700 hover:bg-zinc-800"
                        },
                        title: if norm_deg != 0 {
                            format!("Rotate Video 90° CW (Current: {}°) · Right-click for CCW", norm_deg)
                        } else {
                            "Rotate Video 90° CW · Right-click for CCW".to_string()
                        },
                        aria_label: "Rotate Video",
                        onclick: move |e| {
                            e.stop_propagation();
                            let cur = *visual_angle.read();
                            let next_vis = cur + 90;
                            visual_angle.set(next_vis);
                            let next_prop = next_vis.rem_euclid(360);
                            last_prop_deg.set(next_prop);
                            on_change_rotate.call(next_prop);
                        },
                        oncontextmenu: move |e| {
                            e.prevent_default();
                            e.stop_propagation();
                            let cur = *visual_angle.read();
                            let prev_vis = cur - 90;
                            visual_angle.set(prev_vis);
                            let prev_prop = prev_vis.rem_euclid(360);
                            last_prop_deg.set(prev_prop);
                            on_change_rotate.call(prev_prop);
                        },
                        svg {
                            class: "w-5 h-5",
                            view_box: "24 24 208 208",
                            fill: "none",
                            stroke: "currentColor",
                            stroke_width: "16",
                            stroke_linecap: "round",
                            stroke_linejoin: "round",
                            path { d: "M77.1 178.9A72 72 0 1 1 178.9 178.9" }
                            path { d: "M210.0 184.6L173.3 184.6L173.3 147.8" }
                        }
                    }

                    button {
                        r#type: "button",
                        class: "w-7 h-7 flex items-center justify-center text-zinc-400 hover:text-zinc-200 hover:bg-zinc-800 active:scale-90 rounded-lg transition cursor-pointer bg-zinc-950 border border-zinc-700 shadow-xs",
                        title: crate::components::modals::settings_modal::types::with_shortcut("Take Snapshot / Save Frame", "capture_snapshot"),
                        onclick: move |e| {
                            e.stop_propagation();
                            is_flashing.set(true);
                            spawn(async move {
                                tokio::time::sleep(tokio::time::Duration::from_millis(450)).await;
                                is_flashing.set(false);
                            });
                            on_take_snapshot.call(());
                        },
                        svg {
                            class: "w-5 h-5",
                            view_box: "24 24 208 208",
                            g { fill: "none", stroke: "currentColor", stroke_width: "16", stroke_linecap: "round", stroke_linejoin: "round",
                                path { d: "M48 92V68Q48 48 68 48H92" }
                                path { d: "M164 48H188Q208 48 208 68V92" }
                                path { d: "M208 164V188Q208 208 188 208H164" }
                                path { d: "M92 208H68Q48 208 48 188V164" }
                            }
                            circle { cx: "128", cy: "128", r: "30", fill: "currentColor" }
                        }
                    }
                }
            }

            if *show_color_panel.read() && metadata.is_some() {
                crate::components::color_grading_panel::ColorGradingPanel {
                    settings: color_grade.clone(),
                    on_change: move |next_grade: crate::state::ColorGradeSettings| {
                        crate::components::color_grading_panel::sync_grade_to_js(&next_grade);
                        on_change_color_grade.call(next_grade);
                    },
                    split_enabled: *split_wipe_enabled.read(),
                    on_toggle_split: move |_| {
                        let cur = *split_wipe_enabled.read();
                        split_wipe_enabled.set(!cur);
                    },
                    on_close: move |_| {
                        show_color_panel.set(false);
                        split_wipe_enabled.set(false);
                    },
                }
            }
        }
    }
}
