use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Represents a single Primary Color Wheel (Lift, Gamma, Gain, or Offset).
/// `r`, `g`, `b` are chroma/channel offsets in `[-1.0, 1.0]` (0.0 is neutral).
/// `master` is the master luminance jog wheel offset in `[-1.0, 1.0]` (0.0 is neutral).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct ColorWheelValue {
    #[serde(default)]
    pub r: f64,
    #[serde(default)]
    pub g: f64,
    #[serde(default)]
    pub b: f64,
    #[serde(default)]
    pub master: f64,
}

impl Default for ColorWheelValue {
    fn default() -> Self {
        Self {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            master: 0.0,
        }
    }
}

impl ColorWheelValue {
    pub fn is_neutral(&self) -> bool {
        self.r.abs() < 1e-4
            && self.g.abs() < 1e-4
            && self.b.abs() < 1e-4
            && self.master.abs() < 1e-4
    }
}

/// Control point on a Custom Curve (`x` input in `[0.0, 1.0]`, `y` output in `[0.0, 1.0]`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct CurvePoint {
    pub x: f64,
    pub y: f64,
}

impl CurvePoint {
    pub fn new(x: f64, y: f64) -> Self {
        Self {
            x: x.clamp(0.0, 1.0),
            y: y.clamp(0.0, 1.0),
        }
    }
}

pub fn default_curve_points() -> Vec<CurvePoint> {
    vec![CurvePoint::new(0.0, 0.0), CurvePoint::new(1.0, 1.0)]
}

pub fn is_curve_points_neutral(pts: &[CurvePoint]) -> bool {
    if pts.len() < 2 {
        return true;
    }
    if pts.len() == 2 {
        return (pts[0].x - 0.0).abs() < 1e-3
            && (pts[0].y - 0.0).abs() < 1e-3
            && (pts[1].x - 1.0).abs() < 1e-3
            && (pts[1].y - 1.0).abs() < 1e-3;
    }
    pts.iter().all(|p| (p.x - p.y).abs() < 1e-3)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ColorCurves {
    #[serde(default = "default_curve_points")]
    pub master: Vec<CurvePoint>,
    #[serde(default = "default_curve_points")]
    pub red: Vec<CurvePoint>,
    #[serde(default = "default_curve_points")]
    pub green: Vec<CurvePoint>,
    #[serde(default = "default_curve_points")]
    pub blue: Vec<CurvePoint>,
}

impl Default for ColorCurves {
    fn default() -> Self {
        Self {
            master: default_curve_points(),
            red: default_curve_points(),
            green: default_curve_points(),
            blue: default_curve_points(),
        }
    }
}

impl ColorCurves {
    pub fn is_neutral(&self) -> bool {
        is_curve_points_neutral(&self.master)
            && is_curve_points_neutral(&self.red)
            && is_curve_points_neutral(&self.green)
            && is_curve_points_neutral(&self.blue)
    }
}

fn default_luma_mix() -> f64 {
    100.0
}

fn default_pivot() -> f64 {
    0.435
}

fn default_lut_intensity() -> f64 {
    100.0
}

/// Complete Color Grading state.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ColorGradeSettings {
    #[serde(default)]
    pub enabled: bool,

    // Primary Color Wheels (Lift / Gamma / Gain / Offset)
    #[serde(default)]
    pub lift: ColorWheelValue,
    #[serde(default)]
    pub gamma: ColorWheelValue,
    #[serde(default)]
    pub gain: ColorWheelValue,
    #[serde(default)]
    pub offset: ColorWheelValue,
    #[serde(default = "default_luma_mix", alias = "lumaMix")]
    pub luma_mix: f64,

    // Primary Bars / Sliders
    #[serde(default)]
    pub temperature: f64, // -100..+100 (Cool Blue .. Warm Amber)
    #[serde(default)]
    pub tint: f64,        // -100..+100 (Green .. Magenta)
    #[serde(default)]
    pub contrast: f64,    // -100..+100 (S-curve contrast around pivot)
    #[serde(default = "default_pivot")]
    pub pivot: f64,       // 0.10..0.90 (Contrast center pivot, default 0.435)
    #[serde(default, alias = "midtoneDetail")]
    pub midtone_detail: f64, // -100..+100 (Local midtone clarity / skin softening)
    #[serde(default, alias = "colorBoost")]
    pub color_boost: f64, // -100..+100 (Skin-protected vibrance)
    #[serde(default)]
    pub shadows: f64,     // -100..+100 (Shadow tonal zone recovery/depth)
    #[serde(default)]
    pub highlights: f64,  // -100..+100 (Highlight tonal zone recovery/gain)
    #[serde(default)]
    pub saturation: f64,  // -100..+100 (-100 = monochrome, 0 = normal, +100 = 2x)
    #[serde(default)]
    pub hue: f64,         // -180..+180 degrees

    // Custom Spline Curves (Y, R, G, B)
    #[serde(default)]
    pub curves: ColorCurves,

    // Legacy fields retained for backwards-compatible project deserialization
    #[serde(default, skip_serializing)]
    pub lut_path: Option<String>,
    #[serde(default = "default_lut_intensity", skip_serializing)]
    pub lut_intensity: f64,
}

