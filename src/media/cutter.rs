use crate::media::frame_time::{file_start_time, input_seek, seek_to_shown_frame, shown_frame_time};
use crate::state::{EncoderInfo, VideoMetadata};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[allow(dead_code)]
pub struct CutSegmentReq {
    pub start: f64,
    pub end: f64,
    pub output_path: String,
}

pub fn get_ffmpeg_path() -> PathBuf {
    super::bin_resolver::resolve_binary("ffmpeg")
}

pub fn to_base64(bytes: &[u8]) -> String {
    const CHARSET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(CHARSET[((triple >> 18) & 0x3F) as usize] as char);
        out.push(CHARSET[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(CHARSET[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(CHARSET[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn detect_available_encoders() -> Vec<EncoderInfo> {
    let ffmpeg_bin = get_ffmpeg_path();
    let mut cmd = Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let output_str = cmd
        .arg("-hide_banner")
        .arg("-encoders")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();

    let known_encoders = [
        ("h264_nvenc", "h264", "H.264 (NVIDIA NVENC)", "nvenc"),
        ("hevc_nvenc", "hevc", "H.265/HEVC (NVIDIA NVENC)", "nvenc"),
        ("av1_nvenc", "av1", "AV1 (NVIDIA NVENC)", "nvenc"),
        ("h264_qsv", "h264", "H.264 (Intel QuickSync)", "qsv"),
        ("hevc_qsv", "hevc", "H.265/HEVC (Intel QuickSync)", "qsv"),
        ("av1_qsv", "av1", "AV1 (Intel QuickSync)", "qsv"),
        ("h264_amf", "h264", "H.264 (AMD AMF)", "amf"),
        ("hevc_amf", "hevc", "H.265/HEVC (AMD AMF)", "amf"),
        ("av1_amf", "av1", "AV1 (AMD AMF)", "amf"),
        ("libx264", "h264", "H.264 (x264 - CPU High Quality)", "software"),
        ("libx265", "hevc", "H.265/HEVC (x265 - CPU High Quality)", "software"),
        ("libsvtav1", "av1", "AV1 (SVT-AV1 - CPU)", "software"),
        ("libvpx-vp9", "vp9", "VP9 (libvpx - CPU)", "software"),
    ];

    let mut detected = Vec::new();
    for (name, codec, label, hw) in known_encoders {
        if output_str.contains(name) {
            detected.push(EncoderInfo {
                name: name.to_string(),
                codec: codec.to_string(),
                label: label.to_string(),
                hardware: hw.to_string(),
                is_available: true,
            });
        }
    }

    if detected.is_empty() {
        detected.push(EncoderInfo {
            name: "libx264".to_string(),
            codec: "h264".to_string(),
            label: "H.264 (libx264 - CPU)".to_string(),
            hardware: "software".to_string(),
            is_available: true,
        });
        detected.push(EncoderInfo {
            name: "libx265".to_string(),
            codec: "hevc".to_string(),
            label: "H.265 (libx265 - CPU)".to_string(),
            hardware: "software".to_string(),
            is_available: true,
        });
    }

    detected
}

pub fn capture_thumbnail_frame(video_path: &str, timestamp: f64) -> Result<(String, u32, u32, String), String> {
    let ffmpeg_bin = get_ffmpeg_path();
    let temp_dir = std::env::temp_dir();
    let out_file = temp_dir.join(format!(
        "hybridcut_thumb_{}.jpg",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
    ));
    let out_path = out_file.to_string_lossy().to_string();

    let mut cmd = Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let (seek, seek_vf) = seek_to_shown_frame(video_path, timestamp);
    let res = cmd
        .args(["-y", "-hide_banner"])
        .args(&seek)
        .args([
            "-i",
            video_path,
            "-vf",
            &format!("{seek_vf}scale=iw:ih{}", crate::media::video_colors::video_colors(video_path).still_options()),
            "-vframes",
            "1",
            "-q:v",
            "2",
            &out_path,
        ])
        .output()
        .map_err(|e| e.to_string())?;

    if !res.status.success() {
        return Err("Failed to capture thumbnail frame".to_string());
    }

    let bytes = std::fs::read(&out_file).map_err(|e| e.to_string())?;
    let data_url = format!("data:image/jpeg;base64,{}", to_base64(&bytes));
    Ok((out_path, 1920, 1080, data_url))
}

pub fn load_image_preview(image_path: &str) -> Result<(u32, u32, String), String> {
    let bytes = std::fs::read(image_path).map_err(|e| e.to_string())?;
    let ext = std::path::Path::new(image_path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("jpeg")
        .to_lowercase();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "webp" => "image/webp",
        _ => "image/jpeg",
    };
    let data_url = format!("data:{};base64,{}", mime, to_base64(&bytes));
    Ok((1920, 1080, data_url))
}

pub fn get_frame_at_time(video_path: &str, time_sec: f64) -> Option<String> {
    if video_path.is_empty() || !std::path::Path::new(video_path).exists() {
        return None;
    }
    let ffmpeg_bin = get_ffmpeg_path();
    let (seek, seek_vf) = seek_to_shown_frame(video_path, time_sec);
    let color = crate::media::video_colors::video_colors(video_path).still_options();

    let mut cmd = Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.arg("-hide_banner").arg("-loglevel").arg("error");
    cmd.args(&seek).arg("-i").arg(video_path)
        .arg("-frames:v").arg("1")
        .arg("-vf").arg(format!("{seek_vf}scale=trunc(iw*sar/2)*2:ih{},setsar=1", color))
        .arg("-q:v").arg("2")
        .arg("-f").arg("image2")
        .arg("pipe:1");
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::null());

    if let Ok(output) = cmd.output() {
        if output.status.success() && !output.stdout.is_empty() {
            let b64 = to_base64(&output.stdout);
            return Some(format!("data:image/jpeg;base64,{}", b64));
        }
    }

    let mut cmd2 = Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd2.creation_flags(0x08000000);
    }
    cmd2.arg("-hide_banner").arg("-loglevel").arg("error");
    cmd2.args(&seek).arg("-i").arg(video_path)
        .arg("-frames:v").arg("1")
        .arg("-vf").arg(format!("{seek_vf}scale=iw:ih{}", color))
        .arg("-q:v").arg("2")
        .arg("-f").arg("image2")
        .arg("pipe:1");
    cmd2.stdout(std::process::Stdio::piped());
    cmd2.stderr(std::process::Stdio::null());

    if let Ok(output) = cmd2.output() {
        if output.status.success() && !output.stdout.is_empty() {
            let b64 = to_base64(&output.stdout);
            return Some(format!("data:image/jpeg;base64,{}", b64));
        }
    }

    if let Ok((temp_path, _, _, data_url)) = capture_thumbnail_frame(video_path, time_sec) {
        let _ = std::fs::remove_file(temp_path);
        return Some(data_url);
    }

    None
}

pub fn clean_ffmpeg_error(raw_err: &str) -> String {
    let mut cleaned_lines = Vec::new();
    let mut skipping_banner = false;

    for line in raw_err.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if skipping_banner {
                continue;
            }
            if !cleaned_lines.is_empty() {
                cleaned_lines.push(line);
            }
            continue;
        }

        if trimmed.starts_with("ffmpeg version")
            || trimmed.starts_with("ffprobe version")
            || trimmed.starts_with("built with")
            || trimmed.starts_with("configuration:")
            || trimmed.starts_with("libavutil")
            || trimmed.starts_with("libavcodec")
            || trimmed.starts_with("libavformat")
            || trimmed.starts_with("libavdevice")
            || trimmed.starts_with("libavfilter")
            || trimmed.starts_with("libswscale")
            || trimmed.starts_with("libswresample")
            || trimmed.starts_with("libpostproc")
        {
            skipping_banner = true;
            continue;
        }

        if skipping_banner && (trimmed.starts_with("--") || trimmed.starts_with("-")) {
            continue;
        }

        skipping_banner = false;
        cleaned_lines.push(line);
    }

    let result = cleaned_lines.join("\n").trim().to_string();
    if result.is_empty() {
        raw_err.trim().to_string()
    } else {
        result
    }
}

#[allow(dead_code)]
pub fn cut_lossless(input_path: &str, start_sec: f64, end_sec: f64, output_path: &str) -> Result<String, String> {
    let ffmpeg_bin = get_ffmpeg_path();
    let start_str = format!("{:.3}", start_sec);
    let end_str = format!("{:.3}", end_sec);

    let mut cmd = Command::new(&ffmpeg_bin);

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }

    if let Some(parent) = ffmpeg_bin.parent() {
        cmd.current_dir(parent);
    }

    let output = cmd
        .args([
            "-y",
            "-hide_banner",
            "-ss",
            &start_str,
            "-to",
            &end_str,
            "-i",
            input_path,
            "-c",
            "copy",
            "-map",
            "0",
            "-avoid_negative_ts",
            "make_zero",
            output_path,
        ])
        .output()
        .map_err(|e| format!("Failed to run ffmpeg: {}", e))?;

    if !output.status.success() {
        return Err(clean_ffmpeg_error(&String::from_utf8_lossy(&output.stderr)));
    }

    Ok(output_path.to_string())
}

pub fn free_dir_path(parent: &std::path::Path, name: &str) -> PathBuf {
    let first = parent.join(name);
    if !first.exists() {
        return first;
    }
    for n in 2..10000 {
        let p = parent.join(format!("{} ({})", name, n));
        if !p.exists() {
            return p;
        }
    }
    first
}

pub fn free_output_path(dir: &str, name: &str, ext: &str) -> PathBuf {
    let first = std::path::Path::new(dir).join(format!("{}.{}", name, ext));
    if !first.exists() {
        return first;
    }
    for n in 2..10000 {
        let p = std::path::Path::new(dir).join(format!("{} ({}).{}", name, n, ext));
        if !p.exists() {
            return p;
        }
    }
    first
}

fn frame_size(metadata: &VideoMetadata) -> (f64, f64) {
    let width = if metadata.width > 0 { metadata.width as f64 } else { 1920.0 };
    let height = if metadata.height > 0 { metadata.height as f64 } else { 1080.0 };
    if metadata.rotation.rem_euclid(180) == 90 { (height, width) } else { (width, height) }
}

fn blur_pix_fmt(source: &str) -> &'static str {
    let source = source.trim().to_ascii_lowercase();
    let is_deep = ["10le", "10be", "12le", "12be", "14le", "14be", "16le", "16be", "48le", "48be", "64le", "64be"]
        .iter()
        .any(|end| source.ends_with(end));
    let is_rgb = ["rgb", "bgr", "gbr", "argb", "abgr", "0rgb", "0bgr", "x2", "pal8"].iter().any(|name| source.starts_with(name));
    match (is_rgb, source.contains("444"), source.contains("422"), is_deep) {
        (true, _, _, false) => "gbrp",
        (true, _, _, true) => "gbrp10le",
        (_, true, _, false) => "yuv444p",
        (_, true, _, true) => "yuv444p10le",
        (_, _, true, false) => "yuv422p",
        (_, _, true, true) => "yuv422p10le",
        (_, _, _, false) => "yuv420p",
        (_, _, _, true) => "yuv420p10le",
    }
}

fn blur_filter(blur: &crate::state::ClipBlur, metadata: &VideoMetadata, source_pix_fmt: &str) -> String {
    let (width, height) = frame_size(metadata);
    let short = width.min(height);
    let sigma = short * 0.06 * blur.strength / 100.0;
    let pix_fmt = blur_pix_fmt(source_pix_fmt);
    let full = if pix_fmt.ends_with("10le") { 1023 } else { 255 };
    let color_across = if pix_fmt.contains("420") || pix_fmt.contains("422") { 2.0 } else { 1.0 };
    let color_down = if pix_fmt.contains("420") { 2.0 } else { 1.0 };
    let soften = format!(
        "gblur=sigma={sigma:.2}:steps=4:planes=1,gblur=sigma={:.2}:sigmaV={:.2}:steps=4:planes=6",
        sigma / color_across,
        sigma / color_down
    );
    let mut parts = vec![format!("format={pix_fmt}")];
    for (n, area) in blur.areas.iter().enumerate() {
        let (left, top) = (width * area.x, height * area.y);
        let (right, bottom) = (left + width * area.width, top + height * area.height);
        let fade = (0.35 * (right - left).min(bottom - top)).clamp(0.01 * short, 0.12 * short);
        let low = |v: f64| (v.max(0.0) / 2.0).floor() * 2.0;
        let high = |v: f64, most: f64| ((v / 2.0).ceil() * 2.0).min((most / 2.0).floor() * 2.0);
        let (x, y) = (low(left - fade).min(low(width - 2.0)), low(top - fade).min(low(height - 2.0)));
        let w = (high(right + fade, width) - x).max(2.0);
        let h = (high(bottom + fade, height) - y).max(2.0);
        let soft_edge = |across: f64, down: f64| {
            let outside = |axis: &str, step: f64, from: f64, to: f64| {
                let at = format!("({axis}*{step}+{})", step / 2.0);
                format!("max(0,max({from:.2}-{at},{at}-{to:.2}))")
            };
            format!(
                "'st(0,min(1,hypot({},{})/{fade:.3}));{full}*(1-ld(0)*ld(0)*(3-2*ld(0)))'",
                outside("X", across, left - x, right - x),
                outside("Y", down, top - y, bottom - y)
            )
        };
        let mask = if pix_fmt.starts_with("gbrp") {
            let edge = soft_edge(1.0, 1.0);
            format!("r={edge}:g={edge}:b={edge}")
        } else {
            let color = soft_edge(color_across, color_down);
            format!("lum={}:cb={color}:cr={color}", soft_edge(1.0, 1.0))
        };
        parts.push(format!(
            "split[whole{n}][area{n}];[area{n}]crop={w}:{h}:{x}:{y},split=3[sharp{n}][soft{n}][first{n}];\
             [soft{n}]{soften}[blurred{n}];[first{n}]trim=end_frame=1,geq={mask}[mask{n}];\
             [sharp{n}][blurred{n}][mask{n}]maskedmerge[done{n}];[whole{n}][done{n}]overlay={x}:{y}:format=auto"
        ));
    }
    parts.join(",")
}

fn zoom_filter(zoom: crate::state::ClipZoom, metadata: &VideoMetadata) -> String {
    let (width, height) = frame_size(metadata);
    let area = zoom.shown();
    let even = |v: f64| (v / 2.0).round().max(1.0) * 2.0;
    let area_w = even(width * area.width).min(width);
    let area_h = even(height * area.height).min(height);
    let x = even(width * area.x + 2.0) - 2.0;
    let y = even(height * area.y + 2.0) - 2.0;
    format!(
        "crop={area_w}:{area_h}:{}:{},scale={width}:{height}:flags=lanczos,setsar=sar*{}/{}:max=1000",
        x.min(width - area_w).max(0.0),
        y.min(height - area_h).max(0.0),
        width * area_h,
        height * area_w
    )
}

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputFrame {
    pub source_width: i64,
    pub source_height: i64,
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

fn has_crop(settings: &crate::state::ExportSettings) -> bool {
    !matches!(settings.aspect_ratio_crop.as_str(), "" | "none" | "original")
}

pub fn output_frame(settings: &crate::state::ExportSettings, metadata: &VideoMetadata) -> OutputFrame {
    let (src_w, src_h) = frame_size(metadata);
    let sideways = settings.rotate_deg.rem_euclid(180) == 90;
    let (src_w, src_h) = if sideways { (src_h, src_w) } else { (src_w, src_h) };
    let (source_width, source_height) = (src_w as i64, src_h as i64);
    let even = |v: f64| (v / 2.0).floor() as i64 * 2;
    let (width, height, x, y) = match &settings.custom_crop {
        _ if !has_crop(settings) => (source_width, source_height, 0, 0),
        Some(c) if settings.aspect_ratio_crop == "custom" => {
            (even(src_w * c.width), even(src_h * c.height), even(src_w * c.x), even(src_h * c.y))
        }
        _ => {
            let pan = settings.crop_position.clamp(0.0, 100.0);
            let target_ratio = match settings.aspect_ratio_crop.as_str() {
                "1:1" => 1.0,
                "4:5" => 4.0 / 5.0,
                _ => 9.0 / 16.0,
            };
            if src_w / src_h > target_ratio {
                let width = even(src_h * target_ratio);
                (width, source_height, even((source_width - width).max(0) as f64 * (pan / 100.0)), 0)
            } else {
                let height = even(src_w / target_ratio);
                (source_width, height, 0, even((source_height - height).max(0) as f64 / 2.0))
            }
        }
    };
    let (width, height) = (width.clamp(2.min(source_width), source_width), height.clamp(2.min(source_height), source_height));
    OutputFrame {
        source_width,
        source_height,
        x: x.clamp(0, source_width - width),
        y: y.clamp(0, source_height - height),
        width,
        height,
    }
}

pub fn frame_filters(settings: &crate::state::ExportSettings, metadata: &VideoMetadata) -> Vec<String> {
    let mut filters: Vec<String> = Vec::new();
    if settings.rotate_deg != 0 {
        match settings.rotate_deg {
            90 => filters.push("transpose=1".to_string()),
            180 => filters.push("transpose=2,transpose=2".to_string()),
            270 => filters.push("transpose=2".to_string()),
            _ => {}
        }
    }
    if settings.flip == "horizontal" || settings.flip == "hflip" {
        filters.push("hflip".to_string());
    } else if settings.flip == "vertical" || settings.flip == "vflip" {
        filters.push("vflip".to_string());
    }
    if has_crop(settings) {
        let frame = output_frame(settings, metadata);
        filters.push(format!("crop={}:{}:{}:{}", frame.width, frame.height, frame.x, frame.y));
    }
    filters
}

fn filter_path(path: &str) -> String {
    path.replace('\\', "/").chars().fold(String::new(), |mut text, c| {
        match c {
            ':' => text.push_str("\\\\:"),
            '\'' => text.push_str("\\\\\\'"),
            ',' | ';' | '[' | ']' => text.extend(['\\', c]),
            _ => text.push(c),
        }
        text
    })
}

#[derive(Clone, Copy)]
struct FilterClock {
    origin: f64,
    start: f64,
    end: f64,
    speed: f64,
}

fn overlay_filter(
    layers: &[crate::state::OverlayLayer],
    colors: &crate::media::video_colors::VideoColors,
    pix_fmt: &str,
    clock: FilterClock,
) -> String {
    use crate::media::video_colors::Hdr;
    let main = blur_pix_fmt(pix_fmt).replace("gbrp", "yuv444p");
    let layer_fmt = main.replace("yuv", "yuva");
    let kind = main.trim_end_matches("le").replace("p10", "#").replace('p', "").replace('#', "p10");
    let light = match colors.hdr {
        Some(Hdr::Pq) => Some(
            "st(0,pow(203/10000*pow(val/maxval,2.2),0.1593017578125));\
             maxval*pow((0.8359375+18.8515625*ld(0))/(1+18.6875*ld(0)),78.84375)",
        ),
        Some(Hdr::Hlg) => Some(
            "st(0,0.265*pow(val/maxval,2.2));\
             maxval*if(lte(ld(0),1/12),sqrt(3*ld(0)),0.17883277*log(12*ld(0)-0.28466892)+0.55991073)",
        ),
        None => None,
    };
    let light = light.map_or(String::new(), |light| {
        format!(
            "format=gbrap12le,colorchannelmixer=0.6274:0.3293:0.0433:0:0.0691:0.9195:0.0114:0:0.0164:0.0880:0.8956,\
             lutrgb=r='{light}':g='{light}':b='{light}',"
        )
    });
    let matrix = if colors.matrix == "auto" { "bt709" } else { colors.matrix };
    let range = if colors.full_range { "pc" } else { "tv" };
    let same_colors = colors.matrix_tag_filter().map_or(String::new(), |tag| format!(",{tag}"));
    let to_main = format!("scale=out_color_matrix={matrix}:out_range={range}:flags=bicubic+accurate_rnd+full_chroma_int");
    let mut graph = format!("format={main}{same_colors}[under]");
    for (i, layer) in layers.iter().enumerate() {
        let source = filter_path(&layer.path);
        let (source, place) = match &layer.video {
            None => (format!("movie=filename={source}"), "0:0".to_string()),
            Some(video) => {
                let turned = match video.turned {
                    90 => ",transpose=cclock",
                    180 => ",hflip,vflip",
                    270 => ",transpose=clock",
                    _ => "",
                };
                let opacity = if video.opacity < 99.5 {
                    format!(",format=yuva444p,lut=a='val*{:.3}'", (video.opacity / 100.0).clamp(0.0, 1.0))
                } else {
                    String::new()
                };
                let shown = crate::media::video_colors::video_colors(&layer.path);
                let source = format!(
                    "movie=filename={source}:seek_point={:.3},setpts=(PTS{:+.6}/TB)/{}{turned},scale={}:{}{}{opacity}",
                    (clock.start - video.start_at - 1.0).max(0.0),
                    video.start_at - clock.origin - file_start_time(&layer.path),
                    clock.speed,
                    video.width,
                    video.height,
                    shown.sdr_options("bt709"),
                );
                (source, format!("{}:{}:eof_action=pass", video.left, video.top))
            }
        };
        let read = if layer.video.is_some() {
            "scale=in_color_matrix=bt709:".to_string() + to_main.trim_start_matches("scale=")
        } else {
            to_main.clone()
        };
        let to_layer = if light.is_empty() { read } else { format!("{light}{to_main}") };
        graph.push_str(&format!(
            ";{source},{to_layer},format={layer_fmt}{same_colors}[over{i}];[{under}][over{i}]overlay={place}:format={kind}",
            under = if i == 0 { "under".to_string() } else { format!("under{i}") },
        ));
        if i + 1 < layers.len() {
            graph.push_str(&format!("[under{}]", i + 1));
        }
    }
    graph
}

fn overlay_sound(layers: &[crate::state::OverlayLayer], clock: FilterClock, rate: u32, layout: &str) -> Option<String> {
    let sounds: Vec<_> = layers.iter().filter_map(|l| l.video.as_ref().filter(|v| v.sound).map(|v| (&l.path, v.start_at))).collect();
    if sounds.is_empty() {
        return None;
    }
    let same = format!("aformat=sample_fmts=fltp:sample_rates={rate}:channel_layouts={layout}");
    let main_step = if clock.speed == 1.0 { "aresample=async=1:first_pts=0," } else { "" };
    let mut graph = format!("{main_step}{same}[main]");
    for (i, (path, start_at)) in sounds.iter().enumerate() {
        let from = (clock.origin - start_at).max(0.0);
        let wait = (start_at - clock.origin).max(0.0);
        let tempo = if clock.speed == 1.0 { String::new() } else { format!(",atrim=end={:.6},{}", clock.end - clock.origin, tempo_filter(clock.speed)) };
        graph.push_str(&format!(
            ";amovie=filename={}:seek_point={:.3},asetpts=PTS{:+.6}/TB,atrim=start=0,aresample={rate}:async=1:first_pts=0,{same}",
            filter_path(path),
            (from - 1.0).max(0.0),
            -from - file_start_time(path),
        ));
        if wait > 0.0 {
            graph.push_str(&format!(
                "[late{i}];anullsrc=r={rate}:cl={layout}:d={wait:.6},{same}[wait{i}];[wait{i}][late{i}]concat=n=2:v=0:a=1"
            ));
        }
        graph.push_str(&format!("{tempo}[sound{i}]"));
    }
    let names: String = (0..sounds.len()).map(|i| format!("[sound{i}]")).collect();
    graph.push_str(&format!(
        ";[main]{names}amix=inputs={}:duration=first:normalize=0,alimiter=limit=0.97:level=0:latency=1,{same}",
        sounds.len() + 1
    ));
    Some(graph)
}

pub fn find_black_borders(settings: &mut crate::state::ExportSettings, source_file: &str, metadata: &VideoMetadata) -> bool {
    if settings.aspect_ratio_crop != "black-borders" {
        return false;
    }
    settings.custom_crop =
        detect_black_border_crop(source_file, metadata.width, metadata.height, metadata.duration)
            .map(|crop| crop.oriented(settings.rotate_deg, &settings.flip));
    let found = settings.custom_crop.is_some();
    settings.aspect_ratio_crop = if found { "custom" } else { "original" }.to_string();
    found
}

const LOUDNESS_STEP: &str = "loudness";

fn audio_filter_args(steps: &[String], loudness: &[Option<String>]) -> Vec<String> {
    if !steps.iter().any(|s| s == LOUDNESS_STEP) {
        return if steps.is_empty() { Vec::new() } else { vec!["-af".to_string(), steps.join(",")] };
    }
    let mut args = Vec::new();
    for (track, filter) in loudness.iter().enumerate() {
        let chain: Vec<&str> = steps
            .iter()
            .filter_map(|s| if s == LOUDNESS_STEP { filter.as_deref() } else { Some(s.as_str()) })
            .collect();
        if !chain.is_empty() {
            args.extend([format!("-filter:a:{track}"), chain.join(",")]);
        }
    }
    args
}

fn measured_loudness<F>(
    settings: &crate::state::ExportSettings,
    source_file: &str,
    metadata: &VideoMetadata,
    progress_cb: &F,
) -> Result<Vec<Option<String>>, String>
where
    F: Fn(f64) + Send + Sync,
{
    let all: Vec<usize> = metadata.streams.iter().filter(|s| s.codec_type == "audio").map(|s| s.index).collect();
    let tracks = crate::tools::loudness::Track::all(metadata);
    let wanted = export_audio_indices(settings, metadata);
    let part = 100.0 / wanted.len().max(1) as f64;
    let mut filters = Vec::new();
    for (n, index) in wanted.iter().enumerate() {
        let Some(place) = all.iter().position(|i| i == index) else { continue };
        let bar = |percent: f64| progress_cb(n as f64 * part + percent * part / 100.0);
        filters.push(crate::tools::loudness::find_filter(
            source_file,
            metadata.duration,
            place,
            &tracks[place],
            settings.target_lufs,
            |args, from, length| {
                run_ffmpeg_command_inner(
                    &get_ffmpeg_path(),
                    "Measure Loudness",
                    args,
                    None,
                    0.0,
                    metadata.duration,
                    metadata.duration,
                    &|percent| bar(from * 100.0 + percent * length),
                )
            },
        )?);
    }
    Ok(filters)
}

pub fn copy_input_fixes(source_file: &str) -> Vec<String> {
    let is_avi = std::path::Path::new(source_file)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            ["avi", "divx", "vob", "mpg", "mpeg"]
                .iter()
                .any(|x| e.eq_ignore_ascii_case(x))
        })
        .unwrap_or(false);
    if is_avi {
        vec!["-fflags".to_string(), "+genpts".to_string()]
    } else {
        Vec::new()
    }
}

fn copy_video_bsf(metadata: &VideoMetadata, out_ext: &str) -> Vec<String> {
    if metadata.video_codec.eq_ignore_ascii_case("mpeg4") && !out_ext.eq_ignore_ascii_case("avi") {
        vec!["-bsf:v".to_string(), "mpeg4_unpack_bframes".to_string()]
    } else {
        Vec::new()
    }
}

fn lossless_video_bsf(metadata: &VideoMetadata, out_ext: &str, source_file: &str) -> Vec<String> {
    let bsf = copy_video_bsf(metadata, out_ext);
    if !bsf.is_empty() || !copy_input_fixes(source_file).is_empty() {
        return bsf;
    }
    let codec = metadata.video_codec.to_ascii_lowercase();
    if matches!(codec.as_str(), "mpeg2video" | "mpeg1video" | "h264" | "hevc") {
        vec!["-bsf:v".to_string(), "noise=drop='lt(pts,startpts)'".to_string()]
    } else {
        Vec::new()
    }
}

