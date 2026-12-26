use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use image::codecs::png::{CompressionType, FilterType as PngFilterType, PngEncoder};
use image::imageops::FilterType;
use image::{AnimationDecoder, ColorType, ImageEncoder, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

pub const OVERLAY_VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "m4v", "flv", "wmv", "ts", "mpeg", "mpg", "m2ts", "ogv",
    "3gp", "avif",
];

#[derive(Debug, Clone)]
pub struct AnimatedOverlayFrame {
    pub image: Arc<RgbaImage>,
    pub start_secs: f64,
    pub duration_secs: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OverlayTransformKind {
    Rotate,
    Move,
    Scale,
    Fade,
}

impl OverlayTransformKind {
    pub const ALL: [OverlayTransformKind; 4] = [
        OverlayTransformKind::Rotate,
        OverlayTransformKind::Move,
        OverlayTransformKind::Scale,
        OverlayTransformKind::Fade,
    ];

    pub fn label(self) -> &'static str {
        match self {
            OverlayTransformKind::Rotate => "Rotate",
            OverlayTransformKind::Move => "Move",
            OverlayTransformKind::Scale => "Size",
            OverlayTransformKind::Fade => "Opacity / Fade",
        }
    }

    pub fn short_tag(self) -> &'static str {
        match self {
            OverlayTransformKind::Rotate => "Rot",
            OverlayTransformKind::Move => "Move",
            OverlayTransformKind::Scale => "Size",
            OverlayTransformKind::Fade => "Fade",
        }
    }
}

/// A tracked, individually toggleable/editable/removable timed transform applied to an overlay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayTransformEffect {
    pub id: u64,
    pub kind: OverlayTransformKind,
    pub enabled: bool,
    pub from_secs: f64,
    pub to_secs: f64,
    pub start_a: f32,
    pub start_b: f32,
    pub end_a: f32,
    pub end_b: f32,
}

impl OverlayTransformEffect {
    pub fn summary(&self) -> String {
        match self.kind {
            OverlayTransformKind::Rotate => {
                format!("Rotate {:.0}° → {:.0}°", self.start_a, self.end_a)
            }
            OverlayTransformKind::Move => format!(
                "Move ({:.0}%,{:.0}%) → ({:.0}%,{:.0}%)",
                self.start_a * 100.0,
                self.start_b * 100.0,
                self.end_a * 100.0,
                self.end_b * 100.0
            ),
            OverlayTransformKind::Scale => format!(
                "Scale {:.0}% → {:.0}%",
                self.start_a * 100.0,
                self.end_a * 100.0
            ),
            OverlayTransformKind::Fade => format!(
                "Fade {:.0}% → {:.0}%",
                self.start_a * 100.0,
                self.end_a * 100.0
            ),
        }
    }
}

