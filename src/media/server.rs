use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU16, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

pub static SERVER_PORT: AtomicU16 = AtomicU16::new(41789);
static ACTIVE_STREAM_PID: AtomicU32 = AtomicU32::new(0);

const CORS_HEADERS: &str = concat!(
    "Access-Control-Allow-Origin: *\r\n",
    "Access-Control-Allow-Private-Network: true\r\n",
    "Access-Control-Allow-Methods: GET, HEAD, OPTIONS\r\n",
    "Access-Control-Allow-Headers: Range, Content-Type, Accept, Origin, Access-Control-Request-Private-Network\r\n",
    "Access-Control-Expose-Headers: Content-Range, Content-Length, Accept-Ranges\r\n",
    "Access-Control-Max-Age: 86400\r\n",
);

// Scale to square pixels (SAR 1:1) using display dimensions (iw * sar : ih) so anamorphic
// streams and MJPEG scrub preview frames render at the exact same aspect ratio in HTML5 <video>/<img>.
/// TS/VOB/MPG seek by timestamp search, not to a keyframe. A plain -ss there often lands just
/// after the keyframe, so ffmpeg could only start at the next keyframe (up to a GOP late).
/// For those files, seek this many seconds early and let ffmpeg decode up to the exact time
/// (input -ss `time - pre_roll`, then output -ss `pre_roll`). 0 for other files.
fn seek_pre_roll(file_path: &str, time_sec: f64) -> f64 {
    let timestamp_seek = std::path::Path::new(file_path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            ["ts", "m2ts", "mts", "m2t", "tp", "trp", "vob", "mpg", "mpeg"]
                .iter()
                .any(|x| e.eq_ignore_ascii_case(x))
        })
        .unwrap_or(false);
    if timestamp_seek && time_sec > 0.05 {
        time_sec.min(2.5)
    } else {
        0.0
    }
}

fn build_stream_ffmpeg_args(
    file_path: &str,
    start_sec: f64,
    has_video: bool,
    has_audio: bool,
    audio_track: usize,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-probesize".into(),
        "2000000".into(),
        "-analyzeduration".into(),
        "1000000".into(),
    ];

    let pre_roll = seek_pre_roll(file_path, start_sec);

    if start_sec > 0.05 {
        args.push("-ss".into());
        args.push(format!("{:.3}", start_sec - pre_roll));
    }

    args.extend([
        "-i".into(),
        file_path.to_string(),
        "-map_metadata".into(),
        "-1".into(),
        "-map_chapters".into(),
        "-1".into(),
    ]);
    if pre_roll > 0.0 {
        args.push("-ss".into());
        args.push(format!("{:.3}", pre_roll));
    }

    if has_video {
        args.extend(["-map".into(), "0:v:0?".into()]);
    }
    if has_audio {
        // The audio track picked in the player (0 = first).
        args.extend(["-map".into(), format!("0:a:{}?", audio_track)]);
    }

    if has_video {
        args.extend([
            "-vf".into(),
            stream_vf(file_path),
            "-c:v".into(),
            "libx264".into(),
            "-preset".into(),
            "ultrafast".into(),
            "-tune".into(),
            "zerolatency".into(),
            "-crf".into(),
            "18".into(),
            "-profile:v".into(),
            "baseline".into(),
            "-pix_fmt".into(),
            "yuv420p".into(),
            "-g".into(),
            "15".into(),
            "-force_key_frames".into(),
            "expr:eq(n,1)".into(),
            "-bf".into(),
            "0".into(),
            "-threads".into(),
            "4".into(),
        ]);
    } else {
        args.push("-vn".into());
    }

    if has_audio {
        // Encode live-stream audio with libopus in fMP4 so WebView2 decodes audio
        // directly in software via its built-in ffmpeg.dll (libopus) with zero
        // Windows MediaFoundation MFT dependency and locked 0-PTS sync.
        args.extend([
            "-af".into(),
            "aresample=async=1:first_pts=0".into(),
            "-c:a".into(),
            "libopus".into(),
            "-b:a".into(),
            "160k".into(),
            "-ac".into(),
            "2".into(),
            "-ar".into(),
            "48000".into(),
        ]);
    }

    args.extend([
        "-f".into(),
        "mp4".into(),
        "-frag_duration".into(),
        "200000".into(),
        "-movflags".into(),
        "+frag_keyframe+empty_moov+default_base_moof".into(),
        "-flush_packets".into(),
        "1".into(),
        "pipe:1".into(),
    ]);

    args
}

/// Non-mutating fragmented MP4 box observer that tracks `moov` track timescales and `moof`
/// decode timestamps (`tfdt`) across arbitrary `read()` chunk boundaries so `/stream` can burst
/// the initial buffer unthrottled and then pace delivery just ahead of playback without overflowing
/// Chromium's ~20 MB `MultiBuffer` forward cache.
struct Mp4FragmentPacer {
    track_timescales: HashMap<u32, u32>,
    hdr_buf: [u8; 16],
    hdr_len: usize,
    payload_rem: u64,
    cur_type: [u8; 4],
    capture_box: bool,
    box_buf: Vec<u8>,
    last_media_sec: f64,
    desynced: bool,
}

impl Mp4FragmentPacer {
    fn new() -> Self {
        Self {
            track_timescales: HashMap::new(),
            hdr_buf: [0u8; 16],
            hdr_len: 0,
            payload_rem: 0,
            cur_type: [0u8; 4],
            capture_box: false,
            box_buf: Vec::with_capacity(4096),
            last_media_sec: 0.0,
            desynced: false,
        }
    }