impl Default for ColorGradeSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            lift: ColorWheelValue::default(),
            gamma: ColorWheelValue::default(),
            gain: ColorWheelValue::default(),
            offset: ColorWheelValue::default(),
            luma_mix: default_luma_mix(),
            temperature: 0.0,
            tint: 0.0,
            contrast: 0.0,
            pivot: default_pivot(),
            midtone_detail: 0.0,
            color_boost: 0.0,
            shadows: 0.0,
            highlights: 0.0,
            saturation: 0.0,
            hue: 0.0,
            curves: ColorCurves::default(),
            lut_path: None,
            lut_intensity: default_lut_intensity(),
        }
    }
}

impl ColorGradeSettings {
    /// Returns true if any parameter deviates from neutral (regardless of `enabled`).
    pub fn has_adjustments(&self) -> bool {
        !self.lift.is_neutral()
            || !self.gamma.is_neutral()
            || !self.gain.is_neutral()
            || !self.offset.is_neutral()
            || self.temperature.abs() > 0.05
            || self.tint.abs() > 0.05
            || self.contrast.abs() > 0.05
            || (self.contrast.abs() > 0.05 && (self.pivot - 0.435).abs() > 0.005)
            || self.midtone_detail.abs() > 0.05
            || self.color_boost.abs() > 0.05
            || self.shadows.abs() > 0.05
            || self.highlights.abs() > 0.05
            || self.saturation.abs() > 0.05
            || self.hue.abs() > 0.05
            || !self.curves.is_neutral()
    }

    /// Returns true if color grading is enabled AND has non-neutral adjustments.
    pub fn is_active(&self) -> bool {
        self.enabled && self.has_adjustments()
    }

    /// Resets all grading parameters to neutral while preserving `enabled`.
    pub fn reset_parameters(&mut self) {
        let was_enabled = self.enabled;
        *self = Self::default();
        self.enabled = was_enabled;
    }

    /// Short human-readable summary of active adjustments for UI badges.
    pub fn summary_badge(&self) -> String {
        if !self.is_active() {
            return "Inactive".to_string();
        }
        let mut parts = Vec::new();
        if self.contrast.abs() > 0.05
            || self.shadows.abs() > 0.05
            || self.highlights.abs() > 0.05
            || self.gamma.master.abs() > 1e-4
            || self.lift.master.abs() > 1e-4
            || self.gain.master.abs() > 1e-4
            || self.offset.master.abs() > 1e-4
            || !self.curves.is_neutral()
        {
            parts.push("Light");
        }
        if self.temperature.abs() > 0.05
            || self.tint.abs() > 0.05
            || self.saturation.abs() > 0.05
            || self.color_boost.abs() > 0.05
            || self.hue.abs() > 0.05
            || [self.lift, self.gamma, self.gain, self.offset]
                .iter()
                .any(|w| w.r.abs() > 1e-4 || w.g.abs() > 1e-4 || w.b.abs() > 1e-4)
        {
            parts.push("Color");
        }
        if self.midtone_detail.abs() > 0.05 {
            parts.push("Detail");
        }
        if parts.is_empty() {
            "Active".to_string()
        } else {
            parts.join(" + ")
        }
    }
}

