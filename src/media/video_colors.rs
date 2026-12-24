//! Which color standard a video uses, so pictures, previews and exports all show the same colors.
//!
//! Video stores colors in one of a few ways (BT.601 for SD, BT.709 for HD, BT.2020 for HDR) and
//! says which one in its color tags. Many files have no tags, or only some. Players then go by
//! size: BT.709 from 720 lines up, BT.601 below. HybridCut follows the same rule.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::SystemTime;

/// The two kinds of HDR brightness curves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hdr {
    Pq,
    Hlg,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoColors {
    /// Name for the scale filter's `in_color_matrix` / `out_color_matrix`.
    pub matrix: &'static str,
    /// The file has all three color tags, so nothing has to be guessed.
    pub tagged: bool,
    pub hdr: Option<Hdr>,
    /// The video stores RGB (some screen recordings). `matrix` is then the one to convert to.
    pub rgb: bool,
}

impl VideoColors {
    /// `text` holds ffprobe's `name=value` lines.
    fn from_probe(text: &str) -> Option<Self> {
        let value = |name: &str| {
            text.lines()
                .find_map(|l| l.trim().strip_prefix(name)?.strip_prefix('='))
                .unwrap_or("")
        };
        let height: u32 = value("height").parse().ok()?;
        let pix_fmt = value("pix_fmt");
        let rgb = ["gbr", "rgb", "bgr", "argb", "abgr", "0rgb", "0bgr", "pal8"]
            .iter()
            .any(|p| pix_fmt.starts_with(p));
        let tagged = ["color_space", "color_transfer", "color_primaries"]
            .iter()
            .all(|tag| !matches!(value(tag), "" | "unknown" | "reserved"));
        let by_size = if height >= 720 { "bt709" } else { "bt601" };
        let matrix = if rgb || !tagged {
            by_size
        } else {
            match value("color_space") {
                "bt709" => "bt709",
                "bt470bg" | "smpte170m" => "bt601",
                "bt2020nc" => "bt2020",
                "smpte240m" => "smpte240m",
                "fcc" => "fcc",
                _ => "auto",
            }
        };
        let hdr = match value("color_transfer") {
            "smpte2084" if tagged && !rgb => Some(Hdr::Pq),
            "arib-std-b67" if tagged && !rgb => Some(Hdr::Hlg),
            _ => None,
        };
        Some(Self { matrix, tagged, hdr, rgb })
    }

    /// Filter that writes the missing color tags. Needed when the picture size changes: players
    /// go by size when there are no tags, so an HD video cropped below 720 lines would be shown
    /// with SD colors. None when the video already has its tags.
    pub fn tag_filter(&self) -> Option<String> {
        if self.tagged && !self.rgb {
            return None;
        }
        let tag = if self.matrix == "bt709" { "bt709" } else { "smpte170m" };
        Some(format!("setparams=colorspace={tag}:color_primaries={tag}:color_trc={tag}"))
    }

    /// Filter that writes the tag for `matrix` again. The color adjustments go through RGB, which
    /// drops it.
    pub fn matrix_tag_filter(&self) -> Option<String> {
        let tag = match self.matrix {
            "auto" => return None,
            "bt601" => "smpte170m",
            "bt2020" => "bt2020nc",
            other => other,
        };
        Some(format!("setparams=colorspace={tag}"))
    }

    /// Options to add to a `scale` filter that converts this video to the colors of `target`.
    pub fn scale_options(&self, target: &str) -> String {
        format!(":in_color_matrix={}:out_color_matrix={}:{}", self.matrix, target, SCALE_FLAGS)
    }

    /// `scale_options`, but HDR also becomes normal video, with the brightness the preview shows.
    pub fn sdr_options(&self, target: &str) -> String {
        let Some(lut) = self.hdr.and_then(hdr_lut_file) else {
            return self.scale_options(target);
        };
        let lut = lut.to_string_lossy().replace('\\', "/").replace(':', "\\:");
        format!(
            ":in_color_matrix={}:{SCALE_FLAGS},format=gbrp16le,lut3d=file='{lut}':interp=tetrahedral,\
             sidedata=mode=delete,format=gbrp,scale=out_color_matrix={target}:{SCALE_FLAGS}",
            self.matrix
        )
    }

