use serde::{Deserialize, Serialize};

pub use crate::media::color_science::ColorGradeSettings;
pub use crate::media::media_gen::ThumbnailItem;

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct StreamMetadata {
    pub index: usize,
    pub codec_name: String,
    pub codec_type: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub channels: Option<u32>,
    pub sample_rate: Option<u32>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
    pub pix_fmt: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ChapterMetadata {
    pub id: i64,
    pub start: f64,
    pub end: f64,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct VideoMetadata {
    #[serde(default, alias = "filePath")]
    pub file_path: String,
    #[serde(default, alias = "fileName")]
    pub file_name: String,
    #[serde(default, alias = "fileSize")]
    pub file_size: u64,
    #[serde(default, alias = "formatName")]
    pub format_name: String,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub fps: f64,
    #[serde(default, alias = "videoCodec")]
    pub video_codec: String,
    #[serde(default, alias = "audioCodec")]
    pub audio_codec: String,
    #[serde(default, alias = "hasAudio")]
    pub has_audio: bool,
    #[serde(default, alias = "isNonNative")]
    pub is_non_native: bool,
    #[serde(default)]
    pub streams: Vec<StreamMetadata>,
    #[serde(default)]
    pub chapters: Vec<ChapterMetadata>,
    #[serde(default)]
    pub keyframes: Vec<f64>,
    #[serde(default, alias = "isVfr")]
    pub is_vfr: bool,
    #[serde(default, alias = "vfrReason")]
    pub vfr_reason: Option<String>,
    #[serde(default, alias = "declaredFps")]
    pub declared_fps: Option<f64>,
    #[serde(default, alias = "avgFps")]
    pub avg_fps: Option<f64>,
    #[serde(default)]
    pub rotation: i32,
    #[serde(default, alias = "hasCover")]
    pub has_cover: bool,
    #[serde(skip)]
    pub initial_poster: Option<std::sync::Arc<str>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CropRect {
    #[serde(default)]
    pub x: f64,
    #[serde(default)]
    pub y: f64,
    #[serde(default)]
    pub width: f64,
    #[serde(default)]
    pub height: f64,
}

impl CropRect {
    fn quarter_turn(self) -> Self {
        Self { x: (1.0 - self.y - self.height).max(0.0), y: self.x, width: self.height, height: self.width }
    }

    fn flipped(self, flip: &str) -> Self {
        match flip {
            "horizontal" | "hflip" => Self { x: (1.0 - self.x - self.width).max(0.0), ..self },
            "vertical" | "vflip" => Self { y: (1.0 - self.y - self.height).max(0.0), ..self },
            _ => self,
        }
    }

    pub fn oriented(self, rotate_deg: i32, flip: &str) -> Self {
        let turns = rotate_deg.rem_euclid(360) / 90;
        (0..turns).fold(self, |rect, _| rect.quarter_turn()).flipped(flip)
    }

    pub fn reoriented(self, from: (i32, &str), to: (i32, &str)) -> Self {
        let back = (360 - from.0.rem_euclid(360)) % 360;
        self.flipped(from.1).oriented(back, "none").oriented(to.0, to.1)
    }
}

#[cfg(test)]
mod crop_rect_tests {
    use super::CropRect;

    fn same(a: CropRect, b: (f64, f64, f64, f64)) {
        let close = [(a.x, b.0), (a.y, b.1), (a.width, b.2), (a.height, b.3)].iter().all(|(a, b)| (a - b).abs() < 1e-9);
        assert!(close, "{a:?} is not {b:?}");
    }

    #[test]
    fn crop_moves_with_the_picture() {
        let top_left = CropRect { x: 0.0, y: 0.0, width: 0.3, height: 0.5 };
        same(top_left.oriented(90, "none"), (0.5, 0.0, 0.5, 0.3));
        same(top_left.oriented(180, "none"), (0.7, 0.5, 0.3, 0.5));
        same(top_left.oriented(0, "horizontal"), (0.7, 0.0, 0.3, 0.5));
        same(top_left.oriented(90, "vertical"), (0.5, 0.7, 0.5, 0.3));
    }

    #[test]
    fn turning_back_gives_the_same_crop() {
        let rect = CropRect { x: 0.1, y: 0.2, width: 0.3, height: 0.4 };
        for from in [(0, "none"), (90, "horizontal"), (180, "vertical"), (270, "horizontal")] {
            for to in [(0, "none"), (90, "vertical"), (270, "none")] {
                let there = rect.oriented(from.0, from.1).reoriented(from, to);
                let direct = rect.oriented(to.0, to.1);
                same(there, (direct.x, direct.y, direct.width, direct.height));
            }
        }
    }
}

impl Default for CropRect {
    fn default() -> Self {
        Self {
            x: 0.1,
            y: 0.1,
            width: 0.8,
            height: 0.8,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Segment {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub start: f64,
    pub end: f64,
    #[serde(default)]
    pub color: String,
    #[serde(default, alias = "loopStart")]
    pub loop_start: Option<f64>,
    #[serde(default, alias = "loopEnd")]
    pub loop_end: Option<f64>,
    #[serde(default, alias = "audioMuted")]
    pub audio_muted: bool,
    #[serde(default = "normal_speed")]
    pub speed: f64,
    #[serde(default)]
    pub smooth: bool,
    #[serde(default)]
    pub zoom: Option<ClipZoom>,
    #[serde(default)]
    pub blur: Option<ClipBlur>,
    #[serde(default)]
    pub overlay: Vec<OverlayItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlay_layers: Option<Vec<OverlayLayer>>,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum OverlayKind {
    #[default]
    Text,
    Image,
    Video,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct OverlayItem {
    pub kind: OverlayKind,
    pub text: String,
    pub font: String,
    pub color: String,
    pub style: String,
    pub path: String,
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub opacity: f64,
    pub start_at: f64,
    pub sound: bool,
    pub has_sound: bool,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
}

impl Default for OverlayItem {
    fn default() -> Self {
        Self {
            kind: OverlayKind::Text,
            text: String::new(),
            font: "Arial".to_string(),
            color: "#ffffff".to_string(),
            style: "outline".to_string(),
            path: String::new(),
            x: 0.5,
            y: 0.5,
            size: 0.1,
            opacity: 100.0,
            start_at: 0.0,
            sound: true,
            has_sound: false,
            width: 0,
            height: 0,
            duration: 0.0,
        }
    }
}

impl OverlayItem {
    pub fn is_visible(&self) -> bool {
        match self.kind {
            OverlayKind::Text => !self.text.trim().is_empty(),
            OverlayKind::Image => !self.path.is_empty(),
            OverlayKind::Video => !self.path.is_empty() && self.width > 0 && self.height > 0,
        }
    }

    pub fn plays_between(&self, start: f64, end: f64) -> bool {
        self.kind != OverlayKind::Video || (self.start_at < end - 0.001 && self.start_at + self.duration > start + 0.001)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct OverlayLayer {
    pub path: String,
    #[serde(default)]
    pub video: Option<OverlayVideo>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct OverlayVideo {
    pub start_at: f64,
    pub left: i64,
    pub top: i64,
    pub width: i64,
    pub height: i64,
    pub opacity: f64,
    pub turned: i32,
    pub sound: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BlurArea {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ClipBlur {
    pub strength: f64,
    pub areas: Vec<BlurArea>,
}

impl Default for ClipBlur {
    fn default() -> Self {
        Self { strength: 60.0, areas: Vec::new() }
    }
}

impl ClipBlur {
    pub fn checked(self) -> Self {
        let fixed = |v: f64, high: f64| if v.is_finite() { v.clamp(0.0, high) } else { 0.0 };
        let areas = self
            .areas
            .into_iter()
            .map(|a| {
                let (x, y) = (fixed(a.x, 1.0), fixed(a.y, 1.0));
                BlurArea { x, y, width: fixed(a.width, 1.0 - x), height: fixed(a.height, 1.0 - y) }
            })
            .filter(|a| a.width > 0.0 && a.height > 0.0)
            .collect();
        let strength = if self.strength.is_finite() { self.strength.clamp(5.0, 100.0) } else { 60.0 };
        Self { strength, areas }
    }

    pub fn is_on(&self) -> bool {
        !self.areas.is_empty()
    }
}

pub const MOST_ZOOM: f64 = 10.0;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ClipZoom {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Default for ClipZoom {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, width: 1.0, height: 1.0 }
    }
}

impl ClipZoom {
    pub fn checked(self) -> Self {
        let fixed = |v: f64, low: f64, high: f64| if v.is_finite() { v.clamp(low, high) } else { low };
        let width = fixed(self.width, 1.0 / MOST_ZOOM, 1.0);
        let height = fixed(self.height, 1.0 / MOST_ZOOM, 1.0);
        Self { x: fixed(self.x, 0.0, 1.0 - width), y: fixed(self.y, 0.0, 1.0 - height), width, height }
    }

    pub fn scale(self) -> f64 {
        1.0 / self.width.max(self.height)
    }

    pub fn to_scale(self, scale: f64) -> Self {
        let size = 1.0 / scale;
        Self {
            x: self.x + (self.width - size) / 2.0,
            y: self.y + (self.height - size) / 2.0,
            width: size,
            height: size,
        }
        .checked()
    }

    pub fn shown(self) -> Self {
        let area = self.checked();
        area.to_scale(area.scale())
    }

    pub fn is_on(self) -> bool {
        self.scale() > 1.0005
    }

    pub fn percent(self) -> String {
        format!("{:.0}", self.scale() * 100.0)
    }
}

pub const SLOWEST_CLIP: f64 = 0.1;
pub const FASTEST_CLIP: f64 = 10.0;

fn normal_speed() -> f64 {
    1.0
}

pub fn speed_text(speed: f64) -> String {
    format!("{speed:.3}").trim_end_matches('0').trim_end_matches('.').to_string()
}

impl Segment {
    pub fn new(id: &str, name: &str, start: f64, end: f64, color: &str) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            start,
            end,
            color: color.to_string(),
            loop_start: None,
            loop_end: None,
            audio_muted: false,
            speed: 1.0,
            smooth: false,
            zoom: None,
            blur: None,
            overlay: Vec::new(),
            overlay_layers: None,
        }
    }

    #[allow(dead_code)]
    pub fn duration(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }

    pub fn rate(&self) -> f64 {
        if self.speed.is_finite() && self.speed > 0.0 { self.speed.clamp(SLOWEST_CLIP, FASTEST_CLIP) } else { 1.0 }
    }

    pub fn has_speed(&self) -> bool {
        (self.rate() - 1.0).abs() > 0.0005
    }

    pub fn zoomed(&self) -> Option<ClipZoom> {
        self.zoom.map(ClipZoom::checked).filter(|z| z.is_on())
    }

    pub fn blurred(&self) -> Option<ClipBlur> {
        self.blur.clone().map(ClipBlur::checked).filter(ClipBlur::is_on)
    }

    pub fn has_overlay(&self) -> bool {
        self.overlay.iter().any(OverlayItem::is_visible)
    }

    pub fn overlay_items(&self) -> Vec<OverlayItem> {
        self.overlay.iter().filter(|item| item.is_visible()).cloned().collect()
    }

    pub fn output_duration(&self) -> f64 {
        (self.end - self.start).max(0.0) / self.rate()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipColorPreset {
    pub name: &'static str,
    pub hex: &'static str,
}

pub const CLIP_COLOR_PRESETS: &[ClipColorPreset] = &[
    ClipColorPreset { name: "Teal", hex: "#14b8a6" },
    ClipColorPreset { name: "Coral", hex: "#f43f5e" },
    ClipColorPreset { name: "Sky Blue", hex: "#0ea5e9" },
    ClipColorPreset { name: "Amber", hex: "#f59e0b" },
    ClipColorPreset { name: "Violet", hex: "#8b5cf6" },
    ClipColorPreset { name: "Emerald", hex: "#10b981" },
    ClipColorPreset { name: "Pink", hex: "#ec4899" },
    ClipColorPreset { name: "Cyan", hex: "#06b6d4" },
    ClipColorPreset { name: "Orange", hex: "#f97316" },
    ClipColorPreset { name: "Indigo", hex: "#6366f1" },
    ClipColorPreset { name: "Lime", hex: "#84cc16" },
    ClipColorPreset { name: "Crimson", hex: "#e11d48" },
    ClipColorPreset { name: "Royal Blue", hex: "#3b82f6" },
    ClipColorPreset { name: "Marigold", hex: "#eab308" },
    ClipColorPreset { name: "Fuchsia", hex: "#d946ef" },
    ClipColorPreset { name: "Mint", hex: "#2dd4bf" },
    ClipColorPreset { name: "Peach", hex: "#fb923c" },
    ClipColorPreset { name: "Periwinkle", hex: "#818cf8" },
    ClipColorPreset { name: "Jade", hex: "#059669" },
    ClipColorPreset { name: "Plum", hex: "#a855f7" },
];

pub const CLIP_PALETTE: &[&str] = &[
    "#0ea5e9",
    "#f43f5e",
    "#14b8a6",
    "#f59e0b",
    "#8b5cf6",
    "#10b981",
    "#ec4899",
    "#06b6d4",
    "#f97316",
    "#6366f1",
    "#84cc16",
    "#e11d48",
    "#3b82f6",
    "#eab308",
    "#d946ef",
    "#2dd4bf",
    "#fb923c",
    "#818cf8",
    "#059669",
    "#a855f7",
];

pub const THEME_CLIP_COLOR: &str = "theme";

pub fn clip_css_color(color: &str) -> &str {
    match color {
        THEME_CLIP_COLOR => "var(--theme-clip)",
        "" => "#14b8a6",
        picked => picked,
    }
}

pub fn get_clip_color(index: usize) -> &'static str {
    CLIP_PALETTE[index % CLIP_PALETTE.len()]
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimelineClipPosition {
    pub segment_id: String,
    pub index: usize,
    pub timeline_start: f64,
    pub timeline_end: f64,
    pub duration: f64,
    pub source_start: f64,
    pub source_end: f64,
}

pub fn is_clip_order_changed(segments: &[Segment]) -> bool {
    if segments.len() <= 1 {
        return false;
    }
    for i in 0..segments.len() - 1 {
        if segments[i].start > segments[i + 1].start + 0.001 {
            return true;
        }
        if (segments[i].start - segments[i + 1].start).abs() <= 0.001
            && segments[i].end > segments[i + 1].end + 0.001
        {
            return true;
        }
    }
    false
}

pub fn compute_timeline_clip_positions(
    segments: &[Segment],
    is_reordered: bool,
) -> Vec<TimelineClipPosition> {
    if segments.is_empty() {
        return Vec::new();
    }

    if !is_reordered {
        return segments
            .iter()
            .enumerate()
            .map(|(idx, s)| {
                let duration = (s.end - s.start).max(0.0);
                TimelineClipPosition {
                    segment_id: s.id.clone(),
                    index: idx,
                    timeline_start: s.start,
                    timeline_end: s.end,
                    duration,
                    source_start: s.start,
                    source_end: s.end,
                }
            })
            .collect();
    }

    let base_start = segments
        .iter()
        .map(|s| s.start)
        .fold(f64::INFINITY, f64::min);
    let mut current = if base_start.is_finite() { base_start } else { 0.0 };

    segments
        .iter()
        .enumerate()
        .map(|(idx, s)| {
            let duration = (s.end - s.start).max(0.0);
            let timeline_start = current;
            let timeline_end = current + duration;
            current += duration;
            TimelineClipPosition {
                segment_id: s.id.clone(),
                index: idx,
                timeline_start,
                timeline_end,
                duration,
                source_start: s.start,
                source_end: s.end,
            }
        })
        .collect()
}

pub fn uncovered_ranges(segments: &[Segment], duration: f64, fps: f64) -> Vec<(f64, f64)> {
    let frame = 1.0 / fps.max(1.0);
    let half = frame * 0.5;
    let dur = duration.max(0.0);
    let mut spans: Vec<(f64, f64)> = segments
        .iter()
        .map(|s| (s.start.max(0.0), s.end.min(dur)))
        .filter(|(a, b)| b > a)
        .collect();
    spans.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut gaps = Vec::new();
    let mut cursor = 0.0f64;
    for (a, b) in spans {
        if a - cursor > half {
            gaps.push((cursor, a));
        }
        if b > cursor {
            cursor = b;
        }
    }
    if dur - cursor > half {
        gaps.push((cursor, dur));
    }

    gaps.into_iter()
        .map(|(a, b)| {
            let sa = ((a / frame).round() * frame).max(0.0);
            let sb = if dur - b <= half { dur } else { (b / frame).round() * frame };
            (sa, sb)
        })
        .filter(|(a, b)| b - a > half)
        .collect()
}

pub fn segments_cover_full_video(segments: &[Segment], duration: f64, fps: f64) -> bool {
    uncovered_ranges(segments, duration, fps).is_empty()
}

pub fn compute_new_segment_range(
    segments: &[Segment],
    active_segment_id: Option<&str>,
    _current_time: f64,
    duration: f64,
    fps: f64,
) -> Option<(f64, f64)> {
    let gaps = uncovered_ranges(segments, duration, fps);
    let first = *gaps.first()?;
    let half = 0.5 / fps.max(1.0);

    let reference = active_segment_id
        .and_then(|id| segments.iter().find(|s| s.id == id))
        .or_else(|| segments.last());
    if let Some(seg) = reference {
        if let Some(g) = gaps.iter().find(|g| g.0 >= seg.end - half) {
            return Some(*g);
        }
    }
    Some(first)
}

fn deserialize_multi_cut_mode<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct MultiCutModeVisitor;
    impl<'de> serde::de::Visitor<'de> for MultiCutModeVisitor {
        type Value = String;
        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a string or boolean for multiCutMode")
        }
        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(v.to_string())
        }
        fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(if v { "merge".to_string() } else { "separate".to_string() })
        }
    }
    deserializer.deserialize_any(MultiCutModeVisitor)
}

fn deserialize_opt_multi_cut_mode<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct OptMultiCutModeVisitor;
    impl<'de> serde::de::Visitor<'de> for OptMultiCutModeVisitor {
        type Value = Option<String>;
        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("an optional string or boolean for multiCutMode")
        }
        fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(Some(v.to_string()))
        }
        fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(Some(if v { "merge".to_string() } else { "separate".to_string() }))
        }
        fn visit_none<E>(self) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(None)
        }
        fn visit_some<D2>(self, deserializer: D2) -> Result<Self::Value, D2::Error>
        where
            D2: serde::Deserializer<'de>,
        {
            deserializer.deserialize_any(self)
        }
    }
    deserializer.deserialize_option(OptMultiCutModeVisitor)
}

fn default_smart_quality() -> String {
    "normal".to_string()
}

fn default_target_size_mb() -> f64 {
    25.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EncoderInfo {
    pub name: String,
    pub codec: String,
    pub label: String,
    pub hardware: String,
    pub is_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExportSettings {
    #[serde(default)]
    pub mode: String,
    #[serde(default, alias = "outputContainer", alias = "container")]
    pub output_container: String,
    #[serde(default, alias = "videoEncoder")]
    pub video_encoder: String,
    #[serde(default, alias = "audioAction")]
    pub audio_action: String,
    #[serde(default, alias = "audioBitrate")]
    pub audio_bitrate: String,
    #[serde(default, alias = "audioSampleRate")]
    pub audio_sample_rate: String,
    #[serde(default, alias = "audioChannels")]
    pub audio_channels: String,
    #[serde(default)]
    pub crf: u32,
    #[serde(default, alias = "targetSizeEnabled")]
    pub target_size_enabled: bool,
    #[serde(default = "default_target_size_mb", alias = "targetSizeMb")]
    pub target_size_mb: f64,
    #[serde(default = "default_smart_quality", alias = "smartQuality")]
    pub smart_quality: String,
    #[serde(default)]
    pub preset: String,
    #[serde(default, alias = "normalizeAudio")]
    pub normalize_audio: bool,
    #[serde(default, alias = "targetLufs")]
    pub target_lufs: f64,
    #[serde(default, alias = "copySubtitles")]
    pub copy_subtitles: bool,
    #[serde(default, alias = "selectedAudioTrackIndices")]
    pub selected_audio_track_indices: Option<Vec<usize>>,
    #[serde(default, alias = "defaultAudioTrackIndex")]
    pub default_audio_track_index: Option<usize>,
    #[serde(default, alias = "selectedSubtitleTrackIndices")]
    pub selected_subtitle_track_indices: Option<Vec<usize>>,
    #[serde(default, alias = "defaultSubtitleTrackIndex")]
    pub default_subtitle_track_index: Option<usize>,
    #[serde(default, alias = "multiCutMode", deserialize_with = "deserialize_multi_cut_mode")]
    pub multi_cut_mode: String,
    #[serde(default, alias = "outputDir", alias = "outputDirectory")]
    pub output_dir: String,
    #[serde(default, alias = "outputFilenamePattern")]
    pub output_filename_pattern: String,
    #[serde(default, alias = "saveInSourceDir")]
    pub save_in_source_dir: bool,
    #[serde(default, alias = "concatSegments")]
    pub concat_segments: Option<bool>,
    #[serde(default, alias = "embedThumbnail")]
    pub embed_thumbnail: bool,
    #[serde(default, alias = "thumbnailImagePath")]
    pub thumbnail_image_path: Option<String>,
    #[serde(default, alias = "rotateDeg")]
    pub rotate_deg: i32,
    #[serde(default)]
    pub flip: String,
    #[serde(default, alias = "aspectRatioCrop")]
    pub aspect_ratio_crop: String,
    #[serde(default, alias = "cropPosition")]
    pub crop_position: f64,
    #[serde(default, alias = "customCrop")]
    pub custom_crop: Option<CropRect>,
    #[serde(default, alias = "audioSyncOffsetMs")]
    pub audio_sync_offset_ms: f64,
    #[serde(default, alias = "colorGrade", alias = "colorCorrection")]
    pub color_grade: ColorGradeSettings,
    #[serde(default, alias = "audioChannelRepair")]
    pub audio_channel_repair: Option<String>,
    #[serde(default, alias = "audioFadeMs")]
    pub audio_fade_ms: u32,
    #[serde(default, alias = "useClipNames")]
    pub use_clip_names: bool,
    #[serde(default, alias = "separateInSubfolder")]
    pub separate_in_subfolder: bool,
    #[serde(default, alias = "mergedKeepsName")]
    pub merged_keeps_name: bool,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            mode: "fast".to_string(),
            output_container: "original".to_string(),
            video_encoder: "libx264".to_string(),
            audio_action: "copy".to_string(),
            audio_bitrate: "192k".to_string(),
            audio_sample_rate: "auto".to_string(),
            audio_channels: "auto".to_string(),
            crf: 21,
            target_size_enabled: false,
            target_size_mb: 25.0,
            smart_quality: "normal".to_string(),
            preset: "medium".to_string(),
            normalize_audio: false,
            target_lufs: -14.0,
            copy_subtitles: true,
            selected_audio_track_indices: None,
            default_audio_track_index: None,
            selected_subtitle_track_indices: None,
            default_subtitle_track_index: None,
            multi_cut_mode: "separate".to_string(),
            output_dir: String::new(),
            output_filename_pattern: "{name}".to_string(),
            save_in_source_dir: false,
            concat_segments: None,
            embed_thumbnail: false,
            thumbnail_image_path: None,
            rotate_deg: 0,
            flip: "none".to_string(),
            aspect_ratio_crop: "original".to_string(),
            crop_position: 50.0,
            custom_crop: None,
            audio_sync_offset_ms: 0.0,
            color_grade: ColorGradeSettings::default(),
            audio_channel_repair: None,
            audio_fade_ms: 0,
            use_clip_names: false,
            separate_in_subfolder: false,
            merged_keeps_name: false,
        }
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub settings: ExportSettings,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CutJob {
    pub id: String,
    pub name: String,
    pub status: String,
    pub progress: f64,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default, alias = "sourceFile")]
    pub source_file: String,
    #[serde(default, alias = "outputFile")]
    pub output_file: String,
    #[serde(default, alias = "outputFiles")]
    pub output_files: Vec<String>,
    pub settings: ExportSettings,
    #[serde(default)]
    pub segments: Vec<Segment>,
    #[serde(default, alias = "concat")]
    pub concat: bool,
    #[serde(default, alias = "multiCutMode", deserialize_with = "deserialize_opt_multi_cut_mode")]
    pub multi_cut_mode: Option<String>,
    #[serde(default, alias = "fps")]
    pub fps: f64,
    #[serde(default, alias = "speed")]
    pub speed: String,
    #[serde(default, alias = "currentTime")]
    pub current_time: f64,
    #[serde(default, alias = "totalDuration")]
    pub total_duration: f64,
    #[serde(default, alias = "command")]
    pub command: Option<String>,
    #[serde(default, alias = "isReordered")]
    pub is_reordered: Option<bool>,
    #[serde(default, alias = "createdAt")]
    pub created_at: u64,
    #[serde(default, alias = "completedAt")]
    pub completed_at: Option<u64>,
    #[serde(default)]
    pub metadata: Option<VideoMetadata>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AudioChannelAnalysis {
    #[serde(default, rename = "hasAudio", alias = "has_audio")]
    pub has_audio: bool,
    #[serde(default, rename = "channelCount", alias = "channel_count")]
    pub channel_count: u32,
    #[serde(default)]
    pub status: String,
    #[serde(default, rename = "activeChannel", alias = "active_channel")]
    pub active_channel: Option<String>,
    #[serde(default, rename = "silentChannel", alias = "silent_channel")]
    pub silent_channel: Option<String>,
    #[serde(default, rename = "leftPeakDb", alias = "left_peak_db")]
    pub left_peak_db: Option<f64>,
    #[serde(default, rename = "leftRmsDb", alias = "left_rms_db")]
    pub left_rms_db: Option<f64>,
    #[serde(default, rename = "rightPeakDb", alias = "right_peak_db")]
    pub right_peak_db: Option<f64>,
    #[serde(default, rename = "rightRmsDb", alias = "right_rms_db")]
    pub right_rms_db: Option<f64>,
    #[serde(default, rename = "differenceDb", alias = "difference_db")]
    pub difference_db: Option<f64>,
    #[serde(default)]
    pub message: String,
    #[serde(default, rename = "recommendedFix", alias = "recommended_fix")]
    pub recommended_fix: Option<String>,
}

pub fn execute_system_action(action: &str) {
    if action == "doNothing" || action.is_empty() {
        return;
    }
    if action == "quit" {
        std::process::exit(0);
    }
    #[cfg(windows)]
    {
        match action {
            "shutdown" => {
                let _ = std::process::Command::new("shutdown.exe")
                    .args(["/s", "/t", "30", "/c", "HybridCut: Batch queue completed."])
                    .spawn();
            }
            "sleep" => {
                let _ = std::process::Command::new("rundll32.exe")
                    .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                    .spawn();
            }
            "hibernate" => {
                let _ = std::process::Command::new("shutdown.exe")
                    .arg("/h")
                    .spawn();
            }
            "lock" => {
                let _ = std::process::Command::new("rundll32.exe")
                    .args(["user32.dll,LockWorkStation"])
                    .spawn();
            }
            "logoff" => {
                let _ = std::process::Command::new("shutdown.exe")
                    .arg("/l")
                    .spawn();
            }
            _ => {}
        }
    }
    #[cfg(target_os = "macos")]
    {
        match action {
            "shutdown" => {
                let _ = std::process::Command::new("osascript")
                    .args(["-e", "tell application \"System Events\" to shut down"])
                    .spawn();
            }
            "sleep" | "hibernate" => {
                let _ = std::process::Command::new("pmset")
                    .arg("sleepnow")
                    .spawn();
            }
            "lock" => {
                let _ = std::process::Command::new("/System/Library/CoreServices/Menu Extras/User.menu/Contents/Resources/CGSession")
                    .arg("-suspend")
                    .spawn();
            }
            "logoff" => {
                let _ = std::process::Command::new("osascript")
                    .args(["-e", "tell application \"System Events\" to log out"])
                    .spawn();
            }
            _ => {}
        }
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        match action {
            "shutdown" => {
                let _ = std::process::Command::new("shutdown")
                    .args(["-h", "+1"])
                    .spawn();
            }
            "sleep" => {
                let _ = std::process::Command::new("systemctl")
                    .arg("suspend")
                    .spawn();
            }
            "hibernate" => {
                let _ = std::process::Command::new("systemctl")
                    .arg("hibernate")
                    .spawn();
            }
            "lock" => {
                let _ = std::process::Command::new("loginctl")
                    .arg("lock-session")
                    .spawn();
            }
            "logoff" => {
                let _ = std::process::Command::new("loginctl")
                    .args(["terminate-session", "self"])
                    .spawn();
            }
            _ => {}
        }
    }
}

#[cfg(windows)]
mod win_shell {
    #[link(name = "user32")]
    extern "system" {
        fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
        fn BringWindowToTop(hwnd: isize) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn SwitchToThisWindow(hwnd: isize, alt_tab: i32);
    }

    pub unsafe fn activate_hwnd(hwnd: isize) {
        ShowWindow(hwnd, 9);
        BringWindowToTop(hwnd);
        SetForegroundWindow(hwnd);
        SwitchToThisWindow(hwnd, 1);
    }
}

pub fn open_with_default_app(path_str: &str) {
    let clean_path = path_str.trim();
    if clean_path.is_empty() {
        return;
    }
    #[cfg(windows)]
    {
        let win_path = clean_path.replace('/', "\\");
        if std::path::Path::new(&win_path).exists() {
            let _ = std::process::Command::new("explorer").arg(&win_path).spawn();
        }
    }
    #[cfg(not(windows))]
    {
        if std::path::Path::new(clean_path).exists() {
            let _ = std::process::Command::new("xdg-open").arg(clean_path).spawn();
        }
    }
}

pub fn open_url(url: &str) {
    if !url.starts_with("https://") {
        return;
    }
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(program).arg(url).spawn();
}

pub fn open_guide_page(page: &str) {
    open_url(&format!("https://github.com/{}/blob/master/docs/{}", crate::updater::UPDATE_REPO, page));
}

pub fn videos_folder_name() -> &'static str {
    if cfg!(target_os = "macos") { "Movies" } else { "Videos" }
}

pub fn show_item_in_folder(path_str: &str) {
    let clean_path = path_str.trim();
    if clean_path.is_empty() {
        return;
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let win_path = clean_path.replace('/', "\\");
        let p = std::path::Path::new(&win_path);
        
        let target_path = if p.exists() {
            p.to_path_buf()
        } else if let Some(parent) = p.parent() {
            if parent.exists() {
                parent.to_path_buf()
            } else {
                p.to_path_buf()
            }
        } else {
            p.to_path_buf()
        };

        let target_str = target_path.to_string_lossy().to_string();

        std::thread::spawn(move || {
            let ps_script = r#"
$t = $env:HYBRIDCUT_REVEAL_TARGET
if (-not $t) { exit 1 }
try {
    $full = [System.IO.Path]::GetFullPath($t).TrimEnd('\', '/')
    $isDir = [System.IO.Directory]::Exists($full)
    $dirToMatch = if ($isDir) { $full } else { [System.IO.Path]::GetDirectoryName($full) }
    $fileToSelect = if ($isDir) { $null } else { [System.IO.Path]::GetFileName($full) }

    $sh = New-Object -ComObject Shell.Application
    $found = $null
    foreach ($w in $sh.Windows()) {
        try {
            $p = $w.Document.Folder.Self.Path
            if ($p) {
                $fp = [System.IO.Path]::GetFullPath($p).TrimEnd('\', '/')
                if ($fp -ieq $dirToMatch) {
                    $found = $w
                    break
                }
            }
        } catch {}
    }

    if ($found) {
        if ($fileToSelect) {
            try {
                $item = $found.Document.Folder.ParseName($fileToSelect)
                if ($item) {
                    $found.Document.SelectItem($item, 25)
                }
            } catch {}
        }
        Write-Output $found.HWND
        exit 0
    } else {
        exit 2
    }
} catch {
    exit 1
}
"#;

            let output = std::process::Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-Command", ps_script])
                .env("HYBRIDCUT_REVEAL_TARGET", &target_str)
                .creation_flags(CREATE_NO_WINDOW)
                .output();

            let mut activated = false;
            if let Ok(out) = output {
                if out.status.code() == Some(0) {
                    let hwnd_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if let Ok(hwnd_val) = hwnd_str.parse::<isize>() {
                        unsafe {
                            win_shell::activate_hwnd(hwnd_val);
                        }
                        activated = true;
                    }
                }
            }

            if !activated {
                let p = std::path::Path::new(&target_str);
                if p.is_dir() {
                    let _ = std::process::Command::new("explorer")
                        .arg(&target_str)
                        .spawn();
                } else {
                    let _ = std::process::Command::new("explorer")
                        .args(["/select,", &target_str])
                        .spawn();
                }
            }
        });
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .args(["-R", clean_path])
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let p = std::path::Path::new(clean_path);
        let folder = if p.is_dir() { p } else { p.parent().unwrap_or(p) };
        let _ = std::process::Command::new("xdg-open")
            .arg(folder)
            .spawn();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpModalType {
    Shortcuts,
    About,
}

#[derive(Debug, Clone, Copy, PartialEq)]
#[allow(dead_code)]
pub enum ModalType {
    None,
    Export,
    Settings,
    Help(HelpModalType),
    ExportProgress,
    OpenUrl,
    Queue,
    RemuxMerge,
    SceneDetect,
    SilenceDetect,
    GifMaker,
    AudioExtract,
    TrackExtract,
    VideoRotate,
    MkvMultiplexer,
    AudioMux,
    Loudness,
    ChannelRepair,
    AudioSync,
    BlackFreezeDetect,
    CommandHistory,
    CreateClips,
    RemoveClips,
    PasteRanges,
    ExportClipList,
    BatchProcess,
    Compress,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectData {
    #[serde(default = "default_project_version")]
    pub version: u32,
    #[serde(rename = "sourceFilePath", alias = "media_path", default)]
    pub media_path: String,
    #[serde(rename = "currentTime", alias = "current_time", default)]
    pub current_time: f64,
    #[serde(default)]
    pub segments: Vec<Segment>,
    #[serde(rename = "activeSegmentId", alias = "active_segment_id", default)]
    pub active_segment_id: Option<String>,
    #[serde(rename = "outputContainer", alias = "output_container", default = "default_output_container")]
    pub output_container: String,
    #[serde(rename = "outputDirectory", alias = "output_dir", alias = "outputDir", default = "default_output_dir")]
    pub output_dir: String,
    #[serde(rename = "rotateDeg", alias = "rotate_deg", alias = "rotation", default)]
    pub rotate_deg: i32,
    #[serde(default = "default_flip")]
    pub flip: String,
    #[serde(rename = "cropMode", alias = "crop_mode", default = "default_crop_mode")]
    pub crop_mode: String,
    #[serde(rename = "cropPosition", alias = "crop_position", default = "default_crop_position")]
    pub crop_position: f64,
    #[serde(rename = "customCrop", alias = "custom_crop", default, skip_serializing_if = "Option::is_none")]
    pub custom_crop: Option<CropRect>,
    #[serde(rename = "colorGrade", alias = "color_grade", alias = "colorCorrection", default)]
    pub color_grade: ColorGradeSettings,
    #[serde(rename = "exportSettings", alias = "export_settings", default, skip_serializing_if = "Option::is_none")]
    pub export_settings: Option<serde_json::Value>,
    #[serde(rename = "appendSources", alias = "append_sources", default, skip_serializing_if = "Option::is_none")]
    pub append_sources: Option<Vec<String>>,
}

fn default_project_version() -> u32 {
    1
}

fn default_output_container() -> String {
    "mp4".to_string()
}

fn default_output_dir() -> String {
    String::new()
}

fn default_crop_mode() -> String {
    "original".to_string()
}

fn default_crop_position() -> f64 {
    50.0
}

fn default_flip() -> String {
    "none".to_string()
}

impl ProjectData {
    pub fn normalize(&mut self) {
        if let Some(ref es) = self.export_settings {
            if let Some(obj) = es.as_object() {
                if self.output_container.is_empty() || self.output_container == "mp4" {
                    if let Some(oc) = obj.get("outputContainer").and_then(|v| v.as_str()) {
                        self.output_container = oc.to_string();
                    }
                }
                if self.output_dir.is_empty() {
                    if let Some(od) = obj.get("outputDirectory").and_then(|v| v.as_str()) {
                        self.output_dir = od.to_string();
                    }
                }
                if self.rotate_deg == 0 {
                    if let Some(rd) = obj.get("rotateDeg").and_then(|v| v.as_i64()) {
                        self.rotate_deg = rd as i32;
                    }
                }
                if self.flip == "none" || self.flip.is_empty() {
                    if let Some(fl) = obj.get("flip").and_then(|v| v.as_str()) {
                        self.flip = fl.to_string();
                    }
                }
                if self.crop_mode == "original" || self.crop_mode.is_empty() {
                    if let Some(cm) = obj.get("cropMode").or_else(|| obj.get("aspectRatioCrop")).and_then(|v| v.as_str()) {
                        self.crop_mode = cm.to_string();
                    }
                }
                if self.custom_crop.is_none() {
                    if let Some(cc) = obj.get("customCrop").or_else(|| obj.get("custom_crop")) {
                        if let Ok(rect) = serde_json::from_value::<CropRect>(cc.clone()) {
                            self.custom_crop = Some(rect);
                        }
                    }
                }
                if (self.crop_position - 50.0).abs() < 1e-4 {
                    if let Some(cp) = obj.get("cropPosition").or_else(|| obj.get("crop_position")).and_then(|v| v.as_f64()) {
                        self.crop_position = cp;
                    }
                }
                if !self.color_grade.is_active() {
                    if let Some(cg) = obj.get("colorGrade").or_else(|| obj.get("color_grade")).or_else(|| obj.get("colorCorrection")) {
                        if let Ok(grade) = serde_json::from_value::<ColorGradeSettings>(cg.clone()) {
                            self.color_grade = grade;
                        }
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RecentItem {
    pub path: String,
    pub name: String,
    pub is_project: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[allow(dead_code)]
pub struct QueueItem {
    pub id: String,
    pub media_name: String,
    pub media_path: String,
    pub segments: Vec<Segment>,
    pub total_duration: f64,
    pub output_container: String,
    pub output_dir: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SnapshotToastData {
    pub file_path: String,
    pub file_name: String,
    pub time_sec: Option<f64>,
    pub file_size: Option<u64>,
    pub preview_data_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToastNotification {
    pub id: u64,
    pub message: String,
    pub is_error: bool,
}

pub fn get_recent_file_path() -> std::path::PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = std::path::PathBuf::from(appdata).join("HybridCut");
        let _ = std::fs::create_dir_all(&dir);
        dir.join("recent.json")
    } else {
        std::path::PathBuf::from(".hybridcut_recent.json")
    }
}

pub fn load_recent_items() -> Vec<RecentItem> {
    let p = get_recent_file_path();
    if let Ok(content) = std::fs::read_to_string(p) {
        if let Ok(items) = serde_json::from_str::<Vec<RecentItem>>(&content) {
            return items.into_iter().filter(|i| i.is_project).collect();
        }
    }
    Vec::new()
}

pub fn save_recent_items(items: &[RecentItem]) {
    let p = get_recent_file_path();
    if let Ok(json) = serde_json::to_string_pretty(items) {
        let _ = std::fs::write(p, json);
    }
}

pub fn add_recent_item_to_list(path: &str, name: &str, is_project: bool, items: &mut Vec<RecentItem>) {
    if !is_project {
        return;
    }
    items.retain(|i| i.path != path && i.is_project);
    items.insert(
        0,
        RecentItem {
            path: path.to_string(),
            name: name.to_string(),
            is_project: true,
        },
    );
    if items.len() > 20 {
        items.truncate(20);
    }
    save_recent_items(items);
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct WindowState {
    pub maximized: bool,
}

pub fn get_window_state_path() -> std::path::PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = std::path::PathBuf::from(appdata).join("HybridCut");
        let _ = std::fs::create_dir_all(&dir);
        dir.join("window_state.json")
    } else {
        std::path::PathBuf::from(".hybridcut_window_state.json")
    }
}

pub fn load_window_state() -> WindowState {
    let p = get_window_state_path();
    if let Ok(content) = std::fs::read_to_string(p) {
        if let Ok(state) = serde_json::from_str::<WindowState>(&content) {
            return state;
        }
    }
    WindowState::default()
}

pub fn save_window_state(maximized: bool) {
    let p = get_window_state_path();
    let state = WindowState { maximized };
    if let Ok(json) = serde_json::to_string(&state) {
        let _ = std::fs::write(p, json);
    }
}

pub fn is_window_maximized() -> bool {
    let w = dioxus::desktop::window();
    #[cfg(target_os = "windows")]
    {
        use dioxus::desktop::tao::platform::windows::WindowExtWindows;
        let hwnd = w.hwnd();
        if hwnd != 0 {
            extern "system" {
                fn IsZoomed(hwnd: isize) -> i32;
            }
            return unsafe { IsZoomed(hwnd) != 0 };
        }
    }
    w.is_maximized()
}

#[allow(dead_code)]
pub fn get_presets_file_path() -> std::path::PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = std::path::PathBuf::from(appdata).join("HybridCut");
        let _ = std::fs::create_dir_all(&dir);
        dir.join("presets.json")
    } else {
        std::path::PathBuf::from(".hybridcut_presets.json")
    }
}

#[allow(dead_code)]
pub fn load_presets() -> Vec<Preset> {
    let p = get_presets_file_path();
    if let Ok(content) = std::fs::read_to_string(p) {
        if let Ok(items) = serde_json::from_str::<Vec<Preset>>(&content) {
            if !items.is_empty() {
                return items;
            }
        }
    }
    vec![
        Preset {
            id: "preset-fast".to_string(),
            name: "Lossless (Fast Stream Copy)".to_string(),
            is_default: true,
            settings: ExportSettings {
                mode: "fast".to_string(),
                output_container: "original".to_string(),
                ..ExportSettings::default()
            },
        },
        Preset {
            id: "preset-smart".to_string(),
            name: "Smart Frame-Accurate".to_string(),
            is_default: false,
            settings: ExportSettings {
                mode: "smart".to_string(),
                output_container: "mp4".to_string(),
                smart_quality: "normal".to_string(),
                ..ExportSettings::default()
            },
        },
        Preset {
            id: "preset-hq".to_string(),
            name: "High Quality MP4 (Re-encode)".to_string(),
            is_default: false,
            settings: ExportSettings {
                mode: "accurate".to_string(),
                output_container: "mp4".to_string(),
                crf: 19,
                audio_action: "aac".to_string(),
                audio_bitrate: "192k".to_string(),
                ..ExportSettings::default()
            },
        },
    ]
}

#[allow(dead_code)]
pub fn save_presets(presets: &[Preset]) {
    let p = get_presets_file_path();
    if let Ok(json) = serde_json::to_string_pretty(presets) {
        let _ = std::fs::write(p, json);
    }
}

pub const DEFAULT_ACCENT: &str = "#A6FF12";

pub fn ensure_visible_accent(hex: &str) -> String {
    let h = hex.trim();
    if h.len() != 7 || !h.starts_with('#') {
        return hex.to_string();
    }
    let v = match u32::from_str_radix(&h[1..], 16) {
        Ok(v) => v,
        Err(_) => return hex.to_string(),
    };
    let rgb = (
        ((v >> 16) & 255) as f64 / 255.0,
        ((v >> 8) & 255) as f64 / 255.0,
        (v & 255) as f64 / 255.0,
    );
    let lin = |c: f64| if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let lum = |(r, g, b): (f64, f64, f64)| 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
    let bg_lum = lum((0x18 as f64 / 255.0, 0x19 as f64 / 255.0, 0x1d as f64 / 255.0));
    let contrast = |c: (f64, f64, f64)| {
        let l = lum(c);
        (l.max(bg_lum) + 0.05) / (l.min(bg_lum) + 0.05)
    };
    if contrast(rgb) >= 3.0 {
        return hex.to_string();
    }

    let (r, g, b) = rgb;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l0 = (max + min) / 2.0;
    let d = max - min;
    let (hue, sat) = if d < 1e-9 {
        (0.0, 0.0)
    } else {
        let s = if l0 > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
        let hh = if max == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if max == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        };
        (hh * 60.0, s)
    };
    let hsl_to_rgb = |l: f64| -> (f64, f64, f64) {
        let c = (1.0 - (2.0 * l - 1.0).abs()) * sat;
        let x = c * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
        let m = l - c / 2.0;
        let (r1, g1, b1) = match (hue / 60.0) as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        (r1 + m, g1 + m, b1 + m)
    };

    let mut l = l0;
    let mut out = rgb;
    while l < 1.0 {
        l = (l + 0.01).min(1.0);
        out = hsl_to_rgb(l);
        if contrast(out) >= 3.0 {
            break;
        }
    }
    let to8 = |c: f64| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", to8(out.0), to8(out.1), to8(out.2))
}

fn default_theme() -> String {
    "dark".to_string()
}
fn default_zoom_factor() -> f64 {
    1.0
}
fn default_volume() -> f64 {
    1.0
}
fn default_true() -> bool {
    true
}
fn default_autosave_interval() -> u32 {
    5
}
fn default_hcut_save_location() -> String {
    "video".to_string()
}
fn default_accent() -> String {
    DEFAULT_ACCENT.to_string()
}
fn default_shortcut_preset() -> String {
    "hybridcut".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppSettings {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_zoom_factor", alias = "zoomFactor")]
    pub zoom_factor: f64,
    #[serde(default, alias = "defaultExportDir")]
    pub default_export_dir: String,
    #[serde(default = "default_true", alias = "snapToFramerateDefault")]
    pub snap_to_framerate_default: bool,
    #[serde(default = "default_true", alias = "snapToKeyframesDefault")]
    pub snap_to_keyframes_default: bool,
    #[serde(default = "default_true", alias = "autosaveEnabled")]
    pub autosave_enabled: bool,
    #[serde(default = "default_autosave_interval", alias = "autosaveInterval")]
    pub autosave_interval: u32,
    #[serde(default = "default_true", alias = "taskbarProgressEnabled")]
    pub taskbar_progress_enabled: bool,
    #[serde(default = "default_true", alias = "notificationsEnabled")]
    pub notifications_enabled: bool,
    #[serde(default = "default_hcut_save_location", alias = "hcutSaveLocation", alias = "acutSaveLocation")]
    pub hcut_save_location: String,
    #[serde(default, alias = "hcutCustomDir", alias = "acutCustomDir")]
    pub hcut_custom_dir: String,
    #[serde(default = "default_accent", alias = "accentColor")]
    pub accent_color: String,
    #[serde(default)]
    pub shortcuts: std::collections::HashMap<String, String>,
    #[serde(default = "default_shortcut_preset", alias = "shortcutPreset")]
    pub shortcut_preset: String,
    #[serde(default, alias = "customFfmpegPath")]
    pub custom_ffmpeg_path: String,
    #[serde(default, alias = "ownLanguages")]
    pub own_languages: Vec<String>,
    #[serde(default, alias = "customFfprobePath")]
    pub custom_ffprobe_path: String,
    #[serde(default = "default_snapshot_format", alias = "snapshotFormat")]
    pub snapshot_format: String,
    #[serde(default = "default_snapshot_quality", alias = "snapshotJpegQuality")]
    pub snapshot_jpeg_quality: u32,
    #[serde(default, alias = "keepSourceFileDate")]
    pub keep_source_file_date: bool,
    #[serde(default = "default_true", alias = "confirmCloseUnsaved")]
    pub confirm_close_unsaved: bool,
    #[serde(default = "default_chapter_import", alias = "chapterImport")]
    pub chapter_import: String,
    #[serde(default, alias = "autoUpdate")]
    pub auto_update: bool,
    #[serde(default = "default_true", alias = "hevcSystemDecoder")]
    pub hevc_system_decoder: bool,
    #[serde(default = "default_volume")]
    pub volume: f64,
}

fn default_snapshot_format() -> String {
    "png".to_string()
}
fn default_snapshot_quality() -> u32 {
    95
}
fn default_chapter_import() -> String {
    "ask".to_string()
}

static UNSAVED_CHANGES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_unsaved_changes(unsaved: bool) {
    UNSAVED_CHANGES.store(unsaved, std::sync::atomic::Ordering::Relaxed);
}

pub fn play_warning_sound() {
    #[cfg(windows)]
    {
        extern "system" {
            fn MessageBeep(u_type: u32) -> i32;
        }
        unsafe {
            MessageBeep(0x30);
        }
    }
}

pub fn has_unsaved_changes() -> bool {
    UNSAVED_CHANGES.load(std::sync::atomic::Ordering::Relaxed)
}

fn same_media_path(a: &str, b: &str) -> bool {
    let norm = |p: &str| p.trim().replace('/', "\\").to_lowercase();
    norm(a) == norm(b)
}

pub fn find_project_file(media_path: &str, settings: &AppSettings) -> Option<(std::path::PathBuf, Option<ProjectData>)> {
    let media = std::path::Path::new(media_path);
    let stem = media.file_stem()?.to_string_lossy().to_string();
    let custom = settings.hcut_custom_dir.trim();
    let dir = if settings.hcut_save_location == "custom" && !custom.is_empty() && std::path::Path::new(custom).is_dir() {
        std::path::PathBuf::from(custom)
    } else {
        media.parent()?.to_path_buf()
    };
    for n in 1..=50 {
        let name = if n == 1 { format!("{}.hcut", stem) } else { format!("{} ({}).hcut", stem, n) };
        let candidate = dir.join(name);
        if !candidate.exists() {
            return Some((candidate, None));
        }
        let own = std::fs::read_to_string(&candidate)
            .ok()
            .and_then(|t| serde_json::from_str::<ProjectData>(&t).ok())
            .filter(|proj| same_media_path(&proj.media_path, media_path));
        if let Some(proj) = own {
            return Some((candidate, Some(proj)));
        }
    }
    None
}

pub fn needs_close_confirm() -> bool {
    UNSAVED_CHANGES.load(std::sync::atomic::Ordering::Relaxed) && load_settings().confirm_close_unsaved
}

#[allow(unused_imports)]
pub use crate::media::bin_resolver::FfmpegDetectionResult;

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            zoom_factor: default_zoom_factor(),
            default_export_dir: String::new(),
            snap_to_framerate_default: true,
            snap_to_keyframes_default: true,
            autosave_enabled: true,
            autosave_interval: 5,
            taskbar_progress_enabled: true,
            notifications_enabled: true,
            hcut_save_location: default_hcut_save_location(),
            hcut_custom_dir: String::new(),
            accent_color: default_accent(),
            shortcuts: std::collections::HashMap::new(),
            shortcut_preset: default_shortcut_preset(),
            custom_ffmpeg_path: String::new(),
            own_languages: Vec::new(),
            custom_ffprobe_path: String::new(),
            snapshot_format: default_snapshot_format(),
            snapshot_jpeg_quality: default_snapshot_quality(),
            keep_source_file_date: false,
            confirm_close_unsaved: true,
            chapter_import: default_chapter_import(),
            auto_update: false,
            hevc_system_decoder: true,
            volume: default_volume(),
        }
    }
}

pub fn get_settings_file_path() -> std::path::PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        let dir = std::path::PathBuf::from(appdata).join("HybridCut");
        let _ = std::fs::create_dir_all(&dir);
        dir.join("settings.json")
    } else {
        std::path::PathBuf::from(".hybridcut_settings.json")
    }
}

pub fn load_settings() -> AppSettings {
    let p = get_settings_file_path();
    let settings = if let Ok(content) = std::fs::read_to_string(p) {
        if let Ok(mut s) = serde_json::from_str::<AppSettings>(&content) {
            if s.theme != "light" {
                s.theme = "dark".to_string();
            }
            s.volume = s.volume.clamp(0.0, 1.0);
            s
        } else {
            AppSettings::default()
        }
    } else {
        AppSettings::default()
    };
    crate::media::bin_resolver::set_custom_ffmpeg_path(if settings.custom_ffmpeg_path.trim().is_empty() { None } else { Some(settings.custom_ffmpeg_path.clone()) });
    crate::media::bin_resolver::set_custom_ffprobe_path(if settings.custom_ffprobe_path.trim().is_empty() { None } else { Some(settings.custom_ffprobe_path.clone()) });
    crate::media::probe::set_hevc_system_decoder(settings.hevc_system_decoder);
    settings
}

pub fn save_settings(settings: &AppSettings) {
    crate::media::probe::set_hevc_system_decoder(settings.hevc_system_decoder);
    crate::media::bin_resolver::set_custom_ffmpeg_path(if settings.custom_ffmpeg_path.trim().is_empty() { None } else { Some(settings.custom_ffmpeg_path.clone()) });
    crate::media::bin_resolver::set_custom_ffprobe_path(if settings.custom_ffprobe_path.trim().is_empty() { None } else { Some(settings.custom_ffprobe_path.clone()) });
    let p = get_settings_file_path();
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = std::fs::write(p, json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_projects_open_at_normal_speed() {
        let mut clip: Segment = serde_json::from_str(r#"{"start": 1.0, "end": 9.0}"#).unwrap();
        assert!(!clip.has_speed());
        assert_eq!(clip.output_duration(), 8.0);
        clip.speed = 2.0;
        assert_eq!(clip.output_duration(), 4.0);
        assert_eq!((speed_text(1.25), speed_text(2.0)), ("1.25".to_string(), "2".to_string()));
    }

    #[test]
    fn test_camelcase_hcut_deserialization_and_normalization() {
        let camel_json = r##"{
            "version": 1,
            "name": "my_video",
            "sourceFilePath": "C:\\videos\\test.mp4",
            "sourceFileName": "test.mp4",
            "segments": [
                {
                    "id": "seg-1",
                    "name": "Clip 1",
                    "start": 5.0,
                    "end": 20.0,
                    "color": "#14b8a6"
                }
            ],
            "activeSegmentId": "seg-1",
            "exportSettings": {
                "outputDirectory": "C:\\output",
                "outputContainer": "mkv",
                "rotateDeg": 90,
                "flip": "horizontal",
                "cropMode": "16:9"
            },
            "currentTime": 14.852,
            "framerate": 60.0
        }"##;

        let mut proj: ProjectData = serde_json::from_str(camel_json).expect("Failed to deserialize camelCase project JSON");
        proj.normalize();

        assert_eq!(proj.media_path, "C:\\videos\\test.mp4");
        assert!((proj.current_time - 14.852).abs() < 1e-4, "currentTime was not restored from camelCase format!");
        assert_eq!(proj.segments.len(), 1);
        assert_eq!(proj.active_segment_id, Some("seg-1".to_string()));
        assert_eq!(proj.output_container, "mkv");
        assert_eq!(proj.output_dir, "C:\\output");
        assert_eq!(proj.rotate_deg, 90);
        assert_eq!(proj.flip, "horizontal");
        assert_eq!(proj.crop_mode, "16:9");
    }

    #[test]
    fn test_hybridcut_project_deserialization() {
        let hybridcut_json = r#"{
            "version": 1,
            "media_path": "/home/user/video.mp4",
            "current_time": 25.4333,
            "segments": [],
            "active_segment_id": null,
            "output_container": "mp4",
            "output_dir": "/home/user/out",
            "rotate_deg": 0,
            "flip": "none",
            "crop_mode": "original"
        }"#;

        let mut proj: ProjectData = serde_json::from_str(hybridcut_json).expect("Failed to deserialize HybridCut project JSON");
        proj.normalize();

        assert_eq!(proj.media_path, "/home/user/video.mp4");
        assert!((proj.current_time - 25.4333).abs() < 1e-4);
        assert_eq!(proj.output_container, "mp4");
    }

    #[test]
    fn test_project_cross_compatibility_serialization() {
        let mut exp = serde_json::Map::new();
        exp.insert("outputDirectory".to_string(), serde_json::Value::String("C:\\out".to_string()));
        exp.insert("outputContainer".to_string(), serde_json::Value::String("mp4".to_string()));

        let proj = ProjectData {
            version: 1,
            media_path: "C:\\media\\file.mp4".to_string(),
            current_time: 18.75,
            segments: vec![Segment::new("s1", "Clip 1", 10.0, 30.0, "#14b8a6")],
            active_segment_id: Some("s1".to_string()),
            output_container: "mp4".to_string(),
            output_dir: "C:\\out".to_string(),
            rotate_deg: 0,
            flip: "none".to_string(),
            crop_mode: "original".to_string(),
            crop_position: 50.0,
            custom_crop: None,
            color_grade: ColorGradeSettings::default(),
            export_settings: Some(serde_json::Value::Object(exp)),
            append_sources: None,
        };

        let serialized_str = serde_json::to_string(&proj).expect("Stringify failed");
        assert!(serialized_str.contains("\"currentTime\":18.75"));
        assert!(serialized_str.contains("\"sourceFilePath\":\"C:\\\\media\\\\file.mp4\""));
        assert!(serialized_str.contains("\"activeSegmentId\":\"s1\""));
        assert!(serialized_str.contains("\"outputContainer\":\"mp4\""));

        let mut read_back: ProjectData = serde_json::from_str(&serialized_str).expect("Readback failed");
        read_back.normalize();
        assert!((read_back.current_time - 18.75).abs() < 1e-6);
        assert_eq!(read_back.media_path, "C:\\media\\file.mp4");
        assert_eq!(read_back.active_segment_id, Some("s1".to_string()));
    }

    #[test]
    fn test_camelcase_custom_crop_and_crop_position() {
        let camel_json = r#"{
            "version": 1,
            "sourceFilePath": "C:\\videos\\cinema.mp4",
            "segments": [],
            "exportSettings": {
                "cropMode": "custom",
                "cropPosition": 65.5,
                "customCrop": {
                    "x": 0.05,
                    "y": 0.12,
                    "width": 0.90,
                    "height": 0.76
                }
            },
            "currentTime": 0.0
        }"#;

        let mut proj: ProjectData = serde_json::from_str(camel_json).expect("Failed to deserialize camelCase crop JSON");
        proj.normalize();

        assert_eq!(proj.crop_mode, "custom");
        assert!((proj.crop_position - 65.5).abs() < 1e-4);
        assert!(proj.custom_crop.is_some());
        let crop = proj.custom_crop.unwrap();
        assert!((crop.x - 0.05).abs() < 1e-4);
        assert!((crop.y - 0.12).abs() < 1e-4);
        assert!((crop.width - 0.90).abs() < 1e-4);
        assert!((crop.height - 0.76).abs() < 1e-4);
    }

    #[test]
    fn test_compute_new_segment_range_after_cut() {
        let seg1 = Segment::new("seg-1", "Clip 1", 10.0, 25.0, "#14b8a6");
        let segments = vec![seg1];

        let (start, end) = compute_new_segment_range(
            &segments,
            Some("seg-1"),
            25.0,
            100.0,
            30.0,
        ).unwrap();

        assert!((start - 25.0).abs() < 1e-4, "Start should be 25.0, got {}", start);
        assert!((end - 100.0).abs() < 1e-4, "End should be 100.0, got {}", end);
    }

    #[test]
    fn test_compute_new_segment_range_multiple_cuts() {
        let seg1 = Segment::new("seg-1", "Clip 1", 5.0, 15.0, "#14b8a6");
        let seg2 = Segment::new("seg-2", "Clip 2", 20.0, 35.0, "#3b82f6");
        let segments = vec![seg1, seg2];

        let (start, end) = compute_new_segment_range(
            &segments,
            Some("seg-2"),
            35.0,
            80.0,
            30.0,
        ).unwrap();

        assert!((start - 35.0).abs() < 1e-4, "Start should be 35.0, got {}", start);
        assert!((end - 80.0).abs() < 1e-4, "End should be 80.0, got {}", end);
    }

    #[test]
    fn test_compute_new_segment_range_none_when_covered() {
        let seg1 = Segment::new("seg-1", "Clip 1", 0.0, 60.0, "#14b8a6");
        let segments = vec![seg1];
        assert!(compute_new_segment_range(&segments, Some("seg-1"), 15.0, 60.0, 30.0).is_none());
    }

    #[test]
    fn test_compute_new_segment_range_fills_before_clip() {
        let seg1 = Segment::new("seg-1", "Clip 1", 30.0, 40.0, "#14b8a6");
        let seg2 = Segment::new("seg-2", "Clip 2", 40.0, 60.0, "#3b82f6");
        let segments = vec![seg1, seg2];
        let (start, end) = compute_new_segment_range(&segments, Some("seg-2"), 50.0, 60.0, 30.0).unwrap();
        assert!(start.abs() < 1e-4, "Start should be 0, got {}", start);
        assert!((end - 30.0).abs() < 1e-4, "End should be 30.0, got {}", end);
    }

    #[test]
    fn test_compute_new_segment_range_gap_between_clips() {
        let seg1 = Segment::new("seg-1", "Clip 1", 0.0, 10.0, "#14b8a6");
        let seg2 = Segment::new("seg-2", "Clip 2", 25.0, 60.0, "#3b82f6");
        let segments = vec![seg1, seg2];
        let (start, end) = compute_new_segment_range(&segments, Some("seg-2"), 30.0, 60.0, 30.0).unwrap();
        assert!((start - 10.0).abs() < 1e-4, "Start should be 10.0, got {}", start);
        assert!((end - 25.0).abs() < 1e-4, "End should be 25.0, got {}", end);
    }
}