fn fast_copy_range(source_file: &str, start: f64, end: f64, metadata: &VideoMetadata) -> (f64, f64, f64) {
    let fallback = (start, (end - start).max(0.001), start);
    let ffprobe_bin = crate::media::probe::get_ffprobe_path();
    let run_probe = |args: &[String]| -> Option<String> {
        let mut cmd = Command::new(&ffprobe_bin);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let out = cmd.args(args).output().ok()?;
        if !out.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&out.stdout).to_string())
    };
    let read_packets = |from: f64, to: f64| -> Option<(i32, Vec<(f64, f64, bool)>)> {
        let interval = format!("{:.6}%{:.6}", from.max(0.0), to);
        let mut args = copy_input_fixes(source_file);
        args.extend(
            [
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-read_intervals",
            &interval,
            "-show_entries",
            "stream=has_b_frames:packet=pts_time,dts_time,flags",
            "-of",
            "compact",
            source_file,
            ]
            .map(String::from),
        );
        let listing = run_probe(&args)?;
        let mut has_b_frames = 0;
        let mut packets = Vec::new();
        for line in listing.lines() {
            let line = line.trim();
            let fields = line.split('|').skip(1).filter_map(|f| f.split_once('='));
            if line.starts_with("stream|") {
                for (k, v) in fields {
                    if k == "has_b_frames" {
                        has_b_frames = v.parse().unwrap_or(0);
                    }
                }
            } else if line.starts_with("packet|") {
                let (mut pts, mut dts, mut key) = (None, None, false);
                for (k, v) in fields {
                    match k {
                        "pts_time" => pts = v.parse::<f64>().ok(),
                        "dts_time" => dts = v.parse::<f64>().ok(),
                        "flags" => key = v.contains('K'),
                        _ => {}
                    }
                }
                if let Some(p) = pts {
                    packets.push((p, dts.unwrap_or(p), key));
                }
            }
        }
        Some((has_b_frames, packets))
    };

    let file_start = file_start_time(source_file);
    let fps = if metadata.fps > 0.0 { metadata.fps } else { 30.0 };
    let start_abs = start + file_start;
    let end_abs = end + file_start;

    let mut seek = if start > 0.05 { start } else { 0.0 };
    let mut real_start = start;
    if start > 0.05 {
        if let Some((has_b_frames, packets)) = read_packets(start_abs - 30.0, start_abs + 2.0) {
            let mut keyframes: Vec<f64> = packets.iter().filter(|p| p.2).map(|p| p.0).collect();
            keyframes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            keyframes.dedup();
            if let Some(i) = keyframes.iter().rposition(|&k| k <= start_abs + 0.002) {
                let kf = keyframes[i];
                let ext = std::path::Path::new(source_file)
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let timestamp_seek = matches!(
                    ext.as_str(),
                    "ts" | "m2ts" | "mts" | "m2t" | "tp" | "trp" | "vob" | "mpg" | "mpeg"
                );
                let seek_abs = if i == 0 && start_abs < 30.0 {
                    file_start
                } else if timestamp_seek {
                    let delay = packets.iter().find(|p| p.0 == kf).map(|p| (p.0 - p.1).clamp(0.0, 0.5)).unwrap_or(0.0);
                    let margin = delay + if i > 0 { ((kf - keyframes[i - 1]) / 2.0).min(0.1) } else { 0.1 };
                    let back_off = if has_b_frames > 0 { 3.0 / 23.0 } else { 0.0 };
                    kf - margin + back_off
                } else {
                    let gap = if i + 1 < keyframes.len() { keyframes[i + 1] - kf } else { 1.0 };
                    kf + (gap / 2.0).min(1.0)
                };
                let s = (seek_abs - file_start).max(0.0);
                if s.is_finite() && s < end - 0.05 {
                    seek = s;
                    real_start = (kf - file_start).max(0.0);
                }
            }
        }
    }

    let mut stop_abs = end_abs;
    if let Some((_, packets)) = read_packets(end_abs - 3.0, end_abs + 3.0) {
        if let Some(mut j) = packets.iter().rposition(|p| p.0 < end_abs - 0.002) {
            loop {
                let max_pts = packets[..=j].iter().map(|p| p.0).fold(f64::MIN, f64::max);
                let need = packets.iter().rposition(|p| p.0 <= max_pts).unwrap_or(j);
                if need <= j {
                    break;
                }
                j = need;
            }
            stop_abs = packets[j].1 + 0.5 / fps;
        }
    }
    let duration = stop_abs - file_start - seek;
    if !duration.is_finite() || duration <= 0.0 {
        return fallback;
    }
    (seek, duration, real_start)
}

fn write_clip_chapters(chapters: &[crate::state::ChapterMetadata], clip_start: f64, clip_len: f64) -> Option<PathBuf> {
    let esc = |t: &str| {
        let mut o = String::new();
        for c in t.chars() {
            if matches!(c, '=' | ';' | '#' | '\\' | '\n') {
                o.push('\\');
            }
            o.push(c);
        }
        o
    };
    let mut text = String::from(";FFMETADATA1\n");
    let mut count = 0;
    for ch in chapters {
        let a = (ch.start - clip_start).max(0.0);
        let b = (ch.end - clip_start).min(clip_len);
        if b - a < 0.05 {
            continue;
        }
        text.push_str(&format!(
            "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n",
            (a * 1000.0).round() as i64,
            (b * 1000.0).round() as i64,
            esc(&ch.title)
        ));
        count += 1;
    }
    if count == 0 {
        return None;
    }
    let path = std::env::temp_dir().join(format!(
        "hybridcut_chapters_{}_{}.txt",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
    ));
    std::fs::write(&path, text).ok()?;
    crate::media::command_log::note_helper_file(&path, &std::fs::read_to_string(&path).unwrap_or_default());
    Some(path)
}

pub(crate) fn reencode_gop_frames(fps: f64) -> u32 {
    let valid_fps = if fps.is_finite() && fps > 0.0 { fps } else { 30.0 };
    valid_fps.round().clamp(24.0, 60.0) as u32
}

pub fn parse_audio_bitrate_kbps(bitrate: &str) -> f64 {
    let s = bitrate.trim().to_ascii_lowercase();
    if s.is_empty() {
        return 192.0;
    }
    if let Some(m) = s.strip_suffix('m') {
        if let Ok(v) = m.trim().parse::<f64>() {
            if v.is_finite() && v > 0.0 {
                return v * 1000.0;
            }
        }
    }
    let num = s.trim_end_matches("kbps").trim_end_matches('k').trim();
    match num.parse::<f64>() {
        Ok(v) if v.is_finite() && v > 0.0 => v,
        _ => 192.0,
    }
}

pub fn compute_target_video_bitrate_kbps(target_mb: f64, duration_secs: f64, audio_kbps: f64) -> u32 {
    let mb = if target_mb.is_finite() && target_mb > 0.0 { target_mb } else { 25.0 };
    let dur = if duration_secs.is_finite() && duration_secs > 0.5 { duration_secs } else { 0.5 };
    let aud = if audio_kbps.is_finite() && audio_kbps >= 0.0 { audio_kbps } else { 0.0 };
    let total_kbps = (mb * 8_000.0 * 0.94) / dur;
    (total_kbps - aud).clamp(100.0, 200_000.0).round() as u32
}

pub fn get_display_rotation_ccw(cw_degrees: i32, existing_rotation: i32) -> String {
    let ccw = ((existing_rotation - cw_degrees) % 360 + 360) % 360;
    ccw.to_string()
}

pub fn safe_reencode_pix_fmt(encoder: &str, src_pix_fmt: Option<&str>) -> Option<&'static str> {
    let enc = encoder.to_ascii_lowercase();
    let src = src_pix_fmt.unwrap_or("").trim().to_ascii_lowercase();
    let is_high_bit = src.contains("10") || src.contains("12") || src.contains("16") || src.contains("p010") || src.contains("p016");

    if matches!(enc.as_str(), "h264_nvenc" | "h264_qsv" | "h264_amf" | "libx264") {
        return Some("yuv420p");
    }
    if matches!(
        enc.as_str(),
        "hevc_nvenc" | "av1_nvenc" | "hevc_qsv" | "av1_qsv" | "hevc_amf" | "av1_amf" | "libsvtav1"
    ) {
        return Some(if is_high_bit { "yuv420p10le" } else { "yuv420p" });
    }
    if matches!(enc.as_str(), "libx265" | "libvpx-vp9") {
        let is_non_yuv = !src.is_empty()
            && !src.starts_with("yuv")
            && !src.starts_with("nv12")
            && !src.starts_with("nv21")
            && !src.starts_with("p010")
            && !src.starts_with("p016");
        if is_non_yuv {
            return Some(if is_high_bit { "yuv420p10le" } else { "yuv420p" });
        }
        if src == "yuvj420p" {
            return Some("yuv420p");
        }
    }
    None
}

pub fn resolve_safe_reencode_encoder(encoder: &str, width: u32, height: u32) -> String {
    if width == 0 || height == 0 {
        return encoder.to_string();
    }
    let enc = encoder.to_ascii_lowercase();
    let max_side = width.max(height);
    let min_side = width.min(height);
    if matches!(enc.as_str(), "h264_nvenc" | "h264_qsv" | "h264_amf") {
        if max_side > 4096 || min_side < 160 {
            return "libx264".to_string();
        }
    } else if matches!(enc.as_str(), "hevc_nvenc" | "hevc_qsv" | "hevc_amf") {
        if max_side > 8192 || min_side < 160 {
            return "libx265".to_string();
        }
    } else if matches!(enc.as_str(), "av1_nvenc" | "av1_qsv" | "av1_amf") {
        if max_side > 8192 || min_side < 160 {
            return "libsvtav1".to_string();
        }
    }
    encoder.to_string()
}

pub fn audio_incompatible_with_container(
    metadata: &VideoMetadata,
    out_ext: &str,
    selected_indices: &[usize],
) -> bool {
    let ext = out_ext.trim().to_ascii_lowercase();
    let audio_codecs: Vec<String> = if !selected_indices.is_empty() && !metadata.streams.is_empty() {
        metadata
            .streams
            .iter()
            .filter(|s| s.codec_type == "audio" && selected_indices.contains(&s.index))
            .map(|s| s.codec_name.to_ascii_lowercase())
            .collect()
    } else if metadata.has_audio && !metadata.audio_codec.is_empty() {
        vec![metadata.audio_codec.to_ascii_lowercase()]
    } else {
        Vec::new()
    };
    if audio_codecs.is_empty() {
        return false;
    }

    for codec in &audio_codecs {
        let ok = match ext.as_str() {
            "mp4" | "m4v" => matches!(
                codec.as_str(),
                "aac" | "mp3" | "mp2" | "ac3" | "eac3" | "alac" | "opus" | "flac"
            ),
            "mov" => {
                codec.starts_with("pcm_")
                    || matches!(
                        codec.as_str(),
                        "aac" | "mp3" | "mp2" | "ac3" | "eac3" | "alac" | "opus" | "flac"
                    )
            }
            "webm" => matches!(codec.as_str(), "opus" | "vorbis"),
            "ts" | "m2ts" | "mts" => matches!(
                codec.as_str(),
                "aac" | "mp3" | "mp2" | "ac3" | "eac3" | "dts" | "dca" | "opus"
            ),
            _ => true,
        };
        if !ok {
            return true;
        }
    }
    false
}

pub fn audio_edge_fade_filter(fade_ms: u32, start: f64, clip_duration_secs: f64) -> Option<String> {
    if fade_ms == 0 || !clip_duration_secs.is_finite() || clip_duration_secs <= 0.02 {
        return None;
    }
    let max_fade = (clip_duration_secs * 0.45).max(0.005);
    let fade_sec = ((fade_ms as f64) / 1000.0).min(max_fade);
    let fade_out_start = (clip_duration_secs - fade_sec).max(0.0);
    Some(format!(
        "afade=t=in:st={start}:d={fade_sec:.3},afade=t=out:st={:.3}:d={fade_sec:.3}",
        start + fade_out_start
    ))
}

pub fn get_audio_repair_pan_filter(mode: Option<&str>) -> Option<&'static str> {
    match mode {
        Some("left_to_both") => Some("aformat=channel_layouts=stereo,pan=stereo|c0=c0|c1=c0"),
        Some("right_to_both") => Some("aformat=channel_layouts=stereo,pan=stereo|c0=c1|c1=c1"),
        Some("blend_both") | Some("downmix_mono") | Some("auto") => {
            Some("aformat=channel_layouts=stereo,pan=stereo|c0=0.5*c0+0.5*c1|c1=0.5*c0+0.5*c1")
        }
        _ => None,
    }
}

static ACTIVE_CUT_PID: std::sync::Mutex<Option<u32>> = std::sync::Mutex::new(None);
static CUT_CANCELLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static CUT_PAUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(windows)]
fn suspend_process_by_pid(pid: u32) {
    type Handle = *mut std::ffi::c_void;
    type NtStatus = i32;

    extern "system" {
        fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> Handle;
        fn CloseHandle(hObject: Handle) -> i32;
        fn GetModuleHandleA(lpModuleName: *const i8) -> Handle;
        fn GetProcAddress(hModule: Handle, lpProcName: *const i8) -> *mut std::ffi::c_void;
    }

    const PROCESS_SUSPEND_RESUME: u32 = 0x0800;

    unsafe {
        let handle = OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid);
        if !handle.is_null() {
            let ntdll = GetModuleHandleA(b"ntdll.dll\0".as_ptr() as *const i8);
            if !ntdll.is_null() {
                let func = GetProcAddress(ntdll, b"NtSuspendProcess\0".as_ptr() as *const i8);
                if !func.is_null() {
                    let nt_suspend: extern "system" fn(Handle) -> NtStatus = std::mem::transmute(func);
                    let _ = nt_suspend(handle);
                }
            }
            CloseHandle(handle);
        }
    }
}

#[cfg(windows)]
fn resume_process_by_pid(pid: u32) {
    type Handle = *mut std::ffi::c_void;
    type NtStatus = i32;

    extern "system" {
        fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> Handle;
        fn CloseHandle(hObject: Handle) -> i32;
        fn GetModuleHandleA(lpModuleName: *const i8) -> Handle;
        fn GetProcAddress(hModule: Handle, lpProcName: *const i8) -> *mut std::ffi::c_void;
    }

    const PROCESS_SUSPEND_RESUME: u32 = 0x0800;

    unsafe {
        let handle = OpenProcess(PROCESS_SUSPEND_RESUME, 0, pid);
        if !handle.is_null() {
            let ntdll = GetModuleHandleA(b"ntdll.dll\0".as_ptr() as *const i8);
            if !ntdll.is_null() {
                let func = GetProcAddress(ntdll, b"NtResumeProcess\0".as_ptr() as *const i8);
                if !func.is_null() {
                    let nt_resume: extern "system" fn(Handle) -> NtStatus = std::mem::transmute(func);
                    let _ = nt_resume(handle);
                }
            }
            CloseHandle(handle);
        }
    }
}

#[cfg(not(windows))]
fn suspend_process_by_pid(pid: u32) {
    let _ = std::process::Command::new("kill")
        .args(["-STOP", &pid.to_string()])
        .spawn();
}

#[cfg(not(windows))]
fn resume_process_by_pid(pid: u32) {
    let _ = std::process::Command::new("kill")
        .args(["-CONT", &pid.to_string()])
        .spawn();
}

#[allow(dead_code)]
pub fn is_cut_paused() -> bool {
    CUT_PAUSED.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn pause_active_cut() {
    if !CUT_PAUSED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        if let Ok(guard) = ACTIVE_CUT_PID.lock() {
            if let Some(pid) = *guard {
                suspend_process_by_pid(pid);
            }
        }
    }
}

pub fn resume_active_cut() {
    if CUT_PAUSED.swap(false, std::sync::atomic::Ordering::SeqCst) {
        if let Ok(guard) = ACTIVE_CUT_PID.lock() {
            if let Some(pid) = *guard {
                resume_process_by_pid(pid);
            }
        }
    }
}