    /// `sdr_options` for a frame saved as a picture: JPEG and WebP are always shown as BT.601.
    pub fn still_options(&self) -> String {
        self.sdr_options("bt601")
    }
}

const SCALE_FLAGS: &str = "flags=bicubic+accurate_rnd+full_chroma_int";

/// Table for ffmpeg's `lut3d` filter that turns HDR into normal video. Written once to the
/// temporary folder. None when that fails.
fn hdr_lut_file(hdr: Hdr) -> Option<PathBuf> {
    let name = if hdr == Hdr::Pq { "pq" } else { "hlg" };
    let path = std::env::temp_dir().join(format!("hybridcut_hdr_{name}_1.cube"));
    if path.exists() {
        return Some(path);
    }
    const SIZE: usize = 33;
    let mut text = format!("LUT_3D_SIZE {SIZE}\n");
    let level = |i: usize| i as f64 / (SIZE - 1) as f64;
    for b in 0..SIZE {
        for g in 0..SIZE {
            for r in 0..SIZE {
                let c = hdr_to_sdr(hdr, [level(r), level(g), level(b)]);
                text.push_str(&format!("{:.5} {:.5} {:.5}\n", c[0], c[1], c[2]));
            }
        }
    }
    // Several exports can start together: write under another name, then move it into place.
    let part = path.with_extension(format!("{}_{}.part", std::process::id(), fastrand::u32(..)));
    std::fs::write(&part, text).ok()?;
    if std::fs::rename(&part, &path).is_err() {
        let _ = std::fs::remove_file(&part);
    }
    path.exists().then_some(path)
}

/// One HDR color (BT.2020, 0 to 1) as a normal screen color. Follows what the preview's browser
/// engine shows for HDR video on a normal screen.
fn hdr_to_sdr(hdr: Hdr, rgb: [f64; 3]) -> [f64; 3] {
    // Light, where 1.0 is the white of a normal picture (203 nits).
    let light = match hdr {
        Hdr::Pq => rgb.map(|v| {
            let p = v.powf(1.0 / 78.84375);
            let n = ((p - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * p)).powf(1.0 / 0.1593017578125);
            n * 10000.0 / 203.0
        }),
        Hdr::Hlg => {
            let scene = rgb.map(|v| {
                if v <= 0.5 {
                    v * v / 3.0
                } else {
                    (((v - 0.55991073) / 0.17883277).exp() + 0.28466892) / 12.0
                }
            });
            let luma = 0.2627 * scene[0] + 0.678 * scene[1] + 0.0593 * scene[2];
            scene.map(|v| v * luma.max(1e-9).powf(0.2) * 1000.0 / 203.0)
        }
    };
    // Normal brightness is halved to make room for highlights, which are pressed together up to
    // 1000 nits.
    let max = light[0].max(light[1]).max(light[2]);
    let gain = if max >= 1000.0 / 203.0 {
        1.0 / max
    } else {
        let over = (max - 1.0).max(0.0);
        (1.0 - 0.045 * over) / (2.0 * (1.0 + 0.275 * over))
    };
    let [r, g, b] = light.map(|v| v * gain);
    // BT.2020 to the smaller range of normal screens, then the screen's brightness curve.
    [
        1.660491 * r - 0.587641 * g - 0.072850 * b,
        -0.124550 * r + 1.132900 * g - 0.008349 * b,
        -0.018151 * r - 0.100579 * g + 1.118730 * b,
    ]
    .map(|v| {
        let v = v.clamp(0.0, 1.0);
        if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
    })
}

