use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EffectKind {
    Zoom,
    ZoomIn,
    ZoomOut,
    Flash,
    Shake,
    Bounce,
    FadeIn,
    FadeOut,
    Vignette,
    Grayscale,
    Invert,
    Blur,
    RgbSplit,
    ColorShift,
    Pixelate,
    FilmGrain,
    Nightmare,
    Heaven,
    LostMedia,
}

impl EffectKind {
    pub const ALL: [EffectKind; 17] = [
        EffectKind::Zoom,
        EffectKind::Flash,
        EffectKind::Shake,
        EffectKind::Bounce,
        EffectKind::FadeIn,
        EffectKind::FadeOut,
        EffectKind::Vignette,
        EffectKind::Grayscale,
        EffectKind::Invert,
        EffectKind::Blur,
        EffectKind::RgbSplit,
        EffectKind::ColorShift,
        EffectKind::Pixelate,
        EffectKind::FilmGrain,
        EffectKind::LostMedia,
        EffectKind::Nightmare,
        EffectKind::Heaven,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EffectKind::Zoom => "Zoom",
            EffectKind::ZoomIn => "Zoom In (legacy)",
            EffectKind::ZoomOut => "Zoom Out (legacy)",
            EffectKind::Flash => "Flash",
            EffectKind::Shake => "Camera Shake",
            EffectKind::Bounce => "Bounce",
            EffectKind::FadeIn => "Fade In",
            EffectKind::FadeOut => "Fade Out",
            EffectKind::Vignette => "Vignette",
            EffectKind::Grayscale => "Grayscale",
            EffectKind::Invert => "Invert Colors",
            EffectKind::Blur => "Blur",
            EffectKind::RgbSplit => "RGB Split",
            EffectKind::ColorShift => "Color Shift",
            EffectKind::Pixelate => "Pixelate",
            EffectKind::FilmGrain => "Film Grain",
            EffectKind::LostMedia => "Lost Media",
            EffectKind::Nightmare => "Nightmare Mode",
            EffectKind::Heaven => "Heaven Mode",
        }
    }

    pub fn default_duration(self) -> f64 {
        match self {
            EffectKind::Flash => 0.45,
            EffectKind::Shake | EffectKind::Bounce => 1.0,
            EffectKind::FadeIn | EffectKind::FadeOut => 1.0,
            EffectKind::Zoom | EffectKind::ZoomIn | EffectKind::ZoomOut => 2.0,
            _ => 2.0,
        }
    }

    pub fn default_color(self) -> [u8; 3] {
        match self {
            EffectKind::Flash => [255, 255, 255],
            EffectKind::FadeIn | EffectKind::FadeOut => [0, 0, 0],
            EffectKind::ColorShift => [255, 132, 0],
            EffectKind::Nightmare => [220, 0, 20],
            EffectKind::Heaven => [255, 242, 196],
            EffectKind::LostMedia => [210, 188, 150],
            _ => [255, 255, 255],
        }
    }

    pub fn uses_color(self) -> bool {
        matches!(
            self,
            EffectKind::Flash | EffectKind::FadeIn | EffectKind::FadeOut | EffectKind::ColorShift
        )
    }

    pub fn uses_focus_point(self) -> bool {
        matches!(self, EffectKind::Zoom | EffectKind::ZoomIn | EffectKind::ZoomOut)
    }

    /// Regional pixel FX support interactive Targeted Area (`X/Y/W/H`).
    /// Zoom intentionally uses ONLY Focus X/Y (no pointless W/H!).
    pub fn supports_region(self) -> bool {
        matches!(
            self,
            EffectKind::Grayscale
                | EffectKind::Invert
                | EffectKind::Blur
                | EffectKind::RgbSplit
                | EffectKind::ColorShift
                | EffectKind::Pixelate
                | EffectKind::FilmGrain
        )
    }

    /// Effects that also transform the audio track in both live preview and export.
    pub fn affects_audio(self) -> bool {
        matches!(
            self,
            EffectKind::Nightmare | EffectKind::Heaven | EffectKind::LostMedia
        )
    }
}

fn default_zoom_ramp() -> f32 {
    0.35
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoEffect {
    pub id: u64,
    pub kind: EffectKind,
    pub enabled: bool,
    pub start_secs: f64,
    pub end_secs: f64,
    /// Effect strength (0.01..=100.0, default 1.0)
    pub intensity: f32,
    /// Normalized focus center for Zoom effects (0.0..=1.0)
    pub center_x: f32,
    pub center_y: f32,
    /// Color used by Flash / Fade In / Fade Out / Color Shift tint
    pub color: [u8; 3],
    /// For Fade In/Out: hold solid fade color outside `[start_secs, end_secs]`.
    #[serde(default)]
    pub hold_color_outside: bool,
    /// Optional targeted screen region `[x, y, w, h]` normalized 0..1.
    #[serde(default)]
    pub region: Option<[f32; 4]>,
    /// Unified Zoom: instant jump instead of smooth in/out ramp.
    #[serde(default)]
    pub instant_zoom: bool,
    /// Unified Zoom: ramp-in duration in seconds.
    #[serde(default = "default_zoom_ramp")]
    pub zoom_in_secs: f32,
    /// Unified Zoom: ramp-out duration in seconds.
    #[serde(default = "default_zoom_ramp")]
    pub zoom_out_secs: f32,
    /// Color Shift temperature (`-1.0` cool blue .. `+1.0` warm amber).
    #[serde(default)]
    pub color_temp: f32,
    /// Color Shift hue rotation in degrees (`-180.0..=180.0`).
    #[serde(default)]
    pub hue_deg: f32,
    /// Color Shift tint mix strength toward `color` (`0.0..=1.0`).
    #[serde(default)]
    pub tint_strength: f32,
    /// When `true`, apply this effect ONLY to the main clip (leaving overlays/sub-clips & text untouched).
    /// When `false` (default), apply post-composite over the main clip, overlays/sub-clips, and text.
    #[serde(default)]
    pub main_clip_only: bool,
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
            region: None,
            instant_zoom: false,
            zoom_in_secs: 0.35,
            zoom_out_secs: 0.35,
            color_temp: 0.0,
            hue_deg: 0.0,
            tint_strength: if kind == EffectKind::ColorShift { 0.30 } else { 0.0 },
            main_clip_only: false,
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

/// One individual pixel-shader operation with its own independent optional region mask,
/// so a targeted Blur/Pixelate NEVER accidentally crops a full-screen ColorShift to a square!
#[derive(Debug, Clone)]
pub struct PixelEffectOp {
    pub kind: PixelEffectOpKind,
    pub region: Option<[f32; 4]>,
    pub post_composite: bool,
}

#[derive(Debug, Clone)]
pub enum PixelEffectOpKind {
    Grayscale(f32),
    Invert,
    RgbSplit(i32),
    Blur(u32),
    ColorShift {
        temp: f32,
        hue_deg: f32,
        tint_color: [u8; 3],
        tint_strength: f32,
    },
    Pixelate(u32),
    FilmGrain(f32),
    Nightmare(f32),
    Heaven(f32),
    LostMedia(f32),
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
    /// True when the active color wash should be drawn AFTER overlays/text (`!main_clip_only`).
    pub color_wash_post_composite: bool,
    pub vignette_alpha: f32,
    /// True when the active vignette should be drawn AFTER overlays/text (`!main_clip_only`).
    pub vignette_post_composite: bool,
    /// Legacy summary flags (kept readable for tests/HUD inspection).
    pub invert: bool,
    pub grayscale: f32,
    pub blur_radius: u32,
    pub rgb_split_px: i32,
    pub pixelate_block: u32,
    pub color_temp: f32,
    pub hue_deg: f32,
    pub tint_color: [u8; 3],
    pub tint_strength: f32,
    pub grain_amount: f32,
    pub nightmare_strength: f32,
    pub heaven_strength: f32,
    pub lost_media_strength: f32,
    pub frame_seed: u32,
    /// Ordered per-effect pixel operations, each with its own independent region mask.
    pub pixel_ops: Vec<PixelEffectOp>,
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
            color_wash_post_composite: false,
            vignette_alpha: 0.0,
            vignette_post_composite: false,
            invert: false,
            grayscale: 0.0,
            blur_radius: 0,
            rgb_split_px: 0,
            pixelate_block: 0,
            color_temp: 0.0,
            hue_deg: 0.0,
            tint_color: [255, 255, 255],
            tint_strength: 0.0,
            grain_amount: 0.0,
            nightmare_strength: 0.0,
            heaven_strength: 0.0,
            lost_media_strength: 0.0,
            frame_seed: 0,
            pixel_ops: Vec::new(),
            active_badges: Vec::new(),
        }
    }
}

