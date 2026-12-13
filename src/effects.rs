#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

#[derive(Debug, Clone, PartialEq)]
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
            active_badges: Vec::new(),
        }
    }
}

pub fn evaluate_effects_preview(effects: &[VideoEffect], time_secs: f64) -> EvaluatedEffectsPreview {
    let mut out = EvaluatedEffectsPreview::default();
    for fx in effects {
        let Some(p) = fx.progress_at(time_secs) else {
            continue;
        };
        let inten = fx.intensity.clamp(0.1, 2.5);
        match fx.kind {
            EffectKind::ZoomIn => {
                // Smooth ease-out curve
                let ease = 1.0 - (1.0 - p) * (1.0 - p);
                let z = 1.0 + 0.75 * inten * ease;
                out.zoom_factor *= z;
                out.focus_x = fx.center_x.clamp(0.0, 1.0);
                out.focus_y = fx.center_y.clamp(0.0, 1.0);
            }
            EffectKind::ZoomOut => {
                let ease = 1.0 - p * p;
                let z = 1.0 + 0.75 * inten * ease;
                out.zoom_factor *= z;
                out.focus_x = fx.center_x.clamp(0.0, 1.0);
                out.focus_y = fx.center_y.clamp(0.0, 1.0);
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
                let amp = 0.022 * inten;
                let sx = (time_secs as f32 * 53.0).sin() * amp;
                let sy = (time_secs as f32 * 67.0).cos() * amp;
                out.zoom_factor *= 1.08;
                out.shake_offset_norm.0 += sx;
                out.shake_offset_norm.1 += sy;
            }
            EffectKind::Vignette => {
                out.vignette_alpha = (out.vignette_alpha + 0.45 * inten).clamp(0.0, 0.85);
            }
            EffectKind::Grayscale => out.active_badges.push("GRAYSCALE"),
            EffectKind::Invert => out.active_badges.push("INVERT"),
            EffectKind::Blur => out.active_badges.push("BLUR"),
            EffectKind::RgbSplit => out.active_badges.push("RGB SPLIT"),
        }
    }
    out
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
    let spd = speed.clamp(0.0625, 32.0);
    let mut filters = Vec::new();
    let ow = out_w.max(2);
    let oh = out_h.max(2);

    for fx in effects {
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
        let inten = fx.intensity.clamp(0.1, 2.5) as f64;
        let hex_color = format!(
            "0x{:02X}{:02X}{:02X}",
            fx.color[0], fx.color[1], fx.color[2]
        );

        match fx.kind {
            EffectKind::ZoomIn => {
                let extra = 0.75 * inten;
                let cx = fx.center_x.clamp(0.0, 1.0) as f64;
                let cy = fx.center_y.clamp(0.0, 1.0) as f64;
                let z = format!(
                    "if(between(t\\,{rs:.4}\\,{re:.4})\\,1+{extra:.4}*((t-{rs:.4})/{dur:.4})\\,1)"
                );
                filters.push(format!(
                    "crop=w='iw/({z})':h='ih/({z})':x='(iw-out_w)*{cx:.4}':y='(ih-out_h)*{cy:.4}':exact=1,scale={ow}:{oh}:flags=bilinear,setsar=1"
                ));
            }
            EffectKind::ZoomOut => {
                let extra = 0.75 * inten;
                let cx = fx.center_x.clamp(0.0, 1.0) as f64;
                let cy = fx.center_y.clamp(0.0, 1.0) as f64;
                let z = format!(
                    "if(between(t\\,{rs:.4}\\,{re:.4})\\,1+{extra:.4}*(1-(t-{rs:.4})/{dur:.4})\\,1)"
                );
                filters.push(format!(
                    "crop=w='iw/({z})':h='ih/({z})':x='(iw-out_w)*{cx:.4}':y='(ih-out_h)*{cy:.4}':exact=1,scale={ow}:{oh}:flags=bilinear,setsar=1"
                ));
            }
            EffectKind::Shake => {
                let amp_x = (ow as f64 * 0.025 * inten).clamp(2.0, ow as f64 * 0.08);
                let amp_y = (oh as f64 * 0.025 * inten).clamp(2.0, oh as f64 * 0.08);
                filters.push(format!(
                    "crop=w='if(between(t\\,{rs:.4}\\,{re:.4})\\,iw*0.90\\,iw)':h='if(between(t\\,{rs:.4}\\,{re:.4})\\,ih*0.90\\,ih)':x='if(between(t\\,{rs:.4}\\,{re:.4})\\,(iw-out_w)/2+sin(t*53)*{amp_x:.2}\\,0)':y='if(between(t\\,{rs:.4}\\,{re:.4})\\,(ih-out_h)/2+cos(t*67)*{amp_y:.2}\\,0)':exact=1,scale={ow}:{oh}:flags=bilinear,setsar=1"
                ));
            }
            EffectKind::Flash => {
                // 4-step smooth decaying flash envelope
                let steps = 4;
                let step_d = dur / steps as f64;
                for k in 0..steps {
                    let s0 = rs + k as f64 * step_d;
                    let s1 = rs + (k + 1) as f64 * step_d;
                    let frac = 1.0 - (k as f64 / steps as f64);
                    let alpha = (frac.powf(1.6) * 0.88 * inten).clamp(0.05, 0.95);
                    filters.push(format!(
                        "drawbox=x=0:y=0:w=iw:h=ih:color={hex_color}@{alpha:.3}:t=fill:enable='between(t,{s0:.4},{s1:.4})'"
                    ));
                }
            }
            EffectKind::FadeIn => {
                filters.push(format!(
                    "fade=t=in:st={rs:.4}:d={dur:.4}:color={hex_color}"
                ));
            }
            EffectKind::FadeOut => {
                filters.push(format!(
                    "fade=t=out:st={rs:.4}:d={dur:.4}:color={hex_color}"
                ));
            }
            EffectKind::Vignette => {
                let angle = (std::f64::consts::FRAC_PI_3 * inten).clamp(0.25, 1.45);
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
                filters.push(format!(
                    "negate=enable='between(t,{rs:.4},{re:.4})'"
                ));
            }
            EffectKind::Blur => {
                let radius = (6.0 * inten).round().clamp(1.0, 20.0) as u32;
                filters.push(format!(
                    "boxblur=luma_radius={radius}:luma_power=2:enable='between(t,{rs:.4},{re:.4})'"
                ));
            }
            EffectKind::RgbSplit => {
                let shift = (8.0 * inten).round().clamp(2.0, 32.0) as i32;
                filters.push(format!(
                    "rgbashift=rh={shift}:bh=-{shift}:rv={}:enable='between(t,{rs:.4},{re:.4})'",
                    (shift / 2).max(1)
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
        assert!(filters.len() >= 5);
        assert!(filters[0].contains("crop="));
        assert!(filters[1].contains("drawbox="));
    }
}