pub fn cancel_active_cut() {
    CUT_CANCELLED.store(true, std::sync::atomic::Ordering::SeqCst);
    resume_active_cut();
    if let Ok(guard) = ACTIVE_CUT_PID.lock() {
        if let Some(pid) = *guard {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                let mut cmd = std::process::Command::new("taskkill");
                cmd.args(["/pid", &pid.to_string(), "/f", "/t"]);
                cmd.creation_flags(0x08000000);
                let _ = cmd.spawn();
            }
            #[cfg(not(windows))]
            {
                let _ = std::process::Command::new("kill")
                    .args(["-9", &pid.to_string()])
                    .spawn();
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProbedPacket {
    pub pts: i64,
    pub dts: i64,
    pub pts_time: f64,
    pub dts_time: f64,
    pub duration: i64,
    pub is_keyframe: bool,
}

#[derive(Debug, Clone)]
pub struct ProbedStreamInfo {
    pub time_base_num: i64,
    pub time_base_den: i64,
    pub pix_fmt: String,
    pub profile: String,
    pub has_b_frames: i32,
    pub start_time: f64,
    pub field_order: String,
}

impl Default for ProbedStreamInfo {
    fn default() -> Self {
        Self {
            time_base_num: 1,
            time_base_den: 15360,
            pix_fmt: "yuv420p".to_string(),
            profile: String::new(),
            has_b_frames: 2,
            start_time: 0.0,
            field_order: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SmartHeadSegment {
    pub seek_arg: f64,
    pub start_time: f64,
    pub end_pts: Option<i64>,
    pub end_time: f64,
    pub duration: f64,
}

#[derive(Debug, Clone)]
pub struct SmartMidSegment {
    pub seek_arg: f64,
    pub to_time: Option<f64>,
    pub bsf_arg: String,
    pub duration: f64,
}

#[derive(Debug, Clone)]
pub struct SmartTailSegment {
    pub seek_arg: f64,
    pub start_pts: i64,
    pub end_time: f64,
    pub duration: f64,
}

#[derive(Debug, Clone)]
pub struct SmartExportPlan {
    pub stream_info: ProbedStreamInfo,
    pub timescale: i64,
    pub reorder_frames: i32,
    pub head: Option<SmartHeadSegment>,
    pub mid: Option<SmartMidSegment>,
    pub tail: Option<SmartTailSegment>,
    pub video_lead_in: f64,
}

fn probe_packets_window(
    source_file: &str,
    win_start: f64,
    win_end: f64,
) -> (ProbedStreamInfo, Vec<ProbedPacket>) {
    let ffprobe_bin = crate::media::probe::get_ffprobe_path();
    let mut cmd = Command::new(&ffprobe_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let interval = format!("{:.6}%{:.6}", win_start.max(0.0), win_end.max(win_start + 0.1));
    let output = cmd
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-read_intervals",
            &interval,
            "-show_entries",
            "stream=time_base,pix_fmt,profile,has_b_frames,start_time,field_order:packet=pts,dts,pts_time,dts_time,duration,flags",
            "-of",
            "compact",
            source_file,
        ])
        .output();

    let mut info = ProbedStreamInfo::default();
    let mut raw_packets: Vec<(Option<i64>, Option<i64>, Option<f64>, Option<f64>, i64, bool)> = Vec::new();

    if let Ok(out) = output {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout);
            for line in s.lines() {
                let line = line.trim();
                if line.starts_with("stream|") {
                    for field in line.split('|').skip(1) {
                        if let Some((k, v)) = field.split_once('=') {
                            match k {
                                "time_base" => {
                                    if let Some((n, d)) = v.split_once('/') {
                                        info.time_base_num = n.parse().unwrap_or(1);
                                        info.time_base_den = d.parse().unwrap_or(15360).max(1);
                                    }
                                }
                                "pix_fmt" if v != "N/A" && !v.is_empty() => {
                                    info.pix_fmt = v.to_string();
                                }
                                "profile" if v != "N/A" && !v.is_empty() => {
                                    info.profile = v.to_string();
                                }
                                "has_b_frames" => {
                                    info.has_b_frames = v.parse().unwrap_or(2);
                                }
                                "start_time" => {
                                    if let Ok(st) = v.parse::<f64>() {
                                        info.start_time = st;
                                    }
                                }
                                "field_order" if v != "N/A" && !v.is_empty() => {
                                    info.field_order = v.to_string();
                                }
                                _ => {}
                            }
                        }
                    }
                } else if line.starts_with("packet|") {
                    let mut pts: Option<i64> = None;
                    let mut dts: Option<i64> = None;
                    let mut pts_time: Option<f64> = None;
                    let mut dts_time: Option<f64> = None;
                    let mut duration: i64 = 0;
                    let mut is_kf = false;

                    for field in line.split('|').skip(1) {
                        if let Some((k, v)) = field.split_once('=') {
                            match k {
                                "pts" => pts = v.parse().ok(),
                                "dts" => dts = v.parse().ok(),
                                "pts_time" => pts_time = v.parse().ok(),
                                "dts_time" => dts_time = v.parse().ok(),
                                "duration" => duration = v.parse().unwrap_or(0),
                                "flags" => is_kf = v.contains('K'),
                                _ => {}
                            }
                        }
                    }
                    if pts_time.is_some() || pts.is_some() {
                        raw_packets.push((pts, dts, pts_time, dts_time, duration, is_kf));
                    }
                }
            }
        }
    }

    let tb = (info.time_base_num.max(1) as f64) / (info.time_base_den.max(1) as f64);
    let first_valid_dts_idx = raw_packets.iter().position(|p| p.1.is_some());
    let mut packets: Vec<ProbedPacket> = Vec::with_capacity(raw_packets.len());
    for (pts_opt, dts_opt, pt_opt, dt_opt, dur, is_kf) in raw_packets {
        let pts_time = pt_opt.unwrap_or_else(|| pts_opt.unwrap_or(0) as f64 * tb);
        let pts = pts_opt.unwrap_or_else(|| (pts_time / tb).round() as i64);
        let dts_time = dt_opt.unwrap_or(pts_time);
        let dts = dts_opt.unwrap_or(pts);
        packets.push(ProbedPacket {
            pts,
            dts,
            pts_time,
            dts_time,
            duration: dur,
            is_keyframe: is_kf,
        });
    }

    if let Some(valid_idx) = first_valid_dts_idx {
        if valid_idx > 0 && valid_idx < packets.len() {
            let step = if packets[0].duration > 0 {
                packets[0].duration
            } else if valid_idx + 1 < packets.len() && packets[valid_idx + 1].dts > packets[valid_idx].dts {
                packets[valid_idx + 1].dts - packets[valid_idx].dts
            } else {
                1
            }
            .max(1);
            let base_dts = packets[valid_idx].dts;
            for i in 0..valid_idx {
                let dts = base_dts - ((valid_idx - i) as i64) * step;
                packets[i].dts = dts;
                packets[i].dts_time = dts as f64 * tb;
            }
        }
    } else if packets.len() >= 2 && packets[0].dts >= packets[1].dts {
        let step = if packets[0].duration > 0 {
            packets[0].duration
        } else if packets.len() >= 3 && packets[2].dts > packets[1].dts {
            packets[2].dts - packets[1].dts
        } else {
            1
        };
        packets[0].dts = packets[1].dts - step.max(1);
        packets[0].dts_time = packets[0].dts as f64 * tb;
    }

    (info, packets)
}

pub fn plan_smart_export(
    source_file: &str,
    start: f64,
    end: f64,
    metadata: &VideoMetadata,
) -> SmartExportPlan {
    let fps = if metadata.fps > 0.0 { metadata.fps } else { 30.0 };
    let frame_dur = 1.0 / fps;
    let snap_tol = 0.4 * frame_dur;

    let ts_offset = file_start_time(source_file);
    let eff_start = start + ts_offset;
    let eff_end = end + ts_offset;

    let head_win_start = (eff_start - 30.0).max(0.0);
    let (stream_info, packets) = if (end - start) <= 90.0 {
        probe_packets_window(source_file, head_win_start, eff_end + 2.0)
    } else {
        let (info, mut p1) = probe_packets_window(source_file, head_win_start, eff_start + 30.0);
        let (_, p2) = probe_packets_window(source_file, (eff_end - 30.0).max(0.0), eff_end + 2.0);
        let last_dts = p1.last().map(|p| p.dts).unwrap_or(i64::MIN);
        for pkt in p2 {
            if pkt.dts > last_dts {
                p1.push(pkt);
            }
        }
        (info, p1)
    };

    let timescale = if stream_info.time_base_den <= 1000 {
        90000
    } else {
        stream_info.time_base_den
    };

    let seek_base = stream_info.start_time.max(0.0);

    let first_video_pts_time = packets
        .iter()
        .map(|p| p.pts_time)
        .filter(|&t| t >= eff_start - snap_tol)
        .fold(f64::INFINITY, f64::min);
    let video_lead_in = if first_video_pts_time.is_finite()
        && first_video_pts_time < eff_end
        && first_video_pts_time > eff_start
    {
        first_video_pts_time - eff_start
    } else {
        0.0
    };
    let eff_start = eff_start + video_lead_in;

    let kf_indices: Vec<usize> = packets
        .iter()
        .enumerate()
        .filter_map(|(i, p)| if p.is_keyframe { Some(i) } else { None })
        .collect();

    let find_prime_seek = |target_pts: f64| -> f64 {
        if kf_indices.is_empty() {
            return (target_pts - seek_base - 2.0).max(0.0);
        }
        let mut gop_kf_pos = 0usize;
        for (pos, &pkt_idx) in kf_indices.iter().enumerate() {
            if packets[pkt_idx].pts_time <= target_pts + snap_tol {
                gop_kf_pos = pos;
            } else {
                break;
            }
        }
        let prime_pos = gop_kf_pos.saturating_sub(1);
        let prime_pts = packets[kf_indices[prime_pos]].pts_time;
        if prime_pos == 0 && prime_pts <= seek_base + 0.5 {
            0.0
        } else {
            (prime_pts - seek_base - 0.05).max(0.0)
        }
    };

    let first_kf_idx = kf_indices
        .iter()
        .copied()
        .find(|&idx| packets[idx].pts_time >= eff_start - snap_tol && packets[idx].pts_time < eff_end - snap_tol);

    let max_probed_pts = packets.iter().map(|p| p.pts_time).fold(0.0_f64, f64::max);
    let at_eof = (metadata.duration > 0.0 && (metadata.duration + ts_offset - eff_end) <= snap_tol)
        || (max_probed_pts > 0.0 && eff_end >= max_probed_pts - snap_tol);

    let last_kf_idx = kf_indices
        .iter()
        .copied()
        .rev()
        .find(|&idx| packets[idx].pts_time <= eff_end + snap_tol);

    let can_stream_copy_mid = match (first_kf_idx, last_kf_idx) {
        (Some(fkf), Some(lkf)) if lkf > fkf && (packets[lkf].pts_time - packets[fkf].pts_time) >= 0.2 => true,
        (Some(fkf), _) if at_eof && (eff_end - packets[fkf].pts_time) >= 0.2 => true,
        _ => false,
    };

    if !can_stream_copy_mid {
        let seek_arg = find_prime_seek(eff_start);
        return SmartExportPlan {
            reorder_frames: stream_info.has_b_frames.clamp(0, 2),
            stream_info,
            timescale,
            head: Some(SmartHeadSegment {
                seek_arg,
                start_time: eff_start,
                end_pts: None,
                end_time: eff_end,
                duration: (eff_end - eff_start).max(0.001),
            }),
            mid: None,
            tail: None,
            video_lead_in,
        };
    }

    let fkf_idx = first_kf_idx.unwrap();
    let first_kf = &packets[fkf_idx];
    let lkf_idx_opt = if at_eof {
        None
    } else {
        last_kf_idx.filter(|&lkf| lkf > fkf_idx)
    };

    let scan_end = lkf_idx_opt.unwrap_or(packets.len()).min(fkf_idx + 120).min(packets.len());
    let surviving: Vec<&ProbedPacket> = packets[fkf_idx..scan_end]
        .iter()
        .filter(|p| p.pts >= first_kf.pts && p.dts >= first_kf.dts)
        .collect();

    let min_cts_ticks = if surviving.len() > 1 {
        surviving[1..]
            .iter()
            .map(|p| p.pts - p.dts)
            .min()
            .unwrap_or(0)
            .max(0)
    } else {
        (first_kf.pts - first_kf.dts).max(0)
    };

    let avg_dur = if first_kf.duration > 0 {
        first_kf.duration
    } else if surviving.len() > 1 && surviving[1].dts > first_kf.dts {
        surviving[1].dts - first_kf.dts
    } else {
        ((stream_info.time_base_den as f64) / fps).round().max(1.0) as i64
    };

    let dts_target_0 = if surviving.len() > 1 {
        ((surviving[1].dts - first_kf.pts) - avg_dur + min_cts_ticks).min(0)
    } else {
        ((first_kf.dts - first_kf.pts) + min_cts_ticks).min(0)
    };

    let reorder_frames = ((-dts_target_0 as f64) / (avg_dur.max(1) as f64))
        .round()
        .clamp(0.0, 2.0) as i32;

    let head = if (first_kf.pts_time - eff_start) > snap_tol {
        Some(SmartHeadSegment {
            seek_arg: find_prime_seek(eff_start),
            start_time: eff_start,
            end_pts: Some(first_kf.pts),
            end_time: first_kf.pts_time,
            duration: (first_kf.pts_time - eff_start).max(0.001),
        })
    } else {
        None
    };

    let mid_seek = if fkf_idx == 0 && first_kf.pts_time <= seek_base + 0.5 {
        0.0
    } else {
        (first_kf.pts_time - seek_base - 0.05).max(0.0)
    };

    let first_dts_limit = first_kf.dts - avg_dur / 2;

    let (mid_bsf, mid_to, mid_dur) = if let Some(lkf_idx) = lkf_idx_opt {
        let last_kf = &packets[lkf_idx];
        let bsf = format!(
            "noise=drop='lt(dts,{})+lt(pts,{})+gte(dts,{})',setts=pts='PTS-{}':dts='if(eq(N,0),{},DTS-{}+{})'",
            first_dts_limit,
            first_kf.pts,
            last_kf.dts,
            first_kf.pts,
            dts_target_0,
            first_kf.pts,
            min_cts_ticks
        );
        (
            bsf,
            Some(last_kf.pts_time + 0.5),
            (last_kf.pts_time - first_kf.pts_time).max(0.001),
        )
    } else {
        let bsf = format!(
            "noise=drop='lt(dts,{})+lt(pts,{})',setts=pts='PTS-{}':dts='if(eq(N,0),{},DTS-{}+{})'",
            first_dts_limit,
            first_kf.pts,
            first_kf.pts,
            dts_target_0,
            first_kf.pts,
            min_cts_ticks
        );
        (
            bsf,
            None,
            (eff_end - first_kf.pts_time).max(0.001),
        )
    };

    let mid = Some(SmartMidSegment {
        seek_arg: mid_seek,
        to_time: mid_to,
        bsf_arg: mid_bsf,
        duration: mid_dur,
    });

    let tail = if let Some(lkf_idx) = lkf_idx_opt {
        let tail_min_pkt = packets[lkf_idx..]
            .iter()
            .min_by_key(|p| p.pts)
            .unwrap_or(&packets[lkf_idx]);
        if (eff_end - tail_min_pkt.pts_time) > snap_tol {
            Some(SmartTailSegment {
                seek_arg: find_prime_seek(tail_min_pkt.pts_time),
                start_pts: tail_min_pkt.pts,
                end_time: eff_end,
                duration: (eff_end - tail_min_pkt.pts_time).max(0.001),
            })
        } else {
            None
        }
    } else {
        None
    };

    SmartExportPlan {
        stream_info,
        timescale,
        reorder_frames,
        head,
        mid,
        tail,
        video_lead_in,
    }
}

pub fn get_smart_decode_anchor(
    source_file: &str,
    start: f64,
    metadata: &VideoMetadata,
) -> f64 {
    let epsilon = 0.001;
    if !metadata.keyframes.is_empty() {
        let mut anchor = 0.0;
        for &kf in &metadata.keyframes {
            if kf > start + epsilon {
                break;
            }
            anchor = kf;
        }
        if anchor > 0.0 || start < 5.0 {
            return anchor;
        }
    }

    if start <= 0.5 {
        return 0.0;
    }

    let file_start = file_start_time(source_file);
    let window_start = (start + file_start - 30.0).max(0.0);
    let window_end = start + file_start + 2.0;
    let (_, packets) = probe_packets_window(source_file, window_start, window_end);
    let mut best_anchor = 0.0;
    for pkt in packets {
        let time = pkt.pts_time - file_start;
        if pkt.is_keyframe && time <= start + epsilon && time > best_anchor {
            best_anchor = time;
        }
    }
    best_anchor
}

#[allow(dead_code)]
pub fn find_interior_keyframes(
    source_file: &str,
    start: f64,
    end: f64,
    metadata: &VideoMetadata,
) -> Vec<f64> {
    let fps = if metadata.fps > 0.0 { metadata.fps } else { 30.0 };
    let snap_tol = 0.4 / fps;

    if !metadata.keyframes.is_empty() {
        let in_range: Vec<f64> = metadata
            .keyframes
            .iter()
            .copied()
            .filter(|&kf| kf >= start - snap_tol && kf <= end + snap_tol)
            .collect();
        if !in_range.is_empty() {
            return in_range;
        }
    }

    if end - start <= 0.2 {
        return Vec::new();
    }

    let (_, packets) = probe_packets_window(source_file, (start - 1.0).max(0.0), end + 1.0);
    let mut result = Vec::new();
    for pkt in packets {
        if pkt.is_keyframe && pkt.pts_time >= start - snap_tol && pkt.pts_time <= end + snap_tol {
            if !result.iter().any(|&existing: &f64| (existing - pkt.pts_time).abs() < 0.01) {
                result.push(pkt.pts_time);
            }
        }
    }
    result.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    result
}

#[allow(dead_code)]
pub fn are_smart_boundaries_safe(
    source_file: &str,
    start: f64,
    end: f64,
    metadata: &VideoMetadata,
) -> bool {
    let plan = plan_smart_export(source_file, start, end, metadata);
    plan.head.is_none() && plan.tail.is_none() && plan.mid.is_some()
}

pub fn smart_export_supported(metadata: &VideoMetadata) -> bool {
    let codec = metadata.video_codec.to_lowercase();
    if codec == "vp9" && cfg!(target_arch = "aarch64") {
        return false;
    }
    if matches!(codec.as_str(), "h264" | "hevc" | "vp9" | "av1") {
        return true;
    }
    if matches!(codec.as_str(), "mpeg2video" | "mpeg1video" | "mpeg4") {
        let ext = std::path::Path::new(&metadata.file_path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        return ext != "avi";
    }
    false
}

fn is_qscale_encoder(encoder: &str) -> bool {
    matches!(encoder, "mpeg2video" | "mpeg1video" | "mpeg4")
}

pub fn get_smart_encoder_and_crf(
    settings: &crate::state::ExportSettings,
    metadata: &VideoMetadata,
) -> (String, String) {
    let codec = metadata.video_codec.to_lowercase();
    let requested = settings.video_encoder.to_lowercase();
    let src_pix_fmt = metadata
        .streams
        .iter()
        .find(|s| s.codec_type == "video")
        .and_then(|s| s.pix_fmt.as_deref())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_8bit_420 = src_pix_fmt.is_empty()
        || matches!(src_pix_fmt.as_str(), "yuv420p" | "yuvj420p" | "nv12");
    let is_8_or_10bit_420 = is_8bit_420
        || matches!(src_pix_fmt.as_str(), "yuv420p10le" | "yuv420p10be" | "p010le" | "p010be");
    let dims_ok_h264_hw = metadata.width == 0
        || metadata.height == 0
        || (metadata.width.max(metadata.height) <= 4096 && metadata.width.min(metadata.height) >= 160);
    let dims_ok_hevc_hw = metadata.width == 0
        || metadata.height == 0
        || (metadata.width.max(metadata.height) <= 8192 && metadata.width.min(metadata.height) >= 160);

    let encoder = if codec.contains("hevc") || codec.contains("h265") {
        if !is_8_or_10bit_420 || !dims_ok_hevc_hw {
            "libx265".to_string()
        } else if requested.contains("nvenc") {
            "hevc_nvenc".to_string()
        } else if requested.contains("qsv") {
            "hevc_qsv".to_string()
        } else if requested.contains("amf") {
            "hevc_amf".to_string()
        } else {
            "libx265".to_string()
        }
    } else if codec.contains("vp9") {
        "libvpx-vp9".to_string()
    } else if codec.contains("av1") {
        "libsvtav1".to_string()
    } else if codec == "mpeg2video" || codec == "mpeg1video" || codec == "mpeg4" {
        codec.clone()
    } else {
        if !is_8bit_420 || !dims_ok_h264_hw {
            "libx264".to_string()
        } else if requested.contains("nvenc") {
            "h264_nvenc".to_string()
        } else if requested.contains("qsv") {
            "h264_qsv".to_string()
        } else if requested.contains("amf") {
            "h264_amf".to_string()
        } else {
            "libx264".to_string()
        }
    };

    if is_qscale_encoder(&encoder) {
        let q = match settings.smart_quality.as_str() {
            "low" => "5",
            "normal" => "3",
            _ => "2",
        };
        return (encoder, q.to_string());
    }

    let crf = match settings.smart_quality.as_str() {
        "low" => "23",
        "normal" => "18",
        "high" => "14",
        "highest" => "8",
        "ultra" => "3",
        "lossless" => "0",
        _ => "18",
    };

    (encoder, crf.to_string())
}

pub fn quality_args(encoder: &str, crf: u32) -> Vec<String> {
    let enc = encoder.to_lowercase();
    let list = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    let number = crf.to_string();
    if enc.contains("nvenc") {
        list(&["-cq", &number])
    } else if enc.contains("qsv") {
        list(&["-global_quality", &crf.max(1).to_string()])
    } else if enc == "av1_amf" {
        let number = (crf * 9 / 2).min(255).to_string();
        list(&["-rc", "cqp", "-qp_i", &number, "-qp_p", &number])
    } else if enc == "h264_amf" {
        list(&["-rc", "cqp", "-qp_i", &number, "-qp_p", &number, "-qp_b", &number])
    } else if enc.contains("amf") {
        list(&["-rc", "cqp", "-qp_i", &number, "-qp_p", &number])
    } else {
        list(&["-crf", &number])
    }
}

pub fn encoder_preset_args(encoder: &str, preset: &str) -> Vec<String> {
    let enc = encoder.to_lowercase();
    let p = preset.trim().to_lowercase();
    let p = if p.is_empty() { "medium".to_string() } else { p };

    let rank: usize = match p.as_str() {
        "ultrafast" | "p1" => 0,
        "superfast" => 1,
        "veryfast" | "p2" => 2,
        "faster" | "p3" => 3,
        "fast" => 4,
        "medium" | "p4" => 5,
        "slow" | "p5" => 6,
        "slower" | "p6" => 7,
        "veryslow" | "p7" => 8,
        _ => 5,
    };
    let s = |v: &str| v.to_string();

    if enc.contains("nvenc") {
        let nv = ["p1", "p1", "p2", "p3", "p3", "p4", "p5", "p6", "p7"][rank];
        vec![s("-preset"), s(nv)]
    } else if enc.contains("qsv") {
        let q = ["veryfast", "veryfast", "veryfast", "faster", "fast", "medium", "slow", "slower", "veryslow"][rank];
        vec![s("-preset"), s(q)]
    } else if enc.contains("amf") {
        let a = if rank <= 3 { "speed" } else if rank <= 5 { "balanced" } else { "quality" };
        vec![s("-quality"), s(a)]
    } else if enc == "libsvtav1" {
        let svt = ["10", "10", "10", "9", "8", "6", "5", "4", "2"][rank];
        vec![s("-preset"), s(svt)]
    } else if enc.starts_with("libvpx") {
        let cpu = ["8", "7", "6", "5", "4", "3", "2", "1", "0"][rank];
        vec![
            s("-deadline"), s("good"),
            s("-cpu-used"), s(cpu),
            s("-row-mt"), s("1"),
            s("-b:v"), s("0"),
        ]
    } else if enc == "libx264" || enc == "libx265" {
        let x = ["ultrafast", "superfast", "veryfast", "faster", "fast", "medium", "slow", "slower", "veryslow"][rank];
        vec![s("-preset"), s(x)]
    } else {
        Vec::new()
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_output_args(args: &mut Vec<String>, output_path: &str) {
    if args.last().map(|a| a != output_path).unwrap_or(true) {
        return;
    }
    if !args.iter().any(|a| a == "-ignore_unknown") {
        let at = if args.first().map(|a| a == "-y").unwrap_or(false) { 1 } else { 0 };
        args.insert(at, "-ignore_unknown".to_string());
    }
    if !args.iter().any(|a| a == "-max_muxing_queue_size") {
        let at = args.len() - 1;
        args.insert(at, "4096".to_string());
        args.insert(at, "-max_muxing_queue_size".to_string());
    }
    if !args.iter().any(|a| a.starts_with("-map_metadata")) {
        let at = args.len() - 1;
        args.insert(at, "0".to_string());
        args.insert(at, "-map_metadata".to_string());
    }
    let ext = std::path::Path::new(output_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_temp_part = std::path::Path::new(output_path)
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.starts_with("hybridcut_part_"))
        .unwrap_or(false);
    if is_temp_part || !matches!(ext.as_str(), "mp4" | "m4v" | "mov") {
        return;
    }
    let has_tag = args.iter().any(|a| a.starts_with("-tag:v") || a == "-vtag");
    if !has_tag && output_is_hevc(args) {
        let at = args.len() - 1;
        args.insert(at, "hvc1".to_string());
        args.insert(at, "-tag:v".to_string());
    }
    if !args.iter().any(|a| a == "-movflags") {
        let at = args.len() - 1;
        args.insert(at, "+faststart".to_string());
        args.insert(at, "-movflags".to_string());
    }
}

pub fn hdr10_x265_params(source_file: &str) -> Option<String> {
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Option<String>>>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Some(hit) = cache.lock().ok().and_then(|c| c.get(source_file).cloned()) {
        return hit;
    }
    let mut cmd = Command::new(crate::media::probe::get_ffprobe_path());
    cmd.args([
        "-v", "error", "-select_streams", "v:0", "-read_intervals", "%+#1", "-show_frames",
        "-show_entries", "frame=side_data_list", "-of", "json",
    ])
    .arg(source_file);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let result = cmd.output().ok().and_then(|out| {
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
        let side = json["frames"][0]["side_data_list"].as_array()?.clone();
        let num = |v: &serde_json::Value| -> Option<f64> {
            let t = v.as_str()?;
            let (a, b) = t.split_once('/').unwrap_or((t, "1"));
            let (a, b): (f64, f64) = (a.parse().ok()?, b.parse().ok()?);
            if b == 0.0 { None } else { Some(a / b) }
        };
        let md = side.iter().find(|d| d["side_data_type"] == "Mastering display metadata")?;
        let c = |k: &str| num(&md[k]).map(|v| (v * 50000.0).round() as u64);
        let l = |k: &str| num(&md[k]).map(|v| (v * 10000.0).round() as u64);
        let mut params = format!(
            "hdr10=1:master-display=G({},{})B({},{})R({},{})WP({},{})L({},{})",
            c("green_x")?, c("green_y")?, c("blue_x")?, c("blue_y")?, c("red_x")?, c("red_y")?,
            c("white_point_x")?, c("white_point_y")?, l("max_luminance")?, l("min_luminance")?
        );
        if let Some(cll) = side.iter().find(|d| d["side_data_type"] == "Content light level metadata") {
            if let (Some(mc), Some(ma)) = (cll["max_content"].as_u64(), cll["max_average"].as_u64()) {
                params.push_str(&format!(":max-cll={},{}", mc, ma));
            }
        }
        Some(params)
    });
    if let Ok(mut c) = cache.lock() {
        c.insert(source_file.to_string(), result.clone());
    }
    result
}

fn output_is_hevc(args: &[String]) -> bool {
    if args.iter().any(|a| a == "-vn") {
        return false;
    }
    let last_value = |keys: &[&str]| {
        args.windows(2)
            .filter(|w| keys.contains(&w[0].as_str()))
            .map(|w| w[1].to_ascii_lowercase())
            .last()
    };
    let codec = last_value(&["-c:v", "-c:v:0", "-vcodec", "-codec:v"]).or_else(|| last_value(&["-c", "-codec"]));
    match codec.as_deref() {
        Some(c) if c.contains("265") || c.contains("hevc") => true,
        Some("copy") => first_input_video_codec(args).as_deref() == Some("hevc"),
        _ => false,
    }
}

fn first_input_video_codec(args: &[String]) -> Option<String> {
    let input = args.windows(2).find(|w| w[0] == "-i").map(|w| w[1].clone())?;
    let path = if input.to_ascii_lowercase().ends_with(".txt") {
        let list = std::fs::read_to_string(&input).ok()?;
        let line = list.lines().find(|l| l.trim_start().starts_with("file "))?;
        let quoted = line.trim_start().trim_start_matches("file ").trim();
        quoted.trim_matches('\'').replace("'\\''", "'")
    } else {
        input
    };
    let mut cmd = Command::new(crate::media::probe::get_ffprobe_path());
    cmd.args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=codec_name", "-of", "csv=p=0"])
        .arg(&path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let out = cmd.output().ok()?;
    let codec = String::from_utf8_lossy(&out.stdout).trim().to_ascii_lowercase();
    if codec.is_empty() { None } else { Some(codec) }
}

fn subtitles_end_with_clip(length: f64) -> String {
    format!("noise=drop='lt(pts*tb\\,-0.002)',setts=ts=max(TS\\,0):duration=if(gt(TS+DURATION\\,{length:.3}/TB)\\,max({length:.3}/TB-TS\\,1)\\,DURATION)")
}

fn frame_rate_text(fps: f64) -> String {
    for whole in [24.0, 30.0, 48.0, 60.0, 120.0] {
        if (fps - whole * 1000.0 / 1001.0).abs() < 0.005 {
            return format!("{}000/1001", whole as u32);
        }
    }
    crate::state::speed_text(if fps.is_finite() && fps > 0.0 { fps } else { 30.0 })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Copies {
    None,
    EvenlySpaced(f64),
    Irregular,
}

fn find_copies(times: &[f64], expected: usize, frame: f64) -> Copies {
    let count = times.len();
    if count < 8 || count as f64 > expected as f64 * 0.97 {
        return Copies::None;
    }
    let middle = (count - 1) as f64 / 2.0;
    let average = times.iter().sum::<f64>() / count as f64;
    let (mut above, mut below) = (0.0, 0.0);
    for (i, time) in times.iter().enumerate() {
        let from_middle = i as f64 - middle;
        above += from_middle * (time - average);
        below += from_middle * from_middle;
    }
    let spacing = above / below;
    let is_even = times
        .iter()
        .enumerate()
        .all(|(i, time)| (time - average - spacing * (i as f64 - middle)).abs() <= frame);
    if is_even { Copies::EvenlySpaced(spacing) } else { Copies::Irregular }
}

fn copies_in_clip(source_file: &str, anchor: f64, start: f64, end: f64, fps: f64) -> Copies {
    let ffmpeg_bin = get_ffmpeg_path();
    let mut cmd = Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    if let Some(parent) = ffmpeg_bin.parent() {
        cmd.current_dir(parent);
    }
    let filter = format!(
        "trim=start={start:.6}:end={end:.6},setpts=PTS-STARTPTS,fps={},mpdecimate=max=2,showinfo=checksum=0",
        frame_rate_text(fps)
    );
    let (seek, length) = (format!("{anchor:.6}"), format!("{:.3}", end + 0.5));
    let Ok(output) = cmd
        .args(["-hide_banner", "-nostats", "-ss", &seek, "-t", &length, "-i", source_file, "-vf", &filter])
        .args(["-map", "0:V:0", "-fps_mode", "passthrough", "-f", "null", "-"])
        .stdin(std::process::Stdio::null())
        .output()
    else {
        return Copies::None;
    };
    let times: Vec<f64> = String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter_map(|line| line.split("pts_time:").nth(1)?.split_whitespace().next()?.parse().ok())
        .collect();
    find_copies(&times, ((end - start) * fps).round() as usize, 1.0 / fps)
}

fn smooth_filter(speed: f64, rate: &str, duration: f64, copies: Copies) -> String {
    if speed < 1.9 {
        let real_pictures = match copies {
            Copies::None => format!("tpad=stop=4:stop_mode=clone,setpts=PTS/{speed}"),
            Copies::EvenlySpaced(spacing) => {
                format!("mpdecimate=max=2,tpad=stop=4:stop_mode=clone,setpts=N*{:.8}/TB", spacing / speed)
            }
            Copies::Irregular => format!("tpad=stop=12:stop_mode=clone,mpdecimate=max=2,setpts=PTS/{speed}"),
        };
        return format!(
            "setpts=PTS-STARTPTS,fps={rate},{real_pictures},\
             minterpolate=fps={rate}:mi_mode=mci:mc_mode=aobmc:me_mode=bilat:me=epzs:vsbmc=0,\
             trim=end={:.6},fps={rate}",
            duration - 0.0005
        );
    }
    let between = speed.round() as usize;
    let weights = format!("1{} 1", " 2".repeat(between - 1));
    format!("tmix=frames={}:weights={weights},setpts=(PTS-STARTPTS)/{speed},fps={rate}", between + 1)
}

fn tempo_filter(speed: f64) -> String {
    let mut left = speed;
    let mut steps = Vec::new();
    while left > 2.0 {
        steps.push("atempo=2".to_string());
        left /= 2.0;
    }
    while left < 0.5 {
        steps.push("atempo=0.5".to_string());
        left /= 0.5;
    }
    steps.push(format!("atempo={left:.6}"));
    steps.join(",")
}

fn clip_loop(seg: &crate::state::Segment, fps: f64) -> Option<(f64, f64)> {
    let loop_end = seg.loop_end?;
    let frame = 1.0 / fps.max(1.0);
    if loop_end > seg.start + frame && seg.end > loop_end + frame / 2.0 {
        Some((loop_end, seg.end - seg.start))
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn loop_file_to<F>(
    ffmpeg_bin: &std::path::Path,
    base_path: &str,
    base_length: f64,
    total: f64,
    fps: f64,
    target_path: &str,
    cur_offset: f64,
    total_cut_duration: f64,
    progress_cb: &F,
) -> Result<(), String>
where
    F: Fn(f64) + Send + Sync,
{
    let length = (total - 0.5 / fps.max(1.0)).max(0.001);
    let repeats = (total / base_length.max(0.001)).round().max(1.0);
    let whole = (total - repeats * base_length).abs() < 0.5 / fps.max(1.0);
    let mut args: Vec<String> = vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-stream_loop".to_string(),
        if whole { format!("{}", repeats as u64 - 1) } else { "-1".to_string() },
        "-i".to_string(),
        base_path.to_string(),
    ];
    if !whole {
        args.extend(["-t".to_string(), format!("{:.3}", length)]);
    }
    args.extend([
        "-map".to_string(),
        "0".to_string(),
        "-c".to_string(),
        "copy".to_string(),
        "-progress".to_string(),
        "pipe:1".to_string(),
        target_path.to_string(),
    ]);
    prepare_output_args(&mut args, target_path);
    run_ffmpeg_command(
        ffmpeg_bin,
        "Loop Clip",
        &args,
        Some(target_path),
        cur_offset,
        length,
        total_cut_duration,
        progress_cb,
    )
}

fn run_ffmpeg_command<F>(
    ffmpeg_bin: &std::path::Path,
    title: &str,
    args: &[String],
    target_path: Option<&str>,
    cur_offset: f64,
    seg_duration: f64,
    total_cut_duration: f64,
    progress_cb: &F,
) -> Result<(), String>
where
    F: Fn(f64) + Send + Sync,
{
    let unfinished = target_path.filter(|p| !std::path::Path::new(p).exists());
    let result = run_ffmpeg_command_inner(
        ffmpeg_bin, title, args, target_path, cur_offset, seg_duration, total_cut_duration, progress_cb,
    );
    if let (Err(_), Some(path)) = (&result, unfinished) {
        let _ = std::fs::remove_file(path);
    }
    result.map(|_| ())
}

fn run_ffmpeg_command_inner<F>(
    ffmpeg_bin: &std::path::Path,
    title: &str,
    args: &[String],
    target_path: Option<&str>,
    cur_offset: f64,
    seg_duration: f64,
    total_cut_duration: f64,
    progress_cb: &F,
) -> Result<String, String>
where
    F: Fn(f64) + Send + Sync,
{
    if CUT_CANCELLED.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("Job was cancelled".to_string());
    }

    while CUT_PAUSED.load(std::sync::atomic::Ordering::SeqCst) {
        if CUT_CANCELLED.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("Job was cancelled".to_string());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    let effective_args: Vec<String> = if !args.iter().any(|a| a == "-hide_banner") {
        let mut v = Vec::with_capacity(args.len() + 1);
        if let Some(first) = args.first() {
            if first == "-y" {
                v.push("-y".to_string());
                v.push("-hide_banner".to_string());
                v.extend(args[1..].iter().cloned());
            } else {
                v.push("-hide_banner".to_string());
                v.extend(args.iter().cloned());
            }
        } else {
            v.push("-hide_banner".to_string());
        }
        v
    } else {
        args.to_vec()
    };
    let mut effective_args = effective_args;
    if let Some(tp) = target_path {
        prepare_output_args(&mut effective_args, tp);
    }

    let tracked_id = crate::media::command_log::start_command(
        title,
        &ffmpeg_bin.to_string_lossy(),
        &effective_args,
        target_path.map(|s| s.to_string()),
    );

    let mut cmd = Command::new(ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.args(&effective_args);
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let err_msg = format!("FFmpeg execution failed: {}", e);
            crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
            return Err(err_msg);
        }
    };

    if let Ok(mut guard) = ACTIVE_CUT_PID.lock() {
        *guard = Some(child.id());
        if CUT_PAUSED.load(std::sync::atomic::Ordering::SeqCst) {
            suspend_process_by_pid(child.id());
        }
    }

    let stderr_handle = child.stderr.take().map(|stderr| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = std::io::Read::read_to_end(&mut std::io::BufReader::new(stderr), &mut buf);
            buf
        })
    });

    if let Some(stdout) = child.stdout.take() {
        use std::io::BufRead;
        let reader = std::io::BufReader::new(stdout);
        for line_res in reader.lines() {
            if CUT_CANCELLED.load(std::sync::atomic::Ordering::SeqCst) {
                if let Ok(mut guard) = ACTIVE_CUT_PID.lock() {
                    *guard = None;
                }
                let _ = child.kill();
                let _ = child.wait();
                crate::media::command_log::fail_command(&tracked_id, "Job was cancelled", None);
                return Err("Job was cancelled".to_string());
            }
            if let Ok(l) = line_res {
                let trimmed = l.trim();
                if let Some(val_str) = trimmed.strip_prefix("out_time_us=") {
                    if let Ok(us) = val_str.parse::<i64>() {
                        if us > 0 && us < 100_000_000_000_000 {
                            let sec = us as f64 / 1_000_000.0;
                            let processed = (cur_offset + sec.min(seg_duration)).min(total_cut_duration);
                            let pct = ((processed / total_cut_duration) * 100.0).clamp(0.0, 99.5);
                            progress_cb(pct);
                        }
                    }
                } else if let Some(val_str) = trimmed.strip_prefix("out_time=") {
                    if !val_str.starts_with('-') {
                        let parts: Vec<&str> = val_str.split(':').collect();
                        if parts.len() == 3 {
                            let h: f64 = parts[0].parse().unwrap_or(0.0);
                            let m: f64 = parts[1].parse().unwrap_or(0.0);
                            let s: f64 = parts[2].parse().unwrap_or(0.0);
                            let sec = h * 3600.0 + m * 60.0 + s;
                            if sec > 0.0 {
                                let processed = (cur_offset + sec.min(seg_duration)).min(total_cut_duration);
                                let pct = ((processed / total_cut_duration) * 100.0).clamp(0.0, 99.5);
                                progress_cb(pct);
                            }
                        }
                    }
                }
            }
        }
    }

    let status = match child.wait() {
        Ok(s) => s,
        Err(e) => {
            if let Ok(mut guard) = ACTIVE_CUT_PID.lock() {
                *guard = None;
            }
            let err_msg = format!("FFmpeg wait error: {}", e);
            crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
            return Err(err_msg);
        }
    };

    if let Ok(mut guard) = ACTIVE_CUT_PID.lock() {
        *guard = None;
    }

    if CUT_CANCELLED.load(std::sync::atomic::Ordering::SeqCst) {
        crate::media::command_log::fail_command(&tracked_id, "Job was cancelled", None);
        return Err("Job was cancelled".to_string());
    }

    let stderr_bytes = stderr_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    if !status.success() {
        let raw_err = String::from_utf8_lossy(&stderr_bytes);
        let err_msg = clean_ffmpeg_error(&raw_err);
        crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
        return Err(err_msg);
    }

    crate::media::command_log::complete_command(
        &tracked_id,
        Some(format!("Completed: {}", title)),
    );

    Ok(String::from_utf8_lossy(&stderr_bytes).into_owned())
}

fn cropdetect_pixels(stderr: &str) -> Option<(u32, u32, u32, u32)> {
    let mut latest_crop = None;
    for line in stderr.lines() {
        if let Some(idx) = line.find("crop=") {
            let rest = &line[idx + 5..];
            let token = rest
                .split(|c: char| !(c.is_ascii_digit() || c == ':'))
                .next()
                .unwrap_or("");
            let parts: Vec<&str> = token.split(':').collect();
            if parts.len() == 4 {
                if let (Ok(w), Ok(h), Ok(x), Ok(y)) = (
                    parts[0].parse::<u32>(),
                    parts[1].parse::<u32>(),
                    parts[2].parse::<u32>(),
                    parts[3].parse::<u32>(),
                ) {
                    if w > 0 && h > 0 {
                        latest_crop = Some((w, h, x, y));
                    }
                }
            }
        }
    }
    latest_crop
}

fn stream_size_from_stderr(stderr: &str) -> Option<(u32, u32)> {
    for line in stderr.lines() {
        if line.contains("Stream #") && line.contains("Video:") {
            for token in line.split(|c: char| c == ' ' || c == ',' || c == '[') {
                if let Some((w_str, h_str)) = token.split_once('x') {
                    if let (Ok(w), Ok(h)) = (w_str.parse::<u32>(), h_str.parse::<u32>()) {
                        if w > 100 && h > 100 {
                            return Some((w, h));
                        }
                    }
                }
            }
        }
    }
    None
}

fn normalize_crop(
    (crop_w, crop_h, crop_x, crop_y): (u32, u32, u32, u32),
    src_w: u32,
    src_h: u32,
) -> Option<crate::state::CropRect> {
    if src_w == 0 || src_h == 0 {
        return None;
    }
    if (crop_w >= src_w && crop_h >= src_h)
        || ((src_w - crop_w.min(src_w)) <= 16 && (src_h - crop_h.min(src_h)) <= 16)
    {
        return None;
    }
    if crop_w < src_w / 4 || crop_h < src_h / 4 {
        return None;
    }
    let norm_x = (crop_x as f64 / src_w as f64).clamp(0.0, 1.0);
    let norm_y = (crop_y as f64 / src_h as f64).clamp(0.0, 1.0);
    let norm_w = (crop_w as f64 / src_w as f64).clamp(0.01, 1.0);
    let norm_h = (crop_h as f64 / src_h as f64).clamp(0.01, 1.0);
    if norm_w >= 0.985 && norm_h >= 0.985 {
        return None;
    }
    Some(crate::state::CropRect {
        x: norm_x,
        y: norm_y,
        width: norm_w,
        height: norm_h,
    })
}

#[cfg(test)]
pub fn parse_cropdetect_output(
    stderr: &str,
    orig_width: u32,
    orig_height: u32,
) -> Option<crate::state::CropRect> {
    let crop = cropdetect_pixels(stderr)?;
    let (src_w, src_h) = if orig_width == 0 || orig_height == 0 {
        stream_size_from_stderr(stderr)?
    } else {
        (orig_width, orig_height)
    };
    normalize_crop(crop, src_w, src_h)
}

fn run_cropdetect_sample(
    ffmpeg_bin: &std::path::Path,
    source_file: &str,
    seek_time: &str,
) -> Option<((u32, u32, u32, u32), Option<(u32, u32)>)> {
    let args = [
        "-hide_banner",
        "-ss",
        seek_time,
        "-i",
        source_file,
        "-an",
        "-sn",
        "-threads",
        "2",
        "-vf",
        "cropdetect=24:2:0",
        "-frames:v",
        "25",
        "-f",
        "null",
        "-",
    ];

    let mut cmd = Command::new(ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }

    let output = cmd.args(&args).output().ok()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    Some((cropdetect_pixels(&stderr)?, stream_size_from_stderr(&stderr)))
}

pub fn detect_black_border_crop(
    source_file: &str,
    width: u32,
    height: u32,
    duration: f64,
) -> Option<crate::state::CropRect> {
    let ffmpeg_bin = get_ffmpeg_path();
    if !std::path::Path::new(source_file).exists() {
        return None;
    }

    let seeks: Vec<String> = if duration > 20.0 {
        (0..10)
            .map(|i| format!("{:.3}", duration * (0.05 + 0.10 * i as f64)))
            .collect()
    } else {
        vec!["0".to_string()]
    };

    let tracked_id = crate::media::command_log::start_command(
        "Detect Black Borders",
        &ffmpeg_bin.to_string_lossy(),
        &[
            "-vf".to_string(),
            "cropdetect=24:2:0".to_string(),
            format!("({} spots: {})", seeks.len(), seeks.join(", ")),
        ],
        None,
    );

    let samples: Vec<((u32, u32, u32, u32), Option<(u32, u32)>)> = std::thread::scope(|scope| {
        let handles: Vec<_> = seeks
            .iter()
            .map(|t| {
                let bin = ffmpeg_bin.clone();
                let file = source_file.to_string();
                let t = t.clone();
                scope.spawn(move || run_cropdetect_sample(&bin, &file, &t))
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok().flatten()).collect()
    });

    let (src_w, src_h) = if width > 0 && height > 0 {
        (width, height)
    } else {
        match samples.iter().find_map(|(_, size)| *size) {
            Some(sz) => sz,
            None => {
                crate::media::command_log::complete_command(&tracked_id, Some("Could not read the video size.".to_string()));
                return None;
            }
        }
    };

    let mut union: Option<(u32, u32, u32, u32)> = None;
    for ((w, h, x, y), _) in &samples {
        if *w < src_w / 4 || *h < src_h / 4 {
            continue;
        }
        let (x0, y0, x1, y1) = (*x, *y, (*x + *w).min(src_w), (*y + *h).min(src_h));
        union = Some(match union {
            None => (x0, y0, x1, y1),
            Some((ux0, uy0, ux1, uy1)) => (ux0.min(x0), uy0.min(y0), ux1.max(x1), uy1.max(y1)),
        });
    }

    let detected = union.and_then(|(x0, y0, x1, y1)| {
        normalize_crop((x1.saturating_sub(x0), y1.saturating_sub(y0), x0, y0), src_w, src_h)
    });

    if let Some(crop) = detected {
        crate::media::command_log::complete_command(
            &tracked_id,
            Some(format!(
                "Black borders detected (normalized: x={:.3}, y={:.3}, w={:.3}, h={:.3})",
                crop.x, crop.y, crop.width, crop.height
            )),
        );
        Some(crop)
    } else {
        crate::media::command_log::complete_command(
            &tracked_id,
            Some("No removable black borders detected; keeping original frame.".to_string()),
        );
        None
    }
}

pub fn append_work_dir() -> std::path::PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("HybridCut")
        .join("Append")
}

pub fn is_append_work_file(path: &str) -> bool {
    std::path::Path::new(path).starts_with(append_work_dir())
}

static APPEND_ORIGINS: std::sync::Mutex<Option<std::collections::HashMap<String, std::path::PathBuf>>> =
    std::sync::Mutex::new(None);

pub fn user_dir_for(path: &str) -> std::path::PathBuf {
    if let Ok(g) = APPEND_ORIGINS.lock() {
        if let Some(dir) = g.as_ref().and_then(|m| m.get(path)) {
            return dir.clone();
        }
    }
    std::path::Path::new(path).parent().map(|p| p.to_path_buf()).unwrap_or_default()
}

static APPEND_SOURCES: std::sync::Mutex<Option<std::collections::HashMap<String, Vec<String>>>> =
    std::sync::Mutex::new(None);

pub fn append_sources_for(path: &str) -> Option<Vec<String>> {
    APPEND_SOURCES
        .lock()
        .ok()
        .and_then(|g| g.as_ref().and_then(|m| m.get(path).cloned()))
}

pub fn remove_append_work_file(path: &str) {
    if !is_append_work_file(path) {
        return;
    }
    let p = std::path::Path::new(path);
    if let Some(dir) = p.parent() {
        if dir != append_work_dir().as_path() && dir.starts_with(append_work_dir()) {
            let _ = std::fs::remove_dir_all(dir);
        } else {
            let _ = std::fs::remove_file(p);
        }
    }
    if let Ok(mut g) = APPEND_ORIGINS.lock() {
        if let Some(m) = g.as_mut() {
            m.remove(path);
        }
    }
    if let Ok(mut g) = APPEND_SOURCES.lock() {
        if let Some(m) = g.as_mut() {
            m.remove(path);
        }
    }
}

pub fn clear_append_work_dir() {
    let _ = std::fs::remove_dir_all(append_work_dir());
}

fn file_label(path: &str) -> String {
    std::path::Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(path)
        .to_string()
}

fn main_video_stream(p: &crate::media::probe::ProbeResult) -> Option<&crate::media::probe::StreamInfo> {
    p.streams.iter().find(|s| s.codec_type == "video" && !s.is_attached_pic)
}

fn append_mismatch(base: &crate::media::probe::ProbeResult, other: &crate::media::probe::ProbeResult) -> Option<String> {
    let (bv, ov) = match (main_video_stream(base), main_video_stream(other)) {
        (Some(b), Some(o)) => (b, o),
        (Some(_), None) => return Some("it has no video".to_string()),
        _ => return Some("the open file has no video".to_string()),
    };
    if !bv.codec_name.eq_ignore_ascii_case(&ov.codec_name) {
        return Some(format!("video codec differs ({} vs {})", bv.codec_name, ov.codec_name));
    }
    if bv.width != ov.width || bv.height != ov.height {
        return Some(format!(
            "frame size differs ({}×{} vs {}×{})",
            bv.width.unwrap_or(0), bv.height.unwrap_or(0), ov.width.unwrap_or(0), ov.height.unwrap_or(0)
        ));
    }
    if bv.pix_fmt != ov.pix_fmt {
        return Some(format!(
            "pixel format differs ({} vs {})",
            bv.pix_fmt.as_deref().unwrap_or("?"), ov.pix_fmt.as_deref().unwrap_or("?")
        ));
    }
    if let (Some(bf), Some(of)) = (bv.fps, ov.fps) {
        if (bf - of).abs() > 0.01 {
            return Some(format!("frame rate differs ({:.3} vs {:.3} fps)", bf, of));
        }
    }
    if base.rotation != other.rotation {
        return Some("rotation differs".to_string());
    }
    let ba: Vec<_> = base.streams.iter().filter(|s| s.codec_type == "audio").collect();
    let oa: Vec<_> = other.streams.iter().filter(|s| s.codec_type == "audio").collect();
    if ba.len() != oa.len() {
        return Some(format!("number of audio tracks differs ({} vs {})", ba.len(), oa.len()));
    }
    for (b, o) in ba.iter().zip(oa.iter()) {
        if !b.codec_name.eq_ignore_ascii_case(&o.codec_name) {
            return Some(format!("audio codec differs ({} vs {})", b.codec_name, o.codec_name));
        }
        if b.sample_rate != o.sample_rate || b.channels != o.channels {
            return Some("audio sample rate or channels differ".to_string());
        }
    }
    let bs = base.streams.iter().filter(|s| s.codec_type == "subtitle").count();
    let os = other.streams.iter().filter(|s| s.codec_type == "subtitle").count();
    if bs != os {
        return Some(format!("number of subtitle tracks differs ({} vs {})", bs, os));
    }
    None
}

pub fn check_append(base_path: &str, others: &[String]) -> Result<Option<String>, String> {
    let base = crate::media::probe::probe_video(base_path)
        .map_err(|e| format!("Could not read {}: {}", file_label(base_path), e))?;
    if main_video_stream(&base).is_none() {
        return Err("The open file has no video track.".to_string());
    }
    for path in others {
        let other = crate::media::probe::probe_video(path)
            .map_err(|e| format!("Could not read {}: {}", file_label(path), e))?;
        if let Some(why) = append_mismatch(&base, &other) {
            return Ok(Some(format!("{}: {}", file_label(path), why)));
        }
    }
    Ok(None)
}

pub struct AppendResult {
    pub output_path: String,
    pub part_durations: Vec<f64>,
}

pub fn append_videos<F>(
    base_path: &str,
    others: &[String],
    reencode: bool,
    settings: &crate::state::ExportSettings,
    progress_cb: F,
) -> Result<AppendResult, String>
where
    F: Fn(f64) + Send + Sync,
{
    use std::path::Path;
    CUT_CANCELLED.store(false, std::sync::atomic::Ordering::SeqCst);
    CUT_PAUSED.store(false, std::sync::atomic::Ordering::SeqCst);

    let mut all: Vec<String> = vec![base_path.to_string()];
    all.extend(others.iter().cloned());
    let mut probes = Vec::new();
    for path in &all {
        probes.push(
            crate::media::probe::probe_video(path)
                .map_err(|e| format!("Could not read {}: {}", file_label(path), e))?,
        );
    }
    let durations: Vec<f64> = probes.iter().map(|p| p.duration.max(0.0)).collect();
    let total: f64 = durations.iter().sum::<f64>().max(0.001);
    let base = &probes[0];
    let bv = main_video_stream(base).ok_or_else(|| "The open file has no video track.".to_string())?;

    let base_p = Path::new(base_path);
    let origin_dir = user_dir_for(base_path);
    let stem = base_p.file_stem().and_then(|s| s.to_str()).unwrap_or("video").to_string();
    let base_ext = base_p.extension().and_then(|e| e.to_str()).unwrap_or("mp4").to_ascii_lowercase();
    let ext = if reencode && !matches!(base_ext.as_str(), "mp4" | "m4v" | "mov" | "mkv") {
        "mkv".to_string()
    } else {
        base_ext.clone()
    };
    let work_sub = append_work_dir().join(format!(
        "{}_{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
    ));
    std::fs::create_dir_all(&work_sub).map_err(|e| format!("Could not create HybridCut's working folder: {}", e))?;
    let out = work_sub.join(format!("{}.{}", stem, ext));
    let out_str = out.to_string_lossy().to_string();
    let ffmpeg_bin = get_ffmpeg_path();

    if !reencode {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp_dir = std::env::temp_dir();
        let is_mkv = matches!(ext.as_str(), "mkv" | "mka");
        let part_ext = if is_mkv { "mkv" } else { "mp4" };
        let mut parts: Vec<std::path::PathBuf> = Vec::new();
        let cleanup = |parts: &[std::path::PathBuf]| {
            for p in parts {
                let _ = std::fs::remove_file(p);
            }
        };
        let mut offset = 0.0;
        for (i, path) in all.iter().enumerate() {
            let part = tmp_dir.join(format!("hybridcut_append_{}_{}_{}.{}", std::process::id(), stamp, i, part_ext));
            let part_str = part.to_string_lossy().to_string();
            let mut args: Vec<String> = vec![
                "-y".into(), "-hide_banner".into(),
                "-i".into(), path.clone(),
                "-map".into(), "0:V".into(),
                "-map".into(), "0:a?".into(),
                "-map".into(), "0:s?".into(),
            ];
            if is_mkv {
                args.extend(["-map".into(), "0:t?".into()]);
            }
            args.extend(["-c".into(), "copy".into()]);
            if !is_mkv {
                args.extend(["-video_track_timescale".into(), "90000".into()]);
            }
            args.extend(["-progress".into(), "pipe:1".into(), part_str.clone()]);
            parts.push(part.clone());
            if let Err(e) = run_ffmpeg_command(&ffmpeg_bin, "Append Videos (Prepare Part)", &args, None, offset, durations[i], total * 2.0, &progress_cb) {
                cleanup(&parts);
                return Err(e);
            }
            offset += durations[i];
        }

        let list_file = tmp_dir.join(format!("hybridcut_append_{}_{}.txt", std::process::id(), stamp));
        let mut list = String::new();
        for part in &parts {
            let clean = part.to_string_lossy().replace('\\', "/").replace('\'', "'\\''");
            list.push_str(&format!("file '{}'\n", clean));
        }
        if let Err(e) = std::fs::write(&list_file, &list) {
            cleanup(&parts);
            return Err(format!("Could not write the file list: {}", e));
        }
        crate::media::command_log::note_helper_file(&list_file, &list);
        let mut args: Vec<String> = vec![
            "-y".into(), "-hide_banner".into(),
            "-f".into(), "concat".into(), "-safe".into(), "0".into(),
            "-i".into(), list_file.to_string_lossy().to_string(),
            "-map".into(), "0:V".into(),
            "-map".into(), "0:a?".into(),
            "-map".into(), "0:s?".into(),
        ];
        if is_mkv {
            args.extend(["-map".into(), "0:t?".into()]);
        }
        args.extend([
            "-c".into(), "copy".into(),
            "-progress".into(), "pipe:1".into(),
            out_str.clone(),
        ]);
        let res = run_ffmpeg_command(&ffmpeg_bin, "Append Videos (Lossless)", &args, Some(out_str.as_str()), total, total, total * 2.0, &progress_cb);
        let _ = std::fs::remove_file(&list_file);
        cleanup(&parts);
        if let Err(e) = res {
            let _ = std::fs::remove_dir_all(&work_sub);
            return Err(e);
        }
    } else {
        let (mut w, mut h) = (bv.width.unwrap_or(1920), bv.height.unwrap_or(1080));
        if base.rotation.rem_euclid(180) == 90 {
            std::mem::swap(&mut w, &mut h);
        }
        let (w, h) = ((w / 2) * 2, (h / 2) * 2);
        let fps = bv.fps.filter(|f| *f > 1.0 && *f < 300.0).unwrap_or(30.0);
        let sample_rate = base
            .streams
            .iter()
            .find(|s| s.codec_type == "audio")
            .and_then(|s| s.sample_rate)
            .unwrap_or(48000);
        let has_audio: Vec<bool> = probes.iter().map(|p| p.streams.iter().any(|s| s.codec_type == "audio")).collect();
        let out_audio = has_audio.iter().any(|a| *a);

        let mut args: Vec<String> = vec!["-y".into(), "-hide_banner".into()];
        for path in &all {
            args.extend(["-i".into(), path.clone()]);
        }
        let colors: Vec<_> = all.iter().map(|p| crate::media::video_colors::video_colors(p)).collect();
        let mixed_hdr = colors.iter().any(|c| c.hdr != colors[0].hdr);
        let (target, color_tags) = if mixed_hdr && colors[0].hdr.is_some() {
            ("bt709", ",setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709".to_string())
        } else {
            (colors[0].matrix, colors[0].tag_filter().map(|t| format!(",{t}")).unwrap_or_default())
        };
        let mut graph = String::new();
        let mut concat_inputs = String::new();
        for (i, dur) in durations.iter().enumerate() {
            graph.push_str(&format!(
                "[{i}:V:0]scale={w}:{h}:force_original_aspect_ratio=decrease{}:out_range=tv,format=yuv420p,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps={fps:.6}{color_tags}[v{i}];",
                if mixed_hdr { colors[i].sdr_options(target) } else { colors[i].scale_options(target) }
            ));
            concat_inputs.push_str(&format!("[v{i}]"));
            if out_audio {
                if has_audio[i] {
                    graph.push_str(&format!(
                        "[{i}:a:0]aresample={sample_rate},aformat=sample_fmts=fltp:channel_layouts=stereo[a{i}];"
                    ));
                } else {
                    graph.push_str(&format!(
                        "anullsrc=r={sample_rate}:cl=stereo,atrim=duration={dur:.3}[a{i}];"
                    ));
                }
                concat_inputs.push_str(&format!("[a{i}]"));
            }
        }
        graph.push_str(&format!(
            "{}concat=n={}:v=1:a={}[vout]{}",
            concat_inputs,
            all.len(),
            if out_audio { 1 } else { 0 },
            if out_audio { "[aout]" } else { "" }
        ));
        args.extend(["-filter_complex".into(), graph, "-map".into(), "[vout]".into()]);
        if out_audio {
            args.extend(["-map".into(), "[aout]".into()]);
        }
        args.extend(["-c:v".into(), settings.video_encoder.clone()]);
        args.extend(encoder_preset_args(&settings.video_encoder, &settings.preset));
        args.extend(quality_args(&settings.video_encoder, settings.crf));
        if out_audio {
            args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "192k".into()]);
        }
        args.extend(["-progress".into(), "pipe:1".into(), out_str.clone()]);
        if let Err(e) = run_ffmpeg_command(&ffmpeg_bin, "Append Videos (Re-encode)", &args, Some(out_str.as_str()), 0.0, total, total, &progress_cb) {
            let _ = std::fs::remove_dir_all(&work_sub);
            return Err(e);
        }
    }

    if let Ok(mut g) = APPEND_ORIGINS.lock() {
        g.get_or_insert_with(std::collections::HashMap::new).insert(out_str.clone(), origin_dir);
    }
    let mut sources = append_sources_for(base_path).unwrap_or_else(|| vec![base_path.to_string()]);
    sources.extend(others.iter().cloned());
    if let Ok(mut g) = APPEND_SOURCES.lock() {
        g.get_or_insert_with(std::collections::HashMap::new).insert(out_str.clone(), sources);
    }
    progress_cb(100.0);
    Ok(AppendResult {
        output_path: out_str,
        part_durations: durations,
    })
}

pub fn execute_cut_job<F>(
    settings: &crate::state::ExportSettings,
    source_file: &str,
    segments: &[crate::state::Segment],
    metadata: &VideoMetadata,
    progress_cb: F,
) -> Result<Vec<String>, String>
where
    F: Fn(f64) + Send + Sync,
{
    let source_name = std::path::Path::new(source_file)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| source_file.to_string());
    let mode_name = match settings.mode.as_str() {
        "fast" => "Lossless",
        "smart" => "Smart",
        _ => "Full re-encode",
    };
    let _group = crate::media::command_log::GroupGuard::begin(format!("{} export: {}", mode_name, source_name));
    let files = execute_cut_job_inner(settings, source_file, segments, metadata, progress_cb)?;
    if settings.embed_thumbnail {
        if let Some(thumb) = settings.thumbnail_image_path.as_deref().filter(|p| !p.is_empty()) {
            for f in &files {
                if let Err(e) = embed_thumbnail_into(f, thumb) {
                    eprintln!("[HybridCut] Thumbnail not embedded into {}: {}", f, e);
                }
            }
        }
    }
    if crate::state::load_settings().keep_source_file_date {
        if let Ok(src_time) = std::fs::metadata(source_file).and_then(|m| m.modified()) {
            for f in &files {
                if let Ok(fh) = std::fs::OpenOptions::new().write(true).open(f) {
                    let _ = fh.set_modified(src_time);
                }
            }
        }
    }
    Ok(files)
}

pub fn embed_thumbnail_into(output_path: &str, thumb_path: &str) -> Result<(), String> {
    use std::path::Path;
    let out = Path::new(output_path);
    let ext = out
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if !matches!(ext.as_str(), "mp4" | "m4v" | "mkv") {
        return Ok(());
    }
    if !Path::new(thumb_path).exists() {
        return Err(format!("Thumbnail image not found: {}", thumb_path));
    }
    let ffmpeg_bin = get_ffmpeg_path();

    let mut probe = Command::new(crate::media::probe::get_ffprobe_path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        probe.creation_flags(0x08000000);
    }
    let probe_out = probe
        .args([
            "-v", "error",
            "-show_entries", "stream=codec_type:stream_disposition=attached_pic",
            "-of", "json",
            output_path,
        ])
        .output()
        .map_err(|e| format!("Failed to run ffprobe: {}", e))?;
    let probe_json: serde_json::Value =
        serde_json::from_slice(&probe_out.stdout).unwrap_or(serde_json::Value::Null);
    let n = probe_json
        .get("streams")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter(|st| {
                    let t = st.get("codec_type").and_then(|v| v.as_str()).unwrap_or("");
                    let pic = st
                        .get("disposition")
                        .and_then(|d| d.get("attached_pic"))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0)
                        == 1;
                    matches!(t, "video" | "audio" | "subtitle" | "attachment") && !pic
                })
                .count()
        })
        .unwrap_or(0);
    let keep_maps: Vec<String> = vec![
        "-map".into(), "0:V?".into(),
        "-map".into(), "0:a?".into(),
        "-map".into(), "0:s?".into(),
        "-map".into(), "0:t?".into(),
    ];

    let tmp = out.with_extension(format!("thumbtmp.{}", ext));
    let tmp_str = tmp.to_string_lossy().to_string();
    let mut converted: Option<PathBuf> = None;
    let mut args: Vec<String> = vec![
        "-y".into(), "-hide_banner".into(), "-loglevel".into(), "error".into(),
        "-i".into(), output_path.to_string(),
    ];

    if ext == "mkv" {
        let t_ext = Path::new(thumb_path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        let (attach_path, mime, fname) = if t_ext == "png" {
            (thumb_path.to_string(), "image/png", "cover.png")
        } else if t_ext == "jpg" || t_ext == "jpeg" {
            (thumb_path.to_string(), "image/jpeg", "cover.jpg")
        } else {
            let jpg = out.with_extension("thumbtmp.jpg");
            let mut conv = Command::new(&ffmpeg_bin);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                conv.creation_flags(0x08000000);
            }
            let ok = conv
                .args(["-y", "-hide_banner", "-loglevel", "error", "-i", thumb_path, "-frames:v", "1"])
                .arg(&jpg)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !ok {
                let _ = std::fs::remove_file(&jpg);
                return Err("Could not convert the thumbnail image to JPEG".to_string());
            }
            let p = jpg.to_string_lossy().to_string();
            converted = Some(jpg);
            (p, "image/jpeg", "cover.jpg")
        };
        args.extend(keep_maps);
        args.extend([
            "-c".into(), "copy".into(),
            "-attach".into(), attach_path,
            format!("-metadata:s:{}", n), format!("mimetype={}", mime),
            format!("-metadata:s:{}", n), format!("filename={}", fname),
        ]);
    } else {
        args.extend([
            "-i".into(), thumb_path.to_string(),
        ]);
        args.extend(keep_maps);
        args.extend([
            "-map".into(), "1".into(),
            "-c".into(), "copy".into(),
            format!("-c:{}", n), "mjpeg".into(),
            format!("-disposition:{}", n), "attached_pic".into(),
        ]);
    }
    args.push(tmp_str.clone());
    prepare_output_args(&mut args, &tmp_str);

    let tracked_id = crate::media::command_log::start_command(
        "Embed thumbnail",
        &ffmpeg_bin.to_string_lossy(),
        &args,
        Some(output_path.to_string()),
    );
    let mut cmd = Command::new(&ffmpeg_bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let res = cmd.args(&args).output();
    if let Some(c) = converted {
        let _ = std::fs::remove_file(c);
    }
    let res = match res {
        Ok(r) => r,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            let msg = format!("Failed to run ffmpeg: {}", e);
            crate::media::command_log::fail_command(&tracked_id, &msg, None);
            return Err(msg);
        }
    };
    if !res.status.success() {
        let _ = std::fs::remove_file(&tmp);
        let msg = clean_ffmpeg_error(&String::from_utf8_lossy(&res.stderr));
        crate::media::command_log::fail_command(&tracked_id, &msg, None);
        return Err(msg);
    }
    if let Err(e) = std::fs::rename(&tmp, out) {
        let _ = std::fs::remove_file(&tmp);
        let msg = format!("Could not replace the exported file: {}", e);
        crate::media::command_log::fail_command(&tracked_id, &msg, None);
        return Err(msg);
    }
    crate::media::command_log::complete_command(
        &tracked_id,
        Some(format!("Thumbnail embedded into {}", output_path)),
    );
    Ok(())
}