/// Evaluates Fritsch-Carlson monotonic cubic Hermite spline at `lut_size` evenly spaced samples in `[0.0, 1.0]`.
/// Guaranteed C1 smooth and overshoot-free between control points.
pub fn evaluate_monotonic_spline(points: &[CurvePoint], lut_size: usize) -> Vec<f64> {
    let n_samples = lut_size.max(2);
    if points.is_empty() {
        return (0..n_samples)
            .map(|i| i as f64 / (n_samples - 1) as f64)
            .collect();
    }

    let mut sorted: Vec<CurvePoint> = points
        .iter()
        .map(|p| CurvePoint::new(p.x, p.y))
        .collect();
    sorted.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));

    // Deduplicate points with virtually identical X
    let mut pts: Vec<CurvePoint> = Vec::with_capacity(sorted.len());
    for p in sorted {
        if let Some(last) = pts.last_mut() {
            if (p.x - last.x).abs() < 1e-4 {
                last.y = p.y;
                continue;
            }
        }
        pts.push(p);
    }

    if pts.len() == 1 {
        return vec![pts[0].y.clamp(0.0, 1.0); n_samples];
    }

    let n = pts.len();
    let mut dx = vec![0.0; n - 1];
    let mut dy = vec![0.0; n - 1];
    let mut ms = vec![0.0; n - 1];

    for i in 0..(n - 1) {
        dx[i] = (pts[i + 1].x - pts[i].x).max(1e-6);
        dy[i] = pts[i + 1].y - pts[i].y;
        ms[i] = dy[i] / dx[i];
    }

    // Tangents at each knot
    let mut c1 = vec![0.0; n];
    c1[0] = ms[0];
    c1[n - 1] = ms[n - 2];
    for i in 0..(n - 2) {
        let m0 = ms[i];
        let m1 = ms[i + 1];
        if m0 * m1 <= 0.0 {
            c1[i + 1] = 0.0;
        } else {
            let dx0 = dx[i];
            let dx1 = dx[i + 1];
            let common = dx0 + dx1;
            c1[i + 1] = 3.0 * common / ((common + dx1) / m0 + (common + dx0) / m1);
        }
    }

    // Fritsch-Carlson monotonicity constraint
    for i in 0..(n - 1) {
        if ms[i].abs() < 1e-9 {
            c1[i] = 0.0;
            c1[i + 1] = 0.0;
        } else {
            let alpha = c1[i] / ms[i];
            let beta = c1[i + 1] / ms[i];
            let hypot = (alpha * alpha + beta * beta).sqrt();
            if hypot > 3.0 {
                let tau = 3.0 / hypot;
                c1[i] = tau * alpha * ms[i];
                c1[i + 1] = tau * beta * ms[i];
            }
        }
    }

    let mut out = Vec::with_capacity(n_samples);
    for s_idx in 0..n_samples {
        let x = s_idx as f64 / (n_samples - 1) as f64;
        let y = if x <= pts[0].x {
            pts[0].y
        } else if x >= pts[n - 1].x {
            pts[n - 1].y
        } else {
            // Find segment
            let mut seg = 0;
            for i in 0..(n - 1) {
                if x >= pts[i].x && x <= pts[i + 1].x {
                    seg = i;
                    break;
                }
            }
            let h = dx[seg];
            let t = ((x - pts[seg].x) / h).clamp(0.0, 1.0);
            let t2 = t * t;
            let t3 = t2 * t;
            let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
            let h10 = t3 - 2.0 * t2 + t;
            let h01 = -2.0 * t3 + 3.0 * t2;
            let h11 = t3 - t2;
            h00 * pts[seg].y + h10 * h * c1[seg] + h01 * pts[seg + 1].y + h11 * h * c1[seg + 1]
        };
        out.push(y.clamp(0.0, 1.0));
    }
    out
}

#[inline]
fn sample_1d_lut(lut: &[f64], val: f64) -> f64 {
    let clamped = val.clamp(0.0, 1.0);
    let max_idx = (lut.len() - 1) as f64;
    let pos = clamped * max_idx;
    let idx0 = (pos.floor() as usize).min(lut.len() - 1);
    let idx1 = (idx0 + 1).min(lut.len() - 1);
    let frac = pos - idx0 as f64;
    lut[idx0] * (1.0 - frac) + lut[idx1] * frac
}

/// Precomputed 1D Curve tables for fast batch pixel evaluation.
pub struct CompiledColorGrade {
    pub settings: ColorGradeSettings,
    pub curve_master: Vec<f64>,
    pub curve_r: Vec<f64>,
    pub curve_g: Vec<f64>,
    pub curve_b: Vec<f64>,
    pub has_curves: bool,
}

impl CompiledColorGrade {
    pub fn new(settings: &ColorGradeSettings) -> Self {
        let has_curves = !settings.curves.is_neutral();
        let curve_master = evaluate_monotonic_spline(&settings.curves.master, 256);
        let curve_r = evaluate_monotonic_spline(&settings.curves.red, 256);
        let curve_g = evaluate_monotonic_spline(&settings.curves.green, 256);
        let curve_b = evaluate_monotonic_spline(&settings.curves.blue, 256);

        Self {
            settings: settings.clone(),
            curve_master,
            curve_r,
            curve_g,
            curve_b,
            has_curves,
        }
    }

