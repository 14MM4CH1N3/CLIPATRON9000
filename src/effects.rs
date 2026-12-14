use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EffectKind {
    ZoomIn,
    ZoomOut,
    Flash,
    Shake,
    FadeIn,
    FadeOut,
    Vignette,
    Grayscale,
    Invert,
    Blur,
    RgbSplit,
}

impl EffectKind {
    pub const ALL: [EffectKind; 11] = [
        EffectKind::ZoomIn,
        EffectKind::ZoomOut,
        EffectKind::Flash,
        EffectKind::Shake,
        EffectKind::FadeIn,
        EffectKind::FadeOut,
        EffectKind::Vignette,
        EffectKind::Grayscale,
        EffectKind::Invert,
        EffectKind::Blur,
        EffectKind::RgbSplit,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EffectKind::ZoomIn => "Zoom In",
            EffectKind::ZoomOut => "Zoom Out",
            EffectKind::Flash => "Flash",
            EffectKind::Shake => "Camera Shake",
            EffectKind::FadeIn => "Fade In",
            EffectKind::FadeOut => "Fade Out",
            EffectKind::Vignette => "Vignette",
            EffectKind::Grayscale => "Grayscale",
            EffectKind::Invert => "Invert Colors",
            EffectKind::Blur => "Blur",
            EffectKind::RgbSplit => "RGB Split",
        }
    }

    pub fn default_duration(self) -> f64 {
        match self {
            EffectKind::Flash => 0.45,
            EffectKind::Shake => 0.8,
            EffectKind::FadeIn | EffectKind::FadeOut => 1.0,
            EffectKind::ZoomIn | EffectKind::ZoomOut => 1.5,
            _ => 2.0,
        }
    }

    pub fn default_color(self) -> [u8; 3] {
        match self {
            EffectKind::Flash => [255, 255, 255],
            EffectKind::FadeIn | EffectKind::FadeOut => [0, 0, 0],
            _ => [255, 255, 255],
        }
    }

    pub fn uses_color(self) -> bool {
        matches!(
            self,
            EffectKind::Flash | EffectKind::FadeIn | EffectKind::FadeOut
        )
    }

    pub fn uses_focus_point(self) -> bool {
        matches!(self, EffectKind::ZoomIn | EffectKind::ZoomOut)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoEffect {
    pub id: u64,
    pub kind: EffectKind,
    pub enabled: bool,
    pub start_secs: f64,
    pub end_secs: f64,
    /// Effect strength (0.1..=2.0, default 1.0)
    pub intensity: f32,
    /// Normalized focus center for Zoom effects (0.0..=1.0)
    pub center_x: f32,
    pub center_y: f32,
    /// Color used by Flash / Fade In / Fade Out
    pub color: [u8; 3],
    /// For Fade In: hold solid fade color before `start_secs` (default `false` = normal video before fade).
    /// For Fade Out: hold solid fade color after `end_secs` (default `false` = normal video after fade).
    #[serde(default)]
    pub hold_color_outside: bool,
}

impl VideoEffect {
    pub fn new(id: u64, kind: EffectKind, start_secs: f64, max_duration: f64) -> Self {
        let dur = max_duration.max(0.1);
        let s = start_secs.clamp(0.0, (dur - 0.05).max(0.0));
        let e = (s + kind.default_duration()).min(dur).max((s + 0.05).min(dur));
        Self {
            id,
            kind,
            enabled: true,
            start_secs: s,
            end_secs: e,
            intensity: 1.0,
            center_x: 0.5,
            center_y: 0.5,
            color: kind.default_color(),
            hold_color_outside: false,
        }
    }

    /// Progress in `0.0..=1.0` if active at `time_secs`, else `None`.
    pub fn progress_at(&self, time_secs: f64) -> Option<f32> {
        if !self.enabled || self.end_secs <= self.start_secs + 0.005 {
            return None;
        }
        if time_secs < self.start_secs - 1e-4 || time_secs > self.end_secs + 1e-4 {
            return None;
        }
        let span = (self.end_secs - self.start_secs).max(1e-4);
        Some(((time_secs - self.start_secs) / span).clamp(0.0, 1.0) as f32)
    }
}

/// Live preview visual evaluation of all active effects at a given timestamp.
#[derive(Debug, Clone)]
pub struct EvaluatedEffectsPreview {
    pub zoom_factor: f32,
    pub focus_x: f32,
    pub focus_y: f32,
    pub shake_offset_norm: (f32, f32),
    /// Optional color wash `(r, g, b, alpha_0_to_1)` for Flash / Fade In / Fade Out.
    pub color_wash: Option<([u8; 3], f32)>,
    pub vignette_alpha: f32,
    /// Real-time pixel-shader effects rendered directly onto the live viewport preview frame.
    pub invert: bool,
    pub grayscale: f32,
    pub blur_radius: u32,
    pub rgb_split_px: i32,
    pub active_badges: Vec<&'static str>,
}

impl Default for EvaluatedEffectsPreview {
    fn default() -> Self {
        Self {
            zoom_factor: 1.0,
            focus_x: 0.5,
            focus_y: 0.5,
            shake_offset_norm: (0.0, 0.0),
            color_wash: None,
            vignette_alpha: 0.0,
            invert: false,
            grayscale: 0.0,
            blur_radius: 0,
            rgb_split_px: 0,
            active_badges: Vec::new(),
        }
    }
}

impl EvaluatedEffectsPreview {
    pub fn has_pixel_fx(&self) -> bool {
        self.invert || self.grayscale > 0.005 || self.blur_radius > 0 || self.rgb_split_px > 0
    }

    pub fn pixel_fx_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.invert.hash(&mut h);
        ((self.grayscale * 100.0).round() as u32).hash(&mut h);
        self.blur_radius.hash(&mut h);
        self.rgb_split_px.hash(&mut h);
        h.finish()
    }
}