fn export_audio_indices(settings: &crate::state::ExportSettings, metadata: &VideoMetadata) -> Vec<usize> {
    if settings.audio_action == "mute" || !metadata.has_audio {
        return Vec::new();
    }
    let all: Vec<usize> = metadata
        .streams
        .iter()
        .filter(|s| s.codec_type == "audio")
        .map(|s| s.index)
        .collect();
    match &settings.selected_audio_track_indices {
        Some(sel) => all.into_iter().filter(|i| sel.contains(i)).collect(),
        None => all,
    }
}

fn export_subtitle_tracks(
    settings: &crate::state::ExportSettings,
    metadata: &VideoMetadata,
    out_ext: &str,
) -> Vec<(usize, &'static str)> {
    if !settings.copy_subtitles {
        return Vec::new();
    }
    let ext = out_ext.to_ascii_lowercase();
    let mut out = Vec::new();
    for st in metadata.streams.iter().filter(|s| s.codec_type == "subtitle") {
        if let Some(sel) = &settings.selected_subtitle_track_indices {
            if !sel.contains(&st.index) {
                continue;
            }
        }
        let c = st.codec_name.to_ascii_lowercase();
        let is_text = matches!(c.as_str(), "subrip" | "srt" | "ass" | "ssa" | "mov_text" | "webvtt" | "text");
        let codec: Option<&'static str> = match ext.as_str() {
            "mkv" | "mka" => Some(if c == "mov_text" { "srt" } else { "copy" }),
            "mp4" | "m4v" | "mov" => {
                if c == "mov_text" { Some("copy") } else if is_text { Some("mov_text") } else { None }
            }
            "webm" => {
                if c == "webvtt" { Some("copy") } else if is_text { Some("webvtt") } else { None }
            }
            "ts" => {
                if c == "dvb_subtitle" || c == "dvb_teletext" { Some("copy") } else { None }
            }
            _ => None,
        };
        if let Some(codec) = codec {
            out.push((st.index, codec));
        }
    }
    out
}