    /// Evaluates the color grading pipeline on an RGB pixel in `[0.0, 1.0]`.
    /// This exact math is mirrored in `assets/color_grading.js` WebGL2 fragment shader.
    pub fn evaluate_pixel(&self, r_in: f64, g_in: f64, b_in: f64) -> (f64, f64, f64) {
        let s = &self.settings;
        if !s.enabled {
            return (
                r_in.clamp(0.0, 1.0),
                g_in.clamp(0.0, 1.0),
                b_in.clamp(0.0, 1.0),
            );
        }

        let mut r = r_in.clamp(0.0, 1.0);
        let mut g = g_in.clamp(0.0, 1.0);
        let mut b = b_in.clamp(0.0, 1.0);

        // 1. White Balance (Temperature & Tint) with Rec.709 Luma Preservation
        if s.temperature.abs() > 1e-4 || s.tint.abs() > 1e-4 {
            let temp = (s.temperature / 100.0).clamp(-1.0, 1.0);
            let tint = (s.tint / 100.0).clamp(-1.0, 1.0);
            let gr = (1.0 + 0.28 * temp + 0.12 * tint).max(0.1);
            let gg = (1.0 - 0.18 * tint + 0.02 * temp).max(0.1);
            let gb = (1.0 - 0.28 * temp + 0.12 * tint).max(0.1);
            let luma_scale = (0.2126 * gr + 0.7152 * gg + 0.0722 * gb).max(0.1);
            r *= gr / luma_scale;
            g *= gg / luma_scale;
            b *= gb / luma_scale;
        }

        // 2. Primary Wheels: Offset, Lift, Gain, Gamma with Luma Mix
        let luma_mix = (s.luma_mix / 100.0).clamp(0.0, 1.0);

        // 2a. Offset (Global printer lights)
        if !s.offset.is_neutral() {
            let dl = 0.2126 * s.offset.r + 0.7152 * s.offset.g + 0.0722 * s.offset.b;
            let dr = (s.offset.r - luma_mix * dl) + s.offset.master;
            let dg = (s.offset.g - luma_mix * dl) + s.offset.master;
            let db = (s.offset.b - luma_mix * dl) + s.offset.master;
            r += 0.45 * dr;
            g += 0.45 * dg;
            b += 0.45 * db;
        }

        // 2b. Lift (Shadows pivot around white 1.0)
        if !s.lift.is_neutral() {
            let dl = 0.2126 * s.lift.r + 0.7152 * s.lift.g + 0.0722 * s.lift.b;
            let lr = 0.45 * ((s.lift.r - luma_mix * dl) + s.lift.master);
            let lg = 0.45 * ((s.lift.g - luma_mix * dl) + s.lift.master);
            let lb = 0.45 * ((s.lift.b - luma_mix * dl) + s.lift.master);
            r = r * (1.0 - lr) + lr;
            g = g * (1.0 - lg) + lg;
            b = b * (1.0 - lb) + lb;
        }

        // 2c. Gain (Highlights scale around black 0.0)
        if !s.gain.is_neutral() {
            let dl = 0.2126 * s.gain.r + 0.7152 * s.gain.g + 0.0722 * s.gain.b;
            let gr = (1.0 + 0.85 * ((s.gain.r - luma_mix * dl) + s.gain.master)).max(0.05);
            let gg = (1.0 + 0.85 * ((s.gain.g - luma_mix * dl) + s.gain.master)).max(0.05);
            let gb = (1.0 + 0.85 * ((s.gain.b - luma_mix * dl) + s.gain.master)).max(0.05);
            r *= gr;
            g *= gg;
            b *= gb;
        }

        // 2d. Gamma (Midtones power law)
        if !s.gamma.is_neutral() {
            let dl = 0.2126 * s.gamma.r + 0.7152 * s.gamma.g + 0.0722 * s.gamma.b;
            let gmr = (s.gamma.r - luma_mix * dl) + s.gamma.master;
            let gmg = (s.gamma.g - luma_mix * dl) + s.gamma.master;
            let gmb = (s.gamma.b - luma_mix * dl) + s.gamma.master;
            let exp_r = 2.0_f64.powf(-1.35 * gmr.clamp(-1.0, 1.0));
            let exp_g = 2.0_f64.powf(-1.35 * gmg.clamp(-1.0, 1.0));
            let exp_b = 2.0_f64.powf(-1.35 * gmb.clamp(-1.0, 1.0));
            r = r.clamp(0.0, 1.0).powf(exp_r);
            g = g.clamp(0.0, 1.0).powf(exp_g);
            b = b.clamp(0.0, 1.0).powf(exp_b);
        }

        // 3. Shadows & Highlights Tonal Zone Recovery
        if s.shadows.abs() > 1e-4 || s.highlights.abs() > 1e-4 {
            let y = (0.2126 * r + 0.7152 * g + 0.0722 * b).clamp(0.0, 1.0);
            let sh = (s.shadows / 100.0).clamp(-1.0, 1.0) * 0.35;
            let hl = (s.highlights / 100.0).clamp(-1.0, 1.0) * 0.35;
            let inv_y = 1.0 - y;
            let w_shadow = inv_y * inv_y * inv_y;
            let w_highlight = y * y * y;
            let delta = sh * w_shadow * (1.0 - y * 0.5) + hl * w_highlight * (1.0 - y * 0.35);
            r += delta;
            g += delta;
            b += delta;
        }

        // 4. Contrast & Pivot (S-Curve anchored at Pivot)
        if s.contrast.abs() > 1e-4 {
            let c_norm = (s.contrast / 100.0).clamp(-1.0, 1.0);
            let c_power = if c_norm >= 0.0 {
                1.0 + c_norm * 1.15
            } else {
                (1.0 + c_norm * 0.72).max(0.15)
            };
            let p = s.pivot.clamp(0.1, 0.9);
            let eval_scurve = |v: f64| -> f64 {
                let x = v.clamp(0.0, 1.0);
                if c_power >= 1.0 {
                    if x <= p {
                        p * (x / p).powf(c_power)
                    } else {
                        1.0 - (1.0 - p) * ((1.0 - x) / (1.0 - p)).powf(c_power)
                    }
                } else {
                    p + (x - p) * c_power
                }
            };
            r = eval_scurve(r);
            g = eval_scurve(g);
            b = eval_scurve(b);
        }

        // 5. Custom Spline Curves (R, G, B then Master Y)
        if self.has_curves {
            r = sample_1d_lut(&self.curve_r, r);
            g = sample_1d_lut(&self.curve_g, g);
            b = sample_1d_lut(&self.curve_b, b);
            r = sample_1d_lut(&self.curve_master, r);
            g = sample_1d_lut(&self.curve_master, g);
            b = sample_1d_lut(&self.curve_master, b);
        }

        // 6. Hue Rotation, Saturation & Color Boost (Skin-Protected Vibrance)
        if s.hue.abs() > 1e-4 || s.saturation.abs() > 1e-4 || s.color_boost.abs() > 1e-4 {
            r = r.clamp(0.0, 1.0);
            g = g.clamp(0.0, 1.0);
            b = b.clamp(0.0, 1.0);
            let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let mut dr = r - y;
            let mut dg = g - y;
            let mut db = b - y;

            if s.hue.abs() > 1e-4 {
                let theta = s.hue.to_radians();
                let cos_a = theta.cos();
                let sin_a = theta.sin();
                // Luminance-preserving chroma rotation in Rec.709 plane
                let cb = -0.1146 * dr - 0.3854 * dg + 0.5000 * db;
                let cr = 0.5000 * dr - 0.4542 * dg - 0.0458 * db;
                let cb_rot = cb * cos_a - cr * sin_a;
                let cr_rot = cb * sin_a + cr * cos_a;
                dr = 1.5748 * cr_rot;
                dg = -0.1873 * cb_rot - 0.4681 * cr_rot;
                db = 1.8556 * cb_rot;
            }

            let mut sat_mult = (1.0 + s.saturation / 100.0).max(0.0);

            if s.color_boost.abs() > 1e-4 {
                let max_c = r.max(g).max(b);
                let min_c = r.min(g).min(b);
                let cur_sat = (max_c - min_c).clamp(0.0, 1.0);
                let vib = (s.color_boost / 100.0).clamp(-1.0, 1.0);
                let mut vib_weight = 1.0 - cur_sat * cur_sat;
                // Protect natural skin tones when boosting vibrance
                if vib > 0.0 && r > g && g > b && (r - b) > 0.08 {
                    vib_weight *= 0.6;
                }
                sat_mult *= (1.0 + vib * vib_weight).max(0.0);
            }

            r = y + dr * sat_mult;
            g = y + dg * sat_mult;
            b = y + db * sat_mult;
        }

        r = r.clamp(0.0, 1.0);
        g = g.clamp(0.0, 1.0);
        b = b.clamp(0.0, 1.0);


        (
            r.clamp(0.0, 1.0),
            g.clamp(0.0, 1.0),
            b.clamp(0.0, 1.0),
        )
    }
}