/// Apply all enabled tracked `OverlayTransformEffect`s onto `pose` at timeline timestamp `t_secs`.
/// Multiple transforms on different channels stack cleanly, and multiple transforms on the same
/// channel chain chronologically by `from_secs`.
pub fn apply_transform_effects_to_pose(
    pose: &mut EvaluatedOverlayPose,
    transforms: &[OverlayTransformEffect],
    t_secs: f64,
    min_scale: f32,
    max_scale: f32,
) {
    for kind in OverlayTransformKind::ALL {
        let mut active: Vec<&OverlayTransformEffect> = transforms
            .iter()
            .filter(|tr| tr.enabled && tr.kind == kind)
            .collect();
        if active.is_empty() {
            continue;
        }
        active.sort_by(|a, b| {
            a.from_secs
                .partial_cmp(&b.from_secs)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let (val_a, val_b) = if t_secs <= active[0].from_secs {
            (active[0].start_a, active[0].start_b)
        } else {
            // Find the latest transform that has started at or before `t_secs`
            let mut chosen = active[0];
            for tr in &active {
                if t_secs >= tr.from_secs {
                    chosen = tr;
                } else {
                    break;
                }
            }
            if t_secs >= chosen.to_secs {
                (chosen.end_a, chosen.end_b)
            } else {
                let span = (chosen.to_secs - chosen.from_secs).max(1e-6);
                let u = ((t_secs - chosen.from_secs) / span).clamp(0.0, 1.0) as f32;
                (
                    chosen.start_a + (chosen.end_a - chosen.start_a) * u,
                    chosen.start_b + (chosen.end_b - chosen.start_b) * u,
                )
            }
        };

        match kind {
            OverlayTransformKind::Rotate => pose.rotation_deg = val_a.clamp(-36000.0, 36000.0),
            OverlayTransformKind::Move => {
                pose.pos_x = val_a.clamp(-5.0, 6.0);
                pose.pos_y = val_b.clamp(-5.0, 6.0);
            }
            OverlayTransformKind::Scale => pose.scale = val_a.clamp(min_scale, max_scale),
            OverlayTransformKind::Fade => pose.opacity = val_a.clamp(0.0, 1.0),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayKeyframe {
    pub time_secs: f64,
    pub pos_x: f32,
    pub pos_y: f32,
    pub scale: f32,
    pub rotation_deg: f32,
    pub opacity: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvaluatedOverlayPose {
    pub pos_x: f32,
    pub pos_y: f32,
    pub scale: f32,
    pub rotation_deg: f32,
    pub opacity: f32,
}

pub fn upsert_keyframe_in(keyframes: &mut Vec<OverlayKeyframe>, kf: OverlayKeyframe) {
    if let Some(existing) = keyframes
        .iter_mut()
        .find(|k| (k.time_secs - kf.time_secs).abs() <= 0.03)
    {
        *existing = kf;
    } else {
        keyframes.push(kf);
    }
    keyframes.sort_by(|a, b| {
        a.time_secs
            .partial_cmp(&b.time_secs)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
}

#[allow(clippy::too_many_arguments)]
pub fn evaluate_keyframes_pose(
    base: EvaluatedOverlayPose,
    keyframes: &[OverlayKeyframe],
    fade_in_secs: f64,
    fade_out_secs: f64,
    start_secs: Option<f64>,
    end_secs: Option<f64>,
    t_secs: f64,
    clip_start_secs: f64,
    clip_end_secs: f64,
) -> EvaluatedOverlayPose {
    let mut pose = if keyframes.is_empty() {
        base
    } else if keyframes.len() == 1 || t_secs <= keyframes[0].time_secs {
        let k = &keyframes[0];
        EvaluatedOverlayPose {
            pos_x: k.pos_x,
            pos_y: k.pos_y,
            scale: k.scale,
            rotation_deg: k.rotation_deg,
            opacity: k.opacity,
        }
    } else if t_secs >= keyframes[keyframes.len() - 1].time_secs {
        let k = &keyframes[keyframes.len() - 1];
        EvaluatedOverlayPose {
            pos_x: k.pos_x,
            pos_y: k.pos_y,
            scale: k.scale,
            rotation_deg: k.rotation_deg,
            opacity: k.opacity,
        }
    } else {
        let hi_idx = keyframes
            .partition_point(|k| k.time_secs <= t_secs)
            .clamp(1, keyframes.len() - 1);
        let a = &keyframes[hi_idx - 1];
        let b = &keyframes[hi_idx];
        let span = (b.time_secs - a.time_secs).max(1e-6);
        let u = ((t_secs - a.time_secs) / span).clamp(0.0, 1.0) as f32;
        EvaluatedOverlayPose {
            pos_x: a.pos_x + (b.pos_x - a.pos_x) * u,
            pos_y: a.pos_y + (b.pos_y - a.pos_y) * u,
            scale: a.scale + (b.scale - a.scale) * u,
            rotation_deg: a.rotation_deg + (b.rotation_deg - a.rotation_deg) * u,
            opacity: a.opacity + (b.opacity - a.opacity) * u,
        }
    };

    let ov_start = start_secs.unwrap_or(clip_start_secs);
    let ov_end = end_secs.or_else(|| (clip_end_secs > 0.0).then_some(clip_end_secs));
    let mut fade = 1.0_f32;
    if fade_in_secs > 0.005 {
        let dt = (t_secs - ov_start).max(0.0);
        fade = fade.min((dt / fade_in_secs).clamp(0.0, 1.0) as f32);
    }
    if fade_out_secs > 0.005 {
        if let Some(e) = ov_end {
            let dt = (e - t_secs).max(0.0);
            fade = fade.min((dt / fade_out_secs).clamp(0.0, 1.0) as f32);
        }
    }
    pose.opacity = (pose.opacity * fade).clamp(0.0, 1.0);
    pose
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub fn apply_timed_transform_to_keyframes(
    base: EvaluatedOverlayPose,
    keyframes: &mut Vec<OverlayKeyframe>,
    kind: OverlayTransformKind,
    from_secs: f64,
    to_secs: f64,
    start_a: f32,
    start_b: f32,
    end_a: f32,
    end_b: f32,
    min_scale: f32,
    max_scale: f32,
    clip_start_secs: f64,
    clip_end_secs: f64,
) {
    let t0 = from_secs.max(0.0);
    let t1 = to_secs.max(t0 + 0.05);

    let mut p0 = evaluate_keyframes_pose(
        base,
        keyframes,
        0.0,
        0.0,
        None,
        None,
        t0,
        clip_start_secs,
        clip_end_secs,
    );
    let mut p1 = evaluate_keyframes_pose(
        base,
        keyframes,
        0.0,
        0.0,
        None,
        None,
        t1,
        clip_start_secs,
        clip_end_secs,
    );

    let set_channel = |p: &mut EvaluatedOverlayPose, a: f32, b: f32| match kind {
        OverlayTransformKind::Rotate => p.rotation_deg = a.clamp(-36000.0, 36000.0),
        OverlayTransformKind::Move => {
            p.pos_x = a.clamp(-5.0, 6.0);
            p.pos_y = b.clamp(-5.0, 6.0);
        }
        OverlayTransformKind::Scale => p.scale = a.clamp(min_scale, max_scale),
        OverlayTransformKind::Fade => p.opacity = a.clamp(0.0, 1.0),
    };

    set_channel(&mut p0, start_a, start_b);
    set_channel(&mut p1, end_a, end_b);

    let span = (t1 - t0).max(1e-6);
    for kf in keyframes.iter_mut() {
        if kf.time_secs > t0 + 0.03 && kf.time_secs < t1 - 0.03 {
            let u = ((kf.time_secs - t0) / span).clamp(0.0, 1.0) as f32;
            let ia = start_a + (end_a - start_a) * u;
            let ib = start_b + (end_b - start_b) * u;
            let mut tmp = EvaluatedOverlayPose {
                pos_x: kf.pos_x,
                pos_y: kf.pos_y,
                scale: kf.scale,
                rotation_deg: kf.rotation_deg,
                opacity: kf.opacity,
            };
            set_channel(&mut tmp, ia, ib);
            kf.pos_x = tmp.pos_x;
            kf.pos_y = tmp.pos_y;
            kf.scale = tmp.scale;
            kf.rotation_deg = tmp.rotation_deg;
            kf.opacity = tmp.opacity;
        } else if kf.time_secs >= t1 + 0.03 {
            let mut tmp = EvaluatedOverlayPose {
                pos_x: kf.pos_x,
                pos_y: kf.pos_y,
                scale: kf.scale,
                rotation_deg: kf.rotation_deg,
                opacity: kf.opacity,
            };
            set_channel(&mut tmp, end_a, end_b);
            kf.pos_x = tmp.pos_x;
            kf.pos_y = tmp.pos_y;
            kf.scale = tmp.scale;
            kf.rotation_deg = tmp.rotation_deg;
            kf.opacity = tmp.opacity;
        }
    }

    upsert_keyframe_in(
        keyframes,
        OverlayKeyframe {
            time_secs: t0,
            pos_x: p0.pos_x,
            pos_y: p0.pos_y,
            scale: p0.scale,
            rotation_deg: p0.rotation_deg,
            opacity: p0.opacity,
        },
    );
    upsert_keyframe_in(
        keyframes,
        OverlayKeyframe {
            time_secs: t1,
            pos_x: p1.pos_x,
            pos_y: p1.pos_y,
            scale: p1.scale,
            rotation_deg: p1.rotation_deg,
            opacity: p1.opacity,
        },
    );
}

/// Built-in procedural vector shapes that can be placed, styled, resized, rotated,
/// timed on the timeline, keyframed, and given item effects just like image/video overlays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShapeKind {
    Circle,
    Arrow,
    DoubleArrow,
    Star,
    Rectangle,
    RoundedRect,
    Line,
    Triangle,
    Heart,
    Cross,
}

impl ShapeKind {
    pub const ALL: [ShapeKind; 10] = [
        ShapeKind::Circle,
        ShapeKind::Arrow,
        ShapeKind::DoubleArrow,
        ShapeKind::Star,
        ShapeKind::Rectangle,
        ShapeKind::RoundedRect,
        ShapeKind::Line,
        ShapeKind::Triangle,
        ShapeKind::Heart,
        ShapeKind::Cross,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ShapeKind::Circle => "Circle",
            ShapeKind::Arrow => "Arrow",
            ShapeKind::DoubleArrow => "Double Arrow",
            ShapeKind::Star => "Star",
            ShapeKind::Rectangle => "Rectangle",
            ShapeKind::RoundedRect => "Rounded Box",
            ShapeKind::Line => "Line",
            ShapeKind::Triangle => "Triangle",
            ShapeKind::Heart => "Heart",
            ShapeKind::Cross => "Cross",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            ShapeKind::Circle => "Circle",
            ShapeKind::Arrow => "Arrow",
            ShapeKind::DoubleArrow => "2-Way",
            ShapeKind::Star => "Star",
            ShapeKind::Rectangle => "Box",
            ShapeKind::RoundedRect => "Round",
            ShapeKind::Line => "Line",
            ShapeKind::Triangle => "Triangle",
            ShapeKind::Heart => "Heart",
            ShapeKind::Cross => "Cross",
        }
    }

    pub fn default_config(self) -> OverlayShapeConfig {
        match self {
            ShapeKind::Circle => OverlayShapeConfig {
                kind: self,
                fill_color: [255, 55, 55],
                fill_alpha: 0.0,
                border_color: [255, 45, 45],
                border_width: 0.14,
                length_ratio: 1.0,
                corner_radius: 0.2,
                star_points: 5,
            },
            ShapeKind::Arrow => OverlayShapeConfig {
                kind: self,
                fill_color: [255, 45, 45],
                fill_alpha: 1.0,
                border_color: [255, 255, 255],
                border_width: 0.08,
                length_ratio: 2.0,
                corner_radius: 0.2,
                star_points: 5,
            },
            ShapeKind::DoubleArrow => OverlayShapeConfig {
                kind: self,
                fill_color: [45, 200, 255],
                fill_alpha: 1.0,
                border_color: [255, 255, 255],
                border_width: 0.08,
                length_ratio: 2.2,
                corner_radius: 0.2,
                star_points: 5,
            },
            ShapeKind::Star => OverlayShapeConfig {
                kind: self,
                fill_color: [255, 210, 40],
                fill_alpha: 1.0,
                border_color: [20, 20, 20],
                border_width: 0.08,
                length_ratio: 1.0,
                corner_radius: 0.2,
                star_points: 5,
            },
            ShapeKind::Rectangle => OverlayShapeConfig {
                kind: self,
                fill_color: [255, 165, 30],
                fill_alpha: 0.22,
                border_color: [255, 165, 30],
                border_width: 0.10,
                length_ratio: 1.5,
                corner_radius: 0.0,
                star_points: 5,
            },
            ShapeKind::RoundedRect => OverlayShapeConfig {
                kind: self,
                fill_color: [35, 145, 255],
                fill_alpha: 0.85,
                border_color: [255, 255, 255],
                border_width: 0.08,
                length_ratio: 1.6,
                corner_radius: 0.22,
                star_points: 5,
            },
            ShapeKind::Line => OverlayShapeConfig {
                kind: self,
                fill_color: [255, 55, 55],
                fill_alpha: 1.0,
                border_color: [255, 255, 255],
                border_width: 0.06,
                length_ratio: 3.0,
                corner_radius: 0.2,
                star_points: 5,
            },
            ShapeKind::Triangle => OverlayShapeConfig {
                kind: self,
                fill_color: [255, 195, 25],
                fill_alpha: 1.0,
                border_color: [20, 20, 20],
                border_width: 0.09,
                length_ratio: 1.0,
                corner_radius: 0.2,
                star_points: 5,
            },
            ShapeKind::Heart => OverlayShapeConfig {
                kind: self,
                fill_color: [255, 50, 110],
                fill_alpha: 1.0,
                border_color: [255, 255, 255],
                border_width: 0.07,
                length_ratio: 1.0,
                corner_radius: 0.2,
                star_points: 5,
            },
            ShapeKind::Cross => OverlayShapeConfig {
                kind: self,
                fill_color: [50, 220, 120],
                fill_alpha: 1.0,
                border_color: [20, 20, 20],
                border_width: 0.08,
                length_ratio: 1.0,
                corner_radius: 0.2,
                star_points: 5,
            },
        }
    }
}

fn default_shape_alpha() -> f32 {
    1.0
}
fn default_shape_length_ratio() -> f32 {
    1.0
}
fn default_shape_corner_radius() -> f32 {
    0.2
}
fn default_shape_star_points() -> u8 {
    5
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OverlayShapeConfig {
    pub kind: ShapeKind,
    pub fill_color: [u8; 3],
    #[serde(default = "default_shape_alpha")]
    pub fill_alpha: f32,
    pub border_color: [u8; 3],
    /// Inward border thickness as a fraction of the shape's minor half-extent (`0.0..=0.45`).
    pub border_width: f32,
    /// Aspect / length ratio (`width / height`, e.g. `2.5` stretches an arrow/line/box horizontally).
    #[serde(default = "default_shape_length_ratio")]
    pub length_ratio: f32,
    /// Corner roundness (`0.0..=0.5`) used by `ShapeKind::RoundedRect`.
    #[serde(default = "default_shape_corner_radius")]
    pub corner_radius: f32,
    /// Number of star points (`3..=12`) used by `ShapeKind::Star`.
    #[serde(default = "default_shape_star_points")]
    pub star_points: u8,
}

impl OverlayShapeConfig {
    pub fn hash_into<H: std::hash::Hasher>(&self, h: &mut H) {
        use std::hash::Hash;
        self.kind.hash(h);
        self.fill_color.hash(h);
        self.fill_alpha.to_bits().hash(h);
        self.border_color.hash(h);
        self.border_width.to_bits().hash(h);
        self.length_ratio.to_bits().hash(h);
        self.corner_radius.to_bits().hash(h);
        self.star_points.hash(h);
    }
}

#[inline]
fn sd_box_2d(px: f32, py: f32, bx: f32, by: f32) -> f32 {
    let qx = px.abs() - bx;
    let qy = py.abs() - by;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0)
}

#[inline]
fn sd_polygon_2d(px: f32, py: f32, verts: &[(f32, f32)]) -> f32 {
    let n = verts.len();
    if n < 3 {
        return 1e6;
    }
    let mut d2 = (px - verts[0].0).powi(2) + (py - verts[0].1).powi(2);
    let mut sign = 1.0_f32;
    let mut j = n - 1;
    for i in 0..n {
        let (vx, vy) = verts[i];
        let (ux, uy) = verts[j];
        let ex = ux - vx;
        let ey = uy - vy;
        let wx = px - vx;
        let wy = py - vy;
        let denom = (ex * ex + ey * ey).max(1e-8);
        let t = ((wx * ex + wy * ey) / denom).clamp(0.0, 1.0);
        let bx = wx - ex * t;
        let by = wy - ey * t;
        d2 = d2.min(bx * bx + by * by);
        let c1 = py >= vy;
        let c2 = py < uy;
        let c3 = ex * wy > ey * wx;
        if (c1 && c2 && c3) || (!c1 && !c2 && !c3) {
            sign = -sign;
        }
        j = i;
    }
    sign * d2.sqrt()
}

#[inline]
fn sd_heart_norm(x_in: f32, y: f32) -> f32 {
    let x = x_in.abs();
    if y + x > 1.0 {
        ((x - 0.25).powi(2) + (y - 0.75).powi(2)).sqrt() - (std::f32::consts::SQRT_2 * 0.25)
    } else {
        let d_a = x * x + (y - 1.0).powi(2);
        let m = 0.5 * (x + y).max(0.0);
        let d_b = (x - m).powi(2) + (y - m).powi(2);
        let s = if x >= y { 1.0 } else { -1.0 };
        d_a.min(d_b).sqrt() * s
    }
}

/// Rasterize a crisp, anti-aliased RGBA image for any `OverlayShapeConfig`.
pub fn render_shape_rgba(cfg: &OverlayShapeConfig) -> RgbaImage {
    let ratio = cfg.length_ratio.clamp(0.2, 8.0);
    let base = 384.0_f32;
    let (raw_w, raw_h) = if ratio >= 1.0 {
        let w = (base * ratio).min(1536.0);
        let h = (w / ratio).max(96.0);
        (w, h)
    } else {
        let h = (base / ratio).min(1536.0);
        let w = (h * ratio).max(96.0);
        (w, h)
    };
    let w = (((raw_w.round() as u32).max(64)) + 1) & !1;
    let h = (((raw_h.round() as u32).max(64)) + 1) & !1;

    let wf = w as f32;
    let hf = h as f32;
    let pad = 8.0_f32;
    let hx = (wf * 0.5 - pad).max(8.0);
    let hy = (hf * 0.5 - pad).max(8.0);
    let r_min = hx.min(hy);
    let bw_px = cfg.border_width.clamp(0.0, 0.45) * r_min;
    let fa = cfg.fill_alpha.clamp(0.0, 1.0);
    let fill_rgb = [
        cfg.fill_color[0] as f32,
        cfg.fill_color[1] as f32,
        cfg.fill_color[2] as f32,
    ];
    let border_rgb = [
        cfg.border_color[0] as f32,
        cfg.border_color[1] as f32,
        cfg.border_color[2] as f32,
    ];

    // Precompute polygon vertices once per shape for polygon-based kinds
    let poly_verts: Vec<(f32, f32)> = match cfg.kind {
        ShapeKind::Arrow => {
            let head_len = (hy * 1.15).min(hx * 1.15);
            let x_neck = hx - head_len;
            let shaft_hy = hy * 0.34;
            vec![
                (-hx, -shaft_hy),
                (x_neck, -shaft_hy),
                (x_neck, -hy),
                (hx, 0.0),
                (x_neck, hy),
                (x_neck, shaft_hy),
                (-hx, shaft_hy),
            ]
        }
        ShapeKind::DoubleArrow => {
            let head_len = (hy * 0.95).min(hx * 0.65);
            let x_left = -hx + head_len;
            let x_right = hx - head_len;
            let shaft_hy = hy * 0.32;
            vec![
                (-hx, 0.0),
                (x_left, -hy),
                (x_left, -shaft_hy),
                (x_right, -shaft_hy),
                (x_right, -hy),
                (hx, 0.0),
                (x_right, hy),
                (x_right, shaft_hy),
                (x_left, shaft_hy),
                (x_left, hy),
            ]
        }
        ShapeKind::Triangle => vec![(0.0, -hy), (hx, hy), (-hx, hy)],
        ShapeKind::Star => {
            let pts = cfg.star_points.clamp(3, 12) as usize;
            let mut v = Vec::with_capacity(pts * 2);
            let step = std::f32::consts::PI / pts as f32;
            for i in 0..(pts * 2) {
                let ang = -std::f32::consts::FRAC_PI_2 + i as f32 * step;
                let r_mul = if i % 2 == 0 { 1.0 } else { 0.42 };
                v.push((ang.cos() * hx * r_mul, ang.sin() * hy * r_mul));
            }
            v
        }
        ShapeKind::Cross => {
            let arm = r_min * 0.34;
            let ax = arm.min(hx * 0.8);
            let ay = arm.min(hy * 0.8);
            vec![
                (-ax, -hy),
                (ax, -hy),
                (ax, -ay),
                (hx, -ay),
                (hx, ay),
                (ax, ay),
                (ax, hy),
                (-ax, hy),
                (-ax, ay),
                (-hx, ay),
                (-hx, -ay),
                (-ax, -ay),
            ]
        }
        _ => Vec::new(),
    };

    let cr = (cfg.corner_radius.clamp(0.0, 0.5) * 2.0 * r_min)
        .min(r_min - 1.0)
        .max(0.0);
    let line_half_t = (hy * 0.24).max(10.0).min(hx * 0.45);
    let line_ax = (hx - line_half_t).max(0.0);
    let heart_scale = (hx / 0.6036).min(hy / 0.5518);
    let ellipse_is_circle = (hx - hy).abs() < 0.5;
    let aa = 1.2_f32;

    let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
    for y in 0..h {
        let py = (y as f32 + 0.5) - hf * 0.5;
        let row_off = (y as usize) * (w as usize) * 4;
        for x in 0..w {
            let px = (x as f32 + 0.5) - wf * 0.5;
            let sd = match cfg.kind {
                ShapeKind::Circle => {
                    if ellipse_is_circle {
                        px.hypot(py) - r_min
                    } else {
                        let k0 = ((px / hx).powi(2) + (py / hy).powi(2)).sqrt();
                        if k0 < 1e-6 {
                            -r_min
                        } else {
                            let k1 = ((px / (hx * hx)).powi(2) + (py / (hy * hy)).powi(2)).sqrt();
                            k0 * (k0 - 1.0) / k1.max(1e-6)
                        }
                    }
                }
                ShapeKind::Rectangle => sd_box_2d(px, py, hx, hy),
                ShapeKind::RoundedRect => sd_box_2d(px, py, (hx - cr).max(1.0), (hy - cr).max(1.0)) - cr,
                ShapeKind::Line => (px - px.clamp(-line_ax, line_ax)).hypot(py) - line_half_t,
                ShapeKind::Heart => {
                    let nx = px / hx * 0.6036;
                    let ny = 0.5518 - (py / hy) * 0.5518;
                    sd_heart_norm(nx, ny) * heart_scale
                }
                ShapeKind::Arrow
                | ShapeKind::DoubleArrow
                | ShapeKind::Triangle
                | ShapeKind::Star
                | ShapeKind::Cross => sd_polygon_2d(px, py, &poly_verts),
            };

            let outer_cov = (0.5 - sd / aa).clamp(0.0, 1.0);
            if outer_cov <= 0.001 {
                continue;
            }
            let (out_r, out_g, out_b, out_a) = if bw_px > 0.25 {
                let fill_cov = (0.5 - (sd + bw_px) / aa).clamp(0.0, 1.0);
                let border_cov = (outer_cov - fill_cov).clamp(0.0, 1.0);
                let a_fill = fill_cov * fa;
                let a_border = border_cov;
                let a = (a_fill + a_border).clamp(0.0, 1.0);
                if a <= 0.001 {
                    continue;
                }
                let inv_a = 1.0 / a;
                (
                    ((fill_rgb[0] * a_fill + border_rgb[0] * a_border) * inv_a).clamp(0.0, 255.0),
                    ((fill_rgb[1] * a_fill + border_rgb[1] * a_border) * inv_a).clamp(0.0, 255.0),
                    ((fill_rgb[2] * a_fill + border_rgb[2] * a_border) * inv_a).clamp(0.0, 255.0),
                    a,
                )
            } else {
                let a = (outer_cov * fa).clamp(0.0, 1.0);
                if a <= 0.001 {
                    continue;
                }
                (fill_rgb[0], fill_rgb[1], fill_rgb[2], a)
            };

            let idx = row_off + (x as usize) * 4;
            buf[idx] = out_r.round() as u8;
            buf[idx + 1] = out_g.round() as u8;
            buf[idx + 2] = out_b.round() as u8;
            buf[idx + 3] = (out_a * 255.0).round() as u8;
        }
    }

    RgbaImage::from_raw(w, h, buf).unwrap_or_else(|| RgbaImage::new(w, h))
}

#[derive(Debug, Clone)]
pub struct ImageOverlay {
    pub id: u64,
    pub name: String,
    pub path: PathBuf,
    /// When `Some`, this overlay is a built-in procedural editable vector shape (no file on disk required).
    pub shape: Option<OverlayShapeConfig>,
    pub enabled: bool,
    pub pos_x: f32,              // 0.0..=1.0 normalized center X on video
    pub pos_y: f32,              // 0.0..=1.0 normalized center Y on video
    pub scale: f32,              // width as fraction of video width (0.05..=4.0)
    pub rotation_deg: f32,       // clockwise rotation in degrees around center
    pub opacity: f32,            // 0.0..=1.0
    pub start_secs: Option<f64>, // None = visible from start of clip
    pub end_secs: Option<f64>,   // None = visible until end of clip selection
    pub keyframes: Vec<OverlayKeyframe>,
    pub applied_transforms: Vec<OverlayTransformEffect>,
    pub fade_in_secs: f64,
    pub fade_out_secs: f64,
    pub image: Arc<RgbaImage>,
    pub anim_frames: Arc<Vec<AnimatedOverlayFrame>>,
    pub anim_duration_secs: f64,
    pub is_video: bool,
    /// When `false` on a video overlay, its visual frames are hidden while its audio track can still play/export.
    pub video_enabled: bool,
    pub src_width: u32,
    pub src_height: u32,
    pub src_fps: f64,
    pub has_audio: bool,
    pub audio_enabled: bool,
    pub audio_volume: f32,
    pub audio_pitch_semitones: f32,
    pub playback_speed: f64,
    pub loop_playback: bool,
    pub source_start_secs: f64,
    pub source_end_secs: Option<f64>,
    pub audio_fx: crate::export::AudioFxSettings,
    pub item_effects: Vec<crate::effects::VideoEffect>,
    /// Optional entrance / transition animation (Slam Top/Bottom, Slide, Pop In, Bounce).
    pub entrance_anim: crate::caption::TextAnimationKind,
    /// Duration of the entrance animation in seconds (no 10s cap — up to 3600s).
    pub entrance_anim_duration_secs: f32,
}

impl ImageOverlay {
    /// Create a built-in editable procedural shape overlay (no disk file needed).
    pub fn from_shape(id: u64, cfg: OverlayShapeConfig) -> Self {
        let rgba = render_shape_rgba(&cfg);
        let w = rgba.width().max(1);
        let h = rgba.height().max(1);
        let default_scale = if cfg.length_ratio > 1.6 { 0.36 } else { 0.24 };
        Self {
            id,
            name: format!("Shape: {}", cfg.kind.label()),
            path: PathBuf::new(),
            shape: Some(cfg),
            enabled: true,
            pos_x: 0.5,
            pos_y: 0.5,
            scale: default_scale,
            rotation_deg: 0.0,
            opacity: 1.0,
            start_secs: None,
            end_secs: None,
            keyframes: Vec::new(),
            applied_transforms: Vec::new(),
            fade_in_secs: 0.0,
            fade_out_secs: 0.0,
            image: Arc::new(rgba),
            anim_frames: Arc::new(Vec::new()),
            anim_duration_secs: 0.0,
            is_video: false,
            video_enabled: true,
            src_width: w,
            src_height: h,
            src_fps: 0.0,
            has_audio: false,
            audio_enabled: false,
            audio_volume: 1.0,
            audio_pitch_semitones: 0.0,
            playback_speed: 1.0,
            loop_playback: true,
            source_start_secs: 0.0,
            source_end_secs: None,
            audio_fx: crate::export::AudioFxSettings::default(),
            item_effects: Vec::new(),
            entrance_anim: crate::caption::TextAnimationKind::None,
            entrance_anim_duration_secs: 0.55,
        }
    }

    pub fn is_shape(&self) -> bool {
        self.shape.is_some()
    }

    /// Re-rasterize `self.image` (and `src_width`/`src_height`) after editing `self.shape`.
    pub fn rebuild_shape_image(&mut self) {
        if let Some(cfg) = &self.shape {
            let rgba = render_shape_rgba(cfg);
            self.src_width = rgba.width().max(1);
            self.src_height = rgba.height().max(1);
            self.image = Arc::new(rgba);
        }
    }

    #[cfg(test)]
    pub fn from_rgba_image(id: u64, name: String, path: PathBuf, rgba: RgbaImage) -> Self {
        let w = rgba.width().max(1);
        let h = rgba.height().max(1);
        Self {
            id,
            name,
            path,
            shape: None,
            enabled: true,
            pos_x: 0.5,
            pos_y: 0.5,
            scale: 0.30,
            rotation_deg: 0.0,
            opacity: 1.0,
            start_secs: None,
            end_secs: None,
            keyframes: Vec::new(),
            applied_transforms: Vec::new(),
            fade_in_secs: 0.0,
            fade_out_secs: 0.0,
            image: Arc::new(rgba),
            anim_frames: Arc::new(Vec::new()),
            anim_duration_secs: 0.0,
            is_video: false,
            video_enabled: true,
            src_width: w,
            src_height: h,
            src_fps: 0.0,
            has_audio: false,
            audio_enabled: false,
            audio_volume: 1.0,
            audio_pitch_semitones: 0.0,
            playback_speed: 1.0,
            loop_playback: true,
            source_start_secs: 0.0,
            source_end_secs: None,
            audio_fx: crate::export::AudioFxSettings::default(),
            item_effects: Vec::new(),
            entrance_anim: crate::caption::TextAnimationKind::None,
            entrance_anim_duration_secs: 0.55,
        }
    }

    pub fn load_from_path(id: u64, path: PathBuf) -> Result<Self, String> {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Overlay".to_string());

        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();

        // 1) Video overlay (MP4 / MKV / WebM / MOV / AVI / etc.) with optional audio + preview frames
        if OVERLAY_VIDEO_EXTENSIONS.contains(&ext.as_str()) {
            return load_video_overlay(id, name, path);
        }

        // 2) Animated image overlay (GIF, animated WebP, APNG)
        if let Some((frames, total_dur)) = try_decode_animated_overlay(&path) {
            if frames.len() > 1 && total_dur > 0.01 {
                let first = Arc::clone(&frames[0].image);
                let w = first.width().max(1);
                let h = first.height().max(1);
                let fps = (frames.len() as f64 / total_dur).clamp(1.0, 60.0);
                return Ok(Self {
                    id,
                    name,
                    path,
                    shape: None,
                    enabled: true,
                    pos_x: 0.5,
                    pos_y: 0.5,
                    scale: 0.30,
                    rotation_deg: 0.0,
                    opacity: 1.0,
                    start_secs: None,
                    end_secs: None,
                    keyframes: Vec::new(),
                    applied_transforms: Vec::new(),
                    fade_in_secs: 0.0,
                    fade_out_secs: 0.0,
                    image: first,
                    anim_frames: Arc::new(frames),
                    anim_duration_secs: total_dur,
                    is_video: false,
                    video_enabled: true,
                    src_width: w,
                    src_height: h,
                    src_fps: fps,
                    has_audio: false,
                    audio_enabled: false,
                    audio_volume: 1.0,
                    audio_pitch_semitones: 0.0,
                    playback_speed: 1.0,
                    loop_playback: true,
                    source_start_secs: 0.0,
                    source_end_secs: None,
                    audio_fx: crate::export::AudioFxSettings::default(),
                    item_effects: Vec::new(),
                    entrance_anim: crate::caption::TextAnimationKind::None,
                    entrance_anim_duration_secs: 0.55,
                });
            }
        }

        // 3) Static image overlay (PNG / JPG / WebP / BMP / single-frame GIF)
        let dyn_img = image::open(&path)
            .map_err(|err| format!("Could not open overlay '{}': {err}", path.display()))?;
        let rgba = dyn_img.to_rgba8();
        let w = rgba.width();
        let h = rgba.height();
        if w == 0 || h == 0 {
            return Err("Image has zero dimensions.".to_string());
        }
        Ok(Self {
            id,
            name,
            path,
            shape: None,
            enabled: true,
            pos_x: 0.5,
            pos_y: 0.5,
            scale: 0.30,
            rotation_deg: 0.0,
            opacity: 1.0,
            start_secs: None,
            end_secs: None,
            keyframes: Vec::new(),
            applied_transforms: Vec::new(),
            fade_in_secs: 0.0,
            fade_out_secs: 0.0,
            image: Arc::new(rgba),
            anim_frames: Arc::new(Vec::new()),
            anim_duration_secs: 0.0,
            is_video: false,
            video_enabled: true,
            src_width: w,
            src_height: h,
            src_fps: 0.0,
            has_audio: false,
            audio_enabled: false,
            audio_volume: 1.0,
            audio_pitch_semitones: 0.0,
            playback_speed: 1.0,
            loop_playback: true,
            source_start_secs: 0.0,
            source_end_secs: None,
            audio_fx: crate::export::AudioFxSettings::default(),
            item_effects: Vec::new(),
            entrance_anim: crate::caption::TextAnimationKind::None,
            entrance_anim_duration_secs: 0.55,
        })
    }

    pub fn is_animated_image(&self) -> bool {
        !self.is_video && self.anim_frames.len() > 1 && self.anim_duration_secs > 0.01
    }

    pub fn is_animated(&self) -> bool {
        self.is_video || self.is_animated_image()
    }

    pub fn anim_fps(&self) -> f64 {
        if self.is_video {
            let base = if self.src_fps.is_finite() && self.src_fps > 0.5 {
                self.src_fps
            } else {
                30.0
            };
            return (base * self.playback_speed.clamp(0.25, 8.0)).clamp(1.0, 60.0);
        }
        if !self.is_animated_image() {
            return 0.0;
        }
        ((self.anim_frames.len() as f64 / self.anim_duration_secs)
            * self.playback_speed.clamp(0.25, 8.0))
        .clamp(1.0, 60.0)
    }

    pub fn frame_index_at(&self, t_secs: f64, clip_start_secs: f64) -> usize {
        if self.anim_frames.len() <= 1 || self.anim_duration_secs <= 0.01 {
            return 0;
        }
        let origin = self.start_secs.unwrap_or(clip_start_secs);
        let speed = self.playback_speed.clamp(0.05, 100.0);
        let elapsed = (t_secs - origin).max(0.0) * speed;
        let crop_s = self.source_start_secs.clamp(0.0, (self.anim_duration_secs - 0.01).max(0.0));
        let crop_e = self
            .source_end_secs
            .map(|e| e.clamp(crop_s + 0.01, self.anim_duration_secs))
            .unwrap_or(self.anim_duration_secs);
        let span = (crop_e - crop_s).max(0.01);
        let sample_t = if self.loop_playback {
            crop_s + elapsed.rem_euclid(span)
        } else {
            (crop_s + elapsed).min((crop_e - 1e-4).max(crop_s))
        };
        self.anim_frames
            .partition_point(|f| f.start_secs <= sample_t)
            .saturating_sub(1)
            .min(self.anim_frames.len() - 1)
    }

    /// Compute the tight integer bounding box `(box_x, box_y, box_w, box_h)` on a `(canvas_w, canvas_h)`
    /// canvas that fully contains this overlay (including after rotation).
    pub fn tight_rotated_box(&self, canvas_w: u32, canvas_h: u32) -> (i32, i32, u32, u32) {
        let (left, top, draw_w, draw_h) = self.rect_in_canvas(canvas_w as f32, canvas_h as f32);
        let norm_rot = self.rotation_deg.rem_euclid(360.0);
        if norm_rot.abs() < 0.05 || (360.0 - norm_rot).abs() < 0.05 {
            (
                left.round() as i32,
                top.round() as i32,
                draw_w.round().max(1.0) as u32,
                draw_h.round().max(1.0) as u32,
            )
        } else {
            let cx = left + draw_w * 0.5;
            let cy = top + draw_h * 0.5;
            let rad = self.rotation_deg.to_radians();
            let c = rad.cos().abs();
            let s = rad.sin().abs();
            let ext_x = (draw_w * 0.5) * c + (draw_h * 0.5) * s + 1.5;
            let ext_y = (draw_w * 0.5) * s + (draw_h * 0.5) * c + 1.5;
            let x0 = (cx - ext_x).floor() as i32;
            let y0 = (cy - ext_y).floor() as i32;
            let x1 = (cx + ext_x).ceil() as i32;
            let y1 = (cy + ext_y).ceil() as i32;
            (x0, y0, (x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32)
        }
    }

    pub fn has_custom_timing(&self) -> bool {
        self.start_secs.is_some() || self.end_secs.is_some()
    }

    /// Whether this image overlay should be shown at video timestamp `t_secs`,
    /// where unspecified `end_secs` defaults to `clip_end_secs`.
    pub fn has_any_visible_opacity(&self) -> bool {
        self.opacity > 0.005
            || self.keyframes.iter().any(|k| k.opacity > 0.005)
            || self.applied_transforms.iter().any(|t| {
                t.enabled
                    && t.kind == OverlayTransformKind::Fade
                    && (t.start_a > 0.005 || t.end_a > 0.005)
            })
    }

    pub fn is_visible_at_in_clip(&self, t_secs: f64, clip_end_secs: f64) -> bool {
        if !self.enabled || !self.video_enabled || !self.has_any_visible_opacity() {
            return false;
        }
        if let Some(s) = self.start_secs {
            if t_secs < s - 1e-4 {
                return false;
            }
        }
        let eff_end = self
            .end_secs
            .or_else(|| (clip_end_secs > 0.0).then_some(clip_end_secs));
        if let Some(e) = eff_end {
            if t_secs > e + 1e-4 {
                return false;
            }
        }
        true
    }

    /// Deterministic hash of all editable overlay fields (used by Undo/Redo & Autosave).
    pub fn hash_into<H: std::hash::Hasher>(&self, h: &mut H) {
        use std::hash::Hash;
        self.id.hash(h);
        self.name.hash(h);
        self.path.hash(h);
        if let Some(sh) = &self.shape {
            1u8.hash(h);
            sh.hash_into(h);
        } else {
            0u8.hash(h);
        }
        self.enabled.hash(h);
        self.video_enabled.hash(h);
        self.pos_x.to_bits().hash(h);
        self.pos_y.to_bits().hash(h);
        self.scale.to_bits().hash(h);
        self.rotation_deg.to_bits().hash(h);
        self.opacity.to_bits().hash(h);
        self.start_secs.map(|v| v.to_bits()).hash(h);
        self.end_secs.map(|v| v.to_bits()).hash(h);
        self.source_start_secs.to_bits().hash(h);
        self.source_end_secs.map(|v| v.to_bits()).hash(h);
        self.fade_in_secs.to_bits().hash(h);
        self.fade_out_secs.to_bits().hash(h);
        self.keyframes.len().hash(h);
        for k in &self.keyframes {
            k.time_secs.to_bits().hash(h);
            k.pos_x.to_bits().hash(h);
            k.pos_y.to_bits().hash(h);
            k.scale.to_bits().hash(h);
            k.rotation_deg.to_bits().hash(h);
            k.opacity.to_bits().hash(h);
        }
        self.applied_transforms.len().hash(h);
        for tr in &self.applied_transforms {
            tr.id.hash(h);
            tr.kind.hash(h);
            tr.enabled.hash(h);
            tr.from_secs.to_bits().hash(h);
            tr.to_secs.to_bits().hash(h);
            tr.start_a.to_bits().hash(h);
            tr.start_b.to_bits().hash(h);
            tr.end_a.to_bits().hash(h);
            tr.end_b.to_bits().hash(h);
        }
        self.item_effects.len().hash(h);
        for fx in &self.item_effects {
            fx.hash_into(h);
        }
        self.audio_enabled.hash(h);
        self.audio_volume.to_bits().hash(h);
        self.audio_pitch_semitones.to_bits().hash(h);
        self.audio_fx.hash_into(h);
        self.playback_speed.to_bits().hash(h);
        self.loop_playback.hash(h);
        self.entrance_anim.hash(h);
        self.entrance_anim_duration_secs.to_bits().hash(h);
    }

    /// Snapshot serializable fields into `SavedOverlay` (single source of truth for Project Save/Load).
    pub fn to_saved(&self) -> crate::project::SavedOverlay {
        crate::project::SavedOverlay {
            id: self.id,
            name: self.name.clone(),
            path: self.path.clone(),
            shape: self.shape.clone(),
            enabled: self.enabled,
            video_enabled: self.video_enabled,
            pos_x: self.pos_x,
            pos_y: self.pos_y,
            scale: self.scale,
            rotation_deg: self.rotation_deg,
            opacity: self.opacity,
            start_secs: self.start_secs,
            end_secs: self.end_secs,
            keyframes: self.keyframes.clone(),
            applied_transforms: self.applied_transforms.clone(),
            fade_in_secs: self.fade_in_secs,
            fade_out_secs: self.fade_out_secs,
            audio_enabled: self.audio_enabled,
            audio_volume: self.audio_volume,
            audio_pitch_semitones: self.audio_pitch_semitones,
            playback_speed: self.playback_speed,
            loop_playback: self.loop_playback,
            source_start_secs: self.source_start_secs,
            source_end_secs: self.source_end_secs,
            audio_fx: self.audio_fx.clone(),
            item_effects: self.item_effects.clone(),
            entrance_anim: self.entrance_anim,
            entrance_anim_duration_secs: self.entrance_anim_duration_secs,
        }
    }

    /// Apply persisted `SavedOverlay` properties onto a freshly loaded or constructed `ImageOverlay`.
    pub fn apply_saved(&mut self, saved: crate::project::SavedOverlay) {
        self.name = saved.name;
        self.enabled = saved.enabled;
        self.video_enabled = saved.video_enabled;
        self.pos_x = saved.pos_x;
        self.pos_y = saved.pos_y;
        self.scale = saved.scale;
        self.rotation_deg = saved.rotation_deg;
        self.opacity = saved.opacity;
        self.start_secs = saved.start_secs;
        self.end_secs = saved.end_secs;
        self.keyframes = saved.keyframes;
        self.applied_transforms = saved.applied_transforms;
        self.fade_in_secs = saved.fade_in_secs;
        self.fade_out_secs = saved.fade_out_secs;
        self.audio_enabled = saved.audio_enabled;
        self.audio_volume = saved.audio_volume;
        self.audio_pitch_semitones = saved.audio_pitch_semitones;
        self.playback_speed = saved.playback_speed;
        self.loop_playback = saved.loop_playback;
        self.source_start_secs = saved.source_start_secs;
        self.source_end_secs = saved.source_end_secs;
        self.audio_fx = saved.audio_fx;
        self.item_effects = saved.item_effects;
        self.entrance_anim = saved.entrance_anim;
        self.entrance_anim_duration_secs = saved.entrance_anim_duration_secs;
    }

    /// Whether this image overlay should be shown at video timestamp `t_secs`.
    #[cfg(test)]
    pub fn is_visible_at(&self, t_secs: f64) -> bool {
        self.is_visible_at_in_clip(t_secs, 0.0)
    }

    pub fn aspect(&self) -> f32 {
        let w = if self.src_width > 0 {
            self.src_width
        } else {
            self.image.width().max(1)
        };
        let h = if self.src_height > 0 {
            self.src_height
        } else {
            self.image.height().max(1)
        };
        w as f32 / h.max(1) as f32
    }

    /// Compute `(left, top, width, height)` inside a canvas of `(canvas_w, canvas_h)`.
    /// Shared by both the live egui viewport and the export compositor for exact 1:1 parity.
    pub fn rect_in_canvas(&self, canvas_w: f32, canvas_h: f32) -> (f32, f32, f32, f32) {
        let draw_w = (canvas_w * self.scale.clamp(0.01, 50.0)).max(8.0);
        let draw_h = (draw_w / self.aspect().max(0.05)).max(8.0);
        let cx = self.pos_x * canvas_w;
        let cy = self.pos_y * canvas_h;
        (cx - draw_w * 0.5, cy - draw_h * 0.5, draw_w, draw_h)
    }

    pub fn rect_in_canvas_for_pose(
        &self,
        canvas_w: f32,
        canvas_h: f32,
        pose: EvaluatedOverlayPose,
    ) -> (f32, f32, f32, f32) {
        let draw_w = (canvas_w * pose.scale.clamp(0.01, 50.0)).max(8.0);
        let draw_h = (draw_w / self.aspect().max(0.05)).max(8.0);
        let cx = pose.pos_x * canvas_w;
        let cy = pose.pos_y * canvas_h;
        (cx - draw_w * 0.5, cy - draw_h * 0.5, draw_w, draw_h)
    }

    pub fn has_motion_animation(&self) -> bool {
        self.keyframes.len() >= 2
            || self.applied_transforms.iter().any(|t| t.enabled)
            || self.fade_in_secs > 0.005
            || self.fade_out_secs > 0.005
            || self.entrance_anim != crate::caption::TextAnimationKind::None
    }

    /// Summary tags of all active effects/transforms on this overlay (for layer list badges).
    pub fn active_effect_tags(&self) -> Vec<&'static str> {
        let mut tags: Vec<&'static str> = Vec::new();
        for tr in &self.applied_transforms {
            if tr.enabled {
                let tag = tr.kind.short_tag();
                if !tags.contains(&tag) {
                    tags.push(tag);
                }
            }
        }
        if self.entrance_anim != crate::caption::TextAnimationKind::None {
            tags.push(self.entrance_anim.label());
        }
        if self.keyframes.len() >= 2 && !tags.contains(&"KF") {
            tags.push("KF");
        }
        if (self.fade_in_secs > 0.005 || self.fade_out_secs > 0.005) && !tags.contains(&"Fade") {
            tags.push("Fade");
        }
        tags
    }

    pub fn upsert_keyframe(&mut self, kf: OverlayKeyframe) {
        upsert_keyframe_in(&mut self.keyframes, kf);
    }

    /// Add a tracked, individually toggleable/removable timed transform (`from_secs` -> `to_secs`)
    /// to this image or video overlay. Multiple transforms stack cleanly without overwriting each other.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_timed_transform(
        &mut self,
        kind: OverlayTransformKind,
        from_secs: f64,
        to_secs: f64,
        start_a: f32,
        start_b: f32,
        end_a: f32,
        end_b: f32,
        _clip_start_secs: f64,
        _clip_end_secs: f64,
    ) {
        let t0 = from_secs.max(0.0);
        let t1 = to_secs.max(t0 + 0.05);
        let next_id = self
            .applied_transforms
            .iter()
            .map(|t| t.id)
            .max()
            .unwrap_or(0)
            + 1;
        self.applied_transforms.push(OverlayTransformEffect {
            id: next_id,
            kind,
            enabled: true,
            from_secs: t0,
            to_secs: t1,
            start_a,
            start_b,
            end_a,
            end_b,
        });
    }

    /// Evaluate animated `(pos_x, pos_y, scale, rotation_deg, opacity)` at timeline timestamp `t_secs`.
    pub fn evaluate_pose_at(
        &self,
        t_secs: f64,
        clip_start_secs: f64,
        clip_end_secs: f64,
    ) -> EvaluatedOverlayPose {
        // 1) Base pose + manual keyframes (without fade_in/fade_out yet)
        let mut pose = evaluate_keyframes_pose(
            EvaluatedOverlayPose {
                pos_x: self.pos_x,
                pos_y: self.pos_y,
                scale: self.scale,
                rotation_deg: self.rotation_deg,
                opacity: self.opacity,
            },
            &self.keyframes,
            0.0,
            0.0,
            self.start_secs,
            self.end_secs,
            t_secs,
            clip_start_secs,
            clip_end_secs,
        );
        // 2) Stack all enabled tracked timed transforms on top
        apply_transform_effects_to_pose(&mut pose, &self.applied_transforms, t_secs, 0.05, 4.0);
        // 2b) Apply optional entrance / transition animation (Slam Top/Bottom, Slide, Pop In, Bounce)
        let ov_start = self.start_secs.unwrap_or(clip_start_secs);
        if self.entrance_anim != crate::caption::TextAnimationKind::None {
            let elapsed = (t_secs - ov_start).max(0.0);
            pose = crate::caption::apply_entrance_animation(
                self.entrance_anim,
                self.entrance_anim_duration_secs,
                elapsed,
                pose,
            );
        }
        // 3) Apply optional Fade-In / Fade-Out envelope
        let ov_end = self
            .end_secs
            .or_else(|| (clip_end_secs > 0.0).then_some(clip_end_secs));
        let mut fade = 1.0_f32;
        if self.fade_in_secs > 0.005 {
            let dt = (t_secs - ov_start).max(0.0);
            fade = fade.min((dt / self.fade_in_secs).clamp(0.0, 1.0) as f32);
        }
        if self.fade_out_secs > 0.005 {
            if let Some(e) = ov_end {
                let dt = (e - t_secs).max(0.0);
                fade = fade.min((dt / self.fade_out_secs).clamp(0.0, 1.0) as f32);
            }
        }
        pose.opacity = (pose.opacity * fade).clamp(0.0, 1.0);
        pose
    }
}

/// Render a keyframed / fading overlay (static image or animated GIF/WebP/APNG) into a lossless
/// tight-bounded APNG aligned with the active clip segment `[ov_start, ov_end]` at `speed`.
/// Returns `(box_x, box_y, box_w, box_h, fps)` for direct placement in FFmpeg's `overlay=x=box_x:y=box_y`
/// and exact union bounding-box dimensions for per-item FFmpeg effects.
#[allow(clippy::too_many_arguments)]
pub fn render_keyframed_overlay_apng(
    overlay: &ImageOverlay,
    canvas_w: u32,
    canvas_h: u32,
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    out_path: &Path,
) -> Result<(i32, i32, u32, u32, f64), String> {
    let spd = speed.clamp(0.0625, 32.0);
    let ov_s = overlay.start_secs.unwrap_or(clip_start).max(clip_start);
    let ov_e = overlay.end_secs.unwrap_or(clip_end).min(clip_end);
    let active_src_dur = (ov_e - ov_s).max(0.05);
    let active_out_dur = (active_src_dur / spd).max(0.05);

    // Choose smooth sample rate (preserve animated/video overlay native FPS up to 60fps; 24fps for static images)
    let raw_fps = overlay.anim_fps();
    let target_fps = if raw_fps > 0.5 {
        (raw_fps * spd).clamp(12.0, 60.0)
    } else {
        24.0
    };
    let mut fps = target_fps;
    let mut n_frames = (active_out_dur * fps).ceil().max(2.0) as usize;
    if n_frames > 900 {
        n_frames = 900;
        fps = (n_frames as f64 / active_out_dur).clamp(4.0, 60.0);
    }
    let delay_ms = ((1000.0 / fps).round() as u16).clamp(10, 500);

    // 1) Pre-evaluate poses and compute union tight bounding box on canvas
    let mut poses = Vec::with_capacity(n_frames);
    let mut min_x = canvas_w as i32;
    let mut min_y = canvas_h as i32;
    let mut max_x = 0i32;
    let mut max_y = 0i32;

    for i in 0..n_frames {
        let u = if n_frames <= 1 {
            0.0
        } else {
            i as f64 / (n_frames - 1) as f64
        };
        let t_src = ov_s + u * active_src_dur;
        let pose = overlay.evaluate_pose_at(t_src, clip_start, clip_end);
        let (left, top, dw, dh) =
            overlay.rect_in_canvas_for_pose(canvas_w as f32, canvas_h as f32, pose);
        let cx = left + dw * 0.5;
        let cy = top + dh * 0.5;
        let rad = pose.rotation_deg.to_radians();
        let c = rad.cos().abs();
        let s = rad.sin().abs();
        let ex = (dw * 0.5) * c + (dh * 0.5) * s + 2.0;
        let ey = (dw * 0.5) * s + (dh * 0.5) * c + 2.0;
        min_x = min_x.min((cx - ex).floor() as i32);
        min_y = min_y.min((cy - ey).floor() as i32);
        max_x = max_x.max((cx + ex).ceil() as i32);
        max_y = max_y.max((cy + ey).ceil() as i32);
        poses.push((t_src, pose));
    }

    let box_x = min_x.clamp(0, (canvas_w as i32 - 2).max(0));
    let box_y = min_y.clamp(0, (canvas_h as i32 - 2).max(0));
    let box_x1 = max_x.clamp(box_x + 2, canvas_w as i32);
    let box_y1 = max_y.clamp(box_y + 2, canvas_h as i32);
    let box_w = (box_x1 - box_x).max(2) as u32;
    let box_h = (box_y1 - box_y).max(2) as u32;

    // 2) Render each frame into the tight box and collect PNG chunks
    let mut encoded_frames: Vec<(Vec<u8>, Vec<Vec<u8>>, u16)> = Vec::with_capacity(n_frames);
    for (t_src, pose) in poses {
        let mut frame_canvas = RgbaImage::from_pixel(box_w, box_h, Rgba([0, 0, 0, 0]));
        if pose.opacity > 0.005 {
            let src_img: &RgbaImage = if overlay.is_animated_image() {
                let fi = overlay.frame_index_at(t_src, clip_start);
                &overlay.anim_frames[fi].image
            } else {
                &overlay.image
            };
            let (left, top, dw, dh) =
                overlay.rect_in_canvas_for_pose(canvas_w as f32, canvas_h as f32, pose);
            let target_w = dw.round().max(1.0) as u32;
            let target_h = dh.round().max(1.0) as u32;
            let owned_resized;
            let resized: &RgbaImage = if src_img.width() == target_w && src_img.height() == target_h {
                src_img
            } else {
                owned_resized =
                    image::imageops::resize(src_img, target_w, target_h, FilterType::Triangle);
                &owned_resized
            };
            let norm_rot = pose.rotation_deg.rem_euclid(360.0);
            if norm_rot.abs() < 0.05 || (360.0 - norm_rot).abs() < 0.05 {
                let dst_x = left.round() as i32 - box_x;
                let dst_y = top.round() as i32 - box_y;
                blend_rgba_over(&mut frame_canvas, resized, dst_x, dst_y, pose.opacity);
            } else {
                let cx = left + dw * 0.5 - box_x as f32;
                let cy = top + dh * 0.5 - box_y as f32;
                blend_rgba_over_rotated(
                    &mut frame_canvas,
                    resized,
                    cx,
                    cy,
                    pose.rotation_deg.to_radians(),
                    pose.opacity,
                );
            }
        }
        let (ihdr, idats) = encode_rgba_png_chunks(&frame_canvas)?;
        encoded_frames.push((ihdr, idats, delay_ms));
    }

    write_apng_from_chunks(box_w, box_h, &encoded_frames, 1, out_path)?;
    Ok((box_x, box_y, box_w, box_h, fps))
}

/// Render a keyframed / fading **video** overlay (`overlay.is_video == true`) into a lossless
/// tight-bounded APNG by streaming decoded RGBA frames from FFmpeg at the overlay's effective
/// playback speed and applying `evaluate_pose_at` (Move / Rotate / Scale / Fade) per frame.
/// Returns `(box_x, box_y, box_w, box_h, fps)`.
#[allow(clippy::too_many_arguments)]
pub fn render_keyframed_video_overlay_apng(
    overlay: &ImageOverlay,
    canvas_w: u32,
    canvas_h: u32,
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    phase_secs: f64,
    out_path: &Path,
) -> Result<(i32, i32, u32, u32, f64), String> {
    let spd = speed.clamp(0.0625, 32.0);
    let ov_s = overlay.start_secs.unwrap_or(clip_start).max(clip_start);
    let ov_e = overlay.end_secs.unwrap_or(clip_end).min(clip_end);
    let active_src_dur = (ov_e - ov_s).max(0.05);
    let active_out_dur = (active_src_dur / spd).max(0.05);

    // Preserve the overlayed video's native effective FPS (up to 60fps) instead of dropping to 24fps.
    let target_fps = (overlay.anim_fps() * spd).clamp(12.0, 60.0);
    let mut fps = target_fps;
    let mut n_frames = (active_out_dur * fps).ceil().max(2.0) as usize;
    if n_frames > 900 {
        n_frames = 900;
        fps = (n_frames as f64 / active_out_dur).clamp(4.0, 60.0);
    }
    let delay_ms = ((1000.0 / fps).round() as u16).clamp(10, 500);

    // 1) Pre-evaluate poses, union bounding box, and max decode dimensions
    let mut poses = Vec::with_capacity(n_frames);
    let mut min_x = canvas_w as i32;
    let mut min_y = canvas_h as i32;
    let mut max_x = 0i32;
    let mut max_y = 0i32;
    let mut max_dw: u32 = 2;
    let mut max_dh: u32 = 2;

    for i in 0..n_frames {
        let u = if n_frames <= 1 {
            0.0
        } else {
            i as f64 / (n_frames - 1) as f64
        };
        let t_src = ov_s + u * active_src_dur;
        let pose = overlay.evaluate_pose_at(t_src, clip_start, clip_end);
        let (left, top, dw, dh) =
            overlay.rect_in_canvas_for_pose(canvas_w as f32, canvas_h as f32, pose);
        max_dw = max_dw.max(dw.round().max(2.0) as u32);
        max_dh = max_dh.max(dh.round().max(2.0) as u32);
        let cx = left + dw * 0.5;
        let cy = top + dh * 0.5;
        let rad = pose.rotation_deg.to_radians();
        let c = rad.cos().abs();
        let s = rad.sin().abs();
        let ex = (dw * 0.5) * c + (dh * 0.5) * s + 2.0;
        let ey = (dw * 0.5) * s + (dh * 0.5) * c + 2.0;
        min_x = min_x.min((cx - ex).floor() as i32);
        min_y = min_y.min((cy - ey).floor() as i32);
        max_x = max_x.max((cx + ex).ceil() as i32);
        max_y = max_y.max((cy + ey).ceil() as i32);
        poses.push(pose);
    }

    let box_x = min_x.clamp(0, (canvas_w as i32 - 2).max(0));
    let box_y = min_y.clamp(0, (canvas_h as i32 - 2).max(0));
    let box_x1 = max_x.clamp(box_x + 2, canvas_w as i32);
    let box_y1 = max_y.clamp(box_y + 2, canvas_h as i32);
    let box_w = (box_x1 - box_x).max(2) as u32;
    let box_h = (box_y1 - box_y).max(2) as u32;

    // Cap decoded source dimensions reasonably while keeping full crispness up to canvas bounds
    let dec_w = ((max_dw.min(canvas_w.max(64)) + 1) & !1).max(2);
    let dec_h = ((max_dh.min(canvas_h.max(64)) + 1) & !1).max(2);

    // 2) Stream RGBA frames from FFmpeg at the overlay's effective speed & trimmed source window
    let ov_spd = overlay.playback_speed.clamp(0.25, 8.0);
    let effective_speed = (spd * ov_spd).clamp(0.0625, 32.0);
    let src_start = overlay.source_start_secs.max(0.0);
    let src_end = overlay.source_end_secs.filter(|&e| e > src_start + 0.05);
    let start_seek = if let Some(se) = src_end {
        let span = (se - src_start).max(0.05);
        let mapped = if overlay.loop_playback {
            (phase_secs * ov_spd).rem_euclid(span)
        } else {
            (phase_secs * ov_spd).min(span)
        };
        src_start + mapped
    } else {
        src_start + phase_secs * ov_spd
    };
    let mut cmd = crate::platform::tool_command("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    if overlay.loop_playback && src_end.is_none() {
        cmd.args(["-stream_loop", "-1"]);
    }
    if start_seek > 0.005 {
        cmd.args(["-ss", &format!("{start_seek:.4}")]);
    }
    let trim_part = if let Some(se) = src_end {
        let dur = (se - src_start).max(0.05);
        if overlay.loop_playback {
            format!("trim=duration={dur:.4},setpts=PTS-STARTPTS,loop=-1:size=32767:start=0,")
        } else {
            format!("trim=duration={dur:.4},setpts=PTS-STARTPTS,")
        }
    } else {
        String::new()
    };
    let vf = format!(
        "{trim_part}setpts=(PTS-STARTPTS)/{effective_speed:.6},fps={fps:.4},scale={dec_w}:{dec_h}:flags=bilinear,format=rgba"
    );
    cmd.arg("-i")
        .arg(&overlay.path)
        .args(["-an", "-sn", "-vf", &vf, "-frames:v", &n_frames.to_string()])
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    let mut child = cmd
        .spawn()
        .map_err(|err| format!("Failed to decode transformed video overlay: {err}"))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Failed to read transformed video overlay frames".to_string())?;

    let frame_bytes = (dec_w as usize) * (dec_h as usize) * 4;
    let mut raw_buf = vec![0u8; frame_bytes];
    let mut last_valid_frame: Option<RgbaImage> = None;
    let mut encoded_frames: Vec<(Vec<u8>, Vec<Vec<u8>>, u16)> = Vec::with_capacity(n_frames);

    for pose in poses {
        if stdout.read_exact(&mut raw_buf).is_ok() {
            if let Some(img) = RgbaImage::from_raw(dec_w, dec_h, raw_buf.clone()) {
                last_valid_frame = Some(img);
            }
        }
        let mut frame_canvas = RgbaImage::from_pixel(box_w, box_h, Rgba([0, 0, 0, 0]));
        if pose.opacity > 0.005 {
            let src_img: &RgbaImage = last_valid_frame.as_ref().unwrap_or(&overlay.image);
            let (left, top, dw, dh) =
                overlay.rect_in_canvas_for_pose(canvas_w as f32, canvas_h as f32, pose);
            let target_w = dw.round().max(1.0) as u32;
            let target_h = dh.round().max(1.0) as u32;
            let owned_resized;
            let resized: &RgbaImage = if src_img.width() == target_w && src_img.height() == target_h {
                src_img
            } else {
                owned_resized =
                    image::imageops::resize(src_img, target_w, target_h, FilterType::Triangle);
                &owned_resized
            };
            let norm_rot = pose.rotation_deg.rem_euclid(360.0);
            if norm_rot.abs() < 0.05 || (360.0 - norm_rot).abs() < 0.05 {
                let dst_x = left.round() as i32 - box_x;
                let dst_y = top.round() as i32 - box_y;
                blend_rgba_over(&mut frame_canvas, resized, dst_x, dst_y, pose.opacity);
            } else {
                let cx = left + dw * 0.5 - box_x as f32;
                let cy = top + dh * 0.5 - box_y as f32;
                blend_rgba_over_rotated(
                    &mut frame_canvas,
                    resized,
                    cx,
                    cy,
                    pose.rotation_deg.to_radians(),
                    pose.opacity,
                );
            }
        }
        let (ihdr, idats) = encode_rgba_png_chunks(&frame_canvas)?;
        encoded_frames.push((ihdr, idats, delay_ms));
    }

    let _ = child.kill();
    let _ = child.wait();

    write_apng_from_chunks(box_w, box_h, &encoded_frames, 1, out_path)?;
    Ok((box_x, box_y, box_w, box_h, fps))
}

/// Composite all enabled image overlays (and optional on-video text image on top)
/// into a single transparent RGBA frame of `(canvas_w, canvas_h)`.
pub fn render_combined_overlay_frame(
    overlays: &[ImageOverlay],
    on_video_text: Option<&RgbaImage>,
    canvas_w: u32,
    canvas_h: u32,
) -> Option<RgbaImage> {
    let any_img = overlays.iter().any(|o| o.enabled && o.opacity > 0.005);
    if !any_img && on_video_text.is_none() {
        return None;
    }

    let mut canvas = RgbaImage::from_pixel(canvas_w, canvas_h, Rgba([0, 0, 0, 0]));

    for ov in overlays {
        if !ov.enabled || ov.opacity <= 0.005 {
            continue;
        }
        let (left, top, draw_w, draw_h) = ov.rect_in_canvas(canvas_w as f32, canvas_h as f32);
        let target_w = draw_w.round().max(1.0) as u32;
        let target_h = draw_h.round().max(1.0) as u32;

        let resized = if target_w == ov.image.width() && target_h == ov.image.height() {
            (*ov.image).clone()
        } else {
            image::imageops::resize(&*ov.image, target_w, target_h, FilterType::Lanczos3)
        };

        let norm_rot = ov.rotation_deg.rem_euclid(360.0);
        if norm_rot.abs() < 0.05 || (360.0 - norm_rot).abs() < 0.05 {
            blend_rgba_over(
                &mut canvas,
                &resized,
                left.round() as i32,
                top.round() as i32,
                ov.opacity.clamp(0.0, 1.0),
            );
        } else {
            let cx = left + draw_w * 0.5;
            let cy = top + draw_h * 0.5;
            blend_rgba_over_rotated(
                &mut canvas,
                &resized,
                cx,
                cy,
                ov.rotation_deg.to_radians(),
                ov.opacity.clamp(0.0, 1.0),
            );
        }
    }

    if let Some(text_img) = on_video_text {
        blend_rgba_over(&mut canvas, text_img, 0, 0, 1.0);
    }

    Some(canvas)
}

/// Porter-Duff source-over straight-alpha blend of `src` onto `dst` at `(dst_x, dst_y)`.
pub fn blend_rgba_over(
    dst: &mut RgbaImage,
    src: &RgbaImage,
    dst_x: i32,
    dst_y: i32,
    opacity: f32,
) {
    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    let sw = src.width() as i32;
    let sh = src.height() as i32;

    let x0 = dst_x.max(0);
    let y0 = dst_y.max(0);
    let x1 = (dst_x + sw).min(dw);
    let y1 = (dst_y + sh).min(dh);
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let dst_raw = dst.as_mut();
    let src_raw = src.as_raw();
    let dw_u = dw as usize;
    let sw_u = sw as usize;

    for y in y0..y1 {
        let sy = (y - dst_y) as usize;
        let dy = y as usize;
        for x in x0..x1 {
            let sx = (x - dst_x) as usize;
            let dx = x as usize;
            let s_off = (sy * sw_u + sx) * 4;
            let sa = (src_raw[s_off + 3] as f32 / 255.0) * opacity;
            if sa <= 0.001 {
                continue;
            }
            let d_off = (dy * dw_u + dx) * 4;
            let da = dst_raw[d_off + 3] as f32 / 255.0;
            let out_a = sa + da * (1.0 - sa);
            if out_a <= 0.001 {
                continue;
            }

            let sr = src_raw[s_off] as f32;
            let sg = src_raw[s_off + 1] as f32;
            let sb = src_raw[s_off + 2] as f32;

            let dr = dst_raw[d_off] as f32;
            let dg = dst_raw[d_off + 1] as f32;
            let db = dst_raw[d_off + 2] as f32;

            let out_r = (sr * sa + dr * da * (1.0 - sa)) / out_a;
            let out_g = (sg * sa + dg * da * (1.0 - sa)) / out_a;
            let out_b = (sb * sa + db * da * (1.0 - sa)) / out_a;

            dst_raw[d_off] = out_r.round().clamp(0.0, 255.0) as u8;
            dst_raw[d_off + 1] = out_g.round().clamp(0.0, 255.0) as u8;
            dst_raw[d_off + 2] = out_b.round().clamp(0.0, 255.0) as u8;
            dst_raw[d_off + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

pub fn save_overlay_png(img: &RgbaImage, path: &Path) -> Result<(), String> {
    img.save(path)
        .map_err(|err| format!("Failed saving overlay PNG: {err}"))
}

/// Bilinear-sampled rotated Porter-Duff source-over blend of `src` centered at `(cx, cy)` on `dst`.
pub fn blend_rgba_over_rotated(
    dst: &mut RgbaImage,
    src: &RgbaImage,
    cx: f32,
    cy: f32,
    angle_rad: f32,
    opacity: f32,
) {
    let sw = src.width() as f32;
    let sh = src.height() as f32;
    if sw < 1.0 || sh < 1.0 || opacity <= 0.001 {
        return;
    }

    let hw = sw * 0.5;
    let hh = sh * 0.5;
    let cos_a = angle_rad.cos();
    let sin_a = angle_rad.sin();

    // Axis-aligned bounding box of the rotated rectangle on `dst`
    let ext_x = hw * cos_a.abs() + hh * sin_a.abs();
    let ext_y = hw * sin_a.abs() + hh * cos_a.abs();
    let dw = dst.width() as i32;
    let dh = dst.height() as i32;
    let x0 = ((cx - ext_x).floor() as i32 - 1).max(0);
    let y0 = ((cy - ext_y).floor() as i32 - 1).max(0);
    let x1 = ((cx + ext_x).ceil() as i32 + 1).min(dw - 1);
    let y1 = ((cy + ext_y).ceil() as i32 + 1).min(dh - 1);
    if x0 > x1 || y0 > y1 {
        return;
    }

    let sw_i = src.width() as i32;
    let sh_i = src.height() as i32;
    let sw_u = src.width() as usize;
    let dw_u = dst.width() as usize;
    let src_raw = src.as_raw();
    let dst_raw = dst.as_mut();

    let sample_rgba = |ix: i32, iy: i32| -> [f32; 4] {
        if ix < 0 || iy < 0 || ix >= sw_i || iy >= sh_i {
            return [0.0, 0.0, 0.0, 0.0];
        }
        let off = (iy as usize * sw_u + ix as usize) * 4;
        [
            src_raw[off] as f32,
            src_raw[off + 1] as f32,
            src_raw[off + 2] as f32,
            src_raw[off + 3] as f32 / 255.0,
        ]
    };

    for y in y0..=y1 {
        let dy = (y as f32 + 0.5) - cy;
        for x in x0..=x1 {
            let dx = (x as f32 + 0.5) - cx;
            // Inverse rotate back into source coordinates
            let sx = dx * cos_a + dy * sin_a + hw - 0.5;
            let sy = -dx * sin_a + dy * cos_a + hh - 0.5;
            if sx < -1.0 || sy < -1.0 || sx >= sw || sy >= sh {
                continue;
            }

            let ix = sx.floor() as i32;
            let iy = sy.floor() as i32;
            let fx = sx - ix as f32;
            let fy = sy - iy as f32;

            let p00 = sample_rgba(ix, iy);
            let p10 = sample_rgba(ix + 1, iy);
            let p01 = sample_rgba(ix, iy + 1);
            let p11 = sample_rgba(ix + 1, iy + 1);

            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;

            // Premultiplied bilinear interpolation prevents dark fringe artifacts on transparent edges
            let sa_raw = p00[3] * w00 + p10[3] * w10 + p01[3] * w01 + p11[3] * w11;
            let sa = sa_raw * opacity;
            if sa <= 0.001 {
                continue;
            }

            let pr = p00[0] * p00[3] * w00
                + p10[0] * p10[3] * w10
                + p01[0] * p01[3] * w01
                + p11[0] * p11[3] * w11;
            let pg = p00[1] * p00[3] * w00
                + p10[1] * p10[3] * w10
                + p01[1] * p01[3] * w01
                + p11[1] * p11[3] * w11;
            let pb = p00[2] * p00[3] * w00
                + p10[2] * p10[3] * w10
                + p01[2] * p01[3] * w01
                + p11[2] * p11[3] * w11;

            let inv_a = if sa_raw > 1e-5 { 1.0 / sa_raw } else { 0.0 };
            let sr = pr * inv_a;
            let sg = pg * inv_a;
            let sb = pb * inv_a;

            let d_off = (y as usize * dw_u + x as usize) * 4;
            let da = dst_raw[d_off + 3] as f32 / 255.0;
            let out_a = sa + da * (1.0 - sa);
            if out_a <= 0.001 {
                continue;
            }

            let dr = dst_raw[d_off] as f32;
            let dg = dst_raw[d_off + 1] as f32;
            let db = dst_raw[d_off + 2] as f32;

            dst_raw[d_off] = ((sr * sa + dr * da * (1.0 - sa)) / out_a)
                .round()
                .clamp(0.0, 255.0) as u8;
            dst_raw[d_off + 1] = ((sg * sa + dg * da * (1.0 - sa)) / out_a)
                .round()
                .clamp(0.0, 255.0) as u8;
            dst_raw[d_off + 2] = ((sb * sa + db * da * (1.0 - sa)) / out_a)
                .round()
                .clamp(0.0, 255.0) as u8;
            dst_raw[d_off + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
}

fn try_decode_animated_overlay(path: &Path) -> Option<(Vec<AnimatedOverlayFrame>, f64)> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    if ext == "gif" {
        let file = File::open(path).ok()?;
        let dec = image::codecs::gif::GifDecoder::new(BufReader::new(file)).ok()?;
        return collect_overlay_frames(dec.into_frames());
    }

    if ext == "webp" {
        let file = File::open(path).ok()?;
        let dec = image::codecs::webp::WebPDecoder::new(BufReader::new(file)).ok()?;
        if dec.has_animation() {
            return collect_overlay_frames(dec.into_frames());
        }
        return None;
    }

    if matches!(ext.as_str(), "png" | "apng") {
        let file = File::open(path).ok()?;
        let dec = image::codecs::png::PngDecoder::new(BufReader::new(file)).ok()?;
        if dec.is_apng().unwrap_or(false) {
            let apng = dec.apng().ok()?;
            return collect_overlay_frames(apng.into_frames());
        }
    }

    None
}

fn collect_overlay_frames(frames_iter: image::Frames<'_>) -> Option<(Vec<AnimatedOverlayFrame>, f64)> {
    let mut raw: Vec<(RgbaImage, f64)> = Vec::new();
    for frame_res in frames_iter {
        let Ok(frame) = frame_res else {
            break;
        };
        let (num, den) = frame.delay().numer_denom_ms();
        let ms = if den == 0 {
            100.0
        } else {
            num as f64 / den as f64
        };
        let dur_secs = if ms < 10.0 { 0.10 } else { (ms / 1000.0).min(10.0) };
        let rgba = frame.into_buffer();
        if rgba.width() == 0 || rgba.height() == 0 {
            continue;
        }
        raw.push((rgba, dur_secs));
    }

    if raw.len() <= 1 {
        return None;
    }

    // Protect memory on extraordinarily long animations while preserving exact total duration.
    const MAX_OVERLAY_FRAMES: usize = 600;
    let total_dur: f64 = raw.iter().map(|(_, d)| *d).sum();
    if total_dur <= 0.01 {
        return None;
    }

    let mut out = Vec::new();
    if raw.len() > MAX_OVERLAY_FRAMES {
        let step = raw.len() as f64 / MAX_OVERLAY_FRAMES as f64;
        let per_frame_dur = total_dur / MAX_OVERLAY_FRAMES as f64;
        let mut t = 0.0;
        for i in 0..MAX_OVERLAY_FRAMES {
            let src_idx = ((i as f64 * step) as usize).min(raw.len() - 1);
            out.push(AnimatedOverlayFrame {
                image: Arc::new(raw[src_idx].0.clone()),
                start_secs: t,
                duration_secs: per_frame_dur,
            });
            t += per_frame_dur;
        }
    } else {
        let mut t = 0.0;
        for (img, dur) in raw {
            out.push(AnimatedOverlayFrame {
                image: Arc::new(img),
                start_secs: t,
                duration_secs: dur,
            });
            t += dur;
        }
    }

    Some((out, total_dur))
}

/// Render an animated `ImageOverlay` (GIF/WebP/APNG) into a tight-bounded, lossless RGBA APNG
/// with exact resize, rotation, opacity, speed scaling, and optional mid-loop `phase_secs`.
/// Returns `(box_x, box_y)` placement coordinates on the `(canvas_w, canvas_h)` video canvas.
pub fn render_animated_overlay_apng(
    ov: &ImageOverlay,
    canvas_w: u32,
    canvas_h: u32,
    phase_secs: f64,
    speed: f64,
    out_path: &Path,
) -> Result<(i32, i32), String> {
    if !ov.is_animated() {
        return Err("Overlay is not animated.".to_string());
    }

    let (left, top, draw_w, draw_h) = ov.rect_in_canvas(canvas_w as f32, canvas_h as f32);
    let target_w = draw_w.round().max(1.0) as u32;
    let target_h = draw_h.round().max(1.0) as u32;
    let (box_x, box_y, box_w, box_h) = ov.tight_rotated_box(canvas_w, canvas_h);

    let norm_rot = ov.rotation_deg.rem_euclid(360.0);
    let is_rotated = norm_rot.abs() >= 0.05 && (360.0 - norm_rot).abs() >= 0.05;
    let rot_rad = ov.rotation_deg.to_radians();
    let opacity = ov.opacity.clamp(0.0, 1.0);
    let total_speed = (speed.clamp(0.25, 16.0) * ov.playback_speed.clamp(0.25, 8.0)).clamp(0.0625, 32.0);

    // Build ordered (frame_idx, duration_secs) list starting at `phase_secs` (scaled by overlay speed)
    let n = ov.anim_frames.len();
    let mut seq: Vec<(usize, f64)> = Vec::with_capacity(n + 1);
    let media_phase = phase_secs * ov.playback_speed.clamp(0.25, 8.0);
    let wrapped_phase = if media_phase > 1e-4 && ov.anim_duration_secs > 0.01 {
        if ov.loop_playback {
            media_phase.rem_euclid(ov.anim_duration_secs)
        } else {
            media_phase.min((ov.anim_duration_secs - 0.01).max(0.0))
        }
    } else {
        0.0
    };

    if wrapped_phase > 1e-4 {
        let k = ov
            .anim_frames
            .partition_point(|f| f.start_secs <= wrapped_phase)
            .saturating_sub(1)
            .min(n - 1);
        let f = &ov.anim_frames[k];
        let elapsed_in_k = (wrapped_phase - f.start_secs).max(0.0);
        let rem_in_k = (f.duration_secs - elapsed_in_k).max(0.01);
        seq.push((k, rem_in_k));
        for i in (k + 1)..n {
            seq.push((i, ov.anim_frames[i].duration_secs));
        }
        for i in 0..k {
            seq.push((i, ov.anim_frames[i].duration_secs));
        }
        if elapsed_in_k >= 0.01 {
            seq.push((k, elapsed_in_k));
        }
    } else {
        for (i, f) in ov.anim_frames.iter().enumerate() {
            seq.push((i, f.duration_secs));
        }
    }

    let local_left = (left - box_x as f32).round() as i32;
    let local_top = (top - box_y as f32).round() as i32;
    let local_cx = (left + draw_w * 0.5) - box_x as f32;
    let local_cy = (top + draw_h * 0.5) - box_y as f32;

    // Cache rendered PNG chunks per unique source frame index (handles split wrap-around frame cleanly)
    let mut rendered_cache: Vec<Option<(Vec<u8>, Vec<Vec<u8>>)>> = vec![None; n];
    let mut apng_frames: Vec<(Vec<u8>, Vec<Vec<u8>>, u16)> = Vec::with_capacity(seq.len());

    for (frame_idx, dur_secs) in seq {
        if rendered_cache[frame_idx].is_none() {
            let src: &RgbaImage = &ov.anim_frames[frame_idx].image;
            let owned_resized;
            let resized: &RgbaImage = if src.width() == target_w && src.height() == target_h {
                src
            } else {
                owned_resized =
                    image::imageops::resize(src, target_w, target_h, FilterType::Lanczos3);
                &owned_resized
            };
            let mut box_img = RgbaImage::from_pixel(box_w, box_h, Rgba([0, 0, 0, 0]));
            if is_rotated {
                blend_rgba_over_rotated(
                    &mut box_img,
                    resized,
                    local_cx,
                    local_cy,
                    rot_rad,
                    opacity,
                );
            } else {
                blend_rgba_over(&mut box_img, resized, local_left, local_top, opacity);
            }
            let encoded = encode_rgba_png_chunks(&box_img)?;
            rendered_cache[frame_idx] = Some(encoded);
        }
        let (ihdr, idats) = rendered_cache[frame_idx].as_ref().unwrap().clone();
        let delay_ms = ((dur_secs / total_speed) * 1000.0).round().clamp(10.0, 60000.0) as u16;
        apng_frames.push((ihdr, idats, delay_ms));
    }

    let num_plays = if ov.loop_playback { 0 } else { 1 };
    write_apng_from_chunks(box_w, box_h, &apng_frames, num_plays, out_path)?;
    Ok((box_x, box_y))
}

pub(crate) fn encode_rgba_png_chunks(img: &RgbaImage) -> Result<(Vec<u8>, Vec<Vec<u8>>), String> {
    let mut png_bytes = Vec::with_capacity((img.width() * img.height() * 2) as usize);
    let enc = PngEncoder::new_with_quality(
        &mut png_bytes,
        CompressionType::Fast,
        PngFilterType::Adaptive,
    );
    enc.write_image(img.as_raw(), img.width(), img.height(), ColorType::Rgba8.into())
        .map_err(|e| format!("Failed encoding APNG frame: {e}"))?;

    // Parse PNG signature (8 bytes) + chunks (len:4, type:4, data:len, crc:4)
    if png_bytes.len() < 8 || &png_bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("Invalid PNG header produced by encoder.".to_string());
    }
    let mut pos = 8usize;
    let mut ihdr: Option<Vec<u8>> = None;
    let mut idats: Vec<Vec<u8>> = Vec::new();
    while pos + 12 <= png_bytes.len() {
        let len = u32::from_be_bytes([
            png_bytes[pos],
            png_bytes[pos + 1],
            png_bytes[pos + 2],
            png_bytes[pos + 3],
        ]) as usize;
        let ctype = &png_bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start + len;
        if data_end + 4 > png_bytes.len() {
            break;
        }
        if ctype == b"IHDR" {
            ihdr = Some(png_bytes[data_start..data_end].to_vec());
        } else if ctype == b"IDAT" {
            idats.push(png_bytes[data_start..data_end].to_vec());
        }
        pos = data_end + 4;
    }
    let ihdr = ihdr.ok_or_else(|| "Missing IHDR chunk in encoded PNG.".to_string())?;
    if idats.is_empty() {
        return Err("Missing IDAT chunks in encoded PNG.".to_string());
    }
    Ok((ihdr, idats))
}

pub(crate) fn write_apng_from_chunks(
    width: u32,
    height: u32,
    frames: &[(Vec<u8>, Vec<Vec<u8>>, u16)],
    num_plays: u32,
    out_path: &Path,
) -> Result<(), String> {
    if frames.is_empty() {
        return Err("Cannot write APNG with 0 frames.".to_string());
    }
    let file = File::create(out_path)
        .map_err(|e| format!("Failed creating APNG '{}': {e}", out_path.display()))?;
    let mut w = BufWriter::new(file);

    w.write_all(b"\x89PNG\r\n\x1a\n")
        .map_err(|e| format!("APNG write failed: {e}"))?;

    // IHDR from frame 0
    write_png_chunk(&mut w, b"IHDR", &frames[0].0)?;

    // acTL: num_frames, num_plays (0 = infinite loop, 1 = play once)
    let mut actl = [0u8; 8];
    actl[0..4].copy_from_slice(&(frames.len() as u32).to_be_bytes());
    actl[4..8].copy_from_slice(&num_plays.to_be_bytes());
    write_png_chunk(&mut w, b"acTL", &actl)?;

    let mut seq: u32 = 0;
    for (i, (_, idats, delay_ms)) in frames.iter().enumerate() {
        let mut fctl = [0u8; 26];
        fctl[0..4].copy_from_slice(&seq.to_be_bytes());
        seq += 1;
        fctl[4..8].copy_from_slice(&width.to_be_bytes());
        fctl[8..12].copy_from_slice(&height.to_be_bytes());
        // x_offset = 0, y_offset = 0 (bytes 12..20 already 0)
        fctl[20..22].copy_from_slice(&delay_ms.to_be_bytes());
        fctl[22..24].copy_from_slice(&1000u16.to_be_bytes());
        fctl[24] = 1; // APNG_DISPOSE_OP_BACKGROUND
        fctl[25] = 0; // APNG_BLEND_OP_SOURCE
        write_png_chunk(&mut w, b"fcTL", &fctl)?;

        if i == 0 {
            for idat in idats {
                write_png_chunk(&mut w, b"IDAT", idat)?;
            }
        } else {
            for idat in idats {
                let mut fdat = Vec::with_capacity(4 + idat.len());
                fdat.extend_from_slice(&seq.to_be_bytes());
                seq += 1;
                fdat.extend_from_slice(idat);
                write_png_chunk(&mut w, b"fdAT", &fdat)?;
            }
        }
    }

    write_png_chunk(&mut w, b"IEND", &[])?;
    w.flush().map_err(|e| format!("APNG flush failed: {e}"))?;
    Ok(())
}

fn write_png_chunk<W: Write>(w: &mut W, ctype: &[u8; 4], data: &[u8]) -> Result<(), String> {
    let len = data.len() as u32;
    w.write_all(&len.to_be_bytes())
        .map_err(|e| format!("PNG chunk len write error: {e}"))?;
    w.write_all(ctype)
        .map_err(|e| format!("PNG chunk type write error: {e}"))?;
    w.write_all(data)
        .map_err(|e| format!("PNG chunk data write error: {e}"))?;
    let crc = crc32_ieee_two(ctype, data);
    w.write_all(&crc.to_be_bytes())
        .map_err(|e| format!("PNG chunk crc write error: {e}"))?;
    Ok(())
}

fn load_video_overlay(id: u64, name: String, path: PathBuf) -> Result<ImageOverlay, String> {
    let info = crate::media::probe_media(&path, None, None, false)
        .map_err(|err| format!("Could not load video overlay '{}': {err}", path.display()))?;
    let src_w = info.width.max(2);
    let src_h = info.height.max(2);
    let duration_secs = info.duration_secs.max(0.05);
    let has_audio = !info.audio_tracks.is_empty();
    let src_fps = if info.fps.is_finite() && info.fps > 0.5 {
        info.fps
    } else {
        30.0
    };

    let frames = decode_video_preview_frames(&path, src_w, src_h, duration_secs, src_fps)?;
    let first = Arc::clone(&frames[0].image);

    Ok(ImageOverlay {
        id,
        name,
        path,
        shape: None,
        enabled: true,
        pos_x: 0.5,
        pos_y: 0.5,
        scale: 0.35,
        rotation_deg: 0.0,
        opacity: 1.0,
        start_secs: None,
        end_secs: None,
        keyframes: Vec::new(),
        applied_transforms: Vec::new(),
        fade_in_secs: 0.0,
        fade_out_secs: 0.0,
        image: first,
        anim_frames: Arc::new(frames),
        anim_duration_secs: duration_secs,
        is_video: true,
        video_enabled: true,
        src_width: src_w,
        src_height: src_h,
        src_fps,
        has_audio,
        audio_enabled: has_audio,
        audio_volume: 1.0,
        audio_pitch_semitones: 0.0,
        playback_speed: 1.0,
        loop_playback: true,
        source_start_secs: 0.0,
        source_end_secs: None,
        audio_fx: crate::export::AudioFxSettings::default(),
        item_effects: Vec::new(),
        entrance_anim: crate::caption::TextAnimationKind::None,
        entrance_anim_duration_secs: 0.55,
    })
}

fn decode_video_preview_frames(
    path: &Path,
    src_w: u32,
    src_h: u32,
    duration_secs: f64,
    src_fps: f64,
) -> Result<Vec<AnimatedOverlayFrame>, String> {
    const MAX_DIM: u32 = 320;
    const MAX_PREVIEW_FRAMES: usize = 450;

    let scale = (MAX_DIM as f64 / src_w.max(1) as f64)
        .min(MAX_DIM as f64 / src_h.max(1) as f64)
        .min(1.0);
    let pw = ((src_w as f64 * scale).round() as u32).max(2) & !1;
    let ph = ((src_h as f64 * scale).round() as u32).max(2) & !1;

    let native_fps = src_fps.clamp(1.0, 60.0);
    let preview_fps = ((MAX_PREVIEW_FRAMES as f64) / duration_secs.max(0.05))
        .clamp(1.0, 60.0)
        .min(native_fps);
    let frame_dur = 1.0 / preview_fps;

    let mut child = crate::platform::tool_command("ffmpeg")
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(path)
        .args([
            "-an",
            "-sn",
            "-vf",
            &format!("fps={preview_fps:.4},scale={pw}:{ph}:flags=bilinear"),
            "-frames:v",
            &MAX_PREVIEW_FRAMES.to_string(),
            "-pix_fmt",
            "rgba",
            "-f",
            "rawvideo",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed starting ffmpeg for video overlay preview: {e}"))?;

    let frame_bytes = (pw as usize) * (ph as usize) * 4;
    let mut frames = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        let mut buf = vec![0u8; frame_bytes];
        let mut idx = 0usize;
        while idx < MAX_PREVIEW_FRAMES {
            if stdout.read_exact(&mut buf).is_err() {
                break;
            }
            if let Some(img) = RgbaImage::from_raw(pw, ph, buf.clone()) {
                frames.push(AnimatedOverlayFrame {
                    image: Arc::new(img),
                    start_secs: idx as f64 * frame_dur,
                    duration_secs: frame_dur,
                });
                idx += 1;
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();

    if frames.is_empty() {
        return Err(format!(
            "Could not decode preview frames from video overlay '{}'.",
            path.display()
        ));
    }

    // Re-normalize preview frame start times across exact probed duration so scrubbing aligns 1:1
    let step = duration_secs / frames.len() as f64;
    for (i, f) in frames.iter_mut().enumerate() {
        f.start_secs = i as f64 * step;
        f.duration_secs = step;
    }

    Ok(frames)
}

const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0u32;
    while i < 256 {
        let mut c = i;
        let mut bit = 0;
        while bit < 8 {
            if (c & 1) != 0 {
                c = (c >> 1) ^ 0xEDB8_8320;
            } else {
                c >>= 1;
            }
            bit += 1;
        }
        table[i as usize] = c;
        i += 1;
    }
    table
};

fn crc32_ieee_two(a: &[u8], b: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in a.iter().chain(b.iter()) {
        crc = CRC32_TABLE[((crc ^ byte as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composites_multiple_overlays_at_distinct_positions_and_opacity() {
        let red = RgbaImage::from_pixel(40, 40, Rgba([255, 0, 0, 255]));
        let blue = RgbaImage::from_pixel(40, 40, Rgba([0, 0, 255, 255]));

        let mut ov1 = ImageOverlay::from_rgba_image(
            1,
            "red.png".to_string(),
            PathBuf::from("red.png"),
            red,
        );
        ov1.pos_x = 0.25;
        ov1.scale = 0.25;

        let mut ov2 = ImageOverlay::from_rgba_image(
            2,
            "blue.png".to_string(),
            PathBuf::from("blue.png"),
            blue,
        );
        ov2.pos_x = 0.75;
        ov2.scale = 0.25;
        ov2.opacity = 0.5;
        ov2.start_secs = Some(1.0);
        ov2.end_secs = Some(3.0);

        assert!(ov1.is_visible_at(0.0));
        assert!(ov1.is_visible_at_in_clip(4.0, 5.0));
        assert!(!ov1.is_visible_at_in_clip(6.0, 5.0));
        assert!(ov1.is_visible_at_in_clip(6.0, 8.0));
        assert!(!ov2.is_visible_at(0.5));
        assert!(ov2.is_visible_at(1.5));
        assert!(!ov2.is_visible_at(3.5));

        // Verify 90-degree rotation transforms horizontal 60x10 bar into vertical 10x60 bar
        let bar = RgbaImage::from_pixel(60, 10, Rgba([0, 255, 0, 255]));
        let mut rot_ov = ImageOverlay::from_rgba_image(
            3,
            "bar.png".to_string(),
            PathBuf::from("bar.png"),
            bar,
        );
        rot_ov.scale = 0.6;
        rot_ov.rotation_deg = 90.0;
        let rot_frame = render_combined_overlay_frame(&[rot_ov], None, 100, 100).expect("rot");
        assert!(rot_frame.get_pixel(50, 28)[1] > 200, "top of rotated vertical bar should be green");
        assert_eq!(rot_frame.get_pixel(28, 50)[3], 0, "left side outside rotated bar should be transparent");

        let combined =
            render_combined_overlay_frame(&[ov1, ov2], None, 200, 100).expect("combined frame");
        assert_eq!(combined.dimensions(), (200, 100));

        // Left region has solid red
        let p_left = combined.get_pixel(50, 50);
        assert_eq!(p_left[0], 255);
        assert_eq!(p_left[3], 255);

        // Right region has semi-transparent blue
        let p_right = combined.get_pixel(150, 50);
        assert_eq!(p_right[2], 255);
        assert!(p_right[3] > 110 && p_right[3] < 145);

        // Center gap remains transparent
        assert_eq!(combined.get_pixel(100, 50)[3], 0);
    }

    #[test]
    fn keyframe_interpolation_fade_and_apng_rendering_work() {
        let img = RgbaImage::from_pixel(24, 24, Rgba([255, 40, 40, 255]));
        let mut ov = ImageOverlay::from_rgba_image(1, "kf.png".into(), PathBuf::from("kf.png"), img);
        ov.fade_in_secs = 0.5;
        ov.upsert_keyframe(OverlayKeyframe {
            time_secs: 0.0,
            pos_x: 0.2,
            pos_y: 0.5,
            scale: 0.2,
            rotation_deg: 0.0,
            opacity: 1.0,
        });
        ov.upsert_keyframe(OverlayKeyframe {
            time_secs: 2.0,
            pos_x: 0.8,
            pos_y: 0.5,
            scale: 0.4,
            rotation_deg: 180.0,
            opacity: 0.5,
        });
        assert!(ov.has_motion_animation());

        let p0 = ov.evaluate_pose_at(0.0, 0.0, 2.0);
        assert!(p0.opacity < 0.01, "fade-in starts transparent");
        let p_mid = ov.evaluate_pose_at(1.0, 0.0, 2.0);
        assert!((p_mid.pos_x - 0.5).abs() < 0.01);
        assert!((p_mid.rotation_deg - 90.0).abs() < 0.1);
        assert!((p_mid.opacity - 0.75).abs() < 0.01);

        let dir = tempfile::tempdir().expect("tempdir");
        let apng = dir.path().join("motion.apng");
        let (_, _, _, _, fps) =
            render_keyframed_overlay_apng(&ov, 200, 120, 0.0, 1.0, 1.0, &apng).expect("apng");
        assert!(fps >= 10.0);
        assert!(std::fs::metadata(&apng).expect("meta").len() > 200);

        // Verify tracked applied_transforms stack, toggle, and remove cleanly
        let mut tracked = ImageOverlay::from_rgba_image(
            2,
            "sticker.png".to_string(),
            PathBuf::from("sticker.png"),
            RgbaImage::from_pixel(24, 24, Rgba([255, 255, 0, 255])),
        );
        tracked.apply_timed_transform(
            OverlayTransformKind::Rotate,
            1.0,
            3.0,
            0.0,
            0.0,
            360.0,
            0.0,
            0.0,
            4.0,
        );
        tracked.apply_timed_transform(
            OverlayTransformKind::Fade,
            2.0,
            4.0,
            1.0,
            0.0,
            0.0,
            0.0,
            0.0,
            4.0,
        );
        assert_eq!(tracked.applied_transforms.len(), 2);
        assert_eq!(tracked.active_effect_tags(), vec!["Rot", "Fade"]);
        let p_mid2 = tracked.evaluate_pose_at(2.0, 0.0, 4.0);
        assert!((p_mid2.rotation_deg - 180.0).abs() < 1e-3);
        assert!((p_mid2.opacity - 1.0).abs() < 1e-3);
        let p_late = tracked.evaluate_pose_at(3.0, 0.0, 4.0);
        assert!((p_late.rotation_deg - 360.0).abs() < 1e-3);
        assert!((p_late.opacity - 0.5).abs() < 1e-3);

        // Toggle Rotate OFF -> rotation returns to base 0°, Fade stays active!
        tracked.applied_transforms[0].enabled = false;
        assert_eq!(tracked.active_effect_tags(), vec!["Fade"]);
        let p_disabled = tracked.evaluate_pose_at(3.0, 0.0, 4.0);
        assert!((p_disabled.rotation_deg - 0.0).abs() < 1e-3);
        assert!((p_disabled.opacity - 0.5).abs() < 1e-3);

        // Entrance / transition animation works on ImageOverlay (including >10s duration)
        let mut anim_ov = ImageOverlay::from_rgba_image(
            3,
            "slam.png".to_string(),
            PathBuf::from("slam.png"),
            RgbaImage::from_pixel(24, 24, Rgba([0, 200, 255, 255])),
        );
        anim_ov.entrance_anim = crate::caption::TextAnimationKind::SlamTop;
        anim_ov.entrance_anim_duration_secs = 20.0;
        assert!(anim_ov.has_motion_animation());
        let p_start = anim_ov.evaluate_pose_at(0.0, 0.0, 25.0);
        let p_done = anim_ov.evaluate_pose_at(20.0, 0.0, 25.0);
        assert!(p_start.pos_y < 0.0 && p_start.scale > anim_ov.scale * 1.3);
        assert!((p_done.pos_y - anim_ov.pos_y).abs() < 1e-4);
    }

    #[test]
    fn editable_default_shapes_render_with_color_hollow_border_and_length() {
        for kind in ShapeKind::ALL {
            let ov = ImageOverlay::from_shape(10, kind.default_config());
            assert!(ov.is_shape());
            assert!(ov.src_width >= 64 && ov.src_height >= 64);
            let opaque_count = ov
                .image
                .pixels()
                .filter(|p| p[3] > 180)
                .count();
            assert!(
                opaque_count > 100,
                "Shape {:?} must rasterize visible opaque pixels (got {opaque_count})",
                kind
            );
            // Extreme corners must remain transparent (proper padding, no clipping)
            assert_eq!(ov.image.get_pixel(0, 0)[3], 0, "Shape {:?} corner must be transparent", kind);
        }

        // Default Circle is hollow (transparent center, opaque red border ring)
        let mut circle = ImageOverlay::from_shape(11, ShapeKind::Circle.default_config());
        let cx = circle.src_width / 2;
        let cy = circle.src_height / 2;
        assert_eq!(circle.image.get_pixel(cx, cy)[3], 0, "Hollow circle center must be transparent");

        // Switch Circle to solid blue fill & rebuild -> center becomes opaque blue
        if let Some(sh) = circle.shape.as_mut() {
            sh.fill_color = [20, 80, 255];
            sh.fill_alpha = 1.0;
        }
        circle.rebuild_shape_image();
        let center_px = circle.image.get_pixel(circle.src_width / 2, circle.src_height / 2);
        assert_eq!(center_px[3], 255);
        assert!(center_px[2] > 230 && center_px[0] < 40);

        // Stretch Arrow length_ratio -> canvas widens cleanly
        let mut arrow = ImageOverlay::from_shape(12, ShapeKind::Arrow.default_config());
        if let Some(sh) = arrow.shape.as_mut() {
            sh.length_ratio = 3.2;
        }
        arrow.rebuild_shape_image();
        assert!(
            arrow.src_width as f32 / arrow.src_height as f32 > 2.8,
            "Arrow length_ratio=3.2 must produce wide aspect ({}x{})",
            arrow.src_width,
            arrow.src_height
        );
    }
}