    fn iter_child_boxes<'a>(data: &'a [u8]) -> impl Iterator<Item = ([u8; 4], &'a [u8])> {
        let mut pos = 0usize;
        std::iter::from_fn(move || {
            if pos + 8 > data.len() {
                return None;
            }
            let size32 = u32::from_be_bytes([data[pos], data[pos + 1], data[pos + 2], data[pos + 3]]);
            let btype = [data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]];
            let (box_len, hdr) = if size32 == 1 {
                if pos + 16 > data.len() {
                    return None;
                }
                let size64 = u64::from_be_bytes([
                    data[pos + 8],
                    data[pos + 9],
                    data[pos + 10],
                    data[pos + 11],
                    data[pos + 12],
                    data[pos + 13],
                    data[pos + 14],
                    data[pos + 15],
                ]) as usize;
                if size64 < 16 {
                    return None;
                }
                (size64, 16usize)
            } else if size32 == 0 {
                (data.len() - pos, 8usize)
            } else if size32 >= 8 {
                (size32 as usize, 8usize)
            } else {
                return None;
            };
            if pos.saturating_add(box_len) > data.len() {
                return None;
            }
            let payload = &data[pos + hdr..pos + box_len];
            pos += box_len;
            Some((btype, payload))
        })
    }

    fn parse_moov(&mut self, moov_payload: &[u8]) {
        for (btype, trak_payload) in Self::iter_child_boxes(moov_payload) {
            if &btype != b"trak" {
                continue;
            }
            let mut track_id: Option<u32> = None;
            let mut timescale: Option<u32> = None;
            for (ct, cp) in Self::iter_child_boxes(trak_payload) {
                if &ct == b"tkhd" && !cp.is_empty() {
                    let ver = cp[0];
                    if ver == 0 && cp.len() >= 16 {
                        track_id = Some(u32::from_be_bytes([cp[12], cp[13], cp[14], cp[15]]));
                    } else if ver == 1 && cp.len() >= 24 {
                        track_id = Some(u32::from_be_bytes([cp[20], cp[21], cp[22], cp[23]]));
                    }
                } else if &ct == b"mdia" {
                    for (mt, mp) in Self::iter_child_boxes(cp) {
                        if &mt == b"mdhd" && !mp.is_empty() {
                            let ver = mp[0];
                            if ver == 0 && mp.len() >= 16 {
                                timescale = Some(u32::from_be_bytes([mp[12], mp[13], mp[14], mp[15]]));
                            } else if ver == 1 && mp.len() >= 24 {
                                timescale = Some(u32::from_be_bytes([mp[20], mp[21], mp[22], mp[23]]));
                            }
                        }
                    }
                }
            }
            if let (Some(tid), Some(ts)) = (track_id, timescale) {
                if ts > 0 {
                    self.track_timescales.insert(tid, ts);
                }
            }
        }
    }

    fn parse_moof(&mut self, moof_payload: &[u8]) -> Option<f64> {
        let mut found: Option<f64> = None;
        for (btype, traf_payload) in Self::iter_child_boxes(moof_payload) {
            if &btype != b"traf" {
                continue;
            }
            let mut track_id: Option<u32> = None;
            let mut decode_time: Option<i64> = None;
            for (ct, cp) in Self::iter_child_boxes(traf_payload) {
                if &ct == b"tfhd" && cp.len() >= 8 {
                    track_id = Some(u32::from_be_bytes([cp[4], cp[5], cp[6], cp[7]]));
                } else if &ct == b"tfdt" && !cp.is_empty() {
                    let ver = cp[0];
                    if ver == 0 && cp.len() >= 8 {
                        decode_time = Some(i32::from_be_bytes([cp[4], cp[5], cp[6], cp[7]]) as i64);
                    } else if ver == 1 && cp.len() >= 12 {
                        decode_time = Some(i64::from_be_bytes([
                            cp[4], cp[5], cp[6], cp[7], cp[8], cp[9], cp[10], cp[11],
                        ]));
                    }
                }
            }
            if let Some(dt) = decode_time {
                if dt >= 0 {
                    let ts_opt = track_id
                        .and_then(|tid| self.track_timescales.get(&tid).copied())
                        .or_else(|| self.track_timescales.values().next().copied());
                    if let Some(ts) = ts_opt {
                        if ts > 0 {
                            let sec = (dt as f64) / (ts as f64);
                            if sec.is_finite() && (0.0..=86_400.0).contains(&sec) {
                                self.last_media_sec = self.last_media_sec.max(sec);
                                found = Some(self.last_media_sec);
                            }
                        }
                    }
                }
            }
        }
        found
    }

    fn observe_chunk(&mut self, mut chunk: &[u8]) -> Option<f64> {
        if self.desynced {
            return None;
        }
        let mut latest_sec: Option<f64> = None;
        while !chunk.is_empty() {
            if self.payload_rem > 0 {
                let take = (chunk.len() as u64).min(self.payload_rem) as usize;
                if self.capture_box {
                    self.box_buf.extend_from_slice(&chunk[..take]);
                }
                self.payload_rem -= take as u64;
                chunk = &chunk[take..];

                if self.payload_rem == 0 && self.capture_box {
                    let captured = std::mem::take(&mut self.box_buf);
                    if &self.cur_type == b"moov" {
                        self.parse_moov(&captured);
                    } else if &self.cur_type == b"moof" {
                        if let Some(sec) = self.parse_moof(&captured) {
                            latest_sec = Some(sec);
                        }
                    }
                    self.box_buf = captured;
                    self.box_buf.clear();
                    self.capture_box = false;
                }
                continue;
            }

            let needed = if self.hdr_len >= 4
                && u32::from_be_bytes([
                    self.hdr_buf[0],
                    self.hdr_buf[1],
                    self.hdr_buf[2],
                    self.hdr_buf[3],
                ]) == 1
            {
                16usize
            } else {
                8usize
            };

            let copy_n = (needed - self.hdr_len).min(chunk.len());
            self.hdr_buf[self.hdr_len..self.hdr_len + copy_n].copy_from_slice(&chunk[..copy_n]);
            self.hdr_len += copy_n;
            chunk = &chunk[copy_n..];

            if self.hdr_len == 8
                && u32::from_be_bytes([
                    self.hdr_buf[0],
                    self.hdr_buf[1],
                    self.hdr_buf[2],
                    self.hdr_buf[3],
                ]) == 1
            {
                // Need 8 more bytes for 64-bit extended size
                continue;
            }

            let final_needed = if u32::from_be_bytes([
                self.hdr_buf[0],
                self.hdr_buf[1],
                self.hdr_buf[2],
                self.hdr_buf[3],
            ]) == 1
            {
                16usize
            } else {
                8usize
            };
            if self.hdr_len < final_needed {
                continue;
            }

            let size32 = u32::from_be_bytes([
                self.hdr_buf[0],
                self.hdr_buf[1],
                self.hdr_buf[2],
                self.hdr_buf[3],
            ]);
            let btype = [
                self.hdr_buf[4],
                self.hdr_buf[5],
                self.hdr_buf[6],
                self.hdr_buf[7],
            ];
            let total_size = if size32 == 1 {
                u64::from_be_bytes([
                    self.hdr_buf[8],
                    self.hdr_buf[9],
                    self.hdr_buf[10],
                    self.hdr_buf[11],
                    self.hdr_buf[12],
                    self.hdr_buf[13],
                    self.hdr_buf[14],
                    self.hdr_buf[15],
                ])
            } else {
                size32 as u64
            };

            let hdr_u64 = final_needed as u64;
            self.hdr_len = 0;

            if total_size < hdr_u64 {
                self.desynced = true;
                return latest_sec;
            }

            self.cur_type = btype;
            self.payload_rem = total_size - hdr_u64;
            self.capture_box = (&btype == b"moov" || &btype == b"moof")
                && self.payload_rem > 0
                && self.payload_rem <= 262_144;
            self.box_buf.clear();
        }
        latest_sec
    }
}

// Playback stream, paused frame and opening poster: up to 1920 wide. Drag previews use SCRUB_FRAME_SCALE_VF.
const PLAYBACK_SCALE_VF: &str = "scale='max(2,round(min(1920,iw*if(gt(sar,0),sar,1))/2)*2)':'max(2,round(ow*ih/(iw*if(gt(sar,0),sar,1))/2)*2)',setsar=1,format=yuv420p";
const SCRUB_FRAME_SCALE_VF: &str = "scale='max(2,round(min(960,iw*if(gt(sar,0),sar,1))/2)*2)':'max(2,round(ow*ih/(iw*if(gt(sar,0),sar,1))/2)*2)',setsar=1,format=yuv420p";

/// `scale_vf` with the color conversion a still picture needs. Without it, stills of HD video have
/// slightly different colors than the playing video.
fn still_vf(scale_vf: &str, file_path: &str) -> String {
    let colors = super::video_colors::video_colors(file_path);
    if colors.hdr.is_some() {
        // The PNG keeps the HDR colors and tags, so the picture and the video look the same.
        return scale_vf
            .replacen(",setsar=1", &format!("{},setsar=1", colors.scale_options(colors.matrix)), 1)
            .replacen("format=yuv420p", "format=rgb24", 1);
    }
    scale_vf.replacen(",setsar=1", &format!("{},setsar=1", colors.still_options()), 1)
}