/// Parsed 3D `.cube` LUT file.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ParsedCubeLut {
    pub size: usize,
    pub data: Vec<[f64; 3]>, // size * size * size entries, R fastest, then G, then B
}

#[allow(dead_code)]
impl ParsedCubeLut {
    pub fn parse(content: &str) -> Result<Self, String> {
        let mut size: usize = 0;
        let mut data: Vec<[f64; 3]> = Vec::new();

        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("TITLE") || line.starts_with("DOMAIN_") {
                continue;
            }
            if let Some(rest) = line.strip_prefix("LUT_3D_SIZE") {
                size = rest
                    .trim()
                    .parse::<usize>()
                    .map_err(|_| "Invalid LUT_3D_SIZE in .cube file".to_string())?;
                if !(2..=129).contains(&size) {
                    return Err(format!("Unsupported LUT_3D_SIZE: {}", size));
                }
                data.reserve(size * size * size);
                continue;
            }
            if line.starts_with("LUT_1D_SIZE") {
                return Err("Only 3D .cube LUTs (LUT_3D_SIZE) are supported".to_string());
            }
            let mut parts = line.split_whitespace();
            if let (Some(rs), Some(gs), Some(bs)) = (parts.next(), parts.next(), parts.next()) {
                if let (Ok(rv), Ok(gv), Ok(bv)) = (rs.parse::<f64>(), gs.parse::<f64>(), bs.parse::<f64>()) {
                    data.push([rv.clamp(0.0, 1.0), gv.clamp(0.0, 1.0), bv.clamp(0.0, 1.0)]);
                }
            }
        }