fn track_map_args(
    settings: &crate::state::ExportSettings,
    metadata: &VideoMetadata,
    out_ext: &str,
    audio_input: Option<usize>,
    sub_input: Option<usize>,
) -> Vec<String> {
    let mut args = Vec::new();

    if let Some(inp) = audio_input {
        let audio = export_audio_indices(settings, metadata);
        let default_audio = settings.default_audio_track_index.or_else(|| {
            metadata
                .streams
                .iter()
                .find(|s| s.codec_type == "audio" && s.is_default && audio.contains(&s.index))
                .map(|s| s.index)
        });
        for (n, idx) in audio.iter().enumerate() {
            args.push("-map".to_string());
            args.push(format!("{}:{}", inp, idx));
            let is_default = match default_audio {
                Some(d) if audio.contains(&d) => d == *idx,
                _ => n == 0,
            };
            args.push(format!("-disposition:a:{}", n));
            args.push(if is_default { "default".to_string() } else { "0".to_string() });
        }
    }

    if let Some(inp) = sub_input {
        let subs = export_subtitle_tracks(settings, metadata, out_ext);
        for (n, (idx, codec)) in subs.iter().enumerate() {
            args.push("-map".to_string());
            args.push(format!("{}:{}", inp, idx));
            args.push(format!("-c:s:{}", n));
            args.push(codec.to_string());
            let src = metadata.streams.iter().find(|s| s.index == *idx);
            let is_default = settings
                .default_subtitle_track_index
                .map(|d| d == *idx)
                .unwrap_or_else(|| src.map(|s| s.is_default).unwrap_or(false));
            let is_forced = src.map(|s| s.is_forced).unwrap_or(false);
            let disp = match (is_default, is_forced) {
                (true, true) => "default+forced",
                (true, false) => "default",
                (false, true) => "forced",
                (false, false) => "0",
            };
            args.push(format!("-disposition:s:{}", n));
            args.push(disp.to_string());
        }
        if !subs.is_empty() && matches!(out_ext.to_ascii_lowercase().as_str(), "mkv" | "mka") {
            args.push("-map".to_string());
            args.push(format!("{}:t?", inp));
        }
    }
    args
}