/// ffmpeg options for a still picture. JPEG can't say that a picture is HDR, PNG can.
fn still_codec(file_path: &str, jpeg_quality: &'static str) -> [&'static str; 4] {
    if super::video_colors::video_colors(file_path).hdr.is_some() {
        // Level 1: as fast as JPEG. The picture is only shown, never saved.
        ["-c:v", "png", "-compression_level", "1"]
    } else {
        ["-c:v", "mjpeg", "-q:v", jpeg_quality]
    }
}

fn still_mime(picture: &[u8]) -> &'static str {
    if picture.starts_with(b"\x89PNG") { "image/png" } else { "image/jpeg" }
}

/// `PLAYBACK_SCALE_VF` for the live stream, showing the same colors as the file itself.
fn stream_vf(file_path: &str) -> String {
    let colors = super::video_colors::video_colors(file_path);
    let mut vf = PLAYBACK_SCALE_VF.to_string();
    if colors.rgb {
        vf = vf.replacen(",setsar=1", &format!("{},setsar=1", colors.scale_options(colors.matrix)), 1);
    }
    if let Some(tags) = colors.tag_filter() {
        vf.push(',');
        vf.push_str(&tags);
    }
    vf
}

/// Extracts the exact frame displayed by HTML5 `<video>` at `time_sec`: the last frame whose
/// `PTS <= time_sec + 0.001` (matching `timeline.js`'s `_nativeSeekTime` nudge).
/// Plain `ffmpeg -ss T -i file -frames:v 1` instead skips any frame with `PTS < T` and returns
/// the first frame with `PTS >= T` (1 frame ahead whenever `time_sec` lands mid-frame), which
/// caused a visible 1-frame jump when `<video>` finished seeking and replaced the preview image.
fn extract_exact_frame(file_path: &str, time_sec: f64) -> std::io::Result<std::process::Output> {
    let ffmpeg = super::bin_resolver::resolve_binary("ffmpeg");
    let make_cmd = || {
        let mut cmd = Command::new(&ffmpeg);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        if let Some(parent) = ffmpeg.parent() {
            if !parent.as_os_str().is_empty() {
                cmd.current_dir(parent);
            }
        }
        cmd.stdout(Stdio::piped()).stderr(Stdio::null());
        cmd
    };

    let safe_time = time_sec.max(0.0);
    let still_vf = still_vf(PLAYBACK_SCALE_VF, file_path);

    // Very start of video: just decode the first frame directly.
    if safe_time <= 0.001 {
        let mut cmd = make_cmd();
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-probesize",
            "5000000",
            "-analyzeduration",
            "2000000",
            "-i",
            file_path,
            "-map",
            "0:v:0?",
            "-frames:v",
            "1",
            "-vf",
            &still_vf,
            "-f",
            "image2",
            "-update",
            "1",
        ])
        .args(still_codec(file_path, "2"))
        .arg("pipe:1");
        return cmd.output();
    }

    // Match `<video>`'s +1ms seek nudge so boundary timestamps select the exact same frame.
    let target = safe_time + 0.001;
    let pre_roll = seek_pre_roll(file_path, target);
    let reverse_vf = format!("{},reverse", still_vf);

    let windowed = if pre_roll == 0.0 {
        let lookback = 0.15_f64.min(target);
        let win_start = (target - lookback).max(0.0);
        let win_dur = (target - win_start).max(0.001);
        let win_start_arg = format!("{:.6}", win_start);
        let win_dur_arg = format!("{:.6}", win_dur);

        let mut cmd = make_cmd();
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-probesize",
            "5000000",
            "-analyzeduration",
            "2000000",
            "-ss",
            &win_start_arg,
            "-t",
            &win_dur_arg,
            "-i",
            file_path,
            "-map",
            "0:v:0?",
            "-frames:v",
            "1",
            "-vf",
            &reverse_vf,
            "-f",
            "image2",
            "-update",
            "1",
        ])
        .args(still_codec(file_path, "2"))
        .arg("pipe:1");
        cmd.output()
    } else {
        let seek_in = (target - pre_roll).max(0.0);
        let trim_start = (pre_roll - 0.15).max(0.0);
        let seek_in_arg = format!("{:.6}", seek_in);
        let trim_vf = format!(
            "trim=start={:.6}:end={:.6},setpts=PTS-STARTPTS,{},reverse",
            trim_start, pre_roll, still_vf
        );

        let mut cmd = make_cmd();
        cmd.args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-probesize",
            "5000000",
            "-analyzeduration",
            "2000000",
            "-ss",
            &seek_in_arg,
            "-i",
            file_path,
            "-map",
            "0:v:0?",
            "-frames:v",
            "1",
            "-vf",
            &trim_vf,
            "-f",
            "image2",
            "-update",
            "1",
        ])
        .args(still_codec(file_path, "2"))
        .arg("pipe:1");
        cmd.output()
    };

    if let Ok(ref out) = windowed {
        if out.status.success() && !out.stdout.is_empty() {
            return windowed;
        }
    }

    // Fallback for ultra-low-FPS videos (< ~6 fps) where no frame falls inside the 150ms window.
    let seek_in = format!("{:.3}", (safe_time - pre_roll).max(0.0));
    let pre_roll_arg = format!("{:.3}", pre_roll);
    let mut cmd = make_cmd();
    cmd.args([
        "-hide_banner",
        "-loglevel",
        "error",
        "-probesize",
        "5000000",
        "-analyzeduration",
        "2000000",
        "-ss",
        &seek_in,
        "-i",
        file_path,
    ]);
    if pre_roll > 0.0 {
        cmd.args(["-ss", pre_roll_arg.as_str()]);
    }
    cmd.args([
        "-map",
        "0:v:0?",
        "-frames:v",
        "1",
        "-vf",
        &still_vf,
        "-f",
        "image2",
        "-update",
        "1",
    ])
    .args(still_codec(file_path, "2"))
    .arg("pipe:1");
    cmd.output()
}

/// Extracts a fast, SAR-normalized JPEG data URL for the initial frame so `<video>` displays
/// the video immediately on mount instead of waiting for HTTP stream / decoder startup.
pub fn extract_initial_poster_data_url(
    file_path: &str,
    time_sec: f64,
) -> Option<std::sync::Arc<str>> {
    if file_path.is_empty()
        || file_path.starts_with("http://")
        || file_path.starts_with("https://")
    {
        return None;
    }
    let path = Path::new(file_path);
    if !path.exists() {
        return None;
    }
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        if matches!(
            ext.to_ascii_lowercase().as_str(),
            "mp3" | "wav" | "aac" | "m4a" | "flac" | "ogg" | "opus"
        ) {
            return None;
        }
    }

    let out = extract_exact_frame(file_path, time_sec).ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }

    let b64 = super::cutter::to_base64(&out.stdout);
    Some(std::sync::Arc::from(format!("data:{};base64,{}", still_mime(&out.stdout), b64)))
}