pub fn evaluate_effects_preview(effects: &[VideoEffect], time_secs: f64) -> EvaluatedEffectsPreview {
    let mut out = EvaluatedEffectsPreview::default();
    for fx in effects {
        if !fx.enabled || fx.end_secs <= fx.start_secs + 0.005 {
            continue;
        }
        let Some(p) = fx.progress_at(time_secs) else {
            if fx.hold_color_outside {
                match fx.kind {
                    EffectKind::FadeIn if time_secs < fx.start_secs - 1e-4 => {
                        out.color_wash = Some((fx.color, 1.0));
                    }
                    EffectKind::FadeOut if time_secs > fx.end_secs + 1e-4 => {
                        out.color_wash = Some((fx.color, 1.0));
                    }
                    _ => {}
                }
            }
            continue;
        };
        let inten = fx.intensity.clamp(0.01, 100.0);
        match fx.kind {
            EffectKind::ZoomIn => {
                // Smooth ease-out curve
                let ease = 1.0 - (1.0 - p) * (1.0 - p);
                let z = 1.0 + 0.75 * inten * ease;
                out.zoom_factor *= z;
                out.focus_x = fx.center_x.clamp(-2.0, 3.0);
                out.focus_y = fx.center_y.clamp(-2.0, 3.0);
            }
            EffectKind::ZoomOut => {
                let ease = 1.0 - p * p;
                let z = 1.0 + 0.75 * inten * ease;
                out.zoom_factor *= z;
                out.focus_x = fx.center_x.clamp(-2.0, 3.0);
                out.focus_y = fx.center_y.clamp(-2.0, 3.0);
            }
            EffectKind::Flash => {
                // Sharp peak near start, smooth decay
                let alpha = ((1.0 - p).powf(1.8) * 0.92 * inten).clamp(0.0, 1.0);
                if alpha > 0.01 {
                    out.color_wash = Some((fx.color, alpha));
                }
            }
            EffectKind::FadeIn => {
                let alpha = (1.0 - p).clamp(0.0, 1.0);
                if alpha > 0.01 {
                    out.color_wash = Some((fx.color, alpha));
                }
            }
            EffectKind::FadeOut => {
                let alpha = p.clamp(0.0, 1.0);
                if alpha > 0.01 {
                    out.color_wash = Some((fx.color, alpha));
                }
            }
            EffectKind::Shake => {
                let amp = (0.022 * inten).min(0.45);
                let sx = (time_secs as f32 * 53.0).sin() * amp;
                let sy = (time_secs as f32 * 67.0).cos() * amp;
                out.zoom_factor *= (1.08 + 0.045 * inten).clamp(1.08, 2.5);
                out.shake_offset_norm.0 += sx;
                out.shake_offset_norm.1 += sy;
            }
            EffectKind::Vignette => {
                out.vignette_alpha = (out.vignette_alpha + 0.45 * inten).clamp(0.0, 0.95);
            }
            EffectKind::Grayscale => {
                out.grayscale = (out.grayscale + inten).clamp(0.0, 1.0);
            }
            EffectKind::Invert => {
                out.invert = !out.invert;
            }
            EffectKind::Blur => {
                let r = (6.0 * inten).round().clamp(1.0, 120.0) as u32;
                out.blur_radius = out.blur_radius.max(r);
            }
            EffectKind::RgbSplit => {
                let s = (10.0 * inten).round().clamp(2.0, 300.0) as i32;
                out.rgb_split_px = out.rgb_split_px.max(s);
            }
        }
    }
    out
}