impl EvaluatedEffectsPreview {
    pub fn has_pixel_fx(&self) -> bool {
        !self.pixel_ops.is_empty()
    }

    /// Return a lightweight subset containing ONLY post-composite pixel ops (ColorShift, Nightmare,
    /// Heaven, LostMedia) so overlays/sub-videos & text in live preview match export!
    pub fn post_composite_subset(&self) -> Self {
        let mut sub = Self::default();
        sub.frame_seed = self.frame_seed;
        sub.pixel_ops = self
            .pixel_ops
            .iter()
            .filter(|op| op.post_composite)
            .cloned()
            .collect();
        sub
    }

    pub fn pixel_fx_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.pixel_ops.len().hash(&mut h);
        let mut time_dependent = false;
        for op in &self.pixel_ops {
            op.post_composite.hash(&mut h);
            if let Some(r) = op.region {
                1u8.hash(&mut h);
                for v in r {
                    ((v * 200.0).round() as i32).hash(&mut h);
                }
            } else {
                0u8.hash(&mut h);
            }
            match op.kind {
                PixelEffectOpKind::Grayscale(v) => {
                    1u8.hash(&mut h);
                    ((v * 100.0).round() as u32).hash(&mut h);
                }
                PixelEffectOpKind::Invert => {
                    2u8.hash(&mut h);
                }
                PixelEffectOpKind::RgbSplit(s) => {
                    3u8.hash(&mut h);
                    s.hash(&mut h);
                }
                PixelEffectOpKind::Blur(r) => {
                    4u8.hash(&mut h);
                    r.hash(&mut h);
                }
                PixelEffectOpKind::ColorShift {
                    temp,
                    hue_deg,
                    tint_color,
                    tint_strength,
                } => {
                    5u8.hash(&mut h);
                    ((temp * 100.0).round() as i32).hash(&mut h);
                    ((hue_deg * 2.0).round() as i32).hash(&mut h);
                    tint_color.hash(&mut h);
                    ((tint_strength * 100.0).round() as u32).hash(&mut h);
                }
                PixelEffectOpKind::Pixelate(b) => {
                    6u8.hash(&mut h);
                    b.hash(&mut h);
                }
                PixelEffectOpKind::FilmGrain(a) => {
                    7u8.hash(&mut h);
                    ((a * 100.0).round() as u32).hash(&mut h);
                    time_dependent = true;
                }
                PixelEffectOpKind::Nightmare(s) => {
                    8u8.hash(&mut h);
                    ((s * 100.0).round() as u32).hash(&mut h);
                    time_dependent = true;
                }
                PixelEffectOpKind::Heaven(s) => {
                    9u8.hash(&mut h);
                    ((s * 100.0).round() as u32).hash(&mut h);
                    time_dependent = true;
                }
                PixelEffectOpKind::LostMedia(s) => {
                    10u8.hash(&mut h);
                    ((s * 100.0).round() as u32).hash(&mut h);
                    time_dependent = true;
                }
            }
        }
        if time_dependent {
            self.frame_seed.hash(&mut h);
        }
        h.finish()
    }
}