        if size == 0 || data.len() != size * size * size {
            return Err(format!(
                "Invalid .cube LUT: expected {} entries for size {}, found {}",
                size * size * size,
                size,
                data.len()
            ));
        }

        Ok(Self { size, data })
    }

    pub fn sample_trilinear(&self, r: f64, g: f64, b: f64) -> (f64, f64, f64) {
        let s = (self.size - 1) as f64;
        let rf = r.clamp(0.0, 1.0) * s;
        let gf = g.clamp(0.0, 1.0) * s;
        let bf = b.clamp(0.0, 1.0) * s;

        let r0 = (rf.floor() as usize).min(self.size - 1);
        let g0 = (gf.floor() as usize).min(self.size - 1);
        let b0 = (bf.floor() as usize).min(self.size - 1);

        let r1 = (r0 + 1).min(self.size - 1);
        let g1 = (g0 + 1).min(self.size - 1);
        let b1 = (b0 + 1).min(self.size - 1);

        let dr = rf - r0 as f64;
        let dg = gf - g0 as f64;
        let db = bf - b0 as f64;

        let idx = |ri: usize, gi: usize, bi: usize| -> [f64; 3] {
            self.data[ri + gi * self.size + bi * self.size * self.size]
        };

        let c000 = idx(r0, g0, b0);
        let c100 = idx(r1, g0, b0);
        let c010 = idx(r0, g1, b0);
        let c110 = idx(r1, g1, b0);
        let c001 = idx(r0, g0, b1);
        let c101 = idx(r1, g0, b1);
        let c011 = idx(r0, g1, b1);
        let c111 = idx(r1, g1, b1);

        let mut out = [0.0; 3];
        for ch in 0..3 {
            let c00 = c000[ch] * (1.0 - dr) + c100[ch] * dr;
            let c10 = c010[ch] * (1.0 - dr) + c110[ch] * dr;
            let c01 = c001[ch] * (1.0 - dr) + c101[ch] * dr;
            let c11 = c011[ch] * (1.0 - dr) + c111[ch] * dr;
            let c0 = c00 * (1.0 - dg) + c10 * dg;
            let c1 = c01 * (1.0 - dg) + c11 * dg;
            out[ch] = c0 * (1.0 - db) + c1 * db;
        }
        (out[0], out[1], out[2])
    }
}

/// Generates a standard 3D `.cube` LUT file string (e.g. `size = 33` -> 35,937 lattice points).
pub fn generate_cube_lut_string(settings: &ColorGradeSettings, size: usize) -> String {
    let lut_size = size.clamp(17, 65);
    let compiled = CompiledColorGrade::new(settings);
    let mut out = String::with_capacity(lut_size * lut_size * lut_size * 28 + 128);
    out.push_str("# Created by HybridCut Color Engine\n");
    out.push_str("TITLE \"HybridCut_Grade\"\n");
    out.push_str(&format!("LUT_3D_SIZE {}\n", lut_size));
    out.push_str("DOMAIN_MIN 0.0 0.0 0.0\n");
    out.push_str("DOMAIN_MAX 1.0 1.0 1.0\n");

    let denom = (lut_size - 1) as f64;
    for bi in 0..lut_size {
        let b = bi as f64 / denom;
        for gi in 0..lut_size {
            let g = gi as f64 / denom;
            for ri in 0..lut_size {
                let r = ri as f64 / denom;
                let (ro, go, bo) = compiled.evaluate_pixel(r, g, b);
                out.push_str(&format!("{:.6} {:.6} {:.6}\n", ro, go, bo));
            }
        }
    }
    out
}