/// Apply live pixel effects (Grayscale, Invert Colors, RGB Split, Blur) to an RGBA preview frame.
pub fn apply_pixel_effects_preview(
    src_rgba: &[u8],
    width: usize,
    height: usize,
    fx: &EvaluatedEffectsPreview,
) -> Vec<u8> {
    let expected = width.saturating_mul(height).saturating_mul(4);
    if width == 0 || height == 0 || src_rgba.len() < expected {
        return src_rgba.to_vec();
    }
    let mut buf = src_rgba[..expected].to_vec();

    // 1) Grayscale
    if fx.grayscale > 0.005 {
        let amt = fx.grayscale.clamp(0.0, 1.0);
        let inv = 1.0 - amt;
        for px in buf.chunks_exact_mut(4) {
            let r = px[0] as f32;
            let g = px[1] as f32;
            let b = px[2] as f32;
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            px[0] = (r * inv + luma * amt).round().clamp(0.0, 255.0) as u8;
            px[1] = (g * inv + luma * amt).round().clamp(0.0, 255.0) as u8;
            px[2] = (b * inv + luma * amt).round().clamp(0.0, 255.0) as u8;
        }
    }

    // 2) Invert Colors
    if fx.invert {
        for px in buf.chunks_exact_mut(4) {
            px[0] = 255 - px[0];
            px[1] = 255 - px[1];
            px[2] = 255 - px[2];
        }
    }

    // 3) RGB Split (chromatic aberration shift matching FFmpeg rgbashift, scaled to preview width)
    if fx.rgb_split_px > 0 {
        let width_scale = (width as f32 / 640.0).clamp(0.5, 4.0);
        let max_shift = ((width / 2).saturating_sub(1) as f32).max(2.0);
        let shift = ((fx.rgb_split_px as f32) * width_scale)
            .round()
            .clamp(2.0, max_shift) as i32;
        let vshift = (shift / 2).max(1);
        let src = buf.clone();
        let wi = width as i32;
        let hi = height as i32;
        for y in 0..height {
            let yi = y as i32;
            let ry = (yi - vshift).clamp(0, hi - 1) as usize;
            let by = (yi + vshift).clamp(0, hi - 1) as usize;
            let row_out = y * width * 4;
            let row_r = ry * width * 4;
            let row_b = by * width * 4;
            for x in 0..width {
                let xi = x as i32;
                let rx = (xi - shift).clamp(0, wi - 1) as usize;
                let bx = (xi + shift).clamp(0, wi - 1) as usize;
                let o = row_out + x * 4;
                buf[o] = src[row_r + rx * 4];
                buf[o + 2] = src[row_b + bx * 4 + 2];
            }
        }
    }

    // 4) Fast O(W*H) 2-iteration separable box blur (matching FFmpeg boxblur luma_power=2)
    if fx.blur_radius > 0 {
        let width_scale = (width as f32 / 640.0).clamp(0.5, 4.0);
        let max_safe = ((width.min(height) / 3).max(1)).min(160) as i32;
        let r = (((fx.blur_radius as f32) * width_scale).round() as i32).clamp(1, max_safe);
        let win = (2 * r + 1) as u32;
        let mut tmp = vec![0u8; expected];
        let wi = width as i32;
        let hi = height as i32;

        for _pass in 0..2 {
            // Horizontal pass
            for y in 0..height {
                let row = y * width * 4;
                let mut sr = 0u32;
                let mut sg = 0u32;
                let mut sb = 0u32;
                for dx in -r..=r {
                    let sx = dx.clamp(0, wi - 1) as usize;
                    let o = row + sx * 4;
                    sr += buf[o] as u32;
                    sg += buf[o + 1] as u32;
                    sb += buf[o + 2] as u32;
                }
                for x in 0..width {
                    let o = row + x * 4;
                    tmp[o] = (sr / win) as u8;
                    tmp[o + 1] = (sg / win) as u8;
                    tmp[o + 2] = (sb / win) as u8;
                    tmp[o + 3] = buf[o + 3];

                    let old_x = (x as i32 - r).clamp(0, wi - 1) as usize;
                    let new_x = (x as i32 + r + 1).clamp(0, wi - 1) as usize;
                    let oo = row + old_x * 4;
                    let no = row + new_x * 4;
                    sr = sr + buf[no] as u32 - buf[oo] as u32;
                    sg = sg + buf[no + 1] as u32 - buf[oo + 1] as u32;
                    sb = sb + buf[no + 2] as u32 - buf[oo + 2] as u32;
                }
            }

            // Vertical pass
            for x in 0..width {
                let mut sr = 0u32;
                let mut sg = 0u32;
                let mut sb = 0u32;
                for dy in -r..=r {
                    let sy = dy.clamp(0, hi - 1) as usize;
                    let o = (sy * width + x) * 4;
                    sr += tmp[o] as u32;
                    sg += tmp[o + 1] as u32;
                    sb += tmp[o + 2] as u32;
                }
                for y in 0..height {
                    let o = (y * width + x) * 4;
                    buf[o] = (sr / win) as u8;
                    buf[o + 1] = (sg / win) as u8;
                    buf[o + 2] = (sb / win) as u8;
                    buf[o + 3] = tmp[o + 3];

                    let old_y = (y as i32 - r).clamp(0, hi - 1) as usize;
                    let new_y = (y as i32 + r + 1).clamp(0, hi - 1) as usize;
                    let oo = (old_y * width + x) * 4;
                    let no = (new_y * width + x) * 4;
                    sr = sr + tmp[no] as u32 - tmp[oo] as u32;
                    sg = sg + tmp[no + 1] as u32 - tmp[oo + 1] as u32;
                    sb = sb + tmp[no + 2] as u32 - tmp[oo + 2] as u32;
                }
            }
        }
    }

    buf
}