pub fn start_streaming_server() {
    let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<()>(1);
    thread::spawn(move || {
        let port = 41789;
        let listener = match TcpListener::bind(("127.0.0.1", port)) {
            Ok(l) => {
                SERVER_PORT.store(port, Ordering::SeqCst);
                l
            }
            Err(e) => {
                eprintln!("[HybridCut Server] Failed to bind port {}: {}", port, e);
                let fallback_port = 41790;
                match TcpListener::bind(("127.0.0.1", fallback_port)) {
                    Ok(l) => {
                        SERVER_PORT.store(fallback_port, Ordering::SeqCst);
                        l
                    }
                    Err(e2) => {
                        eprintln!("[HybridCut Server] Failed to bind fallback {}: {}", fallback_port, e2);
                        match TcpListener::bind(("127.0.0.1", 0)) {
                            Ok(l) => {
                                if let Ok(addr) = l.local_addr() {
                                    SERVER_PORT.store(addr.port(), Ordering::SeqCst);
                                }
                                l
                            }
                            Err(e3) => {
                                eprintln!("[HybridCut Server] Failed to bind any port: {}", e3);
                                let _ = ready_tx.send(());
                                return;
                            }
                        }
                    }
                }
            }
        };

        let _ = ready_tx.send(());

        println!(
            "[HybridCut Server] Media server listening on port {}",
            SERVER_PORT.load(Ordering::SeqCst)
        );

        for stream in listener.incoming() {
            match stream {
                Ok(tcp_stream) => {
                    thread::spawn(move || {
                        handle_connection(tcp_stream);
                    });
                }
                Err(e) => {
                    eprintln!("[HybridCut Server] Incoming connection error: {}", e);
                }
            }
        }
    });
    let _ = ready_rx.recv_timeout(Duration::from_millis(500));
}