/// The colors of the first video track of a file. Remembered per file.
pub fn video_colors(file_path: &str) -> VideoColors {
    type Key = (String, Option<SystemTime>);
    static CACHE: Mutex<Vec<(Key, VideoColors)>> = Mutex::new(Vec::new());
    let modified = std::fs::metadata(file_path).and_then(|m| m.modified()).ok();
    let key: Key = (file_path.to_string(), modified);
    if let Ok(cache) = CACHE.lock() {
        if let Some((_, colors)) = cache.iter().find(|(k, _)| *k == key) {
            return colors.clone();
        }
    }

    let mut cmd = Command::new(super::bin_resolver::resolve_binary("ffprobe"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let out = cmd
        .args([
            "-v", "error", "-probesize", "5000000", "-analyzeduration", "2000000",
            "-select_streams", "v:0", "-show_entries",
            "stream=height,pix_fmt,color_space,color_transfer,color_primaries",
            "-of", "default=noprint_wrappers=1", file_path,
        ])
        .stderr(Stdio::null())
        .output();
    let found = out.ok().and_then(|o| VideoColors::from_probe(&String::from_utf8_lossy(&o.stdout)));
    let Some(colors) = found else {
        // Unreadable: leave the colors to ffmpeg.
        return VideoColors { matrix: "auto", tagged: true, hdr: None, rgb: false };
    };
    if let Ok(mut cache) = CACHE.lock() {
        if cache.len() >= 50 {
            cache.remove(0);
        }
        cache.push((key, colors.clone()));
    }
    colors
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colors(height: u32, pix_fmt: &str, tags: [&str; 3]) -> VideoColors {
        VideoColors::from_probe(&format!(
            "pix_fmt={pix_fmt}\nheight={height}\ncolor_space={}\ncolor_transfer={}\ncolor_primaries={}\n",
            tags[0], tags[1], tags[2]
        ))
        .unwrap()
    }

    #[test]
    fn untagged_video_goes_by_size() {
        let none = ["unknown"; 3];
        assert_eq!(colors(1080, "yuv420p", none).matrix, "bt709");
        assert_eq!(colors(720, "yuv420p", none).matrix, "bt709");
        assert_eq!(colors(534, "yuv420p", none).matrix, "bt601");
        assert!(colors(1080, "yuv420p", none).tag_filter().unwrap().contains("color_trc=bt709"));
        // One tag alone is ignored by players, so it doesn't count.
        assert_eq!(colors(480, "yuv420p", ["bt709", "unknown", "unknown"]).matrix, "bt601");
    }

    #[test]
    fn tagged_video_keeps_its_own_colors() {
        let sd = colors(480, "yuv420p", ["bt709"; 3]);
        assert_eq!((sd.matrix, sd.tag_filter()), ("bt709", None));
        let hd = colors(1080, "yuv420p", ["smpte170m"; 3]);
        assert_eq!((hd.matrix, hd.tag_filter()), ("bt601", None));
        let hdr = colors(2160, "yuv420p10le", ["bt2020nc", "smpte2084", "bt2020"]);
        assert_eq!((hdr.matrix, hdr.hdr), ("bt2020", Some(Hdr::Pq)));
        assert!(hdr.scale_options("bt2020").contains("out_color_matrix=bt2020"));
    }

    #[test]
    fn hdr_becomes_normal_brightness() {
        assert_eq!(hdr_to_sdr(Hdr::Pq, [0.0; 3]), [0.0; 3]);
        // White of a normal picture (203 nits) in both curves, and the brightest highlight.
        for (hdr, white) in [(Hdr::Pq, 0.5807), (Hdr::Hlg, 0.7499)] {
            let c = hdr_to_sdr(hdr, [white; 3]);
            assert!(c.iter().all(|v| (v - 0.735).abs() < 0.01), "{:?} {:?}", hdr, c);
            assert!(hdr_to_sdr(hdr, [1.0; 3]).iter().all(|v| (v - 1.0).abs() < 0.01));
        }
    }

    #[test]
    fn rgb_video_is_converted_by_size() {
        let rgb = colors(1080, "gbrp", ["gbr", "unknown", "unknown"]);
        assert_eq!((rgb.matrix, rgb.rgb), ("bt709", true));
        assert!(rgb.tag_filter().is_some());
        assert!(VideoColors::from_probe("").is_none());
    }
}