/// Compile all enabled `VideoEffect`s overlapping `[clip_start, clip_end]` into universal built-in
/// FFmpeg video filters (applied in output-time `t` after trim/speed/scale, before overlays/text).
pub fn compile_effects_ffmpeg_filters(
    effects: &[VideoEffect],
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    out_w: u32,
    out_h: u32,
) -> Vec<String> {
    let spd = speed.clamp(0.05, 100.0);
    let mut filters = Vec::new();
    let ow = out_w.max(2);
    let oh = out_h.max(2);

    for (fx_idx, fx) in effects.iter().enumerate() {
        if !fx.enabled || fx.end_secs <= fx.start_secs + 0.005 {
            continue;
        }
        let s = fx.start_secs.max(clip_start);
        let e = fx.end_secs.min(clip_end);
        if e <= s + 0.005 {
            continue;
        }
        let rs = ((s - clip_start).max(0.0)) / spd;
        let re = ((e - clip_start).max(0.005)) / spd;
        let dur = (re - rs).max(0.01);
        let inten = fx.intensity.clamp(0.01, 100.0) as f64;
        let hex_color = format!(
            "0x{:02X}{:02X}{:02X}",
            fx.color[0], fx.color[1], fx.color[2]
        );

        match fx.kind {
            EffectKind::ZoomIn | EffectKind::ZoomOut => {
                // Match preview's quadratic ease curve with per-frame `scale(..., eval=frame)` + `crop`.
                // For extreme zoom (>3x), cascade N equal stages of `z^(1/N)` so intermediate frames
                // stay small and fast even at 1000%+ zoom while preserving exact focus `(cx, cy)`.
                let extra = 0.75 * inten;
                let max_z = 1.0 + extra;
                let cx = fx.center_x.clamp(0.0, 1.0) as f64;
                let cy = fx.center_y.clamp(0.0, 1.0) as f64;
                let p_expr = format!("((t-{rs:.4})/{dur:.4})");
                let ease = if fx.kind == EffectKind::ZoomIn {
                    format!("(1-(1-{p_expr})*(1-{p_expr}))")
                } else {
                    format!("(1-{p_expr}*{p_expr})")
                };
                let z = format!("(1+{extra:.4}*if(between(t\\,{rs:.4}\\,{re:.4})\\,{ease}\\,0))");
                let stages = if max_z <= 3.0 {
                    1
                } else {
                    (max_z.ln() / 2.8_f64.ln()).ceil().clamp(2.0, 6.0) as usize
                };
                let z_stage = if stages == 1 {
                    z
                } else {
                    let inv_n = 1.0 / (stages as f64);
                    format!("pow({z}\\,{inv_n:.6})")
                };
                for _ in 0..stages {
                    filters.push(format!(
                        "scale=w='trunc({ow}*{z_stage}/2)*2':h='trunc({oh}*{z_stage}/2)*2':eval=frame:flags=bilinear,crop=w={ow}:h={oh}:x='(iw-{ow})*{cx:.4}':y='(ih-{oh})*{cy:.4}':exact=1,setsar=1"
                    ));
                }
            }
            EffectKind::Shake => {
                // Scale up during active window using `eval=frame` so crop always has enough
                // margin to pan smoothly by `amp_x/amp_y` even at very high intensity.
                let zoom_pad = (1.08 + 0.045 * inten).clamp(1.08, 2.5);
                let max_pad_x = ((ow as f64) * (zoom_pad - 1.0) * 0.48).max(2.0);
                let max_pad_y = ((oh as f64) * (zoom_pad - 1.0) * 0.48).max(2.0);
                let amp_x = (ow as f64 * (0.022 * inten).min(0.45)).clamp(2.0, max_pad_x);
                let amp_y = (oh as f64 * (0.022 * inten).min(0.45)).clamp(2.0, max_pad_y);
                let sw = format!("if(between(t\\,{rs:.4}\\,{re:.4})\\,trunc({ow}*{zoom_pad:.4}/2)*2\\,{ow})");
                let sh = format!("if(between(t\\,{rs:.4}\\,{re:.4})\\,trunc({oh}*{zoom_pad:.4}/2)*2\\,{oh})");
                filters.push(format!(
                    "scale=w='{sw}':h='{sh}':eval=frame:flags=bilinear,crop=w={ow}:h={oh}:x='if(between(t\\,{rs:.4}\\,{re:.4})\\,(iw-{ow})/2+sin(t*53)*{amp_x:.2}\\,0)':y='if(between(t\\,{rs:.4}\\,{re:.4})\\,(ih-{oh})/2+cos(t*67)*{amp_y:.2}\\,0)':exact=1,setsar=1"
                ));
            }
            EffectKind::Flash => {
                // 10-step smooth decaying flash envelope matching preview's `(1 - p)^1.8 * 0.92 * inten`
                let steps = 10;
                let step_d = dur / steps as f64;
                for k in 0..steps {
                    let s0 = rs + k as f64 * step_d;
                    let s1 = rs + (k + 1) as f64 * step_d;
                    let p = (k as f64 + 0.25) / steps as f64;
                    let alpha = ((1.0 - p).max(0.0).powf(1.8) * 0.92 * inten).clamp(0.0, 1.0);
                    if alpha > 0.01 {
                        filters.push(format!(
                            "drawbox=x=0:y=0:w=iw:h=ih:color={hex_color}@{alpha:.3}:t=fill:enable='between(t,{s0:.4},{s1:.4})'"
                        ));
                    }
                }
            }
            EffectKind::FadeIn => {
                if fx.hold_color_outside {
                    filters.push(format!(
                        "fade=t=in:st={rs:.4}:d={dur:.4}:color={hex_color}"
                    ));
                } else {
                    // Window the fade strictly to [rs, re] so frames before `rs` remain normal video.
                    filters.push(format!(
                        "split[fxfi{fx_idx}a][fxfi{fx_idx}b];[fxfi{fx_idx}b]fade=t=in:st={rs:.4}:d={dur:.4}:color={hex_color}[fxfi{fx_idx}c];[fxfi{fx_idx}a][fxfi{fx_idx}c]overlay=enable='between(t,{rs:.4},{re:.4})'"
                    ));
                }
            }
            EffectKind::FadeOut => {
                if fx.hold_color_outside {
                    filters.push(format!(
                        "fade=t=out:st={rs:.4}:d={dur:.4}:color={hex_color}"
                    ));
                } else {
                    // Window the fade strictly to [rs, re] so frames after `re` remain normal video.
                    filters.push(format!(
                        "split[fxfo{fx_idx}a][fxfo{fx_idx}b];[fxfo{fx_idx}b]fade=t=out:st={rs:.4}:d={dur:.4}:color={hex_color}[fxfo{fx_idx}c];[fxfo{fx_idx}a][fxfo{fx_idx}c]overlay=enable='between(t,{rs:.4},{re:.4})'"
                    ));
                }
            }
            EffectKind::Vignette => {
                let angle = (std::f64::consts::FRAC_PI_3 * inten).clamp(0.10, 1.55);
                filters.push(format!(
                    "vignette=angle={angle:.4}:enable='between(t,{rs:.4},{re:.4})'"
                ));
            }
            EffectKind::Grayscale => {
                let sat = (1.0 - inten).clamp(0.0, 1.0);
                filters.push(format!(
                    "hue=s={sat:.3}:enable='between(t,{rs:.4},{re:.4})'"
                ));
            }
            EffectKind::Invert => {
                // Convert to RGBA before negate so full-range RGB inversion is exact across
                // YUV, paletted GIF, and alpha-bearing formats without inverting alpha.
                filters.push(format!(
                    "format=rgba,negate=negate_alpha=0:enable='between(t,{rs:.4},{re:.4})'"
                ));
            }
            EffectKind::Blur => {
                // Scale blur radius proportionally to output width (matching preview's width/640 scale)
                // and run in RGBA so both luma & chroma blur identically without YUV420p chroma limits.
                let width_scale = (ow as f64 / 640.0).clamp(0.5, 4.0);
                let max_safe = ((ow.min(oh) / 3).max(1)).min(160);
                let radius = (((6.0 * inten).round().clamp(1.0, 120.0) * width_scale).round() as u32)
                    .clamp(1, max_safe);
                filters.push(format!(
                    "format=rgba,boxblur=luma_radius={radius}:luma_power=2:chroma_radius={radius}:chroma_power=2:enable='between(t,{rs:.4},{re:.4})'"
                ));
            }
            EffectKind::RgbSplit => {
                // Scale chromatic shift proportionally to output width (matching preview's width/640 scale).
                let width_scale = (ow as f64 / 640.0).clamp(0.5, 4.0);
                let max_shift = ((ow / 2).saturating_sub(1) as i32).max(2);
                let shift = (((10.0 * inten).round().clamp(2.0, 300.0) * width_scale).round() as i32)
                    .clamp(2, max_shift);
                let vshift = (shift / 2).max(1);
                filters.push(format!(
                    "format=rgba,rgbashift=rh={shift}:bh=-{shift}:rv={vshift}:bv=-{vshift}:enable='between(t,{rs:.4},{re:.4})'"
                ));
            }
        }
    }

    filters
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_and_compiles_timed_video_effects() {
        let mut zoom = VideoEffect::new(1, EffectKind::ZoomIn, 1.0, 5.0);
        zoom.end_secs = 2.5;
        let flash = VideoEffect::new(2, EffectKind::Flash, 2.0, 5.0);

        let before = evaluate_effects_preview(&[zoom.clone(), flash.clone()], 0.2);
        assert!((before.zoom_factor - 1.0).abs() < 1e-4);
        assert!(before.color_wash.is_none());

        let during = evaluate_effects_preview(&[zoom.clone(), flash.clone()], 2.05);
        assert!(during.zoom_factor > 1.2);
        assert!(during.color_wash.is_some());

        let filters = compile_effects_ffmpeg_filters(&[zoom, flash], 0.5, 4.0, 1.0, 640, 360);
        assert!(filters.len() >= 10);
        assert!(filters[0].contains("eval=frame") && filters[0].contains("crop="));
        assert!(filters[1].contains("drawbox="));

        // Invert Colors live preview pixel shader + FFmpeg filter
        let mut inv = VideoEffect::new(3, EffectKind::Invert, 0.5, 4.0);
        inv.end_secs = 2.0;
        let eval_inv = evaluate_effects_preview(&[inv.clone()], 1.0);
        assert!(eval_inv.invert);
        assert!(eval_inv.has_pixel_fx());
        let src = vec![240u8, 20, 10, 255, 0, 255, 128, 255];
        let dst = apply_pixel_effects_preview(&src, 2, 1, &eval_inv);
        assert_eq!(&dst[0..4], &[15, 235, 245, 255]);
        assert_eq!(&dst[4..8], &[255, 0, 127, 255]);
        let inv_filters = compile_effects_ffmpeg_filters(&[inv], 0.0, 4.0, 1.0, 640, 360);
        assert_eq!(inv_filters.len(), 1);
        assert!(inv_filters[0].contains("negate=negate_alpha=0:enable='between(t,"));

        // Verify ALL 4 live pixel preview FX (Invert, Grayscale, Blur, RGB Split) on a sharp colorful frame
        let (w, h) = (64usize, 32usize);
        let mut pattern = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                if x < w / 2 {
                    pattern[o..o + 4].copy_from_slice(&[240, 20, 10, 255]); // Red left half
                } else {
                    pattern[o..o + 4].copy_from_slice(&[10, 40, 245, 255]); // Blue right half
                }
            }
        }

        // Grayscale collapses saturation to 0
        let mut gs = VideoEffect::new(4, EffectKind::Grayscale, 0.0, 4.0);
        gs.end_secs = 2.0;
        let eval_gs = evaluate_effects_preview(&[gs], 1.0);
        assert!(eval_gs.has_pixel_fx());
        let out_gs = apply_pixel_effects_preview(&pattern, w, h, &eval_gs);
        assert_eq!(out_gs[0], out_gs[1]);
        assert_eq!(out_gs[1], out_gs[2]);

        // Blur softens the sharp red/blue edge at x = w/2
        let mut bl = VideoEffect::new(5, EffectKind::Blur, 0.0, 4.0);
        bl.end_secs = 2.0;
        let eval_bl = evaluate_effects_preview(&[bl], 1.0);
        assert!(eval_bl.has_pixel_fx());
        let out_bl = apply_pixel_effects_preview(&pattern, w, h, &eval_bl);
        let seam_o = ((h / 2) * w + (w / 2)) * 4;
        assert!(
            out_bl[seam_o] > 60 && out_bl[seam_o + 2] > 60,
            "blur should blend red and blue across seam, got {:?}",
            &out_bl[seam_o..seam_o + 4]
        );

        // RGB Split separates red & blue channels near the seam
        let mut rgb = VideoEffect::new(6, EffectKind::RgbSplit, 0.0, 4.0);
        rgb.end_secs = 2.0;
        let eval_rgb = evaluate_effects_preview(&[rgb], 1.0);
        assert!(eval_rgb.has_pixel_fx());
        let out_rgb = apply_pixel_effects_preview(&pattern, w, h, &eval_rgb);
        let seam_right = ((h / 2) * w + (w / 2 + 1)) * 4;
        assert!(
            out_rgb[seam_right] > 200 && out_rgb[seam_right + 2] > 200,
            "rgb split should bleed red into blue side near seam, got {:?}",
            &out_rgb[seam_right..seam_right + 4]
        );

        // Extreme ZoomIn (1000% strength = 10.0) previews at 8.5x and cascades FFmpeg zoom stages
        let mut big_zoom = VideoEffect::new(7, EffectKind::ZoomIn, 0.0, 4.0);
        big_zoom.end_secs = 2.0;
        big_zoom.intensity = 10.0;
        let eval_big = evaluate_effects_preview(&[big_zoom.clone()], 2.0);
        assert!(
            (eval_big.zoom_factor - 8.5).abs() < 1e-3,
            "1000% ZoomIn should reach 8.5x zoom (got {})",
            eval_big.zoom_factor
        );
        let big_filters = compile_effects_ffmpeg_filters(&[big_zoom], 0.0, 4.0, 1.0, 640, 360);
        assert!(
            big_filters.len() >= 2 && big_filters.iter().all(|f| f.contains("pow(")),
            "Extreme zoom should cascade multiple bounded stages instead of allocating a giant buffer: {big_filters:?}"
        );

        // FadeIn / FadeOut hold_color_outside toggle: default OFF leaves pre/post frames normal;
        // ON holds solid fade color before FadeIn start / after FadeOut end in preview & FFmpeg.
        let mut fi = VideoEffect::new(8, EffectKind::FadeIn, 1.5, 4.0);
        fi.end_secs = 2.5;
        assert!(!fi.hold_color_outside);
        assert!(evaluate_effects_preview(&[fi.clone()], 0.5).color_wash.is_none());
        let fi_win = compile_effects_ffmpeg_filters(&[fi.clone()], 0.0, 4.0, 1.0, 320, 180);
        assert!(fi_win[0].contains("overlay=enable='between(t,"));

        fi.hold_color_outside = true;
        assert_eq!(
            evaluate_effects_preview(&[fi.clone()], 0.5).color_wash,
            Some(([0, 0, 0], 1.0))
        );
        let fi_hold = compile_effects_ffmpeg_filters(&[fi], 0.0, 4.0, 1.0, 320, 180);
        assert!(fi_hold[0].starts_with("fade=t=in:"));

        let mut fo = VideoEffect::new(9, EffectKind::FadeOut, 1.0, 4.0);
        fo.end_secs = 2.0;
        assert!(evaluate_effects_preview(&[fo.clone()], 3.0).color_wash.is_none());
        let fo_win = compile_effects_ffmpeg_filters(&[fo.clone()], 0.0, 4.0, 1.0, 320, 180);
        assert!(fo_win[0].contains("overlay=enable='between(t,"));

        fo.hold_color_outside = true;
        assert_eq!(
            evaluate_effects_preview(&[fo.clone()], 3.0).color_wash,
            Some(([0, 0, 0], 1.0))
        );
        let fo_hold = compile_effects_ffmpeg_filters(&[fo], 0.0, 4.0, 1.0, 320, 180);
        assert!(fo_hold[0].starts_with("fade=t=out:"));
    }
}