pub fn separate_clips_output_dir(base_out_dir: &str, source_file_name: &str, use_subfolder: bool) -> String {
    if !use_subfolder {
        return base_out_dir.to_string();
    }
    let stem = std::path::Path::new(source_file_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("video");
    let folder_name = format!(
        "{}_clips",
        crate::components::export_panel::sanitize_filename(stem)
    );
    std::path::Path::new(base_out_dir)
        .join(folder_name)
        .to_string_lossy()
        .to_string()
}

fn execute_cut_job_inner<F>(
    settings: &crate::state::ExportSettings,
    source_file: &str,
    segments: &[crate::state::Segment],
    metadata: &VideoMetadata,
    progress_cb: F,
) -> Result<Vec<String>, String>
where
    F: Fn(f64) + Send + Sync,
{
    CUT_CANCELLED.store(false, std::sync::atomic::Ordering::SeqCst);
    CUT_PAUSED.store(false, std::sync::atomic::Ordering::SeqCst);
    use crate::components::export_panel::resolve_filename_pattern;
    use std::path::Path;

    if settings.multi_cut_mode != "chapters" {
        for clip in segments.iter().filter(|s| s.has_overlay()) {
            let Some(layers) = &clip.overlay_layers else {
                return Err(format!("The overlay of \"{}\" is missing. Open the project and start the export again.", clip.name));
            };
            if let Some(lost) = layers.iter().find(|l| !Path::new(&l.path).is_file()) {
                return Err(format!("The overlay of \"{}\" can't be exported. This file is missing: {}", clip.name, lost.path));
            }
        }
    }

    let times: Vec<(f64, f64)> = segments
        .iter()
        .flat_map(|s| [(s.start, s.end), (s.start, s.loop_end.unwrap_or(s.end))])
        .collect();
    let ranges = crate::media::frame_time::clip_ranges(source_file, &times, metadata.fps, metadata.duration);
    let segments: Vec<crate::state::Segment> = segments
        .iter()
        .zip(ranges.chunks(2))
        .map(|(s, range)| {
            let mut s = s.clone();
            let length = s.end - s.start;
            (s.start, s.end) = range[0];
            if s.loop_end.is_some() {
                s.end = s.start + length;
                s.loop_end = Some(range[1].1);
            }
            s
        })
        .collect();
    let segments = segments.as_slice();

    let mut settings = settings.clone();
    if find_black_borders(&mut settings, source_file, metadata) {
        settings.mode = "accurate".to_string();
    }
    if segments.iter().any(|s| s.has_speed() || s.zoomed().is_some() || s.blurred().is_some() || s.has_overlay()) {
        settings.mode = "accurate".to_string();
    }

    let ffmpeg_bin = get_ffmpeg_path();
    let source_dir = {
        let d = user_dir_for(source_file).to_string_lossy().to_string();
        if d.is_empty() { ".".to_string() } else { d }
    };
    let out_dir = if settings.save_in_source_dir || settings.output_dir.is_empty() {
        source_dir
    } else {
        settings.output_dir.clone()
    };
    let _ = std::fs::create_dir_all(&out_dir);

    let ext = if settings.output_container == "original" {
        Path::new(source_file)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("mp4")
    } else {
        &settings.output_container
    };

    let mut created_files = Vec::new();

    if settings.multi_cut_mode == "chapters" {
        progress_cb(10.0);
        let out_name = resolve_filename_pattern(
            &settings.output_filename_pattern,
            &metadata.file_name,
            0,
            1,
        );
        let out_path = free_output_path(&out_dir, &out_name, ext);
        let out_str = out_path.to_string_lossy().to_string();

        let mut meta_txt = String::from(";FFMETADATA1\n");
        for seg in segments {
            let start_ms = (seg.start * 1000.0) as u64;
            let end_ms = (seg.end * 1000.0) as u64;
            meta_txt.push_str(&format!(
                "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={}\n\n",
                start_ms, end_ms, seg.name
            ));
        }

        let meta_file = std::env::temp_dir().join(format!(
            "hybridcut_meta_{}.txt",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
        ));
        let _ = std::fs::write(&meta_file, &meta_txt);
        crate::media::command_log::note_helper_file(&meta_file, &meta_txt);

        let mut cmd = Command::new(&ffmpeg_bin);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut chap_args = vec!["-y".to_string(), "-hide_banner".to_string()];
        let has_rotate = settings.rotate_deg != 0 && (settings.flip == "none" || settings.flip.is_empty());
        if settings.mode != "accurate" && has_rotate {
            chap_args.push("-display_rotation".to_string());
            chap_args.push(get_display_rotation_ccw(settings.rotate_deg, metadata.rotation));
        }
        chap_args.extend(copy_input_fixes(source_file));
        chap_args.extend(vec![
            "-i".to_string(),
            source_file.to_string(),
            "-i".to_string(),
            meta_file.to_string_lossy().to_string(),
            "-map_metadata".to_string(),
            "1".to_string(),
            "-c".to_string(),
            "copy".to_string(),
            "-map".to_string(),
            "0:V?".to_string(),
        ]);
        chap_args.extend(track_map_args(&settings, metadata, ext, Some(0), Some(0)));
        chap_args.extend(copy_video_bsf(metadata, ext));
        chap_args.push(out_str.clone());
        prepare_output_args(&mut chap_args, &out_str);
        let tracked_id = crate::media::command_log::start_command(
            "Embed Chapters",
            &ffmpeg_bin.to_string_lossy(),
            &chap_args,
            Some(out_str.clone()),
        );
        let res = match cmd.args(&chap_args).output() {
            Ok(output) => output,
            Err(e) => {
                let _ = std::fs::remove_file(meta_file);
                let err_msg = format!("FFmpeg error: {}", e);
                crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
                return Err(err_msg);
            }
        };

        let _ = std::fs::remove_file(meta_file);
        if !res.status.success() {
            let _ = std::fs::remove_file(&out_str);
            let err_msg = clean_ffmpeg_error(&String::from_utf8_lossy(&res.stderr));
            crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
            return Err(err_msg);
        }
        crate::media::command_log::complete_command(
            &tracked_id,
            Some(format!("Embedded chapters into {}", out_str)),
        );
        progress_cb(100.0);
        created_files.push(out_str);
        return Ok(created_files);
    }

    let total_cut_duration: f64 = segments
        .iter()
        .map(|s| s.output_duration())
        .sum::<f64>()
        .max(0.001);

    let merge_mode = settings.multi_cut_mode == "merge" || settings.multi_cut_mode == "separate_merge";
    let has_overlay_sound = segments
        .iter()
        .any(|s| s.overlay_layers.iter().flatten().any(|l| l.video.as_ref().is_some_and(|v| v.sound)));
    let reencode_all_audio = merge_mode && segments.iter().any(|s| s.audio_muted || s.has_speed() || has_overlay_sound);
    let first_sound = export_audio_indices(&settings, metadata).first().copied();
    let first_sound = metadata.streams.iter().find(|s| Some(s.index) == first_sound);
    let sound_rate = first_sound.and_then(|s| s.sample_rate).filter(|r| *r > 0).unwrap_or(48000);
    let sound_layout = match first_sound.and_then(|s| s.channels) {
        _ if settings.audio_channel_repair.as_deref().is_some_and(|m| get_audio_repair_pan_filter(Some(m)).is_some()) => "stereo",
        Some(1) => "mono",
        Some(6) => "5.1",
        Some(8) => "7.1",
        _ => "stereo",
    };

    let measures = settings.normalize_audio && metadata.has_audio && settings.audio_action != "mute";
    let measuring_share = if measures { 0.4 } else { 0.0 };
    let loudness = if measures {
        measured_loudness(&settings, source_file, metadata, &|percent| progress_cb(percent * measuring_share))?
    } else {
        Vec::new()
    };
    let progress_cb = |percent: f64| progress_cb(measuring_share * 100.0 + percent * (1.0 - measuring_share));

    let run_cut_segment = |start: f64,
                           end: f64,
                           cur_offset: f64,
                           target_path: &str,
                           seg_muted: bool,
                           speed: f64,
                           smooth: bool,
                           zoom: Option<crate::state::ClipZoom>,
                           blur: Option<crate::state::ClipBlur>,
                           overlay_layers: &[crate::state::OverlayLayer]|
     -> Result<(), String> {
        let seg_duration = (end - start).max(0.001);
        let changed_speed = (speed - 1.0).abs() > 0.0005;
        let out_duration = seg_duration / speed;
        let has_rotate = settings.rotate_deg != 0 && (settings.flip == "none" || settings.flip.is_empty());
        let has_flip = settings.flip == "horizontal"
            || settings.flip == "hflip"
            || settings.flip == "vertical"
            || settings.flip == "vflip";

        let has_crop = settings.aspect_ratio_crop != "original"
            && settings.aspect_ratio_crop != "none"
            && !settings.aspect_ratio_crop.is_empty();
        let has_color_grade = settings.color_grade.is_active();

        let repair_pan = get_audio_repair_pan_filter(settings.audio_channel_repair.as_deref());
        let has_sync = settings.audio_sync_offset_ms.abs() > 0.5;
        let audio_kept = metadata.has_audio && settings.audio_action != "mute";
        let mute_clip = seg_muted && audio_kept;
        let adds_sound = settings.audio_action != "mute" && overlay_layers.iter().any(|l| l.video.as_ref().is_some_and(|v| v.sound));
        let is_silent = settings.audio_action != "mute" && first_sound.is_none() && (adds_sound || (merge_mode && has_overlay_sound));
        let has_audio_fade = settings.audio_fade_ms > 0 && ((audio_kept && !mute_clip) || adds_sound);
        let chosen_audio_for_compat = export_audio_indices(&settings, metadata);
        let audio_needs_container_transcode = audio_kept
            && (settings.audio_action == "copy" || settings.audio_action.is_empty())
            && audio_incompatible_with_container(metadata, ext, &chosen_audio_for_compat);
        let fallback_audio_codec = if ext.eq_ignore_ascii_case("webm") { "libopus" } else { "aac" };
        let force_audio_encode =
            is_silent || adds_sound || (audio_kept && (seg_muted || changed_speed || reencode_all_audio || audio_needs_container_transcode));
        let has_audio_filter = repair_pan.is_some() || settings.normalize_audio || has_sync || force_audio_encode || has_audio_fade;
        let rotate_needs_reencode = has_rotate && matches!(ext.to_ascii_lowercase().as_str(), "mkv" | "webm" | "ts");

        if settings.mode == "fast" && !has_flip && !has_crop && !has_color_grade && !rotate_needs_reencode {
            let mut args = vec!["-y".to_string(), "-hide_banner".to_string()];
            if has_rotate {
                args.push("-display_rotation".to_string());
                args.push(get_display_rotation_ccw(settings.rotate_deg, metadata.rotation));
            }
            args.extend(copy_input_fixes(source_file));
            let (copy_seek, copy_duration, copy_start) = fast_copy_range(source_file, start, end, metadata);
            let chapter_file = write_clip_chapters(&metadata.chapters, copy_start, copy_duration);
            if copy_seek > 0.0 {
                args.extend(["-ss".to_string(), format!("{:.3}", copy_seek)]);
            }
            args.extend(vec![
                "-i".to_string(),
                source_file.to_string(),
            ]);
            if let Some(cf) = chapter_file.as_ref() {
                args.extend(vec![
                    "-f".to_string(),
                    "ffmetadata".to_string(),
                    "-i".to_string(),
                    cf.to_string_lossy().to_string(),
                ]);
            }
            args.extend(vec![
                "-t".to_string(),
                format!("{:.3}", copy_duration),
            ]);

            if has_audio_filter {
                let mut af_list: Vec<String> = Vec::new();
                if let Some(pan) = repair_pan {
                    af_list.push(pan.to_string());
                }
                if settings.audio_sync_offset_ms > 0.5 {
                    af_list.push(format!("adelay={:.0}:all=1", settings.audio_sync_offset_ms));
                } else if settings.audio_sync_offset_ms < -0.5 {
                    af_list.push(format!("atrim=start={:.3},asetpts=PTS-STARTPTS", -settings.audio_sync_offset_ms / 1000.0));
                }
                if settings.normalize_audio {
                    af_list.push(LOUDNESS_STEP.to_string());
                }
                if has_audio_fade {
                    if let Some(fade_f) = audio_edge_fade_filter(settings.audio_fade_ms, 0.0, copy_duration) {
                        af_list.push(fade_f);
                    }
                }
                if mute_clip {
                    af_list.push("volume=0".to_string());
                }

                args.extend(vec![
                    "-c:v".to_string(),
                    "copy".to_string(),
                    "-c:a".to_string(),
                    if settings.audio_action != "copy" && !settings.audio_action.is_empty() {
                        settings.audio_action.clone()
                    } else {
                        fallback_audio_codec.to_string()
                    },
                    "-b:a".to_string(),
                    if settings.audio_bitrate.is_empty() {
                        "192k".to_string()
                    } else {
                        settings.audio_bitrate.clone()
                    },
                ]);
                args.extend(audio_filter_args(&af_list, &loudness));
            } else if settings.audio_action == "mute" {
                args.extend(vec![
                    "-c:v".to_string(),
                    "copy".to_string(),
                ]);
            } else if settings.audio_action != "copy" {
                args.extend(vec![
                    "-c:v".to_string(),
                    "copy".to_string(),
                    "-c:a".to_string(),
                    settings.audio_action.clone(),
                    "-b:a".to_string(),
                    if settings.audio_bitrate.is_empty() {
                        "192k".to_string()
                    } else {
                        settings.audio_bitrate.clone()
                    },
                ]);
            } else {
                args.extend(vec![
                    "-c".to_string(),
                    "copy".to_string(),
                ]);
            }

            args.extend(lossless_video_bsf(metadata, ext, source_file));

            args.push("-map".to_string());
            args.push("0:V?".to_string());
            args.extend(track_map_args(&settings, metadata, ext, Some(0), Some(0)));
            if !export_subtitle_tracks(&settings, metadata, ext).is_empty() {
                args.extend(["-bsf:s".to_string(), subtitles_end_with_clip(copy_duration)]);
            }

            args.extend(vec![
                "-map_chapters".to_string(),
                if chapter_file.is_some() { "1".to_string() } else { "-1".to_string() },
                "-avoid_negative_ts".to_string(),
                "make_zero".to_string(),
                "-progress".to_string(),
                "pipe:1".to_string(),
                target_path.to_string(),
            ]);
            let result = run_ffmpeg_command(
                &ffmpeg_bin,
                if repair_pan.is_some() {
                    "Export Cut (Fast Video Copy + Audio Repair)"
                } else {
                    "Export Cut (Fast Stream-Copy)"
                },
                &args,
                Some(target_path),
                cur_offset,
                seg_duration,
                total_cut_duration,
                &progress_cb,
            );
            if let Some(cf) = chapter_file {
                let _ = std::fs::remove_file(cf);
            }
            return result;
        }

        let smart_unsupported = settings.mode == "smart" && !smart_export_supported(metadata);
        if settings.mode == "accurate" || has_flip || has_crop || has_color_grade || rotate_needs_reencode || smart_unsupported {
            let start = if start > 0.0001 { start - 0.0001 } else { start };
            let raw_anchor = get_smart_decode_anchor(source_file, start, metadata);
            let timestamp_seek = crate::media::server::seek_pre_roll(source_file, 1.0) > 0.0;
            let room = if timestamp_seek { 1.0 } else { 0.05 };
            let anchor = ((raw_anchor - room) * 1000.0).floor() / 1000.0;
            let anchor = if anchor < 1.0 { 0.0 } else { anchor };
            let fine_offset = (start - anchor).max(0.0);

            let src_pix_fmt = metadata
                .streams
                .iter()
                .find(|st| st.codec_type == "video")
                .and_then(|st| st.pix_fmt.as_deref());
            let wanted = settings.video_encoder.to_lowercase();
            let video_encoder = if smart_unsupported
                && ext.eq_ignore_ascii_case("webm")
                && !wanted.contains("vp9")
                && !wanted.contains("av1")
            {
                if cfg!(target_arch = "aarch64") { "libsvtav1" } else { "libvpx-vp9" }
            } else {
                settings.video_encoder.as_str()
            };
            let effective_encoder = resolve_safe_reencode_encoder(
                video_encoder,
                metadata.width,
                metadata.height,
            );
            let target_pix_fmt = safe_reencode_pix_fmt(&effective_encoder, src_pix_fmt);

            let mut args = vec!["-y".to_string(), "-hide_banner".to_string()];
            args.extend(input_seek(anchor));
            if changed_speed {
                args.extend(["-t".to_string(), format!("{:.3}", fine_offset + seg_duration + 0.5)]);
            }
            args.extend(vec![
                "-i".to_string(),
                source_file.to_string(),
            ]);
            let chapter_file = if changed_speed {
                let moved: Vec<crate::state::ChapterMetadata> = metadata
                    .chapters
                    .iter()
                    .map(|c| {
                        let mut c = c.clone();
                        c.start = (c.start - start) / speed;
                        c.end = (c.end - start) / speed;
                        c
                    })
                    .collect();
                write_clip_chapters(&moved, 0.0, out_duration)
            } else {
                None
            };
            if let Some(cf) = chapter_file.as_ref() {
                args.extend(["-f".to_string(), "ffmetadata".to_string(), "-i".to_string(), cf.to_string_lossy().to_string()]);
            }
            if is_silent {
                args.extend(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"].map(String::from));
            }
            let clock = FilterClock { origin: if changed_speed { start } else { anchor }, start, end, speed: if changed_speed { speed } else { 1.0 } };
            let sound_tracks = metadata.streams.iter().filter(|st| st.codec_type == "audio").count();
            if timestamp_seek && export_audio_indices(&settings, metadata).len() < sound_tracks {
                args.extend(
                    ["-map", "0:a", "-c", "copy", "-t", &format!("{:.3}", fine_offset + seg_duration), "-f", "null", "-"]
                        .map(String::from),
                );
            }
            let last = fine_offset + (seg_duration - 0.0005).max(0.0005);
            if changed_speed {
                args.extend(["-map_chapters".to_string(), if chapter_file.is_some() { "1" } else { "-1" }.to_string()]);
                if !export_subtitle_tracks(&settings, metadata, ext).is_empty() {
                    args.extend([
                        "-bsf:s".to_string(),
                        format!(
                            "noise=drop='lt(pts*tb\\,{fine_offset:.3})+gt(pts*tb\\,{last:.3})',setts=ts=(TS-{fine_offset:.3}/TB)/{speed}:duration=DURATION/{speed},{}",
                            subtitles_end_with_clip(out_duration)
                        ),
                    ]);
                }
            } else {
                args.extend([
                    "-ss".to_string(),
                    format!("{:.6}", fine_offset),
                    "-t".to_string(),
                    format!("{:.6}", (seg_duration - 0.0005).max(0.0005)),
                ]);
                if !export_subtitle_tracks(&settings, metadata, ext).is_empty() {
                    args.extend(["-bsf:s".to_string(), subtitles_end_with_clip(seg_duration)]);
                }
            }
            args.extend(["-c:v".to_string(), effective_encoder.clone()]);
            args.extend(encoder_preset_args(&effective_encoder, &settings.preset));
            args.push("-g".to_string());
            args.push(reencode_gop_frames(metadata.fps).to_string());
            if let Some(pf) = target_pix_fmt {
                args.push("-pix_fmt".to_string());
                args.push(pf.to_string());
            }
            if effective_encoder == "libx265" {
                if let Some(hdr) = hdr10_x265_params(source_file) {
                    args.push("-x265-params".to_string());
                    args.push(format!("log-level=error:{}", hdr));
                }
            }

            if settings.target_size_enabled && settings.target_size_mb > 0.0 {
                let effective_dur = if merge_mode { total_cut_duration } else { out_duration };
                let eff_audio_kbps = if settings.audio_action == "mute" || !(metadata.has_audio || is_silent) {
                    0.0
                } else {
                    parse_audio_bitrate_kbps(&settings.audio_bitrate)
                };
                let video_kbps = compute_target_video_bitrate_kbps(
                    settings.target_size_mb,
                    effective_dur,
                    eff_audio_kbps,
                );
                let maxrate_kbps = ((video_kbps as f64) * 1.25).round().max(video_kbps as f64) as u32;
                let bufsize_kbps = video_kbps.saturating_mul(2);
                if effective_encoder.to_lowercase().contains("nvenc") {
                    args.push("-rc".to_string());
                    args.push("vbr".to_string());
                }
                args.push("-b:v".to_string());
                args.push(format!("{}k", video_kbps));
                args.push("-maxrate".to_string());
                args.push(format!("{}k", maxrate_kbps));
                args.push("-bufsize".to_string());
                args.push(format!("{}k", bufsize_kbps));
            } else {
                args.extend(quality_args(&effective_encoder, settings.crf));
            }

            let mut vf_filters: Vec<String> = Vec::new();
            let mut temp_lut_cleanup: Option<PathBuf> = None;
            if changed_speed {
                let rate = frame_rate_text(metadata.fps);
                vf_filters.push(format!("trim=start={fine_offset:.6}:end={last:.6}"));
                vf_filters.push(if smooth {
                    let copies = if speed < 1.9 {
                        copies_in_clip(source_file, anchor, fine_offset, last, metadata.fps)
                    } else {
                        Copies::None
                    };
                    smooth_filter(speed, &rate, out_duration, copies)
                } else {
                    format!("setpts=(PTS-STARTPTS)/{speed},fps={rate}")
                });
            } else if start < 10.0 && shown_frame_time(source_file, start).is_some_and(|first| first > start + 0.001) {
                vf_filters.push(format!("settb=AVTB,trim=end={:.6}", fine_offset + seg_duration - 0.0005));
            }
            vf_filters.extend(blur.map(|b| blur_filter(&b, metadata, src_pix_fmt.unwrap_or(""))));
            vf_filters.extend(zoom.map(|z| zoom_filter(z, metadata)));
            vf_filters.extend(frame_filters(&settings, metadata));
            if !has_crop
                && ((metadata.width > 0 && metadata.width % 2 != 0)
                    || (metadata.height > 0 && metadata.height % 2 != 0))
            {
                vf_filters.push("pad=ceil(iw/2)*2:ceil(ih/2)*2".to_string());
            }
            let colors = crate::media::video_colors::video_colors(source_file);
            if has_color_grade {
                let grade_pix_fmt = target_pix_fmt.or(src_pix_fmt);
                let (color_vf, lut_file) = crate::media::color_science::build_ffmpeg_color_filters(
                    &settings.color_grade,
                    colors.matrix,
                    grade_pix_fmt,
                )?;
                vf_filters.extend(color_vf);
                vf_filters.extend(colors.matrix_tag_filter());
                temp_lut_cleanup = lut_file;
            } else if colors.rgb {
                vf_filters.push(format!("scale=iw:ih{}", colors.scale_options(colors.matrix)));
            }
            if !overlay_layers.is_empty() {
                vf_filters.push(overlay_filter(overlay_layers, &colors, target_pix_fmt.or(src_pix_fmt).unwrap_or(""), clock));
            }
            if !vf_filters.is_empty() || metadata.rotation.rem_euclid(180) == 90 {
                vf_filters.extend(colors.tag_filter());
            }
            if !vf_filters.is_empty() {
                args.push("-vf".to_string());
                args.push(vf_filters.join(","));
            }

            args.push("-map".to_string());
            args.push("0:V:0".to_string());
            args.extend(track_map_args(&settings, metadata, ext, Some(0), Some(0)));
            if is_silent {
                args.extend(["-map".to_string(), if chapter_file.is_some() { "2:a" } else { "1:a" }.to_string()]);
            }

            if settings.audio_action == "mute" || !(metadata.has_audio || is_silent) {
                args.push("-an".to_string());
            } else if settings.audio_action == "copy" && repair_pan.is_none() && !settings.normalize_audio && settings.audio_sync_offset_ms.abs() <= 0.5 && !force_audio_encode && !has_audio_fade {
                args.push("-c:a".to_string());
                args.push("copy".to_string());
            } else {
                args.push("-c:a".to_string());
                args.push(if settings.audio_action != "copy" && !settings.audio_action.is_empty() {
                    settings.audio_action.clone()
                } else {
                    fallback_audio_codec.to_string()
                });
                args.push("-b:a".to_string());
                args.push(if settings.audio_bitrate.is_empty() {
                    "192k".to_string()
                } else {
                    settings.audio_bitrate.clone()
                });
                let mut af_filters: Vec<String> = Vec::new();
                if changed_speed {
                    af_filters.push(format!(
                        "atrim=start={fine_offset:.6}:end={last:.6},asetpts=PTS-{fine_offset:.6}/TB,aresample=async=1:first_pts=0"
                    ));
                }
                if let Some(pan) = repair_pan.filter(|_| !is_silent) {
                    af_filters.push(pan.to_string());
                }
                if settings.audio_sync_offset_ms > 0.5 {
                    af_filters.push(format!("adelay={:.0}:all=1", settings.audio_sync_offset_ms));
                } else if settings.audio_sync_offset_ms < -0.5 {
                    af_filters.push(format!("atrim=start={:.3},asetpts=PTS-STARTPTS", -settings.audio_sync_offset_ms / 1000.0));
                }
                if settings.normalize_audio && !is_silent {
                    af_filters.push(LOUDNESS_STEP.to_string());
                }
                if changed_speed {
                    af_filters.push(tempo_filter(speed));
                }
                if mute_clip {
                    af_filters.push("volume=0".to_string());
                }
                af_filters.extend(overlay_sound(overlay_layers, clock, sound_rate, sound_layout));
                if has_audio_fade {
                    if let Some(fade_f) = audio_edge_fade_filter(settings.audio_fade_ms, if changed_speed { 0.0 } else { fine_offset }, out_duration) {
                        af_filters.push(fade_f);
                    }
                }
                args.extend(audio_filter_args(&af_filters, &loudness));
            }

            args.push("-progress".to_string());
            args.push("pipe:1".to_string());
            args.push(target_path.to_string());

            let title = format!("Export Cut (Accurate {})", video_encoder);
            let res = run_ffmpeg_command(
                &ffmpeg_bin,
                &title,
                &args,
                Some(target_path),
                cur_offset,
                out_duration,
                total_cut_duration,
                &progress_cb,
            );
            for p in temp_lut_cleanup.into_iter().chain(chapter_file) {
                let _ = std::fs::remove_file(p);
            }
            return res;
        }

        let (smart_encoder, smart_crf) = get_smart_encoder_and_crf(&settings, metadata);
        let smart_quality = if is_qscale_encoder(&smart_encoder) {
            vec!["-q:v".to_string(), smart_crf]
        } else {
            quality_args(&smart_encoder, smart_crf.parse().unwrap_or(18))
        };
        let plan = plan_smart_export(source_file, start, end, metadata);

        let codec_lc = metadata.video_codec.to_lowercase();
        let is_hevc = codec_lc.contains("hevc") || codec_lc.contains("h265");
        let use_mp4_temp = !codec_lc.contains("vp8")
            && !codec_lc.contains("vp9")
            && !codec_lc.contains("theora")
            && !is_qscale_encoder(&smart_encoder);
        let temp_v_ext = if use_mp4_temp { "mp4" } else { "mkv" };
        let timescale_str = plan.timescale.to_string();

        let target_ext_lc = Path::new(target_path)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        let target_is_mp4_family = matches!(target_ext_lc.as_str(), "mp4" | "m4v" | "mov");

        let append_smart_encoder_args = |args: &mut Vec<String>| {
            args.push("-c:v".to_string());
            args.push(smart_encoder.clone());
            args.extend(smart_quality.iter().cloned());
            args.extend(encoder_preset_args(&smart_encoder, "fast"));

            let pix_fmt = match plan.stream_info.pix_fmt.as_str() {
                "" | "N/A" | "yuvj420p" => "yuv420p",
                "yuvj422p" => "yuv422p",
                "yuvj444p" => "yuv444p",
                other => other,
            };
            args.push("-pix_fmt".to_string());
            args.push(pix_fmt.to_string());

            if plan.reorder_frames == 0 {
                args.push("-bf".to_string());
                args.push("0".to_string());
                if smart_encoder == "libx264"
                    && plan.stream_info.profile.to_lowercase().contains("baseline")
                {
                    args.push("-profile:v".to_string());
                    args.push("baseline".to_string());
                }
            } else if plan.reorder_frames == 1 {
                if smart_encoder == "libx264" {
                    args.push("-bf".to_string());
                    args.push("2".to_string());
                    args.push("-b-pyramid".to_string());
                    args.push("none".to_string());
                } else if smart_encoder == "libx265" {
                    args.push("-bf".to_string());
                    args.push("2".to_string());
                } else {
                    args.push("-bf".to_string());
                    args.push("1".to_string());
                }
            }

            if is_qscale_encoder(&smart_encoder) && smart_encoder != "mpeg1video" {
                match plan.stream_info.field_order.as_str() {
                    "tt" | "tb" => {
                        args.extend(["-flags".to_string(), "+ildct+ilme".to_string(), "-top".to_string(), "1".to_string()]);
                    }
                    "bb" | "bt" => {
                        args.extend(["-flags".to_string(), "+ildct+ilme".to_string(), "-top".to_string(), "0".to_string()]);
                    }
                    _ => {}
                }
            }

            if smart_encoder == "libx264" {
                args.push("-x264-params".to_string());
                args.push("sps-id=3".to_string());
            } else if smart_encoder == "libx265" {
                let mut x265_params = if plan.reorder_frames == 1 {
                    "repeat-headers=1:info=0:log-level=error:b-pyramid=0".to_string()
                } else {
                    "repeat-headers=1:info=0:log-level=error".to_string()
                };
                if let Some(hdr) = hdr10_x265_params(source_file) {
                    x265_params.push(':');
                    x265_params.push_str(&hdr);
                }
                args.push("-x265-params".to_string());
                args.push(x265_params);
            }

            if use_mp4_temp {
                if is_hevc {
                    args.push("-tag:v".to_string());
                    args.push("hev1".to_string());
                }
                args.push("-video_track_timescale".to_string());
                args.push(timescale_str.clone());
            }
        };

        static SMART_EXPORT_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let temp_dir = std::env::temp_dir();
        let timestamp_ns = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let seq = SMART_EXPORT_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let prefix = format!("hybridcut_smart_{}_{}_{}", std::process::id(), timestamp_ns, seq);

        let temp_head = temp_dir.join(format!("{}_head.{}", prefix, temp_v_ext));
        let temp_mid_ts = temp_dir.join(format!("{}_mid.ts", prefix));
        let temp_mid = temp_dir.join(format!("{}_mid.{}", prefix, temp_v_ext));
        let temp_tail = temp_dir.join(format!("{}_tail.{}", prefix, temp_v_ext));
        let temp_list = temp_dir.join(format!("{}_list.txt", prefix));
        let temp_joined = temp_dir.join(format!("{}_joined.{}", prefix, temp_v_ext));
        let temp_audio = temp_dir.join(format!("{}_audio.mka", prefix));

        let mut video_parts = Vec::new();
        let cleanup_files = vec![
            temp_head.clone(),
            temp_mid_ts.clone(),
            temp_mid.clone(),
            temp_tail.clone(),
            temp_list.clone(),
            temp_joined.clone(),
            temp_audio.clone(),
        ];

        let mut run_smart_pipeline = || -> Result<(), String> {
            let mut part_offset = cur_offset;

            if let Some(head) = &plan.head {
                let trim_filter = if let Some(end_pts) = head.end_pts {
                    format!(
                        "trim=start={:.6}:end_pts={},setpts=PTS-STARTPTS",
                        head.start_time, end_pts
                    )
                } else {
                    format!(
                        "trim=start={:.6}:end={:.6},setpts=PTS-STARTPTS",
                        head.start_time, head.end_time
                    )
                };

                let mut head_args = vec![
                    "-y".to_string(),
                    "-hide_banner".to_string(),
                ];
                if metadata.rotation != 0 {
                    head_args.push("-noautorotate".to_string());
                }
                head_args.extend(input_seek(head.seek_arg));
                head_args.extend([
                    "-copyts".to_string(),
                    "-i".to_string(),
                    source_file.to_string(),
                    "-vf".to_string(),
                    trim_filter,
                    "-an".to_string(),
                    "-sn".to_string(),
                ]);
                append_smart_encoder_args(&mut head_args);
                head_args.push(temp_head.to_string_lossy().to_string());

                let title = if plan.mid.is_none() {
                    format!("Export Cut (Smart Single Recode {})", smart_encoder)
                } else {
                    "Smart Export (Head Edge Recode)".to_string()
                };
                run_ffmpeg_command(
                    &ffmpeg_bin,
                    &title,
                    &head_args,
                    None,
                    part_offset,
                    head.duration,
                    total_cut_duration,
                    &progress_cb,
                )?;
                video_parts.push(temp_head.clone());
                part_offset += head.duration;
            }

            if let Some(mid) = &plan.mid {
                if is_hevc && use_mp4_temp {
                    let mut mid_ts_args = vec![
                        "-y".to_string(),
                        "-hide_banner".to_string(),
                    ];
                    mid_ts_args.extend(input_seek(mid.seek_arg));
                    mid_ts_args.extend([
                        "-copyts".to_string(),
                        "-i".to_string(),
                        source_file.to_string(),
                    ]);
                    if let Some(to_time) = mid.to_time {
                        mid_ts_args.push("-to".to_string());
                        mid_ts_args.push(format!("{:.6}", to_time));
                    }
                    mid_ts_args.extend([
                        "-an".to_string(),
                        "-sn".to_string(),
                        "-c:v".to_string(),
                        "copy".to_string(),
                        "-bsf:v".to_string(),
                        format!("{},hevc_mp4toannexb", mid.bsf_arg),
                        "-f".to_string(),
                        "mpegts".to_string(),
                        temp_mid_ts.to_string_lossy().to_string(),
                    ]);
                    run_ffmpeg_command(
                        &ffmpeg_bin,
                        "Smart Export (Stream Copy Interior HEVC GOPs)",
                        &mid_ts_args,
                        None,
                        part_offset,
                        mid.duration,
                        total_cut_duration,
                        &progress_cb,
                    )?;

                    let mid_remux_args = vec![
                        "-y".to_string(),
                        "-hide_banner".to_string(),
                        "-i".to_string(),
                        temp_mid_ts.to_string_lossy().to_string(),
                        "-c:v".to_string(),
                        "copy".to_string(),
                        "-tag:v".to_string(),
                        "hev1".to_string(),
                        "-video_track_timescale".to_string(),
                        timescale_str.clone(),
                        temp_mid.to_string_lossy().to_string(),
                    ];
                    run_ffmpeg_command(
                        &ffmpeg_bin,
                        "Smart Export (Remux Interior HEVC GOPs)",
                        &mid_remux_args,
                        None,
                        part_offset,
                        mid.duration,
                        total_cut_duration,
                        &progress_cb,
                    )?;
                } else {
                    let mut mid_args = vec![
                        "-y".to_string(),
                        "-hide_banner".to_string(),
                    ];
                    mid_args.extend(copy_input_fixes(source_file));
                    mid_args.extend(input_seek(mid.seek_arg));
                    mid_args.extend([
                        "-copyts".to_string(),
                        "-i".to_string(),
                        source_file.to_string(),
                    ]);
                    if let Some(to_time) = mid.to_time {
                        mid_args.push("-to".to_string());
                        mid_args.push(format!("{:.6}", to_time));
                    }
                    mid_args.extend([
                        "-an".to_string(),
                        "-sn".to_string(),
                        "-c:v".to_string(),
                        "copy".to_string(),
                        "-bsf:v".to_string(),
                        mid.bsf_arg.clone(),
                    ]);
                    if use_mp4_temp {
                        mid_args.push("-video_track_timescale".to_string());
                        mid_args.push(timescale_str.clone());
                    }
                    mid_args.push(temp_mid.to_string_lossy().to_string());

                    run_ffmpeg_command(
                        &ffmpeg_bin,
                        "Smart Export (Stream Copy Interior GOPs)",
                        &mid_args,
                        None,
                        part_offset,
                        mid.duration,
                        total_cut_duration,
                        &progress_cb,
                    )?;
                }
                video_parts.push(temp_mid.clone());
                part_offset += mid.duration;
            }

            if let Some(tail) = &plan.tail {
                let trim_filter = format!(
                    "trim=start_pts={}:end={:.6},setpts=PTS-STARTPTS",
                    tail.start_pts, tail.end_time
                );
                let mut tail_args = vec![
                    "-y".to_string(),
                    "-hide_banner".to_string(),
                ];
                if metadata.rotation != 0 {
                    tail_args.push("-noautorotate".to_string());
                }
                tail_args.extend(input_seek(tail.seek_arg));
                tail_args.extend([
                    "-copyts".to_string(),
                    "-i".to_string(),
                    source_file.to_string(),
                    "-vf".to_string(),
                    trim_filter,
                    "-an".to_string(),
                    "-sn".to_string(),
                ]);
                append_smart_encoder_args(&mut tail_args);
                tail_args.push(temp_tail.to_string_lossy().to_string());

                run_ffmpeg_command(
                    &ffmpeg_bin,
                    "Smart Export (Tail Edge Recode)",
                    &tail_args,
                    None,
                    part_offset,
                    tail.duration,
                    total_cut_duration,
                    &progress_cb,
                )?;
                video_parts.push(temp_tail.clone());
            }

            if video_parts.is_empty() {
                return Err("Smart Export produced no video segments".to_string());
            }

            let joined_video = if video_parts.len() == 1 {
                video_parts[0].clone()
            } else {
                let mut list_content = String::new();
                for part in &video_parts {
                    let clean = part.to_string_lossy().replace('\\', "/");
                    list_content.push_str(&format!("file '{}'\n", clean));
                }
                std::fs::write(&temp_list, &list_content).map_err(|e| e.to_string())?;
                crate::media::command_log::note_helper_file(&temp_list, &list_content);

                let mut join_args = vec![
                    "-y".to_string(),
                    "-hide_banner".to_string(),
                    "-f".to_string(),
                    "concat".to_string(),
                    "-safe".to_string(),
                    "0".to_string(),
                    "-i".to_string(),
                    temp_list.to_string_lossy().to_string(),
                    "-c:v".to_string(),
                    "copy".to_string(),
                ];
                if use_mp4_temp {
                    if is_hevc {
                        join_args.push("-tag:v".to_string());
                        join_args.push("hev1".to_string());
                    }
                    join_args.push("-video_track_timescale".to_string());
                    join_args.push(timescale_str.clone());
                }
                join_args.push(temp_joined.to_string_lossy().to_string());

                run_ffmpeg_command(
                    &ffmpeg_bin,
                    "Smart Export (Concat Video Parts)",
                    &join_args,
                    None,
                    cur_offset,
                    seg_duration,
                    total_cut_duration,
                    &progress_cb,
                )?;
                temp_joined.clone()
            };

            if !export_audio_indices(&settings, metadata).is_empty() {
                let audio_start = start + plan.video_lead_in;
                let audio_duration = (seg_duration - plan.video_lead_in).max(0.045);
                let audio_anchor = ((audio_start - 0.5).max(0.0) * 1000.0).floor() / 1000.0;
                let audio_fine_offset = (audio_start - audio_anchor).max(0.0);

                let mut audio_args = vec![
                    "-y".to_string(),
                    "-hide_banner".to_string(),
                    "-ss".to_string(),
                    format!("{:.6}", audio_anchor),
                    "-i".to_string(),
                    source_file.to_string(),
                    "-ss".to_string(),
                    format!("{:.6}", audio_fine_offset),
                    "-t".to_string(),
                    format!("{:.6}", audio_duration),
                    "-vn".to_string(),
                ];
                for idx in export_audio_indices(&settings, metadata) {
                    audio_args.push("-map".to_string());
                    audio_args.push(format!("0:{}", idx));
                }

                if settings.normalize_audio || repair_pan.is_some() || settings.audio_sync_offset_ms.abs() > 0.5 || (settings.audio_action != "copy" && !settings.audio_action.is_empty()) || force_audio_encode || has_audio_fade {
                    let codec = if settings.audio_action != "copy" && !settings.audio_action.is_empty() {
                        settings.audio_action.as_str()
                    } else {
                        fallback_audio_codec
                    };
                    audio_args.push("-c:a".to_string());
                    audio_args.push(codec.to_string());
                    audio_args.push("-b:a".to_string());
                    audio_args.push(if settings.audio_bitrate.is_empty() {
                        "192k".to_string()
                    } else {
                        settings.audio_bitrate.clone()
                    });
                    let mut af_filters: Vec<String> = Vec::new();
                    if let Some(pan) = repair_pan {
                        af_filters.push(pan.to_string());
                    }
                    if settings.audio_sync_offset_ms > 0.5 {
                        af_filters.push(format!("adelay={:.0}:all=1", settings.audio_sync_offset_ms));
                    } else if settings.audio_sync_offset_ms < -0.5 {
                        af_filters.push(format!("atrim=start={:.3},asetpts=PTS-STARTPTS", -settings.audio_sync_offset_ms / 1000.0));
                    }
                    if settings.normalize_audio {
                        af_filters.push(LOUDNESS_STEP.to_string());
                    }
                    if has_audio_fade {
                        if let Some(fade_f) = audio_edge_fade_filter(settings.audio_fade_ms, audio_fine_offset, audio_duration) {
                            af_filters.push(fade_f);
                        }
                    }
                    if mute_clip {
                        af_filters.push("volume=0".to_string());
                    }
                    audio_args.extend(audio_filter_args(&af_filters, &loudness));
                } else {
                    audio_args.push("-c:a".to_string());
                    audio_args.push("copy".to_string());
                }
                audio_args.push(temp_audio.to_string_lossy().to_string());

                run_ffmpeg_command(
                    &ffmpeg_bin,
                    "Smart Export (Extract Audio Track)",
                    &audio_args,
                    None,
                    cur_offset,
                    seg_duration,
                    total_cut_duration,
                    &progress_cb,
                )?;

                let smart_subs = !export_subtitle_tracks(&settings, metadata, &target_ext_lc).is_empty();
                let mut mux_args = vec!["-y".to_string(), "-hide_banner".to_string()];
                if has_rotate || metadata.rotation != 0 {
                    mux_args.push("-display_rotation".to_string());
                    mux_args.push(get_display_rotation_ccw(settings.rotate_deg, metadata.rotation));
                }
                mux_args.extend(vec![
                    "-i".to_string(),
                    joined_video.to_string_lossy().to_string(),
                    "-i".to_string(),
                    temp_audio.to_string_lossy().to_string(),
                    "-ss".to_string(),
                    format!("{:.6}", start),
                    "-t".to_string(),
                    format!("{:.6}", seg_duration),
                    "-i".to_string(),
                    source_file.to_string(),
                ]);
                mux_args.extend(vec![
                    "-map".to_string(),
                    "0:v".to_string(),
                    "-map".to_string(),
                    "1:a?".to_string(),
                    "-map_metadata".to_string(),
                    "2".to_string(),
                    "-map_chapters".to_string(),
                    "2".to_string(),
                    "-c:v".to_string(),
                    "copy".to_string(),
                    "-c:a".to_string(),
                    "copy".to_string(),
                ]);
                let chosen_audio = export_audio_indices(&settings, metadata);
                let default_audio = settings.default_audio_track_index.or_else(|| {
                    metadata
                        .streams
                        .iter()
                        .find(|s| s.codec_type == "audio" && s.is_default && chosen_audio.contains(&s.index))
                        .map(|s| s.index)
                });
                for (n, idx) in chosen_audio.iter().enumerate() {
                    let is_default = match default_audio {
                        Some(d) if chosen_audio.contains(&d) => d == *idx,
                        _ => n == 0,
                    };
                    mux_args.push(format!("-disposition:a:{}", n));
                    mux_args.push(if is_default { "default".to_string() } else { "0".to_string() });
                }
                if smart_subs {
                    mux_args.extend(track_map_args(&settings, metadata, &target_ext_lc, None, Some(2)));
                    mux_args.extend(["-bsf:s".to_string(), subtitles_end_with_clip(seg_duration)]);
                }
                if target_is_mp4_family {
                    if is_hevc {
                        mux_args.push("-tag:v".to_string());
                        mux_args.push("hev1".to_string());
                    }
                    mux_args.push("-video_track_timescale".to_string());
                    mux_args.push(timescale_str.clone());
                }
                mux_args.push("-progress".to_string());
                mux_args.push("pipe:1".to_string());
                mux_args.push(target_path.to_string());

                run_ffmpeg_command(
                    &ffmpeg_bin,
                    "Smart Export (Final A/V Mux)",
                    &mux_args,
                    Some(target_path),
                    cur_offset,
                    seg_duration,
                    total_cut_duration,
                    &progress_cb,
                )?;
            } else {
                let smart_subs = !export_subtitle_tracks(&settings, metadata, &target_ext_lc).is_empty();
                let mut mux_args = vec!["-y".to_string(), "-hide_banner".to_string()];
                if has_rotate || metadata.rotation != 0 {
                    mux_args.push("-display_rotation".to_string());
                    mux_args.push(get_display_rotation_ccw(settings.rotate_deg, metadata.rotation));
                }
                mux_args.extend(vec![
                    "-i".to_string(),
                    joined_video.to_string_lossy().to_string(),
                    "-ss".to_string(),
                    format!("{:.6}", start),
                    "-t".to_string(),
                    format!("{:.6}", seg_duration),
                    "-i".to_string(),
                    source_file.to_string(),
                    "-map".to_string(),
                    "0:v".to_string(),
                    "-map_metadata".to_string(),
                    "1".to_string(),
                    "-map_chapters".to_string(),
                    "1".to_string(),
                ]);
                if smart_subs {
                    mux_args.extend(track_map_args(&settings, metadata, &target_ext_lc, None, Some(1)));
                    mux_args.extend(["-bsf:s".to_string(), subtitles_end_with_clip(seg_duration)]);
                }
                mux_args.extend(vec![
                    "-c:v".to_string(),
                    "copy".to_string(),
                ]);
                if target_is_mp4_family {
                    if is_hevc {
                        mux_args.push("-tag:v".to_string());
                        mux_args.push("hev1".to_string());
                    }
                    mux_args.push("-video_track_timescale".to_string());
                    mux_args.push(timescale_str.clone());
                }
                mux_args.push("-progress".to_string());
                mux_args.push("pipe:1".to_string());
                mux_args.push(target_path.to_string());

                run_ffmpeg_command(
                    &ffmpeg_bin,
                    "Smart Export (Final Video Mux)",
                    &mux_args,
                    Some(target_path),
                    cur_offset,
                    seg_duration,
                    total_cut_duration,
                    &progress_cb,
                )?;
            }

            Ok(())
        };

        let result = run_smart_pipeline();

        for f in &cleanup_files {
            let _ = std::fs::remove_file(f);
        }

        result
    };

    let is_merge = settings.multi_cut_mode == "merge" || settings.multi_cut_mode == "separate_merge";
    let is_separate = settings.multi_cut_mode == "separate" || settings.multi_cut_mode == "separate_merge";

    let mut temp_files = Vec::new();
    let temp_dir = std::env::temp_dir();
    let mut base_offset: f64 = 0.0;

    let loop_fps = if metadata.fps > 0.0 { metadata.fps } else { 30.0 };
    let cut_clip = |seg: &crate::state::Segment, offset: f64, target: &str| -> Result<(), String> {
        match clip_loop(seg, loop_fps) {
            None => run_cut_segment(seg.start, seg.end, offset, target, seg.audio_muted, seg.rate(), seg.smooth, seg.zoomed(), seg.blurred(), seg.overlay_layers.as_deref().unwrap_or_default()),
            Some((loop_end, total)) => {
                let base_path = temp_dir.join(format!(
                    "hybridcut_loopbase_{}_{}.{}",
                    std::process::id(),
                    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos(),
                    if matches!(ext.to_ascii_lowercase().as_str(), "ts" | "mts" | "m2ts") { "mkv" } else { ext }
                ));
                let base_str = base_path.to_string_lossy().to_string();
                let result = run_cut_segment(seg.start, loop_end, offset, &base_str, seg.audio_muted, seg.rate(), seg.smooth, seg.zoomed(), seg.blurred(), seg.overlay_layers.as_deref().unwrap_or_default()).and_then(|_| {
                    loop_file_to(
                        &ffmpeg_bin,
                        &base_str,
                        (loop_end - seg.start) / seg.rate(),
                        total / seg.rate(),
                        loop_fps,
                        target,
                        offset + (loop_end - seg.start) / seg.rate(),
                        total_cut_duration,
                        &progress_cb,
                    )
                });
                let _ = std::fs::remove_file(&base_path);
                result
            }
        }
    };

    if is_separate {
        let separate_dir = separate_clips_output_dir(
            &out_dir,
            &metadata.file_name,
            settings.separate_in_subfolder,
        );
        if settings.separate_in_subfolder {
            std::fs::create_dir_all(&separate_dir)
                .map_err(|e| format!("Couldn't create the folder {}: {}", separate_dir, e))?;
        }
        for (idx, seg) in segments.iter().enumerate() {
            let seg_dur = seg.output_duration().max(0.001);
            let out_name = crate::components::export_panel::resolve_clip_output_name(
                &settings.output_filename_pattern,
                &metadata.file_name,
                idx,
                segments.len(),
                Some((seg.start, seg.end)),
                Some(seg.name.as_str()),
                settings.use_clip_names,
            );
            let out_path = free_output_path(&separate_dir, &out_name, ext);
            let out_str = out_path.to_string_lossy().to_string();
            cut_clip(seg, base_offset, &out_str)?;
            base_offset += seg_dur;
            created_files.push(out_str.clone());
            if is_merge {
                temp_files.push(out_str);
            }
        }
    }

    if is_merge {
        if temp_files.is_empty() {
            for (idx, seg) in segments.iter().enumerate() {
                let seg_dur = seg.output_duration().max(0.001);
                let temp_path = temp_dir.join(format!(
                    "hybridcut_part_{}_{}_{}.{}",
                    std::process::id(),
                    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos(),
                    idx,
                    ext
                ));
                let temp_str = temp_path.to_string_lossy().to_string();
                cut_clip(seg, base_offset, &temp_str)?;
                base_offset += seg_dur;
                temp_files.push(temp_str);
            }
        }

        progress_cb(99.0);

        let concat_list_file = temp_dir.join(format!(
            "hybridcut_concat_{}_{}.txt",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
        ));
        let mut list_content = String::new();
        for f in &temp_files {
            let clean = f.replace('\\', "/").replace('\'', "'\\''");
            list_content.push_str(&format!("file '{}'\n", clean));
        }
        let _ = std::fs::write(&concat_list_file, &list_content);
        crate::media::command_log::note_helper_file(std::path::Path::new(&concat_list_file), &list_content);

        let merged_name = resolve_filename_pattern(
            &settings.output_filename_pattern,
            &metadata.file_name,
            0,
            1,
        );
        let merged_name = if settings.merged_keeps_name { merged_name } else { format!("{}_merged", merged_name) };
        let final_merged_path = free_output_path(&out_dir, &merged_name, ext);
        let final_str = final_merged_path.to_string_lossy().to_string();

        let mut cmd = Command::new(&ffmpeg_bin);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let mut merge_args: Vec<String> = vec![
            "-y".to_string(),
            "-hide_banner".to_string(),
            "-f".to_string(),
            "concat".to_string(),
            "-safe".to_string(),
            "0".to_string(),
            "-i".to_string(),
            concat_list_file.to_string_lossy().to_string(),
            "-map".to_string(),
            "0".to_string(),
            "-c".to_string(),
            "copy".to_string(),
            final_str.clone(),
        ];
        prepare_output_args(&mut merge_args, &final_str);
        let tracked_id = crate::media::command_log::start_command(
            &format!("Merge Segments ({} clips)", segments.len()),
            &ffmpeg_bin.to_string_lossy(),
            &merge_args,
            Some(final_str.clone()),
        );
        let res = match cmd.args(&merge_args).output() {
            Ok(o) => o,
            Err(e) => {
                let _ = std::fs::remove_file(concat_list_file);
                let err_msg = format!("Merge failed: {}", e);
                crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
                return Err(err_msg);
            }
        };

        let _ = std::fs::remove_file(concat_list_file);
        if settings.multi_cut_mode == "merge" {
            for f in temp_files {
                let _ = std::fs::remove_file(f);
            }
        }

        if !res.status.success() {
            let _ = std::fs::remove_file(&final_str);
            let err_msg = clean_ffmpeg_error(&String::from_utf8_lossy(&res.stderr));
            crate::media::command_log::fail_command(&tracked_id, &err_msg, None);
            return Err(err_msg);
        }
        crate::media::command_log::complete_command(
            &tracked_id,
            Some(format!("Merged into {}", final_str)),
        );
        created_files.push(final_str);
    }

    progress_cb(100.0);
    Ok(created_files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{ExportSettings, Segment, VideoMetadata};
    use std::path::PathBuf;

    fn get_or_create_test_video() -> PathBuf {
        static TEST_VIDEO_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = TEST_VIDEO_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let temp_dir = std::env::temp_dir();
        let test_path = temp_dir.join("hybridcut_unit_test.mp4");
        if test_path.exists() {
            return test_path;
        }

        let ffmpeg_bin = get_ffmpeg_path();
        let mut cmd = Command::new(&ffmpeg_bin);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let status = cmd
            .args([
                "-y",
                "-f", "lavfi", "-i", "testsrc=duration=10:size=640x360:rate=30",
                "-f", "lavfi", "-i", "sine=frequency=1000:duration=10",
                "-g", "60",
                "-c:v", "libx264",
                "-c:a", "aac",
                &test_path.to_string_lossy(),
            ])
            .status()
            .expect("Failed to create test video");

        assert!(status.success(), "Failed to create test video with ffmpeg");
        test_path
    }

    #[test]
    fn speed_filters_keep_the_voice_and_the_frame_rate() {
        assert_eq!(tempo_filter(1.5), "atempo=1.500000");
        assert_eq!(tempo_filter(5.0), "atempo=2,atempo=2,atempo=1.250000");
        assert_eq!(tempo_filter(0.2), "atempo=0.5,atempo=0.5,atempo=0.800000");
        assert_eq!(frame_rate_text(29.97), "30000/1001");
        assert_eq!(frame_rate_text(23.976), "24000/1001");
        assert_eq!(frame_rate_text(25.0), "25");
    }

    #[test]
    fn zoom_shows_only_the_chosen_area() {
        let mut meta = VideoMetadata { width: 1920, height: 1080, ..Default::default() };
        let zoom = crate::state::ClipZoom { x: 1.0, y: 0.0, width: 2.0 / 3.0, height: 2.0 / 3.0 };
        assert_eq!(
            zoom_filter(zoom, &meta),
            "crop=1280:720:640:0,scale=1920:1080:flags=lanczos,setsar=sar*1382400/1382400:max=1000"
        );
        meta.rotation = -90;
        assert!(zoom_filter(zoom, &meta).starts_with("crop=720:1280:360:0,scale=1080:1920:"));
        meta.rotation = 0;
        let square = crate::state::ClipZoom { x: 0.0, y: 0.0, width: 0.28125, height: 0.5 };
        assert_eq!(
            zoom_filter(square, &meta),
            "crop=960:540:0:0,scale=1920:1080:flags=lanczos,setsar=sar*1036800/1036800:max=1000"
        );
        let wider = crate::state::ClipZoom { x: 0.75, y: 0.75, width: 0.25, height: 0.25 }.to_scale(2.0);
        assert_eq!((wider.x, wider.y), (0.5, 0.5));
    }

    #[test]
    fn a_zoomed_clip_joins_the_others() {
        let test_video = get_or_create_test_video();
        let source = test_video.to_string_lossy().to_string();
        let meta = crate::components::modals::batch_modal::probe_metadata(&source).unwrap();
        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.multi_cut_mode = "merge".to_string();
        settings.output_dir = std::env::temp_dir().to_string_lossy().to_string();
        settings.save_in_source_dir = false;
        settings.output_filename_pattern = format!("test_zoom_{}", std::process::id());
        let first = Segment::new("seg-1", "Clip 1", 1.0, 3.0, "#14b8a6");
        let mut second = Segment::new("seg-2", "Clip 2", 4.0, 6.0, "#14b8a6");
        second.zoom = Some(crate::state::ClipZoom { x: 0.1, y: 0.2, width: 0.3, height: 0.7 });
        let created = execute_cut_job(&settings, &source, &[first, second], &meta, |_| {}).unwrap();
        let joined = crate::components::modals::batch_modal::probe_metadata(&created[0]).unwrap();
        let _ = std::fs::remove_file(&created[0]);
        assert_eq!((created.len(), joined.width, joined.height), (1, meta.width, meta.height));
        assert!((joined.duration - 4.0).abs() < 0.1, "the file is {} seconds long", joined.duration);
    }

    #[test]
    fn only_the_chosen_area_is_blurred() {
        let test_video = get_or_create_test_video();
        let source = test_video.to_string_lossy().to_string();
        let meta = crate::components::modals::batch_modal::probe_metadata(&source).unwrap();
        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.multi_cut_mode = "merge".to_string();
        settings.output_dir = std::env::temp_dir().to_string_lossy().to_string();
        settings.save_in_source_dir = false;
        settings.output_filename_pattern = format!("test_blur_{}", std::process::id());
        let first = Segment::new("seg-1", "Clip 1", 1.0, 3.0, "#14b8a6");
        let mut second = Segment::new("seg-2", "Clip 2", 4.0, 6.0, "#14b8a6");
        let corner = crate::state::BlurArea { x: 0.8, y: 0.7, width: 0.2, height: 0.3 };
        let thin = crate::state::BlurArea { x: 0.1, y: 0.1, width: 0.5, height: 0.01 };
        second.blur = Some(crate::state::ClipBlur { strength: 60.0, areas: vec![corner, thin] });
        second.zoom = Some(crate::state::ClipZoom { x: 0.1, y: 0.2, width: 0.7, height: 0.7 });
        let created = execute_cut_job(&settings, &source, &[first, second], &meta, |_| {}).unwrap();
        let joined = crate::components::modals::batch_modal::probe_metadata(&created[0]).unwrap();
        let _ = std::fs::remove_file(&created[0]);
        assert_eq!((created.len(), joined.width, joined.height), (1, meta.width, meta.height));
        assert!((joined.duration - 4.0).abs() < 0.1, "the file is {} seconds long", joined.duration);
        for (source, expected) in [("yuvj420p", "yuv420p"), ("p010le", "yuv420p10le"), ("yuv422p10le", "yuv422p10le"), ("bgra", "gbrp"), ("", "yuv420p")] {
            assert_eq!(blur_pix_fmt(source), expected);
        }
    }

    #[test]
    fn the_overlay_lands_where_it_was_placed() {
        let folder = std::env::temp_dir().join(format!("it's a [test], {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let picture = folder.join("overlay.png");
        let test_video = get_or_create_test_video();
        let source = test_video.to_string_lossy().to_string();
        let meta = crate::components::modals::batch_modal::probe_metadata(&source).unwrap();
        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.multi_cut_mode = "merge".to_string();
        settings.output_dir = folder.to_string_lossy().to_string();
        settings.save_in_source_dir = false;
        settings.rotate_deg = 90;
        settings.flip = "horizontal".to_string();
        settings.aspect_ratio_crop = "1:1".to_string();
        settings.crop_position = 80.0;
        let frame = output_frame(&settings, &meta);
        let (width, height) = (frame.width as u32, frame.height as u32);
        assert_eq!(width, height);
        let mut drawn = image::RgbaImage::new(width, height);
        let block = |x: u32, y: u32| (width / 4..width / 2).contains(&x) && (height / 2..height * 5 / 8).contains(&y);
        for (x, y, pixel) in drawn.enumerate_pixels_mut() {
            *pixel = image::Rgba(if block(x, y) { [255, 0, 0, 255] } else { [0, 0, 0, 0] });
        }
        drawn.save(&picture).unwrap();
        let first = Segment::new("seg-1", "Clip 1", 1.0, 3.0, "#14b8a6");
        let mut second = Segment::new("seg-2", "Clip 2", 4.0, 6.0, "#14b8a6");
        second.overlay = vec![crate::state::OverlayItem { text: "Hello".to_string(), ..Default::default() }];
        assert!(execute_cut_job(&settings, &source, &[second.clone()], &meta, |_| {}).is_err());
        second.overlay_layers = Some(vec![crate::state::OverlayLayer { path: picture.to_string_lossy().to_string(), video: None }]);
        let created = execute_cut_job(&settings, &source, &[first, second], &meta, |_| {}).unwrap();
        let still = folder.join("still.png");
        let mut red = Vec::new();
        for time in ["1", "2.02", "3.9"] {
            let taken = Command::new(get_ffmpeg_path())
                .args(["-v", "error", "-y", "-ss", time, "-i", &created[0], "-frames:v", "1"])
                .arg(&still)
                .status()
                .unwrap();
            assert!(taken.success());
            let shown = image::open(&still).unwrap().to_rgb8();
            assert_eq!(shown.dimensions(), (width, height));
            let is_red = |x: u32, y: u32| matches!(shown.get_pixel(x, y).0, [r, g, b] if r > 235 && g < 25 && b < 25);
            red.push([
                is_red(width / 4 + 3, height / 2 + 3),
                is_red(width / 2 - 4, height * 5 / 8 - 4),
                is_red(width / 4 - 4, height / 2 + 3) && is_red(width / 2 + 3, height / 2 + 3),
            ]);
        }
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(red[0][..2], [false, false]);
        assert_eq!(red[1..], [[true, true, false], [true, true, false]]);
    }

    fn flashes_and_beeps(file: &str, x: u32, y: u32, fps: usize) -> (Vec<f64>, Vec<f64>, f32) {
        let read = |args: &[&str]| {
            let out = Command::new(get_ffmpeg_path()).args(["-v", "error", "-i", file]).args(args).arg("-").output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            out.stdout
        };
        let starts = |on: Vec<bool>, step: f64, gap: usize| {
            let mut last = usize::MAX;
            let mut found = Vec::new();
            for (i, _) in on.iter().enumerate().filter(|(_, on)| **on) {
                if last == usize::MAX || i - last > gap {
                    found.push(i as f64 * step);
                }
                last = i;
            }
            found
        };
        let light = read(&["-vf", &format!("crop=2:2:{x}:{y},scale=1:1,format=gray"), "-fps_mode", "passthrough", "-f", "rawvideo"]);
        let sound = |filter: &str| -> Vec<f32> {
            read(&["-map", "0:a:0", "-af", &format!("aresample=async=1:first_pts=0,{filter}"), "-ac", "1", "-ar", "48000", "-f", "f32le"])
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect()
        };
        let peak = |samples: &[f32]| samples.iter().fold(0.0f32, |most, v| most.max(v.abs()));
        let beeps = sound("highpass=f=1500:p=2,highpass=f=1500:p=2").chunks(240).map(|c| peak(c) > 0.15).collect();
        let hum = peak(&sound("lowpass=f=400:p=2,lowpass=f=400:p=2")[24000..]);
        (starts(light.iter().map(|l| *l > 150).collect(), 1.0 / fps as f64, 3), starts(beeps, 0.005, 20), hum)
    }

    #[test]
    fn the_added_video_stays_in_time() {
        use crate::state::{OverlayLayer, OverlayVideo};
        let folder = std::env::temp_dir().join(format!("added video, {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = |name: &str| folder.join(name).to_string_lossy().to_string();
        let make = |args: &[&str]| assert!(Command::new(get_ffmpeg_path()).args(["-v", "error", "-y"]).args(args).status().unwrap().success());
        let (main, silent, cam, turned) = (file("main.mp4"), file("silent.mp4"), file("my cam's.mkv"), file("turned.mp4"));
        make(&["-f", "lavfi", "-i", "color=c=0x203040:s=640x360:r=30:d=24", "-f", "lavfi", "-i", "sine=f=200:r=48000:d=24", "-af", "volume=2,aformat=channel_layouts=stereo", "-c:v", "libx264", "-g", "90", "-pix_fmt", "yuv420p", "-c:a", "aac", &main]);
        make(&["-i", &main, "-an", "-c", "copy", &silent]);
        make(&["-f", "lavfi", "-i", "color=c=black:s=320x240:r=30:d=20,drawbox=w=160:h=120:c=white:t=fill:enable='lt(mod(t,2),0.0999)'", "-f", "lavfi", "-i", "aevalsrc='if(lt(mod(t,2),0.1),0.8*sin(2*PI*3000*t),0)':s=44100:d=20", "-c:v", "libx264", "-g", "250", "-pix_fmt", "yuv420p", "-c:a", "aac", &cam]);
        make(&["-display_rotation", "90", "-i", &cam, "-c", "copy", &turned]);
        let probe = |path: &str| crate::components::modals::batch_modal::probe_metadata(path).unwrap();
        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.multi_cut_mode = "merge".to_string();
        settings.output_dir = folder.to_string_lossy().to_string();
        settings.save_in_source_dir = false;
        let clip = |start: f64, end: f64, path: &str, start_at: f64| {
            let mut seg = Segment::new("seg", "Clip", start, end, "#14b8a6");
            let info = probe(path);
            let side = info.rotation.rem_euclid(180) == 90;
            seg.overlay = vec![crate::state::OverlayItem { text: "Hello".to_string(), ..Default::default() }];
            seg.overlay_layers = Some(vec![OverlayLayer {
                path: path.to_string(),
                video: Some(OverlayVideo {
                    start_at,
                    left: 40,
                    top: 20,
                    width: if side { 120 } else { 160 },
                    height: if side { 160 } else { 120 },
                    opacity: 100.0,
                    turned: info.rotation.rem_euclid(360),
                    sound: true,
                }),
            }]);
            seg
        };
        let near = |found: &[f64], wanted: &[f64], by: f64| found.len() == wanted.len() && found.iter().zip(wanted).all(|(a, b)| (a - b).abs() <= by);
        let check = |name: &str, source: &str, segments: &[Segment], spot: (u32, u32), wanted: &[f64], hum: bool| {
            let created = execute_cut_job(&settings, source, segments, &probe(source), |_| {}).unwrap();
            let (flashes, beeps, level) = flashes_and_beeps(&created[0], spot.0, spot.1, 30);
            assert!(near(&flashes, wanted, 0.04), "{name}: the flashes are at {flashes:?}");
            assert!(near(&beeps, wanted, 0.045 + 0.02 * segments.len() as f64), "{name}: the beeps are at {beeps:?}");
            assert_eq!(level > 0.1, hum, "{name}: the main sound is at {level}");
        };
        let plain = |start: f64, end: f64| Segment::new("plain", "Plain", start, end, "#14b8a6");
        check("one clip", &main, &[clip(10.5, 18.0, &cam, 3.0)], (60, 40), &[0.5, 2.5, 4.5, 6.5], true);
        check("begins later", &main, &[clip(2.0, 8.0, &cam, 5.0)], (60, 40), &[3.0, 5.0], true);
        check("began before", &main, &[clip(0.0, 5.0, &cam, -1.0)], (60, 40), &[1.0, 3.0], true);
        check("joined", &main, &[plain(1.0, 4.0), clip(12.0, 15.0, &cam, 3.0), clip(6.0, 8.0, &cam, 3.0)], (60, 40), &[4.0, 7.0], true);
        check("no sound", &silent, &[plain(1.0, 4.0), clip(12.0, 15.0, &cam, 3.0)], (60, 40), &[4.0], false);
        let mut muted = clip(10.5, 14.0, &cam, 3.0);
        muted.audio_muted = true;
        check("muted clip", &main, &[muted], (60, 40), &[0.5, 2.5], false);
        let mut fast = clip(10.5, 18.5, &cam, 3.0);
        fast.speed = 2.0;
        check("twice as fast", &main, &[fast.clone()], (60, 40), &[0.25, 1.25, 2.25, 3.25], true);
        fast.start = 1.0;
        fast.end = 9.0;
        check("fast and later", &silent, &[fast], (60, 40), &[1.0, 2.0, 3.0], false);
        check("turned", &main, &[clip(10.5, 13.0, &turned, 3.0)], (60, 160), &[0.5], true);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_sound_fade_ends_with_the_clip() {
        let folder = std::env::temp_dir().join(format!("sound fade {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let main = folder.join("main.mp4").to_string_lossy().to_string();
        let made = Command::new(get_ffmpeg_path())
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=s=320x180:r=30:d=24", "-f", "lavfi", "-i", "sine=f=400:r=48000:d=24"])
            .args(["-af", "volume=4", "-c:v", "libx264", "-g", "90", "-pix_fmt", "yuv420p", "-c:a", "aac", &main])
            .status()
            .unwrap();
        assert!(made.success());
        let metadata = crate::components::modals::batch_modal::probe_metadata(&main).unwrap();
        for mode in ["fast", "smart", "accurate"] {
            for speed in [1.0, 2.0] {
                let mut settings = ExportSettings::default();
                settings.mode = mode.to_string();
                settings.audio_fade_ms = 500;
                settings.output_dir = folder.to_string_lossy().to_string();
                settings.save_in_source_dir = false;
                let mut clip = Segment::new("clip", "Clip", 10.6, 16.6, "#14b8a6");
                clip.speed = speed;
                let created = execute_cut_job(&settings, &main, &[clip], &metadata, |_| {}).unwrap();
                let out = Command::new(get_ffmpeg_path())
                    .args(["-v", "error", "-i", &created[0], "-map", "0:a:0", "-ac", "1", "-ar", "48000", "-f", "f32le", "-"])
                    .output()
                    .unwrap();
                let sound: Vec<f32> = out.stdout.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
                let peak = |from: f64, to: f64| {
                    let at = |t: f64| ((t * 48000.0) as usize).min(sound.len());
                    sound[at(from)..at(to)].iter().fold(0.0f32, |most, v| most.max(v.abs()))
                };
                let length = sound.len() as f64 / 48000.0;
                let name = format!("{mode} {speed}x, {length:.2} s");
                assert!(peak(0.0, 0.05) < 0.1, "{name}: loud start");
                assert!(peak(0.7, 0.8) > 0.3, "{name}: quiet after the fade in");
                assert!(peak(length - 0.8, length - 0.7) > 0.3, "{name}: silent before the end");
                assert!(peak(length - 0.04, length) < 0.1, "{name}: loud end");
            }
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn white_text_has_normal_brightness_in_hdr() {
        use crate::media::video_colors::{Hdr, VideoColors};
        let picture = std::env::temp_dir().join(format!("overlay_white_{}.png", std::process::id()));
        image::RgbaImage::from_pixel(64, 64, image::Rgba([255; 4])).save(&picture).unwrap();
        for (hdr, matrix, pix_fmt, expected) in [
            (Some(Hdr::Pq), "bt2020", "yuv420p10le", 573),
            (Some(Hdr::Hlg), "bt2020", "yuv420p10le", 721),
            (None, "bt709", "yuv420p10le", 940),
            (None, "auto", "yuv422p10le", 940),
            (None, "bt709", "gbrp10le", 940),
        ] {
            let colors = VideoColors { matrix, tagged: true, hdr, rgb: false, full_range: false };
            let layers = [crate::state::OverlayLayer { path: picture.to_string_lossy().to_string(), video: None }];
            let filter = overlay_filter(&layers, &colors, pix_fmt, FilterClock { origin: 0.0, start: 0.0, end: 1.0, speed: 1.0 });
            let source = format!("color=black:s=64x64:r=1:d=1,format={}", if pix_fmt.starts_with("gbrp") { "yuv444p10le" } else { pix_fmt });
            let out = Command::new(get_ffmpeg_path())
                .args(["-v", "error", "-f", "lavfi", "-i", &source, "-vf", &filter, "-frames:v", "1", "-f", "rawvideo", "-"])
                .output()
                .unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            let light = u16::from_le_bytes([out.stdout[4160], out.stdout[4161]]) as i32;
            assert!((light - expected).abs() <= 4, "{hdr:?} {matrix} {pix_fmt}: {light} instead of {expected}");
        }
        let _ = std::fs::remove_file(&picture);
    }

    #[test]
    fn copied_pictures_are_found() {
        let every_fifth: Vec<f64> = (0..60).filter(|i| i % 5 != 3).map(|i| i as f64 / 30.0).collect();
        match find_copies(&every_fifth, 60, 1.0 / 30.0) {
            Copies::EvenlySpaced(spacing) => assert!((spacing - 1.0 / 24.0).abs() < 0.0005, "{spacing}"),
            other => panic!("{other:?}"),
        }
        let all: Vec<f64> = (0..60).map(|i| i as f64 / 30.0).collect();
        assert_eq!(find_copies(&all, 60, 1.0 / 30.0), Copies::None);
        let with_a_pause: Vec<f64> = (0..90).filter(|i| *i < 30 || *i > 60 || i % 3 == 0).map(|i| i as f64 / 30.0).collect();
        assert_eq!(find_copies(&with_a_pause, 90, 1.0 / 30.0), Copies::Irregular);
    }

    #[test]
    fn a_faster_clip_is_shorter() {
        let test_video = get_or_create_test_video();
        let source = test_video.to_string_lossy().to_string();
        let meta = crate::components::modals::batch_modal::probe_metadata(&source).unwrap();
        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.output_dir = std::env::temp_dir().to_string_lossy().to_string();
        settings.save_in_source_dir = false;
        settings.output_filename_pattern = format!("test_speed_{}", std::process::id());
        let mut clip = Segment::new("seg-1", "Clip 1", 1.0, 9.0, "#14b8a6");
        for (speed, smooth, expected) in [(4.0, false, 2.0), (4.0, true, 2.0), (1.25, true, 6.4), (0.5, true, 16.0)] {
            clip.speed = speed;
            clip.smooth = smooth;
            let created = execute_cut_job(&settings, &source, &[clip.clone()], &meta, |_| {}).unwrap();
            let length = crate::media::probe::probe_video(&created[0]).unwrap().duration;
            let _ = std::fs::remove_file(&created[0]);
            assert!((length - expected).abs() < 0.1, "{speed}x: the clip is {length} seconds long");
        }
    }

    #[test]
    fn test_smart_decode_anchor_and_interior_keyframes() {
        let test_video = get_or_create_test_video();
        let test_video_str = test_video.to_string_lossy();
        let meta = VideoMetadata {
            file_path: test_video_str.to_string(),
            duration: 10.0,
            fps: 30.0,
            video_codec: "h264".to_string(),
            audio_codec: "aac".to_string(),
            has_audio: true,
            keyframes: Vec::new(),
            ..Default::default()
        };

        let anchor_1_5 = get_smart_decode_anchor(&test_video_str, 1.5, &meta);
        assert!((anchor_1_5 - 0.0).abs() < 0.05, "Anchor for 1.5s should be 0.0s, got {}", anchor_1_5);

        let anchor_3_5 = get_smart_decode_anchor(&test_video_str, 3.5, &meta);
        assert!((anchor_3_5 - 2.0).abs() < 0.05, "Anchor for 3.5s should be 2.0s, got {}", anchor_3_5);

        let interior = find_interior_keyframes(&test_video_str, 1.5, 7.2, &meta);
        assert!(!interior.is_empty(), "Should find interior keyframes between 1.5 and 7.2");
        assert!(interior.iter().any(|&k| (k - 2.0).abs() < 0.05), "Should contain 2.0s keyframe");
        assert!(interior.iter().any(|&k| (k - 4.0).abs() < 0.05), "Should contain 4.0s keyframe");
        assert!(interior.iter().any(|&k| (k - 6.0).abs() < 0.05), "Should contain 6.0s keyframe");
        assert!(!are_smart_boundaries_safe(&test_video_str, 1.5, 7.2, &meta));
        assert!(are_smart_boundaries_safe(&test_video_str, 2.0, 6.0, &meta));
    }

    #[test]
    fn test_smart_keeps_the_start_of_mkv() {
        let source = std::env::temp_dir().join(format!("hybridcut_mkv_start_{}.mkv", std::process::id()));
        let made = Command::new(get_ffmpeg_path())
            .args(["-y", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=30000/1001:d=6"])
            .args(["-c:v", "libx264", "-preset", "fast", "-g", "48", "-sc_threshold", "0", "-pix_fmt", "yuv420p"])
            .arg(&source)
            .status();
        if !made.map(|s| s.success()).unwrap_or(false) {
            return;
        }
        let fps = 30000.0 / 1001.0;
        let mut meta = VideoMetadata::default();
        meta.fps = fps;
        meta.duration = 6.0;
        meta.video_codec = "h264".to_string();
        let plan = plan_smart_export(&source.to_string_lossy(), 0.0, 101.0 / fps, &meta);
        let mid = plan.mid.expect("the start is copied");
        let copied = source.with_extension("copied.mkv");
        let _ = Command::new(get_ffmpeg_path())
            .args(["-y", "-v", "error", "-copyts", "-i"])
            .arg(&source)
            .args(["-an", "-c:v", "copy", "-bsf:v", &mid.bsf_arg])
            .arg(&copied)
            .status();
        let counted = Command::new(crate::media::probe::get_ffprobe_path())
            .args(["-v", "error", "-count_frames", "-select_streams", "v:0"])
            .args(["-show_entries", "stream=nb_read_frames", "-of", "csv=p=0"])
            .arg(&copied)
            .output()
            .unwrap();
        let _ = std::fs::remove_file(&source);
        let _ = std::fs::remove_file(&copied);
        let frames: u32 = String::from_utf8_lossy(&counted.stdout).trim().parse().unwrap_or(0);
        assert!(frames >= 90, "only {} frames were copied", frames);
    }

    #[test]
    fn test_smart_export_audio_video_sync() {
        let test_video = get_or_create_test_video();
        let test_video_str = test_video.to_string_lossy();
        let meta = VideoMetadata {
            file_path: test_video_str.to_string(),
            file_name: "hybridcut_unit_test.mp4".to_string(),
            duration: 10.0,
            fps: 30.0,
            video_codec: "h264".to_string(),
            audio_codec: "aac".to_string(),
            has_audio: true,
            keyframes: Vec::new(),
            ..Default::default()
        };

        let out_dir = std::env::temp_dir().to_string_lossy().to_string();
        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.output_dir = out_dir;
        settings.output_filename_pattern = "test_smart_out_{index}".to_string();
        settings.output_container = "mp4".to_string();

        let segments = vec![Segment::new("seg-1", "Clip 1", 1.5, 7.2, "#14b8a6")];

        let created = execute_cut_job(&settings, &test_video_str, &segments, &meta, |_| {})
            .expect("Smart export failed");

        assert_eq!(created.len(), 1);
        let out_file = &created[0];
        assert!(std::path::Path::new(out_file).exists());

        let ffprobe_bin = crate::media::probe::get_ffprobe_path();

        let v_out = Command::new(&ffprobe_bin)
            .args([
                "-v", "error",
                "-select_streams", "v:0",
                "-show_entries", "packet=pts_time",
                "-read_intervals", "%+0.1",
                "-of", "csv=p=0",
                out_file,
            ])
            .output()
            .expect("ffprobe video check failed");
        let v_pts_str = String::from_utf8_lossy(&v_out.stdout);
        let first_v_pts: f64 = v_pts_str.lines().next().and_then(|l| l.trim().parse().ok()).unwrap_or(-999.0);
        assert!((first_v_pts - 0.0).abs() < 0.05, "First video packet PTS should be 0.000s, got {}", first_v_pts);

        let a_out = Command::new(&ffprobe_bin)
            .args([
                "-v", "error",
                "-select_streams", "a:0",
                "-show_entries", "packet=pts_time",
                "-read_intervals", "%+0.1",
                "-of", "csv=p=0",
                out_file,
            ])
            .output()
            .expect("ffprobe audio check failed");
        let a_pts_str = String::from_utf8_lossy(&a_out.stdout);
        let first_a_pts: f64 = a_pts_str.lines().next().and_then(|l| l.trim().parse().ok()).unwrap_or(-999.0);
        assert!((first_a_pts - 0.0).abs() < 0.05, "First audio packet PTS should be 0.000s, got {}", first_a_pts);

        let _ = std::fs::remove_file(out_file);
    }

    #[test]
    fn test_smart_export_single_gop_sync() {
        let test_video = get_or_create_test_video();
        let test_video_str = test_video.to_string_lossy();
        let meta = VideoMetadata {
            file_path: test_video_str.to_string(),
            file_name: "hybridcut_unit_test.mp4".to_string(),
            duration: 10.0,
            fps: 30.0,
            video_codec: "h264".to_string(),
            audio_codec: "aac".to_string(),
            has_audio: true,
            keyframes: Vec::new(),
            ..Default::default()
        };

        let out_dir = std::env::temp_dir().to_string_lossy().to_string();
        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.output_dir = out_dir;
        settings.output_filename_pattern = "test_single_gop_{index}".to_string();
        settings.output_container = "mp4".to_string();

        let segments = vec![Segment::new("seg-short", "Short Clip", 1.2, 1.8, "#14b8a6")];

        let created = execute_cut_job(&settings, &test_video_str, &segments, &meta, |_| {})
            .expect("Single GOP smart export failed");

        assert_eq!(created.len(), 1);
        let out_file = &created[0];
        assert!(std::path::Path::new(out_file).exists());

        let ffprobe_bin = crate::media::probe::get_ffprobe_path();

        let v_out = Command::new(&ffprobe_bin)
            .args([
                "-v", "error",
                "-select_streams", "v:0",
                "-show_entries", "packet=pts_time",
                "-read_intervals", "%+0.1",
                "-of", "csv=p=0",
                out_file,
            ])
            .output()
            .expect("ffprobe video check failed");
        let v_pts_str = String::from_utf8_lossy(&v_out.stdout);
        let first_v_pts: f64 = v_pts_str.lines().next().and_then(|l| l.trim().parse().ok()).unwrap_or(-999.0);
        assert!((first_v_pts - 0.0).abs() < 0.05, "First video packet PTS should be 0.000s, got {}", first_v_pts);

        let a_out = Command::new(&ffprobe_bin)
            .args([
                "-v", "error",
                "-select_streams", "a:0",
                "-show_entries", "packet=pts_time",
                "-read_intervals", "%+0.1",
                "-of", "csv=p=0",
                out_file,
            ])
            .output()
            .expect("ffprobe audio check failed");
        let a_pts_str = String::from_utf8_lossy(&a_out.stdout);
        let first_a_pts: f64 = a_pts_str.lines().next().and_then(|l| l.trim().parse().ok()).unwrap_or(-999.0);
        assert!((first_a_pts - 0.0).abs() < 0.05, "First audio packet PTS should be 0.000s, got {}", first_a_pts);

        let _ = std::fs::remove_file(out_file);
    }

    #[test]
    fn test_smart_export_open_gop_hevc_exact_frames() {
        let temp_dir = std::env::temp_dir();
        let hevc_src = temp_dir.join("hybridcut_unit_test_hevc.mp4");
        let ffmpeg_bin = get_ffmpeg_path();

        let status = Command::new(&ffmpeg_bin)
            .args([
                "-y",
                "-f", "lavfi", "-i", "testsrc2=duration=8:size=320x240:rate=30",
                "-c:v", "libx265",
                "-preset", "ultrafast",
                "-x265-params", "keyint=60:min-keyint=60:bframes=4:log-level=error",
                &hevc_src.to_string_lossy(),
            ])
            .status()
            .expect("Failed to create HEVC test video");
        assert!(status.success());

        let hevc_src_str = hevc_src.to_string_lossy().to_string();
        let meta = VideoMetadata {
            file_path: hevc_src_str.clone(),
            file_name: "hybridcut_unit_test_hevc.mp4".to_string(),
            duration: 8.0,
            fps: 30.0,
            video_codec: "hevc".to_string(),
            has_audio: false,
            keyframes: Vec::new(),
            ..Default::default()
        };

        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.audio_action = "mute".to_string();
        settings.output_dir = temp_dir.to_string_lossy().to_string();
        settings.output_filename_pattern = "test_hevc_smart_out_{index}".to_string();
        settings.output_container = "mp4".to_string();

        let segments = vec![Segment::new("seg-hevc", "HEVC Clip", 2.1, 7.0, "#14b8a6")];
        let created = execute_cut_job(&settings, &hevc_src_str, &segments, &meta, |_| {})
            .expect("HEVC Open-GOP smart export failed");
        let out_file = &created[0];

        let decode_out = Command::new(&ffmpeg_bin)
            .args(["-v", "warning", "-i", out_file, "-f", "framecrc", "-"])
            .output()
            .expect("Failed to decode HEVC smart export output");
        let stderr_str = String::from_utf8_lossy(&decode_out.stderr);
        assert!(
            stderr_str.trim().is_empty(),
            "Expected zero decoder warnings on Open-GOP HEVC smart export, got: {}",
            stderr_str
        );
        let frame_count = String::from_utf8_lossy(&decode_out.stdout)
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .count();
        assert_eq!(frame_count, 147, "Expected exactly 147 frames for 2.1s..7.0s @ 30fps, got {}", frame_count);

        let _ = std::fs::remove_file(out_file);
        let _ = std::fs::remove_file(hevc_src);
    }

    #[test]
    fn test_smart_export_non_round_keyframe_first_frame_accuracy() {
        let temp_dir = std::env::temp_dir();
        let g50_src = temp_dir.join("hybridcut_unit_test_g50.mp4");
        let ffmpeg_bin = get_ffmpeg_path();

        let status = Command::new(&ffmpeg_bin)
            .args([
                "-y",
                "-f", "lavfi", "-i", "testsrc2=duration=7:size=320x240:rate=30",
                "-c:v", "libx264",
                "-preset", "ultrafast",
                "-g", "50",
                "-sc_threshold", "0",
                &g50_src.to_string_lossy(),
            ])
            .status()
            .expect("Failed to create g50 test video");
        assert!(status.success());

        let g50_src_str = g50_src.to_string_lossy().to_string();
        let meta = VideoMetadata {
            file_path: g50_src_str.clone(),
            file_name: "hybridcut_unit_test_g50.mp4".to_string(),
            duration: 7.0,
            fps: 30.0,
            video_codec: "h264".to_string(),
            has_audio: false,
            keyframes: Vec::new(),
            ..Default::default()
        };

        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.audio_action = "mute".to_string();
        settings.output_dir = temp_dir.to_string_lossy().to_string();
        settings.output_filename_pattern = "test_g50_smart_out_{index}".to_string();
        settings.output_container = "mp4".to_string();

        let segments = vec![Segment::new("seg-g50", "G50 Clip", 2.0, 5.5, "#14b8a6")];
        let created = execute_cut_job(&settings, &g50_src_str, &segments, &meta, |_| {})
            .expect("G50 smart export failed");
        let out_file = &created[0];

        let decode_out = Command::new(&ffmpeg_bin)
            .args(["-v", "warning", "-i", out_file, "-f", "framecrc", "-"])
            .output()
            .expect("Failed to decode G50 smart export output");
        let frame_count = String::from_utf8_lossy(&decode_out.stdout)
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .count();
        assert_eq!(frame_count, 105, "Expected 105 frames (no dropped first frame at 2.0s), got {}", frame_count);

        let _ = std::fs::remove_file(out_file);
        let _ = std::fs::remove_file(g50_src);
    }

    #[test]
    fn test_parse_cropdetect_output_black_borders() {
        let sample_output = r#"
[Parsed_cropdetect_0 @ 000001f3c3a9d080] x1:0 x2:1919 y1:130 y2:949 w:1920 h:820 x:0 y:130 pts:1200 t:0.040000 crop=1920:820:0:130
[Parsed_cropdetect_0 @ 000001f3c3a9d080] x1:0 x2:1919 y1:140 y2:939 w:1920 h:800 x:0 y:140 pts:2400 t:0.080000 crop=1920:800:0:140
"#;
        let crop = parse_cropdetect_output(sample_output, 1920, 1080).expect("Should detect black borders");
        assert!((crop.x - 0.0).abs() < 1e-4);
        assert!((crop.y - (140.0 / 1080.0)).abs() < 1e-4);
        assert!((crop.width - 1.0).abs() < 1e-4);
        assert!((crop.height - (800.0 / 1080.0)).abs() < 1e-4);
    }

    #[test]
    fn test_parse_cropdetect_output_no_crop() {
        let sample_output = r#"
[Parsed_cropdetect_0 @ 000001f3c3a9d080] x1:0 x2:1919 y1:0 y2:1079 w:1920 h:1080 x:0 y:0 pts:1200 t:0.040000 crop=1920:1080:0:0
"#;
        let crop = parse_cropdetect_output(sample_output, 1920, 1080);
        assert!(crop.is_none(), "When crop matches dimensions, no black borders are present");
    }

    #[test]
    fn test_parse_cropdetect_output_negligible_border_rejected() {
        let sample_output = r#"
[Parsed_cropdetect_0 @ 000001f3c3a9d080] crop=1920:1072:0:4
"#;
        let crop = parse_cropdetect_output(sample_output, 1920, 1080);
        assert!(crop.is_none(), "Negligible border <= 16px should be rejected as original frame");
    }

    #[test]
    fn test_parse_cropdetect_output_dark_frame_rejected() {
        let sample_output = r#"
[Parsed_cropdetect_0 @ 000001f3c3a9d080] crop=112:80:904:500
"#;
        let crop = parse_cropdetect_output(sample_output, 1920, 1080);
        assert!(crop.is_none(), "Tiny slivers from dark scenes should be rejected");
    }

    #[test]
    fn test_parse_cropdetect_output_pure_black_rejected() {
        let sample_output = r#"
[Parsed_cropdetect_0 @ 000001f3c3a9d080] crop=-1904:-1072:1914:1078
"#;
        let crop = parse_cropdetect_output(sample_output, 1920, 1080);
        assert!(crop.is_none(), "Negative dimensions from black frames should be rejected");
    }

    #[test]
    fn test_smart_export_mkv_delayed_video_start_and_bframe_dts() {
        let temp_dir = std::env::temp_dir();
        let mkv_src = temp_dir.join("hybridcut_unit_test_delayed_v.mkv");
        let ffmpeg_bin = get_ffmpeg_path();

        let status = Command::new(&ffmpeg_bin)
            .args([
                "-y",
                "-f", "lavfi", "-i", "testsrc2=duration=6:size=320x240:rate=25",
                "-f", "lavfi", "-i", "sine=frequency=1000:duration=6",
                "-vf", "setpts=PTS+0.085/TB",
                "-c:v", "libx264",
                "-preset", "ultrafast",
                "-g", "50",
                "-bf", "2",
                "-sc_threshold", "0",
                "-c:a", "aac",
                &mkv_src.to_string_lossy(),
            ])
            .status()
            .expect("Failed to create delayed-video MKV test file");
        assert!(status.success());

        let mkv_src_str = mkv_src.to_string_lossy().to_string();
        let meta = VideoMetadata {
            file_path: mkv_src_str.clone(),
            file_name: "hybridcut_unit_test_delayed_v.mkv".to_string(),
            duration: 6.085,
            fps: 25.0,
            video_codec: "h264".to_string(),
            audio_codec: "aac".to_string(),
            has_audio: true,
            keyframes: Vec::new(),
            ..Default::default()
        };

        let plan = plan_smart_export(&mkv_src_str, 0.0, 4.5, &meta);
        assert!(
            plan.head.is_none(),
            "Cutting from 0.0s before a 0.085s first video packet must not schedule an empty head recode"
        );
        assert!(
            (plan.video_lead_in - (0.085 - file_start_time(&mkv_src_str))).abs() < 0.01,
            "Expected the picture ~0.085s after the start of the file, got {}",
            plan.video_lead_in
        );

        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.video_encoder = "libx264".to_string();
        settings.audio_action = "copy".to_string();
        settings.output_dir = temp_dir.to_string_lossy().to_string();
        settings.output_filename_pattern = "test_mkv_delayed_v_out_{index}".to_string();
        settings.output_container = "original".to_string();

        let segments = vec![Segment::new("seg-mkv", "MKV Clip", 0.0, 4.5, "#14b8a6")];
        let created = execute_cut_job(&settings, &mkv_src_str, &segments, &meta, |_| {})
            .expect("Smart export on MKV with delayed video start failed");
        let out_file = &created[0];

        let decode_out = Command::new(&ffmpeg_bin)
            .args(["-v", "error", "-i", out_file, "-map", "0:v:0", "-f", "framecrc", "-"])
            .output()
            .expect("Failed to decode MKV smart export output");
        let frame_count = String::from_utf8_lossy(&decode_out.stdout)
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .count();
        assert!(
            frame_count >= 108,
            "Expected >= 108 video frames (first GOP intact), got {}",
            frame_count
        );

        let _ = std::fs::remove_file(out_file);
        let _ = std::fs::remove_file(mkv_src);
    }

    #[test]
    fn test_clean_ffmpeg_error_banner_stripped() {
        let raw = r#"ffmpeg version n8.0-23-gd1f31a829d-20251022 Copyright (c) 2000-2025 the FFmpeg developers
  built with gcc 15.2.0 (crosstool-NG 1.28.0.1_403899e)
  configuration: --prefix=/ffbuild/prefix --pkg-config-flags=--static
  --enable-gpl --enable-version3
  libavutil      60.  8.100 / 60.  8.100
  libavcodec     62. 11.100 / 62. 11.100
  libavformat    62.  3.100 / 62.  3.100
  libavdevice    62.  1.100 / 62.  1.100
  libavfilter    11.  4.100 / 11.  4.100
  libswscale      9.  1.100 /  9.  1.100
  libswresample   6.  1.100 /  6.  1.100

[mp4 @ 00000253ff466980] Could not find tag for codec pcm_s16le in stream #1
Could not write header for output file #0: Invalid argument"#;

        let cleaned = clean_ffmpeg_error(raw);
        assert!(!cleaned.contains("ffmpeg version"));
        assert!(!cleaned.contains("built with"));
        assert!(!cleaned.contains("configuration:"));
        assert!(!cleaned.contains("libavcodec"));
        assert!(cleaned.contains("Could not find tag for codec pcm_s16le in stream #1"));
        assert!(cleaned.contains("Could not write header for output file #0: Invalid argument"));
    }

    #[test]
    fn every_encoder_gets_the_quality_it_understands() {
        let args = |encoder: &str, crf: u32| quality_args(encoder, crf).join(" ");
        assert_eq!(args("libx264", 21), "-crf 21");
        assert_eq!(args("libsvtav1", 21), "-crf 21");
        assert_eq!(args("hevc_nvenc", 21), "-cq 21");
        assert_eq!(args("h264_qsv", 21), "-global_quality 21");
        assert_eq!(args("hevc_qsv", 0), "-global_quality 1");
        assert_eq!(args("h264_amf", 21), "-rc cqp -qp_i 21 -qp_p 21 -qp_b 21");
        assert_eq!(args("hevc_amf", 21), "-rc cqp -qp_i 21 -qp_p 21");
        assert_eq!(args("av1_amf", 20), "-rc cqp -qp_i 90 -qp_p 90");
    }

    #[test]
    fn test_encoder_preset_args_are_encoder_specific() {
        assert_eq!(encoder_preset_args("libsvtav1", "fast"), vec!["-preset", "8"]);
        assert_eq!(encoder_preset_args("libx264", "fast"), vec!["-preset", "fast"]);
        assert_eq!(encoder_preset_args("libx265", "medium"), vec!["-preset", "medium"]);
        assert_eq!(encoder_preset_args("h264_nvenc", "fast"), vec!["-preset", "p3"]);
        assert_eq!(encoder_preset_args("hevc_nvenc", "p6"), vec!["-preset", "p6"]);
        assert_eq!(encoder_preset_args("h264_qsv", "ultrafast"), vec!["-preset", "veryfast"]);
        assert_eq!(encoder_preset_args("h264_amf", "fast"), vec!["-quality", "balanced"]);
        let vp9 = encoder_preset_args("libvpx-vp9", "fast");
        assert!(!vp9.iter().any(|a| a == "-preset"));
        assert!(vp9.windows(2).any(|w| w[0] == "-cpu-used" && w[1] == "4"));
    }

    #[test]
    fn test_clean_ffmpeg_error_preserves_plain_error() {
        let raw = "Error: Output directory does not exist";
        let cleaned = clean_ffmpeg_error(raw);
        assert_eq!(cleaned, "Error: Output directory does not exist");
    }

    #[test]
    fn test_smart_export_preserves_source_rotation_without_autorotating_edges() {
        let temp_dir = std::env::temp_dir();
        let mov_raw = temp_dir.join("hybridcut_unit_test_rotated_raw.mov");
        let mov_src = temp_dir.join("hybridcut_unit_test_rotated_portrait.mov");
        let ffmpeg_bin = get_ffmpeg_path();
        let ffprobe_bin = crate::media::probe::get_ffprobe_path();

        let status = Command::new(&ffmpeg_bin)
            .args([
                "-y",
                "-f", "lavfi", "-i", "testsrc2=duration=6:size=320x180:rate=30",
                "-f", "lavfi", "-i", "sine=frequency=880:duration=6",
                "-c:v", "libx264",
                "-preset", "ultrafast",
                "-g", "30",
                "-keyint_min", "30",
                "-sc_threshold", "0",
                "-c:a", "aac",
                &mov_raw.to_string_lossy(),
            ])
            .status()
            .expect("Failed to create raw MOV test file");
        assert!(status.success());

        let status = Command::new(&ffmpeg_bin)
            .args([
                "-y",
                "-display_rotation", "270",
                "-i", &mov_raw.to_string_lossy(),
                "-c", "copy",
                &mov_src.to_string_lossy(),
            ])
            .status()
            .expect("Failed to tag MOV test file with display matrix");
        assert!(status.success());
        let _ = std::fs::remove_file(&mov_raw);

        let mov_src_str = mov_src.to_string_lossy().to_string();
        let probe = crate::media::probe::probe_video(&mov_src_str)
            .expect("Failed to probe rotated MOV test file");
        assert_eq!(probe.rotation, -90, "Test fixture should report -90 deg display matrix");

        let meta = VideoMetadata {
            file_path: mov_src_str.clone(),
            file_name: probe.file_name.clone(),
            duration: probe.duration,
            fps: 30.0,
            video_codec: "h264".to_string(),
            audio_codec: "aac".to_string(),
            has_audio: true,
            rotation: probe.rotation,
            keyframes: Vec::new(),
            ..Default::default()
        };

        let plan = plan_smart_export(&mov_src_str, 1.5, 4.5, &meta);
        assert!(plan.head.is_some(), "Expected Smart Head edge recode");
        assert!(plan.mid.is_some(), "Expected Smart Mid stream copy");
        assert!(plan.tail.is_some(), "Expected Smart Tail edge recode");

        let mut settings = ExportSettings::default();
        settings.mode = "smart".to_string();
        settings.video_encoder = "libx264".to_string();
        settings.audio_action = "copy".to_string();
        settings.output_dir = temp_dir.to_string_lossy().to_string();
        settings.output_filename_pattern = "test_rotated_smart_out_{index}".to_string();
        settings.output_container = "original".to_string();

        let segments = vec![Segment::new("seg-rot", "Rotated Clip", 1.5, 4.5, "#14b8a6")];
        let created = execute_cut_job(&settings, &mov_src_str, &segments, &meta, |_| {})
            .expect("Smart export on rotated MOV failed");
        let out_file = &created[0];

        let out_meta = crate::media::probe::probe_video(out_file)
            .expect("Failed to probe Smart export output");
        assert_eq!(
            out_meta.rotation, -90,
            "Smart export must preserve source -90 deg display matrix"
        );

        let frame_out = Command::new(&ffprobe_bin)
            .args([
                "-v", "error",
                "-select_streams", "v:0",
                "-show_entries", "frame=width,height",
                "-of", "csv=p=0",
                out_file,
            ])
            .output()
            .expect("Failed to probe frame dimensions");
        let dims: Vec<String> = String::from_utf8_lossy(&frame_out.stdout)
            .lines()
            .map(|l| l.trim().trim_end_matches(',').to_string())
            .filter(|l| !l.is_empty())
            .collect();
        assert!(dims.len() >= 85, "Expected ~90 frames, got {}", dims.len());
        assert!(
            dims.iter().all(|d| d == "320,180"),
            "All frames must keep 320x180 coded dimensions; found mismatches: {:?}",
            dims.iter().filter(|d| d.as_str() != "320,180").take(5).collect::<Vec<_>>()
        );

        let _ = std::fs::remove_file(out_file);
        let _ = std::fs::remove_file(mov_src);
    }

    #[test]
    fn test_reencode_gop_frames_targets_one_second_clamped() {
        assert_eq!(reencode_gop_frames(0.0), 30);
        assert_eq!(reencode_gop_frames(f64::NAN), 30);
        assert_eq!(reencode_gop_frames(15.0), 24);
        assert_eq!(reencode_gop_frames(23.976), 24);
        assert_eq!(reencode_gop_frames(25.0), 25);
        assert_eq!(reencode_gop_frames(29.97), 30);
        assert_eq!(reencode_gop_frames(50.0), 50);
        assert_eq!(reencode_gop_frames(59.94), 60);
        assert_eq!(reencode_gop_frames(120.0), 60);
    }

    #[test]
    fn test_compute_target_video_bitrate_kbps() {
        assert_eq!(parse_audio_bitrate_kbps("128k"), 128.0);
        assert_eq!(parse_audio_bitrate_kbps("192kbps"), 192.0);
        assert_eq!(parse_audio_bitrate_kbps("1.5m"), 1500.0);
        assert_eq!(parse_audio_bitrate_kbps(""), 192.0);

        assert_eq!(compute_target_video_bitrate_kbps(10.0, 30.0, 128.0), 2379);
        assert_eq!(compute_target_video_bitrate_kbps(1.0, 600.0, 192.0), 100);
        assert_eq!(compute_target_video_bitrate_kbps(25.0, 60.0, 0.0), 3133);
    }

    #[test]
    fn test_audio_edge_fade_filter_builds_and_clamps() {
        assert_eq!(audio_edge_fade_filter(0, 0.0, 10.0), None);
        assert_eq!(audio_edge_fade_filter(25, 0.0, 0.01), None);
        assert_eq!(
            audio_edge_fade_filter(25, 0.0, 10.0).as_deref(),
            Some("afade=t=in:st=0:d=0.025,afade=t=out:st=9.975:d=0.025")
        );
        assert_eq!(
            audio_edge_fade_filter(500, 0.0, 10.0).as_deref(),
            Some("afade=t=in:st=0:d=0.500,afade=t=out:st=9.500:d=0.500")
        );
        assert_eq!(
            audio_edge_fade_filter(1000, 0.0, 1.0).as_deref(),
            Some("afade=t=in:st=0:d=0.450,afade=t=out:st=0.550:d=0.450")
        );
    }

    #[test]
    fn test_video_and_audio_compatibility_guards() {
        assert_eq!(safe_reencode_pix_fmt("h264_nvenc", Some("yuv420p10le")), Some("yuv420p"));
        assert_eq!(safe_reencode_pix_fmt("h264_qsv", Some("yuv422p10le")), Some("yuv420p"));
        assert_eq!(safe_reencode_pix_fmt("libx264", Some("yuv420p10le")), Some("yuv420p"));
        assert_eq!(safe_reencode_pix_fmt("hevc_nvenc", Some("yuv422p10le")), Some("yuv420p10le"));
        assert_eq!(safe_reencode_pix_fmt("hevc_nvenc", Some("yuv444p")), Some("yuv420p"));
        assert_eq!(safe_reencode_pix_fmt("av1_nvenc", Some("rgb24")), Some("yuv420p"));
        assert_eq!(safe_reencode_pix_fmt("libsvtav1", Some("yuv420p10le")), Some("yuv420p10le"));
        assert_eq!(safe_reencode_pix_fmt("libx265", Some("yuv420p10le")), None);
        assert_eq!(safe_reencode_pix_fmt("libx265", Some("gbrp")), Some("yuv420p"));

        assert_eq!(resolve_safe_reencode_encoder("h264_nvenc", 3840, 2160), "h264_nvenc");
        assert_eq!(resolve_safe_reencode_encoder("h264_nvenc", 5120, 2880), "libx264");
        assert_eq!(resolve_safe_reencode_encoder("h264_nvenc", 120, 120), "libx264");
        assert_eq!(resolve_safe_reencode_encoder("hevc_nvenc", 7680, 4320), "hevc_nvenc");
        assert_eq!(resolve_safe_reencode_encoder("hevc_nvenc", 9000, 4320), "libx265");
        assert_eq!(resolve_safe_reencode_encoder("av1_nvenc", 100, 100), "libsvtav1");

        let mut settings = ExportSettings::default();
        settings.video_encoder = "h264_nvenc".to_string();
        let mut meta_h264_10 = VideoMetadata {
            video_codec: "h264".to_string(),
            width: 1920,
            height: 1080,
            streams: vec![crate::state::StreamMetadata {
                index: 0,
                codec_name: "h264".to_string(),
                codec_type: "video".to_string(),
                pix_fmt: Some("yuv420p10le".to_string()),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert_eq!(get_smart_encoder_and_crf(&settings, &meta_h264_10).0, "libx264");
        meta_h264_10.streams[0].pix_fmt = Some("yuv420p".to_string());
        assert_eq!(get_smart_encoder_and_crf(&settings, &meta_h264_10).0, "h264_nvenc");
        meta_h264_10.width = 5120;
        assert_eq!(get_smart_encoder_and_crf(&settings, &meta_h264_10).0, "libx264");

        let meta_hevc_422 = VideoMetadata {
            video_codec: "hevc".to_string(),
            width: 3840,
            height: 2160,
            streams: vec![crate::state::StreamMetadata {
                index: 0,
                codec_name: "hevc".to_string(),
                codec_type: "video".to_string(),
                pix_fmt: Some("yuv422p10le".to_string()),
                ..Default::default()
            }],
            ..Default::default()
        };
        settings.video_encoder = "hevc_nvenc".to_string();
        assert_eq!(get_smart_encoder_and_crf(&settings, &meta_hevc_422).0, "libx265");

        let meta_pcm = VideoMetadata {
            has_audio: true,
            audio_codec: "pcm_s16le".to_string(),
            streams: vec![crate::state::StreamMetadata {
                index: 1,
                codec_name: "pcm_s16le".to_string(),
                codec_type: "audio".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(audio_incompatible_with_container(&meta_pcm, "mp4", &[1]));
        assert!(!audio_incompatible_with_container(&meta_pcm, "mov", &[1]));
        assert!(!audio_incompatible_with_container(&meta_pcm, "mkv", &[1]));
        assert!(audio_incompatible_with_container(&meta_pcm, "webm", &[1]));

        let meta_aac = VideoMetadata {
            has_audio: true,
            audio_codec: "aac".to_string(),
            streams: vec![crate::state::StreamMetadata {
                index: 1,
                codec_name: "aac".to_string(),
                codec_type: "audio".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(!audio_incompatible_with_container(&meta_aac, "mp4", &[1]));
        assert!(audio_incompatible_with_container(&meta_aac, "webm", &[1]));
    }

    #[test]
    fn test_multi_cut_naming_and_subfolder() {
        use crate::components::export_panel::{resolve_clip_output_name, DEFAULT_OUTPUT_NAME};

        assert_eq!(
            resolve_clip_output_name(DEFAULT_OUTPUT_NAME, "Holiday.mp4", 0, 3, Some((10.0, 20.0)), Some("Intro"), true),
            "Intro"
        );
        assert_eq!(
            resolve_clip_output_name(DEFAULT_OUTPUT_NAME, "Holiday.mp4", 1, 3, Some((25.0, 40.0)), Some("Goal 1: Replay?"), true),
            "Goal 1_ Replay"
        );
        assert_eq!(
            resolve_clip_output_name(DEFAULT_OUTPUT_NAME, "Holiday.mp4", 0, 1, Some((10.0, 20.0)), Some("Intro"), true),
            "Intro"
        );

        assert_eq!(
            resolve_clip_output_name("Highlights", "Holiday.mp4", 0, 2, Some((10.0, 20.0)), Some("Boss Fight"), true),
            "Highlights - Boss Fight"
        );

        assert_eq!(
            resolve_clip_output_name(DEFAULT_OUTPUT_NAME, "Holiday.mp4", 0, 2, Some((10.0, 20.0)), Some("Intro"), false),
            "Holiday 00-00-10 - 00-00-20"
        );

        assert_eq!(
            resolve_clip_output_name(DEFAULT_OUTPUT_NAME, "Holiday.mp4", 0, 2, Some((10.0, 20.0)), Some("   "), true),
            "Holiday 00-00-10 - 00-00-20"
        );

        assert_eq!(
            separate_clips_output_dir("C:\\Exports", "Holiday.mp4", false),
            "C:\\Exports"
        );
        let sub = separate_clips_output_dir("C:\\Exports", "Holiday: Trip.mp4", true);
        assert!(sub.ends_with("Holiday_ Trip_clips"), "unexpected subfolder: {}", sub);
    }
}