/// Pixel format to return to after the LUT, so the export keeps the source's format and bit depth.
fn grade_output_pix_fmt(src_pix_fmt: Option<&str>) -> &'static str {
    match src_pix_fmt.unwrap_or("") {
        "yuv420p10le" => "yuv420p10le",
        "yuv422p" => "yuv422p",
        "yuv422p10le" => "yuv422p10le",
        "yuv444p" => "yuv444p",
        "yuv444p10le" => "yuv444p10le",
        _ => "yuv420p",
    }
}

/// Writes a temporary `.cube` 3D LUT file and builds the FFmpeg `-vf` filter strings.
/// The YUV->RGB and RGB->YUV conversions around the LUT use the same matrix, the video's own one
/// (`VideoColors::matrix`); letting FFmpeg pick them on its own reads BT.709 video and writes it
/// back as BT.601, shifting every color.
/// Returns `(vf_filters, optional_temp_lut_path_to_cleanup)`.
pub fn build_ffmpeg_color_filters(
    settings: &ColorGradeSettings,
    matrix: &str,
    src_pix_fmt: Option<&str>,
) -> Result<(Vec<String>, Option<PathBuf>), String> {
    if !settings.is_active() {
        return Ok((Vec::new(), None));
    }

    let mut filters = Vec::new();

    // Generate 33x33x33 3D LUT for all tonal/color/wheel/curve transformations
    let lut_content = generate_cube_lut_string(settings, 33);
    let temp_dir = std::env::temp_dir();
    let unique_id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let file_path = temp_dir.join(format!("hybridcut_grade_{}.cube", unique_id));
    std::fs::write(&file_path, lut_content)
        .map_err(|e| format!("Failed to write temporary 3D LUT: {}", e))?;

    // Escape Windows drive colon and backslashes for FFmpeg filtergraph parser
    let escaped_path = file_path
        .to_string_lossy()
        .replace('\\', "/")
        .replace(':', "\\:");
    filters.push(format!(
        "scale=in_color_matrix={m}:flags=accurate_rnd+full_chroma_int,format=gbrp16le",
        m = matrix
    ));
    filters.push(format!("lut3d=file='{}':interp=tetrahedral", escaped_path));
    filters.push(format!(
        "scale=out_color_matrix={m}:flags=accurate_rnd+full_chroma_int,format={f}",
        m = matrix,
        f = grade_output_pix_fmt(src_pix_fmt)
    ));
    let temp_lut_path = Some(file_path);

    // Spatial Midtone Detail (Clarity / Sharpening / Softening)
    if settings.midtone_detail.abs() > 0.5 {
        let amount = ((settings.midtone_detail / 100.0) * 1.1).clamp(-1.2, 1.5);
        filters.push(format!("unsharp=5:5:{:.3}:5:5:0.0", amount));
    }

    Ok((filters, temp_lut_path))
}

#[derive(Debug, Clone)]
pub struct ColorGradePreset {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub build: fn() -> ColorGradeSettings,
}