pub fn evaluate_effects_preview(effects: &[VideoEffect], time_secs: f64) -> EvaluatedEffectsPreview {
    let mut out = EvaluatedEffectsPreview::default();
    out.frame_seed = (time_secs * 60.0).floor() as u32;

    for fx in effects {
        if !fx.enabled || fx.end_secs <= fx.start_secs + 0.005 {
            continue;
        }
        let Some(p) = fx.progress_at(time_secs) else {
            if fx.hold_color_outside {
                match fx.kind {
                    EffectKind::FadeIn if time_secs < fx.start_secs - 1e-4 => {
                        out.color_wash = Some((fx.color, 1.0));
                        out.color_wash_post_composite = !fx.main_clip_only;
                    }
                    EffectKind::FadeOut if time_secs > fx.end_secs + 1e-4 => {
                        out.color_wash = Some((fx.color, 1.0));
                        out.color_wash_post_composite = !fx.main_clip_only;
                    }
                    _ => {}
                }
            }
            continue;
        };
        let inten = fx.intensity.clamp(0.01, 100.0);
        match fx.kind {
            EffectKind::Zoom => {
                let dur = (fx.end_secs - fx.start_secs).max(0.01) as f32;
                let elapsed = (time_secs - fx.start_secs).max(0.0) as f32;
                let remaining = (fx.end_secs - time_secs).max(0.0) as f32;
                let env = if fx.instant_zoom {
                    1.0
                } else {
                    let zi = fx.zoom_in_secs.clamp(0.0, dur);
                    let zo = fx.zoom_out_secs.clamp(0.0, dur);
                    let fin = if zi > 0.005 {
                        let u = (elapsed / zi).clamp(0.0, 1.0);
                        1.0 - (1.0 - u) * (1.0 - u)
                    } else {
                        1.0
                    };
                    let fout = if zo > 0.005 {
                        let u = (remaining / zo).clamp(0.0, 1.0);
                        1.0 - (1.0 - u) * (1.0 - u)
                    } else {
                        1.0
                    };
                    fin.min(fout)
                };
                out.zoom_factor *= 1.0 + 0.75 * inten * env;
                out.focus_x = fx.center_x.clamp(0.0, 1.0);
                out.focus_y = fx.center_y.clamp(0.0, 1.0);
            }
            EffectKind::ZoomIn => {
                let ease = 1.0 - (1.0 - p) * (1.0 - p);
                out.zoom_factor *= 1.0 + 0.75 * inten * ease;
                out.focus_x = fx.center_x.clamp(0.0, 1.0);
                out.focus_y = fx.center_y.clamp(0.0, 1.0);
            }
            EffectKind::ZoomOut => {
                let ease = 1.0 - p * p;
                out.zoom_factor *= 1.0 + 0.75 * inten * ease;
                out.focus_x = fx.center_x.clamp(0.0, 1.0);
                out.focus_y = fx.center_y.clamp(0.0, 1.0);
            }
            EffectKind::Flash => {
                let alpha = ((1.0 - p).powf(1.8) * 0.92 * inten).clamp(0.0, 1.0);
                if alpha > 0.01 {
                    out.color_wash = Some((fx.color, alpha));
                    out.color_wash_post_composite = !fx.main_clip_only;
                }
            }
            EffectKind::FadeIn => {
                let alpha = (1.0 - p).clamp(0.0, 1.0);
                if alpha > 0.01 {
                    out.color_wash = Some((fx.color, alpha));
                    out.color_wash_post_composite = !fx.main_clip_only;
                }
            }
            EffectKind::FadeOut => {
                let alpha = p.clamp(0.0, 1.0);
                if alpha > 0.01 {
                    out.color_wash = Some((fx.color, alpha));
                    out.color_wash_post_composite = !fx.main_clip_only;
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
            EffectKind::Bounce => {
                let amp = (0.08 * inten).min(0.42);
                let by = -(time_secs as f32 * 8.0).sin().abs() * amp;
                out.zoom_factor *= (1.06 + 0.06 * inten).clamp(1.06, 2.0);
                out.shake_offset_norm.1 += by;
            }
            EffectKind::Vignette => {
                out.vignette_alpha = (out.vignette_alpha + 0.45 * inten).clamp(0.0, 0.95);
                out.vignette_post_composite |= !fx.main_clip_only;
            }
            EffectKind::Grayscale => {
                let amt = inten.clamp(0.0, 1.0);
                out.grayscale = (out.grayscale + amt).clamp(0.0, 1.0);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::Grayscale(amt),
                    region: fx.region,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::Invert => {
                out.invert = !out.invert;
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::Invert,
                    region: fx.region,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::Blur => {
                let r = (6.0 * inten).round().clamp(1.0, 120.0) as u32;
                out.blur_radius = out.blur_radius.max(r);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::Blur(r),
                    region: fx.region,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::RgbSplit => {
                let s = (10.0 * inten).round().clamp(2.0, 300.0) as i32;
                out.rgb_split_px = out.rgb_split_px.max(s);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::RgbSplit(s),
                    region: fx.region,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::ColorShift => {
                let temp = (fx.color_temp * inten).clamp(-1.0, 1.0);
                let hue = fx.hue_deg * inten;
                let tint = (fx.tint_strength * inten).clamp(0.0, 1.0);
                out.color_temp = (out.color_temp + temp).clamp(-1.0, 1.0);
                out.hue_deg += hue;
                out.tint_color = fx.color;
                out.tint_strength = (out.tint_strength + tint).clamp(0.0, 1.0);
                if temp.abs() > 0.01 || hue.abs() > 0.5 || tint > 0.01 {
                    out.pixel_ops.push(PixelEffectOp {
                        kind: PixelEffectOpKind::ColorShift {
                            temp,
                            hue_deg: hue,
                            tint_color: fx.color,
                            tint_strength: tint,
                        },
                        region: fx.region,
                        post_composite: !fx.main_clip_only,
                    });
                }
            }
            EffectKind::Pixelate => {
                let blk = (12.0 * inten).round().clamp(2.0, 96.0) as u32;
                out.pixelate_block = out.pixelate_block.max(blk);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::Pixelate(blk),
                    region: fx.region,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::FilmGrain => {
                let g = (0.28 * inten).clamp(0.0, 1.0);
                out.grain_amount = (out.grain_amount + g).clamp(0.0, 1.0);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::FilmGrain(g),
                    region: fx.region,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::Nightmare => {
                let ns = inten.clamp(0.1, 3.0);
                out.nightmare_strength = (out.nightmare_strength + ns).clamp(0.0, 3.0);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::Nightmare(ns),
                    region: None,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::Heaven => {
                let hs = inten.clamp(0.1, 3.0);
                out.heaven_strength = (out.heaven_strength + hs).clamp(0.0, 3.0);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::Heaven(hs),
                    region: None,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::LostMedia => {
                let ls = inten.clamp(0.1, 3.0);
                out.lost_media_strength = (out.lost_media_strength + ls).clamp(0.0, 3.0);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::LostMedia(ls),
                    region: None,
                    post_composite: !fx.main_clip_only,
                });
            }
        }
    }
    out
}

fn box_blur_rgba(src: &[u8], width: usize, height: usize, radius: i32, passes: usize) -> Vec<u8> {
    let expected = width * height * 4;
    let mut buf = src[..expected].to_vec();
    let max_safe = ((width.min(height) / 3).max(1)).min(160) as i32;
    let r = radius.clamp(1, max_safe);
    let win = (2 * r + 1) as u32;
    let mut tmp = vec![0u8; expected];
    let wi = width as i32;
    let hi = height as i32;

    for _ in 0..passes.max(1) {
        for y in 0..height {
            let row = y * width * 4;
            let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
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
        for x in 0..width {
            let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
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
    buf
}

fn apply_single_pixel_op(
    buf: &mut [u8],
    width: usize,
    height: usize,
    op: &PixelEffectOp,
    frame_seed: u32,
) {
    let expected = width * height * 4;
    let before = op.region.map(|_| buf[..expected].to_vec());

    match op.kind {
        PixelEffectOpKind::Grayscale(amt) => {
            let amt = amt.clamp(0.0, 1.0);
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
        PixelEffectOpKind::Invert => {
            for px in buf.chunks_exact_mut(4) {
                px[0] = 255 - px[0];
                px[1] = 255 - px[1];
                px[2] = 255 - px[2];
            }
        }
        PixelEffectOpKind::RgbSplit(px_shift) => {
            let width_scale = (width as f32 / 640.0).clamp(0.5, 4.0);
            let max_shift = ((width / 2).saturating_sub(1) as f32).max(2.0);
            let shift = ((px_shift as f32) * width_scale)
                .round()
                .clamp(2.0, max_shift) as i32;
            let vshift = (shift / 2).max(1);
            let src = buf.to_vec();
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
        PixelEffectOpKind::Blur(radius) => {
            let width_scale = (width as f32 / 640.0).clamp(0.5, 4.0);
            let r = ((radius as f32) * width_scale).round() as i32;
            let blurred = box_blur_rgba(buf, width, height, r, 2);
            buf.copy_from_slice(&blurred);
        }
        PixelEffectOpKind::ColorShift {
            temp,
            hue_deg,
            tint_color,
            tint_strength,
        } => {
            let temp = temp.clamp(-1.0, 1.0);
            let rad = hue_deg.to_radians();
            let cos_h = rad.cos();
            let sin_h = rad.sin();
            let use_hue = hue_deg.abs() > 0.5;
            let t_amt = tint_strength.clamp(0.0, 1.0);
            let t_inv = 1.0 - t_amt;
            let tr = tint_color[0] as f32;
            let tg = tint_color[1] as f32;
            let tb = tint_color[2] as f32;
            for px in buf.chunks_exact_mut(4) {
                let mut r = px[0] as f32;
                let mut g = px[1] as f32;
                let mut b = px[2] as f32;
                if temp.abs() > 0.01 {
                    r += temp * 42.0;
                    g += temp * 10.0;
                    b -= temp * 42.0;
                }
                if use_hue {
                    let nr = r * (0.213 + cos_h * 0.787 - sin_h * 0.213)
                        + g * (0.715 - cos_h * 0.715 - sin_h * 0.715)
                        + b * (0.072 - cos_h * 0.072 + sin_h * 0.928);
                    let ng = r * (0.213 - cos_h * 0.213 + sin_h * 0.143)
                        + g * (0.715 + cos_h * 0.285 + sin_h * 0.140)
                        + b * (0.072 - cos_h * 0.072 - sin_h * 0.283);
                    let nb = r * (0.213 - cos_h * 0.213 - sin_h * 0.787)
                        + g * (0.715 - cos_h * 0.715 + sin_h * 0.715)
                        + b * (0.072 + cos_h * 0.928 + sin_h * 0.072);
                    r = nr;
                    g = ng;
                    b = nb;
                }
                if t_amt > 0.01 {
                    r = r * t_inv + tr * t_amt;
                    g = g * t_inv + tg * t_amt;
                    b = b * t_inv + tb * t_amt;
                }
                px[0] = r.round().clamp(0.0, 255.0) as u8;
                px[1] = g.round().clamp(0.0, 255.0) as u8;
                px[2] = b.round().clamp(0.0, 255.0) as u8;
            }
        }
        PixelEffectOpKind::Pixelate(block) => {
            let blk = block.clamp(2, 96) as usize;
            let mut by = 0;
            while by < height {
                let y_end = (by + blk).min(height);
                let mut bx = 0;
                while bx < width {
                    let x_end = (bx + blk).min(width);
                    let (mut sr, mut sg, mut sb, mut cnt) = (0u64, 0u64, 0u64, 0u64);
                    for y in by..y_end {
                        let row = y * width * 4;
                        for x in bx..x_end {
                            let o = row + x * 4;
                            sr += buf[o] as u64;
                            sg += buf[o + 1] as u64;
                            sb += buf[o + 2] as u64;
                            cnt += 1;
                        }
                    }
                    let ar = (sr / cnt.max(1)) as u8;
                    let ag = (sg / cnt.max(1)) as u8;
                    let ab = (sb / cnt.max(1)) as u8;
                    for y in by..y_end {
                        let row = y * width * 4;
                        for x in bx..x_end {
                            let o = row + x * 4;
                            buf[o] = ar;
                            buf[o + 1] = ag;
                            buf[o + 2] = ab;
                        }
                    }
                    bx += blk;
                }
                by += blk;
            }
        }
        PixelEffectOpKind::FilmGrain(amount) => {
            let amp = (amount * 70.0).clamp(1.0, 85.0);
            let mut rng = frame_seed.wrapping_mul(747796405).wrapping_add(2891336453);
            for px in buf.chunks_exact_mut(4) {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = (((rng >> 24) as f32 / 127.5) - 1.0) * amp;
                px[0] = (px[0] as f32 + n).round().clamp(0.0, 255.0) as u8;
                px[1] = (px[1] as f32 + n).round().clamp(0.0, 255.0) as u8;
                px[2] = (px[2] as f32 + n).round().clamp(0.0, 255.0) as u8;
            }
        }
        PixelEffectOpKind::Nightmare(ns) => {
            // Unhinged cursed blood-red/black horror: violent tearing, inverted contrast crush,
            // heavy chromatic split, scanline burn, and jagged static.
            let ns = ns.clamp(0.1, 3.0);
            let shift = (16.0 * ns).round().clamp(6.0, (width / 3).max(6) as f32) as i32;
            let src = buf.to_vec();
            let wi = width as i32;
            let mut rng = frame_seed.wrapping_mul(2246822519).wrapping_add(3266489917);
            let phase = (frame_seed % 11) as usize;
            for y in 0..height {
                let row = y * width * 4;
                let band = (y + phase * 7) / 11;
                let tear = match band % 4 {
                    0 => shift,
                    1 => -shift,
                    2 => shift / 2,
                    _ => -(shift * 3 / 4),
                };
                let scan_mul = if y % 3 == 0 { 0.68 } else { 1.08 };
                for x in 0..width {
                    let o = row + x * 4;
                    let rx = (x as i32 - tear).clamp(0, wi - 1) as usize;
                    let gx = (x as i32 + tear / 3).clamp(0, wi - 1) as usize;
                    let bx = (x as i32 + tear).clamp(0, wi - 1) as usize;
                    let ir = (255 - src[row + rx * 4]) as f32;
                    let ig = (255 - src[row + gx * 4 + 1]) as f32;
                    let ib = (255 - src[row + bx * 4 + 2]) as f32;
                    rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                    let g = (((rng >> 24) as f32 / 127.5) - 1.0) * 30.0 * ns;
                    let r_out = (((ir - 72.0) * (2.35 + 0.55 * ns) + 185.0 + g) * scan_mul)
                        .clamp(0.0, 255.0) as u8;
                    let g_out = (((ig - 148.0) * (1.85 + 0.4 * ns) + 28.0 + g * 0.35) * scan_mul)
                        .clamp(0.0, 255.0) as u8;
                    let b_out = (((ib - 152.0) * (1.95 + 0.4 * ns) + 24.0 + g * 0.4) * scan_mul)
                        .clamp(0.0, 255.0) as u8;
                    buf[o] = r_out;
                    buf[o + 1] = g_out;
                    buf[o + 2] = b_out;
                }
            }
        }
        PixelEffectOpKind::Heaven(hs) => {
            // Radiant angelic bloom: soft glowing blur screen-blended with warm gold/white lift
            // and gentle ethereal shimmer.
            let hs = hs.clamp(0.1, 3.0);
            let width_scale = (width as f32 / 640.0).clamp(0.5, 4.0);
            let rad = ((7.0 * hs).clamp(2.0, 24.0) * width_scale).round() as i32;
            let bloom = box_blur_rgba(buf, width, height, rad, 2);
            let shimmer = 1.0 + 0.04 * (frame_seed as f32 * 0.14).sin();
            let blend_amt = (0.58 * hs).clamp(0.25, 0.88);
            let lift_r = (36.0 * hs * shimmer).min(110.0);
            let lift_g = (32.0 * hs * shimmer).min(102.0);
            let lift_b = (20.0 * hs * shimmer).min(86.0);
            for (px, bpx) in buf.chunks_exact_mut(4).zip(bloom.chunks_exact(4)) {
                let r = px[0] as f32 / 255.0;
                let g = px[1] as f32 / 255.0;
                let b = px[2] as f32 / 255.0;
                let br = (bpx[0] as f32 / 255.0 * 1.18).min(1.0);
                let bg = (bpx[1] as f32 / 255.0 * 1.15).min(1.0);
                let bb = (bpx[2] as f32 / 255.0 * 1.08).min(1.0);
                // Screen blend with dreamy bloom + warm golden-white angelic radiance
                let sr = 1.0 - (1.0 - r) * (1.0 - br * blend_amt);
                let sg = 1.0 - (1.0 - g) * (1.0 - bg * blend_amt);
                let sb = 1.0 - (1.0 - b) * (1.0 - bb * blend_amt);
                px[0] = (sr * 255.0 + lift_r).clamp(0.0, 255.0) as u8;
                px[1] = (sg * 255.0 + lift_g).clamp(0.0, 255.0) as u8;
                px[2] = (sb * 255.0 + lift_b).clamp(0.0, 255.0) as u8;
            }
        }
        PixelEffectOpKind::LostMedia(ls) => {
            // Authentic VHS / degraded 90s analog broadcast tape:
            // soft horizontal smear, chroma bleed, CRT scanlines, tracking tear bar, warm faded tint & tape snow.
            let ls = ls.clamp(0.1, 3.0);
            let blurred = box_blur_rgba(buf, width, height, (1.5 * ls).round() as i32, 1);
            let wi = width as i32;
            let chroma_shift = (3.0 * ls).round().clamp(2.0, 18.0) as i32;
            let tear_y = ((frame_seed as usize * 13) % height.max(1)) as isize;
            let mut rng = frame_seed.wrapping_mul(1103515245).wrapping_add(12345);
            let snow_amp = (26.0 * ls).clamp(8.0, 68.0);

            for y in 0..height {
                let row = y * width * 4;
                let dist_tear = (y as isize - tear_y).abs();
                let track_jitter = if dist_tear < 5 {
                    ((5 - dist_tear) as i32) * (if y % 2 == 0 { 3 } else { -3 })
                } else {
                    0
                };
                let scan = if y % 3 == 0 { 0.80 } else { 1.0 };
                for x in 0..width {
                    let o = row + x * 4;
                    let sx = (x as i32 + track_jitter).clamp(0, wi - 1) as usize;
                    let rx = (sx as i32 - chroma_shift).clamp(0, wi - 1) as usize;
                    let bx = (sx as i32 + chroma_shift).clamp(0, wi - 1) as usize;
                    // Blend crisp luma + smeared VHS chroma bleed
                    let r = blurred[row + rx * 4] as f32;
                    let g = blurred[row + sx * 4 + 1] as f32;
                    let b = blurred[row + bx * 4 + 2] as f32;
                    let luma = 0.299 * r + 0.587 * g + 0.114 * b;
                    // Faded desaturated warm broadcast color + lifted milky VHS blacks
                    let sat = (0.58 / ls.sqrt()).clamp(0.25, 0.72);
                    let mut nr = luma + (r - luma) * sat + 14.0;
                    let mut ng = luma + (g - luma) * sat + 10.0;
                    let mut nb = luma + (b - luma) * sat - 4.0;
                    rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                    let noise = (((rng >> 24) as f32 / 127.5) - 1.0) * snow_amp;
                    // White tape dropout speckle inside the tracking tear band
                    let tear_spark = if dist_tear < 2 && ((rng >> 16) & 7) == 0 {
                        95.0
                    } else {
                        0.0
                    };
                    nr = (nr + noise + tear_spark) * scan;
                    ng = (ng + noise + tear_spark) * scan;
                    nb = (nb + noise + tear_spark) * scan;
                    buf[o] = nr.clamp(0.0, 255.0) as u8;
                    buf[o + 1] = ng.clamp(0.0, 255.0) as u8;
                    buf[o + 2] = nb.clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    if let (Some([rx, ry, rw, rh]), Some(orig)) = (op.region, before) {
        let x0 = (rx.clamp(0.0, 1.0) * width as f32).floor() as usize;
        let y0 = (ry.clamp(0.0, 1.0) * height as f32).floor() as usize;
        let x1 = ((rx + rw).clamp(0.0, 1.0) * width as f32).ceil() as usize;
        let y1 = ((ry + rh).clamp(0.0, 1.0) * height as f32).ceil() as usize;
        for y in 0..height {
            let row = y * width * 4;
            let in_y = y >= y0 && y < y1;
            for x in 0..width {
                if !in_y || x < x0 || x >= x1 {
                    let o = row + x * 4;
                    buf[o..o + 4].copy_from_slice(&orig[o..o + 4]);
                }
            }
        }
    }
}

/// Apply live pixel effects to an RGBA preview frame. Each effect respects its OWN optional region mask.
pub fn apply_pixel_effects_preview(
    src_rgba: &[u8],
    width: usize,
    height: usize,
    fx: &EvaluatedEffectsPreview,
) -> Vec<u8> {
    let expected = width.saturating_mul(height).saturating_mul(4);
    if width == 0 || height == 0 || src_rgba.len() < expected || fx.pixel_ops.is_empty() {
        return src_rgba.to_vec();
    }
    let mut buf = src_rgba[..expected].to_vec();
    for op in &fx.pixel_ops {
        apply_single_pixel_op(&mut buf, width, height, op, fx.frame_seed);
    }
    buf
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FxCompileStage {
    /// Only effects with `main_clip_only == true` (applied to main video BEFORE overlays/text).
    PreCompositeOnly,
    /// Only effects with `main_clip_only == false` (applied AFTER overlays/text).
    PostCompositeOnly,
    /// All enabled effects (used for per-overlay item timelines).
    All,
}

/// Compile pre-composite `VideoEffect`s (`main_clip_only == true`) overlapping `[clip_start, clip_end]`
/// into FFmpeg video filters applied strictly to the main clip before overlays & text.
pub fn compile_effects_ffmpeg_filters(
    effects: &[VideoEffect],
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    out_w: u32,
    out_h: u32,
) -> Vec<String> {
    compile_effects_ffmpeg_filters_tagged(
        effects,
        clip_start,
        clip_end,
        speed,
        out_w,
        out_h,
        "fx",
        FxCompileStage::PreCompositeOnly,
    )
}

/// Compile ALL effects for an individual overlay stream (using unique `tag_prefix` so filter labels
/// never collide with main video).
pub fn compile_item_effects_ffmpeg_filters(
    effects: &[VideoEffect],
    item_start: f64,
    item_end: f64,
    speed: f64,
    out_w: u32,
    out_h: u32,
    tag_prefix: &str,
) -> Vec<String> {
    compile_effects_ffmpeg_filters_tagged(
        effects,
        item_start,
        item_end,
        speed,
        out_w,
        out_h,
        tag_prefix,
        FxCompileStage::All,
    )
}

#[allow(clippy::too_many_arguments)]
fn compile_effects_ffmpeg_filters_tagged(
    effects: &[VideoEffect],
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    out_w: u32,
    out_h: u32,
    tag_prefix: &str,
    stage: FxCompileStage,
) -> Vec<String> {
    let spd = speed.clamp(0.05, 100.0);
    let mut filters = Vec::new();
    let ow = out_w.max(2);
    let oh = out_h.max(2);

    for (fx_idx, fx) in effects.iter().enumerate() {
        if !fx.enabled || fx.end_secs <= fx.start_secs + 0.005 {
            continue;
        }
        match stage {
            FxCompileStage::PreCompositeOnly if !fx.main_clip_only => continue,
            FxCompileStage::PostCompositeOnly if fx.main_clip_only => continue,
            _ => {}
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
            EffectKind::Zoom => {
                let extra = 0.75 * inten;
                let max_z = 1.0 + extra;
                let cx = fx.center_x.clamp(0.0, 1.0) as f64;
                let cy = fx.center_y.clamp(0.0, 1.0) as f64;
                let z = if fx.instant_zoom {
                    format!("(1+{extra:.4}*if(between(t\\,{rs:.4}\\,{re:.4})\\,1\\,0))")
                } else {
                    let zi = (fx.zoom_in_secs as f64 / spd).clamp(0.0, dur);
                    let zo = (fx.zoom_out_secs as f64 / spd).clamp(0.0, dur);
                    let fin = if zi > 0.005 {
                        format!("min(1\\,(t-{rs:.4})/{zi:.4})")
                    } else {
                        "1".to_string()
                    };
                    let fout = if zo > 0.005 {
                        format!("min(1\\,({re:.4}-t)/{zo:.4})")
                    } else {
                        "1".to_string()
                    };
                    let env = format!("min({fin}\\,{fout})");
                    format!("(1+{extra:.4}*if(between(t\\,{rs:.4}\\,{re:.4})\\,{env}\\,0))")
                };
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
            EffectKind::Bounce => {
                let zoom_pad = (1.08 + 0.06 * inten).clamp(1.08, 2.0);
                let max_pad_y = ((oh as f64) * (zoom_pad - 1.0) * 0.48).max(2.0);
                let amp_y = (oh as f64 * (0.08 * inten).min(0.42)).clamp(2.0, max_pad_y);
                let sw = format!("if(between(t\\,{rs:.4}\\,{re:.4})\\,trunc({ow}*{zoom_pad:.4}/2)*2\\,{ow})");
                let sh = format!("if(between(t\\,{rs:.4}\\,{re:.4})\\,trunc({oh}*{zoom_pad:.4}/2)*2\\,{oh})");
                filters.push(format!(
                    "scale=w='{sw}':h='{sh}':eval=frame:flags=bilinear,crop=w={ow}:h={oh}:x='(iw-{ow})/2':y='if(between(t\\,{rs:.4}\\,{re:.4})\\,max(0\\,(ih-{oh})/2-abs(sin(t*8))*{amp_y:.2})\\,0)':exact=1,setsar=1"
                ));
            }
            EffectKind::ZoomIn | EffectKind::ZoomOut => {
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
                    filters.push(format!(
                        "split[{tag_prefix}fi{fx_idx}a][{tag_prefix}fi{fx_idx}b];[{tag_prefix}fi{fx_idx}b]fade=t=in:st={rs:.4}:d={dur:.4}:color={hex_color}[{tag_prefix}fi{fx_idx}c];[{tag_prefix}fi{fx_idx}a][{tag_prefix}fi{fx_idx}c]overlay=format=auto:enable='between(t,{rs:.4},{re:.4})'"
                    ));
                }
            }
            EffectKind::FadeOut => {
                if fx.hold_color_outside {
                    filters.push(format!(
                        "fade=t=out:st={rs:.4}:d={dur:.4}:color={hex_color}"
                    ));
                } else {
                    filters.push(format!(
                        "split[{tag_prefix}fo{fx_idx}a][{tag_prefix}fo{fx_idx}b];[{tag_prefix}fo{fx_idx}b]fade=t=out:st={rs:.4}:d={dur:.4}:color={hex_color}[{tag_prefix}fo{fx_idx}c];[{tag_prefix}fo{fx_idx}a][{tag_prefix}fo{fx_idx}c]overlay=format=auto:enable='between(t,{rs:.4},{re:.4})'"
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
                filters.push(wrap_with_optional_region(
                    &format!("hue=s={sat:.3}"),
                    fx.region,
                    &format!("{tag_prefix}g{fx_idx}"),
                    ow,
                    oh,
                    rs,
                    re,
                ));
            }
            EffectKind::Invert => {
                filters.push(wrap_with_optional_region(
                    "format=rgba,negate=negate_alpha=0",
                    fx.region,
                    &format!("{tag_prefix}i{fx_idx}"),
                    ow,
                    oh,
                    rs,
                    re,
                ));
            }
            EffectKind::Blur => {
                let width_scale = (ow as f64 / 640.0).clamp(0.5, 4.0);
                let max_safe = ((ow.min(oh) / 3).max(1)).min(160);
                let radius = (((6.0 * inten).round().clamp(1.0, 120.0) * width_scale).round() as u32)
                    .clamp(1, max_safe);
                filters.push(wrap_with_optional_region(
                    &format!(
                        "format=rgba,boxblur=luma_radius={radius}:luma_power=2:chroma_radius={radius}:chroma_power=2"
                    ),
                    fx.region,
                    &format!("{tag_prefix}b{fx_idx}"),
                    ow,
                    oh,
                    rs,
                    re,
                ));
            }
            EffectKind::RgbSplit => {
                let width_scale = (ow as f64 / 640.0).clamp(0.5, 4.0);
                let max_shift = ((ow / 2).saturating_sub(1) as i32).max(2);
                let shift = (((10.0 * inten).round().clamp(2.0, 300.0) * width_scale).round() as i32)
                    .clamp(2, max_shift);
                let vshift = (shift / 2).max(1);
                filters.push(wrap_with_optional_region(
                    &format!(
                        "format=rgba,rgbashift=rh={shift}:bh=-{shift}:rv={vshift}:bv=-{vshift}"
                    ),
                    fx.region,
                    &format!("{tag_prefix}r{fx_idx}"),
                    ow,
                    oh,
                    rs,
                    re,
                ));
            }
            EffectKind::Pixelate => {
                let blk = (12.0 * inten).round().clamp(2.0, 96.0) as u32;
                let tag = format!("{tag_prefix}px{fx_idx}");
                if let Some([rx, ry, rw, rh]) = fx.region {
                    let x = ((rx.clamp(0.0, 0.99) * ow as f32).round() as u32).min(ow - 2);
                    let y = ((ry.clamp(0.0, 0.99) * oh as f32).round() as u32).min(oh - 2);
                    let w = ((rw.clamp(0.02, 1.0) * ow as f32).round() as u32).clamp(2, ow - x);
                    let h = ((rh.clamp(0.02, 1.0) * oh as f32).round() as u32).clamp(2, oh - y);
                    let sw = (w / blk).max(2);
                    let sh = (h / blk).max(2);
                    filters.push(format!(
                        "split[{tag}bg][{tag}fg];[{tag}fg]crop=w={w}:h={h}:x={x}:y={y},scale=w={sw}:h={sh}:flags=neighbor,scale=w={w}:h={h}:flags=neighbor[{tag}p];[{tag}bg][{tag}p]overlay=x={x}:y={y}:format=auto:enable='between(t,{rs:.4},{re:.4})'"
                    ));
                } else {
                    let sw = (ow / blk).max(2);
                    let sh = (oh / blk).max(2);
                    filters.push(format!(
                        "split[{tag}bg][{tag}fg];[{tag}fg]scale=w={sw}:h={sh}:flags=neighbor,scale=w={ow}:h={oh}:flags=neighbor[{tag}p];[{tag}bg][{tag}p]overlay=x=0:y=0:format=auto:enable='between(t,{rs:.4},{re:.4})'"
                    ));
                }
            }
            EffectKind::FilmGrain => {
                let g = (24.0 * inten).round().clamp(4.0, 90.0) as u32;
                filters.push(wrap_with_optional_region(
                    &format!("noise=alls={g}:allf=t+u"),
                    fx.region,
                    &format!("{tag_prefix}fg{fx_idx}"),
                    ow,
                    oh,
                    rs,
                    re,
                ));
            }
            EffectKind::ColorShift | EffectKind::Nightmare | EffectKind::Heaven | EffectKind::LostMedia => {
                if let Some(f) = compile_single_post_composite_filter(
                    fx,
                    fx_idx,
                    tag_prefix,
                    ow,
                    oh,
                    rs,
                    re,
                ) {
                    filters.push(f);
                }
            }
        }
    }

    filters
}

fn wrap_with_optional_region(
    inner: &str,
    region: Option<[f32; 4]>,
    tag: &str,
    ow: u32,
    oh: u32,
    rs: f64,
    re: f64,
) -> String {
    if let Some([rx, ry, rw, rh]) = region {
        let x = ((rx.clamp(0.0, 0.99) * ow as f32).round() as u32).min(ow.saturating_sub(2));
        let y = ((ry.clamp(0.0, 0.99) * oh as f32).round() as u32).min(oh.saturating_sub(2));
        let w = ((rw.clamp(0.02, 1.0) * ow as f32).round() as u32)
            .clamp(2, ow.saturating_sub(x).max(2));
        let h = ((rh.clamp(0.02, 1.0) * oh as f32).round() as u32)
            .clamp(2, oh.saturating_sub(y).max(2));
        format!(
            "split[{tag}bg][{tag}fg];[{tag}fg]crop=w={w}:h={h}:x={x}:y={y},{inner}[{tag}p];[{tag}bg][{tag}p]overlay=x={x}:y={y}:format=auto:enable='between(t,{rs:.4},{re:.4})'"
        )
    } else if inner.contains(',') {
        format!(
            "split[{tag}bg][{tag}fg];[{tag}fg]{inner}[{tag}p];[{tag}bg][{tag}p]overlay=x=0:y=0:format=auto:enable='between(t,{rs:.4},{re:.4})'"
        )
    } else {
        format!("{inner}:enable='between(t,{rs:.4},{re:.4})'")
    }
}

fn compile_single_post_composite_filter(
    fx: &VideoEffect,
    fx_idx: usize,
    tag_prefix: &str,
    ow: u32,
    oh: u32,
    rs: f64,
    re: f64,
) -> Option<String> {
    let inten = fx.intensity.clamp(0.01, 100.0) as f64;
    let hex_color = format!(
        "0x{:02X}{:02X}{:02X}",
        fx.color[0], fx.color[1], fx.color[2]
    );

    match fx.kind {
        EffectKind::ColorShift => {
            let mut inner_parts = Vec::new();
            let hue = (fx.hue_deg as f64) * inten;
            if hue.abs() > 0.5 {
                inner_parts.push(format!("hue=h={hue:.2}"));
            }
            let temp = (fx.color_temp as f64 * inten).clamp(-1.0, 1.0);
            if temp.abs() > 0.01 {
                let rs_cb = (temp * 0.35).clamp(-1.0, 1.0);
                let bs_cb = (-temp * 0.35).clamp(-1.0, 1.0);
                inner_parts.push(format!("colorbalance=rs={rs_cb:.3}:bs={bs_cb:.3}"));
            }
            let tint_a = (fx.tint_strength as f64 * inten).clamp(0.0, 1.0);
            if tint_a > 0.01 {
                inner_parts.push(format!(
                    "drawbox=x=0:y=0:w=iw:h=ih:color={hex_color}@{tint_a:.3}:t=fill"
                ));
            }
            if inner_parts.is_empty() {
                None
            } else {
                Some(wrap_with_optional_region(
                    &inner_parts.join(","),
                    fx.region,
                    &format!("{tag_prefix}cs{fx_idx}"),
                    ow,
                    oh,
                    rs,
                    re,
                ))
            }
        }
        EffectKind::Nightmare => {
            let ns = inten.clamp(0.1, 3.0);
            let shift = (16.0 * ns).round().clamp(6.0, (ow / 3).max(6) as f64) as i32;
            let vshift = (shift / 3).max(2);
            let contrast = (2.1 + 0.55 * ns).clamp(1.4, 3.0);
            let sat = (2.2 + 0.5 * ns).clamp(1.2, 3.0);
            let noise_s = (36.0 * ns).round().clamp(14.0, 85.0) as u32;
            let tag = format!("{tag_prefix}nm{fx_idx}");
            let inner = format!(
                "format=rgba,negate=negate_alpha=0,eq=contrast={contrast:.2}:brightness=-0.10:saturation={sat:.2},colorbalance=rs=0.80:gs=-0.42:bs=-0.46:rh=0.60:gh=-0.38:bh=-0.42,rgbashift=rh={shift}:bh=-{shift}:rv={vshift}:bv=-{vshift},noise=alls={noise_s}:allf=t+u,drawgrid=w=0:h=3:t=1:c=black@0.32"
            );
            Some(format!(
                "split[{tag}bg][{tag}fg];[{tag}fg]{inner}[{tag}p];[{tag}bg][{tag}p]overlay=x=0:y=0:format=auto:enable='between(t,{rs:.4},{re:.4})'"
            ))
        }
        EffectKind::Heaven => {
            let hs = inten.clamp(0.1, 3.0);
            let width_scale = (ow as f64 / 640.0).clamp(0.5, 4.0);
            let max_safe = ((ow.min(oh) / 4).max(1)).min(48);
            let rad = (((7.0 * hs).clamp(2.0, 22.0) * width_scale).round() as u32).clamp(1, max_safe);
            let bright = (0.14 + 0.08 * hs).clamp(0.08, 0.42);
            let gamma = (1.15 + 0.14 * hs).clamp(1.05, 1.80);
            let op = (0.55 * hs).clamp(0.25, 0.85);
            let tag = format!("{tag_prefix}hv{fx_idx}");
            Some(format!(
                "split[{tag}bg][{tag}fg];[{tag}fg]format=rgba,split[{tag}s1][{tag}s2];[{tag}s2]boxblur=luma_radius={rad}:luma_power=2:chroma_radius={rad}:chroma_power=2,eq=brightness={bright:.2}:saturation=1.22[{tag}bl];[{tag}s1][{tag}bl]blend=all_mode=screen:all_opacity={op:.2},colorbalance=rs=0.22:gs=0.14:bs=-0.04:rh=0.28:gh=0.22:bh=0.06,eq=brightness={bright:.2}:gamma={gamma:.2}[{tag}p];[{tag}bg][{tag}p]overlay=x=0:y=0:format=auto:enable='between(t,{rs:.4},{re:.4})'"
            ))
        }
        EffectKind::LostMedia => {
            let ls = inten.clamp(0.1, 3.0);
            let shift = (3.5 * ls).round().clamp(2.0, 18.0) as i32;
            let noise_s = (26.0 * ls).round().clamp(10.0, 72.0) as u32;
            let sat = (0.58 / ls.sqrt()).clamp(0.25, 0.72);
            let blur_c = (3.0 * ls).round().clamp(1.0, ((ow.min(oh) / 6).max(1)) as f64) as u32;
            let tag = format!("{tag_prefix}lm{fx_idx}");
            let inner = format!(
                "format=rgba,boxblur=luma_radius=1:luma_power=1:chroma_radius={blur_c}:chroma_power=2,rgbashift=rh={shift}:bh=-{shift}:rv=1:bv=-1,eq=saturation={sat:.2}:contrast=0.92:brightness=0.04:gamma=1.08,colorbalance=rs=0.14:gs=0.06:bs=-0.12:rm=0.08:bm=-0.08,noise=alls={noise_s}:allf=t+u,drawgrid=w=0:h=3:t=1:c=black@0.28"
            );
            Some(format!(
                "split[{tag}bg][{tag}fg];[{tag}fg]{inner}[{tag}p];[{tag}bg][{tag}p]overlay=x=0:y=0:format=auto:enable='between(t,{rs:.4},{re:.4})'"
            ))
        }
        _ => None,
    }
}

/// Post-composite visual FX (`main_clip_only == false`) applied AFTER all overlays/sub-videos & text.
pub fn compile_post_composite_effects_ffmpeg_filters(
    effects: &[VideoEffect],
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    out_w: u32,
    out_h: u32,
) -> Vec<String> {
    compile_effects_ffmpeg_filters_tagged(
        effects,
        clip_start,
        clip_end,
        speed,
        out_w,
        out_h,
        "fxp",
        FxCompileStage::PostCompositeOnly,
    )
}

/// Compile audio FX filter chain for all audio-affecting VideoEffects (`Nightmare`, `Heaven`, `LostMedia`)
/// overlapping `[clip_start, clip_end]` — shared by BOTH live preview (`player.rs`) and export (`export.rs`)!
pub fn compile_effects_audio_filter(
    effects: &[VideoEffect],
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    in_label: &str,
    out_label: &str,
) -> Option<String> {
    compile_effects_audio_filter_scoped(
        effects,
        clip_start,
        clip_end,
        speed,
        in_label,
        out_label,
        None,
        "afx",
    )
}

/// Scoped variant: `only_main_clip = Some(true)` compiles ONLY effects with `main_clip_only == true`
/// (for `[abase]` before mixing), while `Some(false)` compiles effects with `main_clip_only == false`
/// (for mixed audio after mixing).
#[allow(clippy::too_many_arguments)]
pub fn compile_effects_audio_filter_scoped(
    effects: &[VideoEffect],
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    in_label: &str,
    out_label: &str,
    only_main_clip: Option<bool>,
    tag_prefix: &str,
) -> Option<String> {
    let spd = speed.clamp(0.05, 100.0);
    let mut active_kinds: Vec<(EffectKind, Vec<String>)> = Vec::new();

    for kind in [EffectKind::Nightmare, EffectKind::Heaven, EffectKind::LostMedia] {
        let mut windows = Vec::new();
        for fx in effects {
            if !fx.enabled || fx.kind != kind || fx.end_secs <= fx.start_secs + 0.005 {
                continue;
            }
            if let Some(want_main) = only_main_clip {
                if fx.main_clip_only != want_main {
                    continue;
                }
            }
            let s = fx.start_secs.max(clip_start);
            let e = fx.end_secs.min(clip_end);
            if e <= s + 0.005 {
                continue;
            }
            let rs = ((s - clip_start).max(0.0)) / spd;
            let re = ((e - clip_start).max(0.005)) / spd;
            windows.push(format!("between(t,{rs:.4},{re:.4})"));
        }
        if !windows.is_empty() {
            active_kinds.push((kind, windows));
        }
    }

    if active_kinds.is_empty() {
        return None;
    }

    let mut parts = Vec::new();
    let mut cur_in = in_label.to_string();
    for (stage_i, (kind, windows)) in active_kinds.iter().enumerate() {
        let is_last = stage_i + 1 == active_kinds.len();
        let stage_out = if is_last {
            out_label.to_string()
        } else {
            format!("[{tag_prefix}st{stage_i}]")
        };
        let expr = windows.join("+");
        let tag = format!("{tag_prefix}{stage_i}");
        let chain = match kind {
            EffectKind::Nightmare => {
                // Cursed demonic distortion: pitch drop (duration-preserving), heavy 4-bit crush,
                // thunderous sub-bass boost, eerie rapid vibrato, haunted cave slapback echo.
                "asetrate=48000*0.82,aresample=48000,atempo=1.2195,acrusher=bits=4:mode=log:mix=0.85,bass=g=15:f=95,vibrato=f=13:d=0.65,aecho=0.8:0.75:45|95:0.55|0.35,alimiter=limit=0.92"
            }
            EffectKind::Heaven => {
                // Ethereal angelic cathedral shimmer: lush multi-tap reverb + airy high-shelf + dreamy chorus.
                "aecho=0.8:0.88:60|120|180:0.48|0.36|0.24,treble=g=6:f=4200,chorus=0.7:0.9:45|65:0.42|0.35:0.25|0.3:2|2.3,alimiter=limit=0.94"
            }
            EffectKind::LostMedia => {
                // Muffled degraded VHS/broadcast tape: narrow analog bandpass + wow/flutter pitch warble + lo-fi warmth.
                "highpass=f=220,lowpass=f=3400,vibrato=f=2.8:d=0.14,acrusher=bits=10:mode=lin:mix=0.22"
            }
            _ => continue,
        };
        parts.push(format!(
            "{cur_in}asplit[{tag}a][{tag}b];[{tag}a]volume=enable='{expr}':volume=0[{tag}ac];[{tag}b]{chain},volume=enable='not({expr})':volume=0[{tag}bc];[{tag}ac][{tag}bc]amix=inputs=2:duration=first:normalize=0{stage_out}"
        ));
        cur_in = stage_out;
    }

    Some(parts.join(";"))
}

/// Legacy alias kept for tests.
#[allow(dead_code)]
pub fn compile_nightmare_audio_filter(
    effects: &[VideoEffect],
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    in_label: &str,
    out_label: &str,
) -> Option<String> {
    compile_effects_audio_filter(effects, clip_start, clip_end, speed, in_label, out_label)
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

        let filters = compile_post_composite_effects_ffmpeg_filters(&[zoom.clone(), flash.clone()], 0.5, 4.0, 1.0, 640, 360);
        assert!(filters.len() >= 10);
        assert!(filters[0].contains("eval=frame") && filters[0].contains("crop="));
        assert!(filters[1].contains("drawbox="));

        // Toggling `main_clip_only = true` routes the effect into pre-composite (`compile_effects_ffmpeg_filters`)
        let mut main_zoom = zoom;
        main_zoom.main_clip_only = true;
        let pre_filters = compile_effects_ffmpeg_filters(&[main_zoom, flash], 0.5, 4.0, 1.0, 640, 360);
        assert_eq!(pre_filters.len(), 1);
        assert!(pre_filters[0].contains("crop="));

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
        let inv_filters = compile_post_composite_effects_ffmpeg_filters(&[inv], 0.0, 4.0, 1.0, 640, 360);
        assert_eq!(inv_filters.len(), 1);
        assert!(
            inv_filters[0].contains("negate=negate_alpha=0")
                && inv_filters[0].contains("enable='between(t,")
        );

        // Verify ALL 4 live pixel preview FX (Invert, Grayscale, Blur, RGB Split) on a sharp colorful frame
        let (w, h) = (64usize, 32usize);
        let mut pattern = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                if x < w / 2 {
                    pattern[o..o + 4].copy_from_slice(&[240, 20, 10, 255]);
                } else {
                    pattern[o..o + 4].copy_from_slice(&[10, 40, 245, 255]);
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

        // RGB Split shifts red right and blue left across the seam
        let mut rgb = VideoEffect::new(6, EffectKind::RgbSplit, 0.0, 4.0);
        rgb.end_secs = 2.0;
        let eval_rgb = evaluate_effects_preview(&[rgb], 1.0);
        assert!(eval_rgb.has_pixel_fx());
        let out_rgb = apply_pixel_effects_preview(&pattern, w, h, &eval_rgb);
        let left_near_seam = ((h / 2) * w + (w / 2 - 2)) * 4;
        assert!(
            out_rgb[left_near_seam] > 200 && out_rgb[left_near_seam + 2] > 200,
            "rgb split should bring blue channel into red side near seam, got {:?}",
            &out_rgb[left_near_seam..left_near_seam + 4]
        );
    }

    #[test]
    fn v2_targeted_region_color_shift_heaven_lost_media_and_nightmare() {
        // Zoom must NOT expose Targeted Area W/H (only Focus X/Y)
        assert!(!EffectKind::Zoom.supports_region());
        assert!(EffectKind::Zoom.uses_focus_point());

        // ColorShift with region=None must affect ALL pixels even when another targeted effect is active!
        let (w, h) = (32usize, 32usize);
        let img = vec![100u8; w * h * 4];
        let mut cs = VideoEffect::new(1, EffectKind::ColorShift, 0.0, 4.0);
        cs.color = [255, 0, 0];
        cs.tint_strength = 0.6;
        cs.region = None;
        let mut targeted_inv = VideoEffect::new(2, EffectKind::Invert, 0.0, 4.0);
        targeted_inv.region = Some([0.25, 0.25, 0.5, 0.5]);

        let ev = evaluate_effects_preview(&[cs.clone(), targeted_inv], 1.0);
        assert!(ev.post_composite_subset().has_pixel_fx());
        let out = apply_pixel_effects_preview(&img, w, h, &ev);
        // Corner pixel (0,0) is OUTSIDE targeted_inv, so it MUST still be red-tinted by full-screen ColorShift!
        assert!(
            out[0] > 160 && out[1] < 80,
            "ColorShift with region=None must tint corners too, got {:?}",
            &out[0..4]
        );

        // Post-composite filter compiles ColorShift, Nightmare, Heaven, and LostMedia
        let nm = VideoEffect::new(3, EffectKind::Nightmare, 0.0, 4.0);
        let hv = VideoEffect::new(4, EffectKind::Heaven, 0.0, 4.0);
        let lm = VideoEffect::new(5, EffectKind::LostMedia, 0.0, 4.0);
        let post = compile_post_composite_effects_ffmpeg_filters(
            &[cs, nm.clone(), hv.clone(), lm.clone()],
            0.0,
            4.0,
            1.0,
            640,
            360,
        );
        assert_eq!(post.len(), 4);

        // Heaven brightens a mid-gray frame; LostMedia introduces scanlines/warmth; Nightmare crushes/inverts
        // None of Nightmare/Heaven/LostMedia draw center-box vignette overlays or shake the screen!
        let ev_nm = evaluate_effects_preview(&[nm.clone()], 1.0);
        assert_eq!(ev_nm.shake_offset_norm, (0.0, 0.0), "Nightmare must not shake the screen");
        assert!((ev_nm.zoom_factor - 1.0).abs() < 1e-5, "Nightmare must not zoom the screen");
        assert_eq!(ev_nm.vignette_alpha, 0.0, "Nightmare must not draw square vignette border");

        let ev_hv = evaluate_effects_preview(&[hv.clone()], 1.0);
        assert_eq!(ev_hv.vignette_alpha, 0.0, "Heaven must not draw square vignette border");
        let out_hv = apply_pixel_effects_preview(&img, w, h, &ev_hv);
        assert!(out_hv[0] > 140, "Heaven should brighten frame, got {}", out_hv[0]);

        let ev_lm = evaluate_effects_preview(&[lm.clone()], 1.0);
        assert_eq!(ev_lm.vignette_alpha, 0.0, "LostMedia must not draw square vignette border");
        let out_lm = apply_pixel_effects_preview(&img, w, h, &ev_lm);
        assert_ne!(out_lm, img, "LostMedia must transform frame");

        // Audio filter compiles for Nightmare, Heaven, and LostMedia
        let afx = compile_effects_audio_filter(
            &[nm, hv, lm],
            0.0,
            4.0,
            1.0,
            "[ain]",
            "[aout]",
        )
        .expect("audio FX must compile");
        assert!(afx.contains("acrusher"));
        assert!(afx.contains("aecho"));
        assert!(afx.contains("lowpass=f=3400"));
    }
}