fn kill_previous_stream_process() {
    let prev_pid = ACTIVE_STREAM_PID.swap(0, Ordering::SeqCst);
    if prev_pid != 0 {
        #[cfg(windows)]
        {
            extern "system" {
                fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> *mut std::ffi::c_void;
                fn TerminateProcess(hProcess: *mut std::ffi::c_void, uExitCode: u32) -> i32;
                fn CloseHandle(hObject: *mut std::ffi::c_void) -> i32;
            }
            unsafe {
                let handle = OpenProcess(0x0001, 0, prev_pid); // PROCESS_TERMINATE
                if !handle.is_null() {
                    let _ = TerminateProcess(handle, 1);
                    let _ = CloseHandle(handle);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = Command::new("kill")
                .args(["-9", &prev_pid.to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

fn send_empty_response(stream: &mut TcpStream, status_code: u16, status_text: &str, extra_headers: &str) {
    let header = format!(
        "HTTP/1.1 {} {}\r\n{}Content-Length: 0\r\n{}Connection: close\r\n\r\n",
        status_code, status_text, extra_headers, CORS_HEADERS
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.flush();
}

fn parse_byte_range(range_header: &str, total_len: u64) -> Option<Result<(u64, u64), ()>> {
    let specs = range_header.strip_prefix("bytes=")?;
    let first_spec = specs.split(',').next().unwrap_or(specs).trim();
    let (start_str, end_str) = first_spec.split_once('-')?;
    let start_str = start_str.trim();
    let end_str = end_str.trim();

    if total_len == 0 {
        return Some(Err(()));
    }

    if start_str.is_empty() {
        // Suffix byte range: bytes=-500
        let suffix_len: u64 = match end_str.parse() {
            Ok(v) if v > 0 => v,
            _ => return Some(Err(())),
        };
        let start = total_len.saturating_sub(suffix_len);
        let end = total_len - 1;
        Some(Ok((start, end)))
    } else {
        let start: u64 = match start_str.parse() {
            Ok(v) => v,
            Err(_) => return Some(Err(())),
        };
        if start >= total_len {
            return Some(Err(()));
        }
        let end: u64 = if !end_str.is_empty() {
            match end_str.parse::<u64>() {
                Ok(v) => v.min(total_len - 1),
                Err(_) => total_len - 1,
            }
        } else {
            total_len - 1
        };
        if end < start {
            return Some(Err(()));
        }
        Some(Ok((start, end)))
    }
}

fn handle_connection(mut stream: TcpStream) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    // Do not put a short write deadline on media responses. Chromium pauses
    // reads while it decodes or when its media buffer is full; a 3-second
    // timeout turns that normal back-pressure into a truncated range response
    // and causes the visible playback stalls that follow.

    let method: String;
    let url_str: String;
    let mut range_header: Option<String> = None;

    {
        let mut reader = BufReader::new(&mut stream);
        let mut request_line = String::new();
        if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
            return;
        }
        let mut parts = request_line.split_whitespace();
        method = parts.next().unwrap_or("").to_uppercase();
        url_str = parts.next().unwrap_or("").to_string();
        if method.is_empty() || url_str.is_empty() {
            return;
        }

        loop {
            let mut line = String::new();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        break;
                    }
                    if let Some((k, v)) = trimmed.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("range") {
                            range_header = Some(v.trim().to_string());
                        }
                    }
                }
            }
        }
    }

    if method == "OPTIONS" {
        send_empty_response(&mut stream, 204, "No Content", "");
        return;
    }

    let (path_part, query_part) = match url_str.split_once('?') {
        Some((p, q)) => (p, q),
        None => (url_str.as_str(), ""),
    };

    let mut query_map = HashMap::new();
    for pair in query_part.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            let decoded_val = urlencoding::decode(v)
                .unwrap_or(std::borrow::Cow::Borrowed(v))
                .to_string();
            query_map.insert(k.to_string(), decoded_val);
        }
    }

    match path_part {
        "/ping" => {
            let body = b"ok";
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n{}Connection: close\r\n\r\n",
                body.len(),
                CORS_HEADERS
            );
            let _ = stream.write_all(header.as_bytes());
            if method != "HEAD" {
                let _ = stream.write_all(body);
            }
            let _ = stream.flush();
        }

        "/icon.png" => {
            // In-app logo (About window, page icon): the black-background version.
            let icon_bytes = include_bytes!("../../assets/app_logo.png");
            let header = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\n{}Connection: close\r\n\r\n",
                icon_bytes.len(),
                CORS_HEADERS
            );
            let _ = stream.write_all(header.as_bytes());
            if method != "HEAD" {
                let _ = stream.write_all(icon_bytes);
            }
            let _ = stream.flush();
        }

        "/silent" => {
            let duration_sec: f64 = query_map
                .get("duration")
                .and_then(|s| s.parse().ok())
                .unwrap_or(10.0);

            let sample_rate = 44100u32;
            let channels = 2u16;
            let bits_per_sample = 16u16;
            let byte_rate = sample_rate * channels as u32 * (bits_per_sample as u32 / 8);
            let block_align = channels * (bits_per_sample / 8);
            let data_len = ((duration_sec * byte_rate as f64) as u32).min(1_000_000_000);
            let total_len = (44 + data_len) as u64;

            let mut wav_header = Vec::with_capacity(44);
            wav_header.extend_from_slice(b"RIFF");
            wav_header.extend_from_slice(&((total_len as u32) - 8).to_le_bytes());
            wav_header.extend_from_slice(b"WAVE");
            wav_header.extend_from_slice(b"fmt ");
            wav_header.extend_from_slice(&16u32.to_le_bytes());
            wav_header.extend_from_slice(&1u16.to_le_bytes());
            wav_header.extend_from_slice(&channels.to_le_bytes());
            wav_header.extend_from_slice(&sample_rate.to_le_bytes());
            wav_header.extend_from_slice(&byte_rate.to_le_bytes());
            wav_header.extend_from_slice(&block_align.to_le_bytes());
            wav_header.extend_from_slice(&bits_per_sample.to_le_bytes());
            wav_header.extend_from_slice(b"data");
            wav_header.extend_from_slice(&data_len.to_le_bytes());

            let (status_line, start, end, extra_range_hdr) = if let Some(ref r_str) = range_header {
                match parse_byte_range(r_str, total_len) {
                    Some(Ok((s, e))) => (
                        "HTTP/1.1 206 Partial Content",
                        s,
                        e,
                        format!("Content-Range: bytes {}-{}/{}\r\n", s, e, total_len),
                    ),
                    Some(Err(())) => {
                        let err_hdr = format!("Content-Range: bytes */{}\r\n", total_len);
                        send_empty_response(&mut stream, 416, "Range Not Satisfiable", &err_hdr);
                        return;
                    }
                    None => ("HTTP/1.1 200 OK", 0, total_len - 1, String::new()),
                }
            } else {
                ("HTTP/1.1 200 OK", 0, total_len - 1, String::new())
            };

            let length = end - start + 1;
            let resp_hdr = format!(
                "{}\r\nContent-Type: audio/wav\r\nAccept-Ranges: bytes\r\n{}Content-Length: {}\r\n{}Connection: close\r\n\r\n",
                status_line, extra_range_hdr, length, CORS_HEADERS
            );
            if stream.write_all(resp_hdr.as_bytes()).is_err() {
                return;
            }
            if method == "HEAD" {
                let _ = stream.flush();
                return;
            }

            let mut remaining = length;
            if start < 44 {
                let h_end = (end + 1).min(44) as usize;
                let slice = &wav_header[start as usize..h_end];
                if stream.write_all(slice).is_err() {
                    return;
                }
                remaining = remaining.saturating_sub(slice.len() as u64);
            }

            let zero_buf = [0u8; 65536];
            while remaining > 0 {
                let to_write = remaining.min(zero_buf.len() as u64) as usize;
                if stream.write_all(&zero_buf[..to_write]).is_err() {
                    break;
                }
                remaining -= to_write as u64;
            }
            let _ = stream.flush();
        }

        "/file" => {
            let file_path = match query_map.get("path") {
                Some(p) => p.clone(),
                None => {
                    send_empty_response(&mut stream, 400, "Bad Request", "");
                    return;
                }
            };

            let path_ref = Path::new(&file_path);
            if !path_ref.exists() {
                send_empty_response(&mut stream, 404, "Not Found", "");
                return;
            }

            let file_meta = match std::fs::metadata(path_ref) {
                Ok(m) => m,
                Err(_) => {
                    send_empty_response(&mut stream, 500, "Internal Server Error", "");
                    return;
                }
            };
            let total_len = file_meta.len();

            let mime = match path_ref
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase()
                .as_str()
            {
                "mp4" | "m4v" => "video/mp4",
                "webm" => "video/webm",
                "ogg" | "ogv" => "video/ogg",
                "mkv" => "video/x-matroska",
                "avi" => "video/x-msvideo",
                "mov" => "video/quicktime",
                "ts" | "mts" | "m2ts" => "video/mp2t",
                "flv" => "video/x-flv",
                "wmv" => "video/x-ms-wmv",
                "3gp" => "video/3gpp",
                "mp3" => "audio/mpeg",
                "wav" => "audio/wav",
                "flac" => "audio/flac",
                "aac" => "audio/aac",
                "m4a" => "audio/mp4",
                "opus" => "audio/ogg",
                "gif" => "image/gif",
                "webp" => "image/webp",
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                _ => "video/mp4",
            };

            if total_len == 0 {
                let extra = format!("Content-Type: {}\r\nAccept-Ranges: bytes\r\n", mime);
                send_empty_response(&mut stream, 200, "OK", &extra);
                return;
            }

            let (status_line, start, end, extra_range_hdr) = if let Some(ref r_str) = range_header {
                match parse_byte_range(r_str, total_len) {
                    Some(Ok((s, e))) => (
                        "HTTP/1.1 206 Partial Content",
                        s,
                        e,
                        format!("Content-Range: bytes {}-{}/{}\r\n", s, e, total_len),
                    ),
                    Some(Err(())) => {
                        let err_hdr = format!("Content-Range: bytes */{}\r\n", total_len);
                        send_empty_response(&mut stream, 416, "Range Not Satisfiable", &err_hdr);
                        return;
                    }
                    None => ("HTTP/1.1 200 OK", 0, total_len - 1, String::new()),
                }
            } else {
                ("HTTP/1.1 200 OK", 0, total_len - 1, String::new())
            };

            let length = end - start + 1;
            let resp_hdr = format!(
                "{}\r\nContent-Type: {}\r\nAccept-Ranges: bytes\r\n{}Content-Length: {}\r\nCache-Control: no-cache\r\n{}Connection: close\r\n\r\n",
                status_line, mime, extra_range_hdr, length, CORS_HEADERS
            );

            if method == "HEAD" {
                let _ = stream.write_all(resp_hdr.as_bytes());
                let _ = stream.flush();
                return;
            }

            let mut file = match File::open(path_ref) {
                Ok(f) => f,
                Err(_) => {
                    send_empty_response(&mut stream, 500, "Internal Server Error", "");
                    return;
                }
            };

            if start > 0 {
                if file.seek(SeekFrom::Start(start)).is_err() {
                    send_empty_response(&mut stream, 500, "Internal Server Error", "");
                    return;
                }
            }

            if stream.write_all(resp_hdr.as_bytes()).is_err() {
                return;
            }

            let mut buf = vec![0u8; 65536];
            let mut remaining = length;
            while remaining > 0 {
                let to_read = remaining.min(buf.len() as u64) as usize;
                match file.read(&mut buf[..to_read]) {
                    Ok(0) => break,
                    Ok(n) => {
                        if stream.write_all(&buf[..n]).is_err() {
                            break;
                        }
                        remaining -= n as u64;
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            let _ = stream.flush();
        }

        // Text subtitle track N (counted among the file's subtitle streams) as WebVTT, for the
        // player's subtitle display.
        "/subs" => {
            let file_path = match query_map.get("path") {
                Some(p) => p.clone(),
                None => {
                    send_empty_response(&mut stream, 400, "Bad Request", "");
                    return;
                }
            };
            let track: usize = query_map.get("track").and_then(|s| s.parse().ok()).unwrap_or(0);
            let ffmpeg = super::bin_resolver::resolve_binary("ffmpeg");
            let mut cmd = Command::new(&ffmpeg);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
            }
            let sub_args: Vec<String> = vec![
                "-hide_banner".into(),
                "-loglevel".into(),
                "error".into(),
                "-i".into(),
                file_path.clone(),
                "-map".into(),
                format!("0:s:{}", track),
                "-f".into(),
                "webvtt".into(),
                "pipe:1".into(),
            ];
            cmd.args(&sub_args);
            cmd.stdout(Stdio::piped());
            cmd.stderr(Stdio::null());
            match cmd.output() {
                Ok(out) if out.status.success() && !out.stdout.is_empty() => {
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/vtt; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\n{}Connection: close\r\n\r\n",
                        out.stdout.len(),
                        CORS_HEADERS
                    );
                    let _ = stream.write_all(header.as_bytes());
                    if method != "HEAD" {
                        let _ = stream.write_all(&out.stdout);
                    }
                    let _ = stream.flush();
                }
                _ => {
                    send_empty_response(&mut stream, 500, "Internal Server Error", "");
                }
            }
        }

        "/stream" => {
            let file_path = match query_map.get("path") {
                Some(p) => p.clone(),
                None => {
                    send_empty_response(&mut stream, 400, "Bad Request", "");
                    return;
                }
            };

            // Reject non-zero and suffix byte-range probes on live streams so Chromium does not
            // spawn a second competing FFmpeg process or kill the active stream.
            if let Some(ref r_str) = range_header {
                if let Some(specs) = r_str.strip_prefix("bytes=") {
                    let first_spec = specs.split(',').next().unwrap_or(specs).trim();
                    if let Some((start_str, _)) = first_spec.split_once('-') {
                        let start_trimmed = start_str.trim();
                        let start_byte: u64 = start_trimmed.parse().unwrap_or(0);
                        if start_trimmed.is_empty() || start_byte > 0 {
                            send_empty_response(
                                &mut stream,
                                416,
                                "Range Not Satisfiable",
                                "Accept-Ranges: none\r\n",
                            );
                            return;
                        }
                    }
                }
            }

            if method == "HEAD" {
                send_empty_response(
                    &mut stream,
                    200,
                    "OK",
                    "Content-Type: video/mp4\r\nAccept-Ranges: none\r\nCache-Control: no-store\r\n",
                );
                return;
            }

            // Terminate any previous active live stream FFmpeg process before spawning a new one
            kill_previous_stream_process();

            let start_sec: f64 = query_map
                .get("start")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0.0);
            let has_video = query_map
                .get("video")
                .map(|s| s.as_str() != "0")
                .unwrap_or(true);
            let has_audio = query_map
                .get("audio")
                .map(|s| s.as_str() != "0")
                .unwrap_or(true);
            let req_rate: f64 = query_map
                .get("rate")
                .and_then(|s| s.parse().ok())
                .unwrap_or(1.0);
            let pace_rate = (req_rate.clamp(0.25, 4.0) * 1.005).max(1.005);
            let ffmpeg = super::bin_resolver::resolve_binary("ffmpeg");

            let mut cmd = Command::new(&ffmpeg);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
            }

            if let Some(parent) = ffmpeg.parent() {
                if !parent.as_os_str().is_empty() {
                    cmd.current_dir(parent);
                }
            }

            let audio_track: usize = query_map
                .get("atrack")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            cmd.args(build_stream_ffmpeg_args(&file_path, start_sec, has_video, has_audio, audio_track));
            cmd.stdout(Stdio::piped());
            cmd.stderr(Stdio::null());

            match cmd.spawn() {
                Ok(mut child) => {
                    let pid = child.id();
                    ACTIVE_STREAM_PID.store(pid, Ordering::SeqCst);

                    if let Some(mut stdout) = child.stdout.take() {
                        let resp_hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nAccept-Ranges: none\r\nCache-Control: no-store\r\n{}Connection: close\r\n\r\n",
                            CORS_HEADERS
                        );
                        if stream.write_all(resp_hdr.as_bytes()).is_ok() {
                            const BURST_SEC: f64 = 10.0;
                            let started_at = Instant::now();
                            let mut pacer = Mp4FragmentPacer::new();
                            let mut buf = [0u8; 65536];
                            'stream_loop: loop {
                                match stdout.read(&mut buf) {
                                    Ok(0) => break,
                                    Ok(n) => {
                                        if stream.write_all(&buf[..n]).is_err() {
                                            break;
                                        }
                                        if let Some(media_sec) = pacer.observe_chunk(&buf[..n]) {
                                            if media_sec > BURST_SEC {
                                                while ACTIVE_STREAM_PID.load(Ordering::Relaxed) == pid {
                                                    let target_sec = BURST_SEC
                                                        + started_at.elapsed().as_secs_f64() * pace_rate;
                                                    let ahead = media_sec - target_sec;
                                                    if ahead <= 0.25 {
                                                        break;
                                                    }
                                                    thread::sleep(Duration::from_secs_f64(ahead.min(0.10)));
                                                }
                                                if ACTIVE_STREAM_PID.load(Ordering::Relaxed) != pid {
                                                    break 'stream_loop;
                                                }
                                            }
                                        }
                                    }
                                    Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                                    Err(_) => break,
                                }
                            }
                            let _ = stream.flush();
                        }
                    } else {
                        send_empty_response(&mut stream, 500, "Internal Server Error", "");
                    }

                    let _ = ACTIVE_STREAM_PID.compare_exchange(pid, 0, Ordering::SeqCst, Ordering::SeqCst);
                    let _ = child.kill();
                    let _ = child.wait();
                }
                Err(e) => {
                    eprintln!("[HybridCut Server] FFmpeg stream spawn error: {}", e);
                    send_empty_response(&mut stream, 500, "Internal Server Error", "");
                }
            }
        }

        "/frame" => {
            let file_path = match query_map.get("path") {
                Some(p) => p.clone(),
                None => {
                    send_empty_response(&mut stream, 400, "Bad Request", "");
                    return;
                }
            };

            let time_sec: f64 = query_map
                .get("time")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0.0);
            let fast_mode = query_map
                .get("fast")
                .map(|s| s.as_str())
                .unwrap_or("0");
            let ffmpeg = super::bin_resolver::resolve_binary("ffmpeg");

            // The still shown while paused must be the exact frame (see seek_pre_roll).
            let pre_roll = seek_pre_roll(&file_path, time_sec);
            let seek_in = format!("{:.3}", time_sec - pre_roll);
            let pre_roll_arg = format!("{:.3}", pre_roll);

            let run_frame_extract = |mode: &str| -> std::io::Result<std::process::Output> {
                let mut cmd = Command::new(&ffmpeg);
                #[cfg(windows)]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
                }
                if let Some(parent) = ffmpeg.parent() {
                    if !parent.as_os_str().is_empty() {
                        cmd.current_dir(parent);
                    }
                }

                match mode {
                    "kf" => {
                        // Drag preview: jump to the keyframe at/before the target and output it
                        // without decoding forward to the exact frame (5-7x faster on long-GOP
                        // files). passthrough keeps ffmpeg from decoding on to the target to fill
                        // the negative timestamps that -noaccurate_seek produces.
                        cmd.args([
                            "-hide_banner",
                            "-loglevel",
                            "error",
                            "-probesize",
                            "5000000",
                            "-analyzeduration",
                            "2000000",
                            "-skip_loop_filter:v",
                            "all",
                            "-noaccurate_seek",
                            "-ss",
                            &format!("{:.3}", time_sec),
                            "-i",
                            &file_path,
                            "-map",
                            "0:v:0",
                            "-frames:v",
                            "1",
                            "-fps_mode",
                            "passthrough",
                            "-vf",
                            &still_vf(SCRUB_FRAME_SCALE_VF, &file_path),
                            "-f",
                            "image2",
                            "-update",
                            "1",
                        ])
                        .args(still_codec(&file_path, "4"))
                        .arg("pipe:1");
                    }
                    "1" => {
                        // Fast reference-frame scrub with accurate seek
                        cmd.args([
                            "-hide_banner",
                            "-loglevel",
                            "error",
                            "-probesize",
                            "5000000",
                            "-analyzeduration",
                            "2000000",
                            "-threads",
                            "2",
                            "-skip_frame:v",
                            "noref",
                            "-skip_loop_filter:v",
                            "all",
                            "-ss",
                            &seek_in,
                            "-i",
                            &file_path,
                        ]);
                        if pre_roll > 0.0 {
                            cmd.args(["-ss", pre_roll_arg.as_str()]);
                        }
                        cmd.args([
                            "-map",
                            "0:v:0",
                            "-frames:v",
                            "1",
                            "-vf",
                            &still_vf(SCRUB_FRAME_SCALE_VF, &file_path),
                            "-f",
                            "image2",
                            "-update",
                            "1",
                        ])
                        .args(still_codec(&file_path, "4"))
                        .arg("pipe:1");
                    }
                    "2" => {
                        // Fast intra-GOP reference-frame scrub (~120-200ms, skips non-reference B-frames)
                        cmd.args([
                            "-hide_banner",
                            "-loglevel",
                            "error",
                            "-probesize",
                            "5000000",
                            "-analyzeduration",
                            "2000000",
                            "-skip_frame:v",
                            "noref",
                            "-skip_loop_filter:v",
                            "all",
                            "-ss",
                            &seek_in,
                            "-i",
                            &file_path,
                        ]);
                        if pre_roll > 0.0 {
                            cmd.args(["-ss", pre_roll_arg.as_str()]);
                        }
                        cmd.args([
                            "-map",
                            "0:v:0",
                            "-frames:v",
                            "1",
                            "-vf",
                            &still_vf(SCRUB_FRAME_SCALE_VF, &file_path),
                            "-f",
                            "image2",
                            "-update",
                            "1",
                        ])
                        .args(still_codec(&file_path, "4"))
                        .arg("pipe:1");
                    }
                    _ => {
                        // Exact frame extraction (the still shown while paused / project load):
                        // picks the exact same frame `<video>` displays at `time_sec` (last frame
                        // with PTS <= time_sec + 0.001) so there is zero 1-frame jump on handoff.
                        return extract_exact_frame(&file_path, time_sec);
                    }
                }

                cmd.stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .output()
            };

            let mut output = run_frame_extract(fast_mode);
            if fast_mode == "kf" {
                let needs_fallback = match &output {
                    Ok(out) => !out.status.success() || out.stdout.is_empty(),
                    Err(_) => true,
                };
                if needs_fallback {
                    output = run_frame_extract("2");
                }
            }
            if fast_mode == "1" {
                let needs_fallback = match &output {
                    Ok(out) => !out.status.success() || out.stdout.is_empty(),
                    Err(_) => true,
                };
                if needs_fallback {
                    output = run_frame_extract("2");
                }
            }

            match output {
                Ok(out) if out.status.success() && !out.stdout.is_empty() => {
                    let resp_hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n{}Connection: close\r\n\r\n",
                        still_mime(&out.stdout),
                        out.stdout.len(),
                        CORS_HEADERS
                    );
                    let _ = stream.write_all(resp_hdr.as_bytes());
                    if method != "HEAD" {
                        let _ = stream.write_all(&out.stdout);
                    }
                    let _ = stream.flush();
                }
                _ => {
                    send_empty_response(&mut stream, 500, "Internal Server Error", "");
                }
            }
        }

        _ => {
            send_empty_response(&mut stream, 404, "Not Found", "");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_byte_range;

    #[test]
    fn test_parse_byte_range_standard() {
        assert_eq!(parse_byte_range("bytes=0-1023", 5000), Some(Ok((0, 1023))));
        assert_eq!(parse_byte_range("bytes=100-", 5000), Some(Ok((100, 4999))));
        assert_eq!(parse_byte_range("bytes=0-999999", 5000), Some(Ok((0, 4999))));
    }

    #[test]
    fn test_parse_byte_range_suffix() {
        assert_eq!(parse_byte_range("bytes=-500", 5000), Some(Ok((4500, 4999))));
        assert_eq!(parse_byte_range("bytes=-9000", 5000), Some(Ok((0, 4999))));
    }

    #[test]
    fn test_parse_byte_range_unsatisfiable() {
        assert_eq!(parse_byte_range("bytes=5000-", 5000), Some(Err(())));
        assert_eq!(parse_byte_range("bytes=6000-7000", 5000), Some(Err(())));
        assert_eq!(parse_byte_range("bytes=100-50", 5000), Some(Err(())));
        assert_eq!(parse_byte_range("bytes=0-10", 0), Some(Err(())));
    }

    #[test]
    fn test_sar_scale_filters_preserve_anamorphic_display_dimensions() {
        let ffmpeg = crate::media::bin_resolver::resolve_binary("ffmpeg");
        let ffprobe = crate::media::bin_resolver::resolve_binary("ffprobe");
        if !ffmpeg.exists() || !ffprobe.exists() {
            return;
        }

        let tmp = std::env::temp_dir();
        let jpg_path = tmp.join("hybridcut_test_anamorphic_scrub.jpg");
        let mp4_path = tmp.join("hybridcut_test_anamorphic_stream.mp4");

        // Anamorphic 848x480 with SAR 427:424 -> display dimensions 854x480 (16:9)
        let scrub_status = std::process::Command::new(&ffmpeg)
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=navy:s=848x480:r=30:d=0.1,setsar=sar=427/424:max=1000",
                "-frames:v",
                "1",
                "-vf",
                super::SCRUB_FRAME_SCALE_VF,
                "-f",
                "image2",
                "-c:v",
                "mjpeg",
                &jpg_path.to_string_lossy(),
            ])
            .status()
            .expect("spawn ffmpeg scrub");
        assert!(scrub_status.success());

        let stream_status = std::process::Command::new(&ffmpeg)
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=navy:s=848x480:r=30:d=0.1,setsar=sar=427/424:max=1000",
                "-frames:v",
                "1",
                "-vf",
                super::PLAYBACK_SCALE_VF,
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                &mp4_path.to_string_lossy(),
            ])
            .status()
            .expect("spawn ffmpeg stream");
        assert!(stream_status.success());

        for p in [&jpg_path, &mp4_path] {
            let probe = std::process::Command::new(&ffprobe)
                .args([
                    "-v",
                    "error",
                    "-select_streams",
                    "v:0",
                    "-show_entries",
                    "stream=width,height,sample_aspect_ratio",
                    "-of",
                    "csv=p=0",
                    &p.to_string_lossy(),
                ])
                .output()
                .expect("spawn ffprobe");
            let info = String::from_utf8_lossy(&probe.stdout);
            assert!(
                info.trim().starts_with("854,480,"),
                "expected 854x480 square-pixel output for {:?}, got: {}",
                p,
                info.trim()
            );
            let _ = std::fs::remove_file(p);
        }
    }

    /// A paused picture of an HD video must show the same colors as the video itself.
    #[test]
    fn test_still_picture_keeps_hd_colors() {
        let ffmpeg = crate::media::bin_resolver::resolve_binary("ffmpeg");
        let clip = std::env::temp_dir().join(format!("hybridcut_still_color_{}.mp4", std::process::id()));
        let made = std::process::Command::new(&ffmpeg)
            .args([
                "-y", "-v", "error", "-f", "lavfi", "-i", "color=c=0xC83C32:s=1280x720:r=25:d=0.4,format=rgb24",
                "-vf", "scale=out_color_matrix=bt709,format=yuv420p,setparams=colorspace=unknown",
                "-c:v", "libx264", "-preset", "ultrafast",
            ])
            .arg(&clip)
            .status();
        if !made.map(|s| s.success()).unwrap_or(false) {
            return; // ffmpeg is not available
        }
        for time in [0.0, 0.2] {
            let still = super::extract_exact_frame(&clip.to_string_lossy(), time).expect("still");
            let jpg = clip.with_extension("jpg");
            std::fs::write(&jpg, &still.stdout).unwrap();
            let rgb = std::process::Command::new(&ffmpeg)
                .args(["-v", "error", "-i"])
                .arg(&jpg)
                .args(["-vf", "scale=1:1:in_color_matrix=bt601", "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
                .output()
                .unwrap()
                .stdout;
            let _ = std::fs::remove_file(&jpg);
            assert_eq!(rgb.len(), 3);
            for (got, want) in rgb.iter().zip([200i32, 60, 50]) {
                assert!((*got as i32 - want).abs() <= 6, "at {}: {:?}", time, rgb);
            }
        }
        let _ = std::fs::remove_file(&clip);
    }

    #[test]
    fn test_extract_initial_poster_data_url() {
        assert!(super::extract_initial_poster_data_url("", 0.0).is_none());
        assert!(super::extract_initial_poster_data_url("https://example.com/video.mp4", 0.0).is_none());

        let ffmpeg = crate::media::bin_resolver::resolve_binary("ffmpeg");
        let tmp_dir = std::env::temp_dir();
        let pid = std::process::id();
        let mkv_path = tmp_dir.join(format!("hybridcut_poster_test_{}.mkv", pid));

        let gen_status = std::process::Command::new(&ffmpeg)
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=teal:s=848x480:r=30:d=0.2,setsar=sar=427/424:max=1000",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                &mkv_path.to_string_lossy(),
            ])
            .status()
            .expect("spawn ffmpeg test generator");
        assert!(gen_status.success());

        let poster = super::extract_initial_poster_data_url(&mkv_path.to_string_lossy(), 0.0)
            .expect("should extract initial poster data URL");
        assert!(poster.starts_with("data:image/jpeg;base64,"));
        assert!(poster.len() > 200);

        let _ = std::fs::remove_file(&mkv_path);
    }

    #[test]
    fn test_exact_frame_matches_html5_video_mid_frame_pts() {
        let ffmpeg = crate::media::bin_resolver::resolve_binary("ffmpeg");
        if !ffmpeg.exists() {
            return;
        }
        let tmp_dir = std::env::temp_dir();
        let pid = std::process::id();
        let mp4_path = tmp_dir.join(format!("hybridcut_midframe_test_{}.mp4", pid));

        // 10 fps (0.1s per frame): frame 0 [0.0..0.1) = RED, frame 1 [0.1..0.2) = GREEN, frame 2 [0.2..0.3) = BLUE.
        let status = std::process::Command::new(&ffmpeg)
            .args([
                "-y", "-hide_banner", "-loglevel", "error",
                "-f", "lavfi", "-i", "color=c=red:s=64x64:r=10:d=0.1",
                "-f", "lavfi", "-i", "color=c=green:s=64x64:r=10:d=0.1",
                "-f", "lavfi", "-i", "color=c=blue:s=64x64:r=10:d=0.1",
                "-filter_complex", "[0:v][1:v][2:v]concat=n=3:v=1:a=0[v]",
                "-map", "[v]", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                &mp4_path.to_string_lossy(),
            ])
            .status()
            .expect("spawn ffmpeg");
        assert!(status.success());

        // Mid-frame timestamp t = 0.13s falls inside frame 1 [0.1, 0.2) -> must return GREEN, not BLUE.
        let out = super::extract_exact_frame(&mp4_path.to_string_lossy(), 0.13)
            .expect("extract exact frame");
        assert!(out.status.success() && !out.stdout.is_empty());

        // Decode the JPEG with ffmpeg into 1x1 RGB to inspect its color without needing the jpeg crate feature.
        use std::io::Write;
        use std::process::Stdio;
        let mut dec = std::process::Command::new(&ffmpeg)
            .args([
                "-hide_banner", "-loglevel", "error",
                "-f", "mjpeg", "-i", "pipe:0",
                "-vf", "scale=1:1", "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn ffmpeg jpeg decoder");
        dec.stdin.take().unwrap().write_all(&out.stdout).expect("write jpeg");
        let dec_out = dec.wait_with_output().expect("read rgb");
        assert!(dec_out.status.success() && dec_out.stdout.len() >= 3);
        let (r, g, b) = (dec_out.stdout[0], dec_out.stdout[1], dec_out.stdout[2]);
        assert!(
            g > r + 40 && g > b + 40,
            "expected GREEN frame 1 at t=0.13s, got RGB=({},{},{})",
            r, g, b
        );

        let _ = std::fs::remove_file(&mp4_path);
    }

    #[test]
    fn test_live_stream_muxes_h264_and_opus_after_mid_gop_seek() {
        assert!(super::CORS_HEADERS.contains("Access-Control-Allow-Private-Network: true"));

        let ffmpeg = crate::media::bin_resolver::resolve_binary("ffmpeg");
        let ffprobe = crate::media::bin_resolver::resolve_binary("ffprobe");
        if !ffmpeg.exists() || !ffprobe.exists() {
            return;
        }

        let tmp_dir = std::env::temp_dir();
        let pid = std::process::id();
        let src_mkv = tmp_dir.join(format!("hybridcut_stream_src_{}.mkv", pid));
        let out_fmp4 = tmp_dir.join(format!("hybridcut_stream_out_{}.mp4", pid));

        let gen_status = std::process::Command::new(&ffmpeg)
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=320x180:rate=30:duration=2.5",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=44100:duration=2.5",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-g",
                "60",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "128k",
                &src_mkv.to_string_lossy(),
            ])
            .status()
            .expect("spawn ffmpeg test mkv generator");
        assert!(gen_status.success());

        let stream_args = super::build_stream_ffmpeg_args(&src_mkv.to_string_lossy(), 1.25, true, true, 0);
        let stream_out = std::process::Command::new(&ffmpeg)
            .args(&stream_args)
            .output()
            .expect("spawn ffmpeg live stream");
        assert!(
            stream_out.status.success() && !stream_out.stdout.is_empty(),
            "expected non-empty fMP4 stream output"
        );
        std::fs::write(&out_fmp4, &stream_out.stdout).expect("write fMP4 output");

        let probe = std::process::Command::new(&ffprobe)
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_type,codec_name,sample_rate,channels",
                "-of",
                "csv=p=0",
                &out_fmp4.to_string_lossy(),
            ])
            .output()
            .expect("spawn ffprobe on fMP4");
        let streams = String::from_utf8_lossy(&probe.stdout);
        assert!(
            streams.contains("h264") && streams.contains("video"),
            "expected h264 video stream in fMP4, got: {}",
            streams
        );
        assert!(
            streams.contains("opus") && streams.contains("48000"),
            "expected 48kHz opus audio stream in fMP4, got: {}",
            streams
        );

        let mut pacer = super::Mp4FragmentPacer::new();
        let mut max_observed_sec = 0.0f64;
        for chunk in stream_out.stdout.chunks(17) {
            if let Some(sec) = pacer.observe_chunk(chunk) {
                max_observed_sec = max_observed_sec.max(sec);
            }
        }
        assert!(
            !pacer.desynced && max_observed_sec > 0.4 && max_observed_sec < 2.0,
            "expected Mp4FragmentPacer to observe ~0.75-1.25s fragment timestamps, got {}",
            max_observed_sec
        );

        let _ = std::fs::remove_file(&src_mkv);
        let _ = std::fs::remove_file(&out_fmp4);
    }
}