pub const COLOR_GRADE_PRESETS: &[ColorGradePreset] = &[
    ColorGradePreset {
        id: "warm",
        name: "Warm",
        description: "Warmer, more golden tones.",
        build: || ColorGradeSettings {
            enabled: true,
            temperature: 30.0,
            saturation: 5.0,
            ..Default::default()
        },
    },
    ColorGradePreset {
        id: "cool",
        name: "Cool",
        description: "Cooler, bluer tones.",
        build: || ColorGradeSettings {
            enabled: true,
            temperature: -30.0,
            ..Default::default()
        },
    },
    ColorGradePreset {
        id: "vivid",
        name: "Vivid",
        description: "Richer colors and more contrast.",
        build: || ColorGradeSettings {
            enabled: true,
            contrast: 12.0,
            saturation: 15.0,
            color_boost: 30.0,
            ..Default::default()
        },
    },
    ColorGradePreset {
        id: "brighter",
        name: "Brighter",
        description: "Lifts dark or underexposed video.",
        build: || ColorGradeSettings {
            enabled: true,
            gamma: ColorWheelValue { r: 0.0, g: 0.0, b: 0.0, master: 0.2 },
            shadows: 25.0,
            highlights: -10.0,
            ..Default::default()
        },
    },
    ColorGradePreset {
        id: "black_white",
        name: "Black & White",
        description: "Removes all color.",
        build: || ColorGradeSettings {
            enabled: true,
            saturation: -100.0,
            contrast: 15.0,
            ..Default::default()
        },
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_neutral_grade_is_identity() {
        let mut settings = ColorGradeSettings::default();
        settings.enabled = true;
        assert!(!settings.is_active());

        let compiled = CompiledColorGrade::new(&settings);
        for &(r, g, b) in &[(0.0, 0.0, 0.0), (0.25, 0.5, 0.75), (1.0, 1.0, 1.0)] {
            let (ro, go, bo) = compiled.evaluate_pixel(r, g, b);
            assert!((ro - r).abs() < 1e-6);
            assert!((go - g).abs() < 1e-6);
            assert!((bo - b).abs() < 1e-6);
        }
    }

    #[test]
    fn test_white_balance_preserves_neutral_luminance() {
        let mut settings = ColorGradeSettings::default();
        settings.enabled = true;
        settings.temperature = 50.0;
        settings.tint = -30.0;

        let compiled = CompiledColorGrade::new(&settings);
        let (r, g, b) = compiled.evaluate_pixel(0.5, 0.5, 0.5);
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        assert!(
            (luma - 0.5).abs() < 1e-4,
            "White balance should preserve Rec.709 luminance on neutral gray, got {}",
            luma
        );
        assert!(r > b, "Warm temperature should boost red relative to blue");
    }

    #[test]
    fn test_monotonic_spline_no_overshoot() {
        let pts = vec![
            CurvePoint::new(0.0, 0.0),
            CurvePoint::new(0.25, 0.10),
            CurvePoint::new(0.75, 0.90),
            CurvePoint::new(1.0, 1.0),
        ];
        let lut = evaluate_monotonic_spline(&pts, 256);
        assert_eq!(lut.len(), 256);
        assert!((lut[0] - 0.0).abs() < 1e-6);
        assert!((lut[255] - 1.0).abs() < 1e-6);
        for i in 0..255 {
            assert!(
                lut[i + 1] >= lut[i] - 1e-9,
                "Monotonic spline must be non-decreasing for monotonic control points"
            );
        }
    }

    #[test]
    fn test_cube_lut_generation_and_parsing() {
        let preset = (COLOR_GRADE_PRESETS[2].build)(); // Vivid
        let cube_str = generate_cube_lut_string(&preset, 17);
        let parsed = ParsedCubeLut::parse(&cube_str).expect("Should parse generated .cube LUT");
        assert_eq!(parsed.size, 17);
        assert_eq!(parsed.data.len(), 17 * 17 * 17);

        let compiled = CompiledColorGrade::new(&preset);
        let (er, eg, eb) = compiled.evaluate_pixel(0.5, 0.5, 0.5);
        let (lr, lg, lb) = parsed.sample_trilinear(0.5, 0.5, 0.5);
        assert!((er - lr).abs() < 1e-4);
        assert!((eg - lg).abs() < 1e-4);
        assert!((eb - lb).abs() < 1e-4);
    }

    #[test]
    fn test_build_ffmpeg_color_filters_and_reset() {
        let mut grade = (COLOR_GRADE_PRESETS[0].build)(); // Warm
        grade.midtone_detail = 25.0;
        assert!(grade.is_active());

        let (filters, temp_lut) = build_ffmpeg_color_filters(&grade, "bt709", Some("yuv420p"))
            .expect("Should build FFmpeg color filters");
        assert_eq!(filters.len(), 4);
        assert!(filters[0].starts_with("scale=in_color_matrix=bt709"));
        assert!(filters[1].starts_with("lut3d=file='"));
        assert!(filters[1].ends_with("':interp=tetrahedral"));
        assert!(filters[2].starts_with("scale=out_color_matrix=bt709"));
        assert!(filters[2].ends_with("format=yuv420p"));
        assert!(filters[3].starts_with("unsharp=5:5:"));

        let lut_path = temp_lut.expect("Should return temporary .cube file path");
        assert!(lut_path.exists());
        let _ = std::fs::remove_file(&lut_path);

        grade.reset_parameters();
        assert!(!grade.has_adjustments());
        assert!(!grade.is_active());
    }
}
