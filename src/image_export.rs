use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

use eframe::egui;
use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};

use crate::caption::{
    load_font_choice, render_caption_preview_at, BannerPosition, BuiltinFont, CaptionConfig,
    FontChoice,
};
use crate::effects::{apply_pixel_effects_preview, evaluate_effects_preview, VideoEffect};
use crate::export::{
    build_resize_filter, compute_target_video_size, extract_meaningful_ffmpeg_error,
    format_file_size, split_extra_args, AspectFitMode, AspectRatioMode, AvailableEncoders,
    ExportEvent, ExportHandle, QualityPreset, ResolutionPreset,
};
use crate::media::{sequence_spans, ClipSegment, MediaInfo};
use crate::overlay::{blend_rgba_over, blend_rgba_over_rotated, ImageOverlay};
use crate::player::escape_ffmpeg_filter_path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StillImageFormat {
    Png,
    WebP,
    Avif,
    Jpg,
}

impl StillImageFormat {
    pub const ALL: [StillImageFormat; 4] = [
        StillImageFormat::Png,
        StillImageFormat::WebP,
        StillImageFormat::Avif,
        StillImageFormat::Jpg,
    ];

    pub fn label(self) -> &'static str {
        match self {
            StillImageFormat::Png => "PNG",
            StillImageFormat::WebP => "WebP",
            StillImageFormat::Avif => "AVIF",
            StillImageFormat::Jpg => "JPEG",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            StillImageFormat::Png => "png",
            StillImageFormat::WebP => "webp",
            StillImageFormat::Avif => "avif",
            StillImageFormat::Jpg => "jpg",
        }
    }

    pub fn is_available(self, avail: &AvailableEncoders) -> bool {
        match self {
            StillImageFormat::Png | StillImageFormat::Jpg => true,
            StillImageFormat::WebP => avail.has("libwebp") || avail.has("libwebp_anim"),
            StillImageFormat::Avif => avail.has("libaom-av1") || avail.has("libsvtav1"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StillImageAdvancedSettings {
    pub png_compression: u8,
    pub webp_lossless: bool,
    pub webp_quality: u8,
    pub webp_compression_level: u8,
    pub avif_lossless: bool,
    pub avif_crf: u8,
    pub avif_speed: u8,
    pub jpg_quality: u8,
    pub extra_args: String,
}

impl Default for StillImageAdvancedSettings {
    fn default() -> Self {
        Self::from_preset(StillImageFormat::Png, QualityPreset::High)
    }
}

impl StillImageAdvancedSettings {
    pub fn from_preset(format: StillImageFormat, quality: QualityPreset) -> Self {
        let mut s = Self {
            png_compression: 6,
            webp_lossless: false,
            webp_quality: 90,
            webp_compression_level: 4,
            avif_lossless: false,
            avif_crf: 22,
            avif_speed: 6,
            jpg_quality: 92,
            extra_args: String::new(),
        };
        s.apply_preset(format, quality);
        s
    }

    pub fn apply_preset(&mut self, format: StillImageFormat, quality: QualityPreset) {
        match format {
            StillImageFormat::Png => {
                self.png_compression = match quality {
                    QualityPreset::Lossless => 9,
                    QualityPreset::High => 6,
                    QualityPreset::Medium => 4,
                    QualityPreset::Low => 9,
                };
            }
            StillImageFormat::WebP => match quality {
                QualityPreset::Lossless => {
                    self.webp_lossless = true;
                    self.webp_quality = 100;
                    self.webp_compression_level = 6;
                }
                QualityPreset::High => {
                    self.webp_lossless = false;
                    self.webp_quality = 92;
                    self.webp_compression_level = 5;
                }
                QualityPreset::Medium => {
                    self.webp_lossless = false;
                    self.webp_quality = 80;
                    self.webp_compression_level = 4;
                }
                QualityPreset::Low => {
                    self.webp_lossless = false;
                    self.webp_quality = 62;
                    self.webp_compression_level = 6;
                }
            },
            StillImageFormat::Avif => match quality {
                QualityPreset::Lossless => {
                    self.avif_lossless = true;
                    self.avif_crf = 0;
                    self.avif_speed = 6;
                }
                QualityPreset::High => {
                    self.avif_lossless = false;
                    self.avif_crf = 20;
                    self.avif_speed = 6;
                }
                QualityPreset::Medium => {
                    self.avif_lossless = false;
                    self.avif_crf = 30;
                    self.avif_speed = 6;
                }
                QualityPreset::Low => {
                    self.avif_lossless = false;
                    self.avif_crf = 40;
                    self.avif_speed = 7;
                }
            },
            StillImageFormat::Jpg => {
                self.jpg_quality = match quality {
                    QualityPreset::Lossless => 98,
                    QualityPreset::High => 92,
                    QualityPreset::Medium => 82,
                    QualityPreset::Low => 65,
                };
            }
        }
    }

    pub fn summary(&self, format: StillImageFormat, avail: &AvailableEncoders) -> String {
        match format {
            StillImageFormat::Png => format!(
                "PNG • lossless RGBA • compression {}",
                self.png_compression
            ),
            StillImageFormat::WebP => {
                let enc = if avail.has("libwebp") {
                    "libwebp"
                } else {
                    "libwebp_anim"
                };
                if self.webp_lossless {
                    format!("{enc} • lossless • level {}", self.webp_compression_level)
                } else {
                    format!(
                        "{enc} • quality {} • level {}",
                        self.webp_quality, self.webp_compression_level
                    )
                }
            }
            StillImageFormat::Avif => {
                let enc = if avail.has("libaom-av1") {
                    "libaom-av1"
                } else {
                    "libsvtav1"
                };
                if self.avif_lossless {
                    format!("{enc} • lossless • speed {}", self.avif_speed)
                } else {
                    format!("{enc} • CRF {} • speed {}", self.avif_crf, self.avif_speed)
                }
            }
            StillImageFormat::Jpg => format!("JPEG • quality {}%", self.jpg_quality),
        }
    }
}

#[derive(Debug, Clone)]
pub struct StillImageExportRequest {
    pub media: MediaInfo,
    pub segments: Vec<ClipSegment>,
    pub timestamp_secs: f64,
    pub trim_start_secs: f64,
    pub trim_end_secs: f64,
    pub output_path: PathBuf,
    pub format: StillImageFormat,
    pub resolution: ResolutionPreset,
    pub aspect_ratio: AspectRatioMode,
    pub custom_aspect: Option<f64>,
    pub aspect_fit: AspectFitMode,
    pub custom_width: Option<u32>,
    pub custom_height: Option<u32>,
    pub advanced: StillImageAdvancedSettings,
    pub web_optimize: bool,
    pub target_size_mb: f64,
    pub target_size_allow_resize: bool,
    pub subtitle_track_index: Option<usize>,
    pub caption: CaptionConfig,
    pub overlays: Vec<ImageOverlay>,
    pub effects: Vec<VideoEffect>,
    pub work_dir: PathBuf,
}

pub fn start_still_image_export(
    req: StillImageExportRequest,
    avail: AvailableEncoders,
    ctx: egui::Context,
) -> ExportHandle {
    let (tx, rx) = mpsc::channel();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let cancel_clone = Arc::clone(&cancel_flag);

    thread::spawn(move || {
        let _cleanup = crate::export_common::ScopedWorkDir::new(req.work_dir.clone());
        let send = |ev: ExportEvent| {
            let _ = tx.send(ev);
            ctx.request_repaint();
        };

        let result = run_still_image_export(&req, &avail, &cancel_clone, &send);
        match result {
            Ok(size_bytes) => send(ExportEvent::Finished {
                path: req.output_path.clone(),
                size_bytes,
            }),
            Err(_) if cancel_clone.load(Ordering::Relaxed) => {
                let _ = fs::remove_file(&req.output_path);
                send(ExportEvent::Cancelled);
            }
            Err(msg) => {
                let _ = fs::remove_file(&req.output_path);
                send(ExportEvent::Failed(msg));
            }
        }
    });

    ExportHandle {
        cancel_flag,
        receiver: rx,
    }
}

pub fn run_still_image_export<F>(
    req: &StillImageExportRequest,
    avail: &AvailableEncoders,
    cancel_flag: &AtomicBool,
    send: &F,
) -> Result<u64, String>
where
    F: Fn(ExportEvent),
{
    if cancel_flag.load(Ordering::Relaxed) {
        return Err("Export cancelled.".to_string());
    }
    let _ = fs::create_dir_all(&req.work_dir);
    if let Some(parent) = req.output_path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }

    send(ExportEvent::Status(format!(
        "Extracting frame at {:.2}s...",
        req.timestamp_secs.max(0.0)
    )));
    send(ExportEvent::Progress(0.15));

    let base_rgba = render_composited_still_frame(req)?;
    if cancel_flag.load(Ordering::Relaxed) {
        return Err("Export cancelled.".to_string());
    }

    send(ExportEvent::Status(format!(
        "Encoding {} image...",
        req.format.label()
    )));
    send(ExportEvent::Progress(0.60));

    let target_bytes = if req.web_optimize && req.target_size_mb > 0.01 {
        Some(crate::export_common::mb_to_bytes(req.target_size_mb))
    } else {
        None
    };

    let tmp_out = req.work_dir.join(format!(
        "still_out.{}",
        req.format.extension()
    ));
    let mut adv = req.advanced.clone();
    // Write lossless intermediate PNG once for FFmpeg-based formats so quality binary search
    // never redundantly re-encodes the exact same `base_rgba` to disk 6+ times.
    let cached_src_png = if req.format != StillImageFormat::Jpg || !adv.extra_args.trim().is_empty()
    {
        let p = req.work_dir.join("still_encode_src.png");
        base_rgba
            .save(&p)
            .map_err(|e| format!("Failed writing intermediate PNG: {e}"))?;
        Some(p)
    } else {
        None
    };
    encode_rgba_to_format_with_cached_png(
        &base_rgba,
        cached_src_png.as_deref(),
        req.format,
        &adv,
        avail,
        &tmp_out,
        &req.work_dir,
    )?;
    let mut best_bytes = fs::metadata(&tmp_out).map(|m| m.len()).unwrap_or(0);

    if let Some(budget) = target_bytes {
        if best_bytes > budget {
            send(ExportEvent::Status(format!(
                "Optimizing {} to fit {}...",
                req.format.label(),
                format_file_size(budget)
            )));
            send(ExportEvent::Progress(0.72));

            // 1) Binary-search lossy quality if applicable
            let can_search_q = match req.format {
                StillImageFormat::Png => false,
                StillImageFormat::WebP => !adv.webp_lossless,
                StillImageFormat::Avif => !adv.avif_lossless,
                StillImageFormat::Jpg => true,
            };
            if can_search_q {
                let mut lo: i32 = 1;
                let mut hi: i32 = match req.format {
                    StillImageFormat::WebP => adv.webp_quality as i32,
                    StillImageFormat::Jpg => adv.jpg_quality as i32,
                    StillImageFormat::Avif => 63 - adv.avif_crf as i32,
                    StillImageFormat::Png => 1,
                }
                .max(1);
                let mut best_q_path: Option<(PathBuf, u64)> = None;
                for iter in 0..6 {
                    if cancel_flag.load(Ordering::Relaxed) {
                        return Err("Export cancelled.".to_string());
                    }
                    let mid = (lo + hi) / 2;
                    let mut try_adv = adv.clone();
                    match req.format {
                        StillImageFormat::WebP => try_adv.webp_quality = mid.clamp(1, 100) as u8,
                        StillImageFormat::Jpg => try_adv.jpg_quality = mid.clamp(1, 100) as u8,
                        StillImageFormat::Avif => {
                            try_adv.avif_crf = (63 - mid).clamp(0, 63) as u8;
                        }
                        StillImageFormat::Png => {}
                    }
                    let try_path = req
                        .work_dir
                        .join(format!("still_try_q{iter}.{}", req.format.extension()));
                    encode_rgba_to_format_with_cached_png(
                        &base_rgba,
                        cached_src_png.as_deref(),
                        req.format,
                        &try_adv,
                        avail,
                        &try_path,
                        &req.work_dir,
                    )?;
                    let sz = fs::metadata(&try_path).map(|m| m.len()).unwrap_or(u64::MAX);
                    if sz <= budget {
                        best_q_path = Some((try_path, sz));
                        lo = mid + 1;
                    } else {
                        hi = mid - 1;
                    }
                    if lo > hi {
                        break;
                    }
                }
                if let Some((path, sz)) = best_q_path {
                    fs::copy(&path, &tmp_out)
                        .map_err(|e| format!("Failed copying optimized image: {e}"))?;
                    best_bytes = sz;
                } else {
                    // Use lowest tested quality before optional resizing
                    match req.format {
                        StillImageFormat::WebP => adv.webp_quality = 15,
                        StillImageFormat::Jpg => adv.jpg_quality = 15,
                        StillImageFormat::Avif => adv.avif_crf = 52,
                        StillImageFormat::Png => {}
                    }
                    encode_rgba_to_format_with_cached_png(
                        &base_rgba,
                        cached_src_png.as_deref(),
                        req.format,
                        &adv,
                        avail,
                        &tmp_out,
                        &req.work_dir,
                    )?;
                    best_bytes = fs::metadata(&tmp_out).map(|m| m.len()).unwrap_or(best_bytes);
                }
            }

            // 2) If still over target budget and resizing is allowed, scale down smoothly
            if best_bytes > budget && req.target_size_allow_resize {
                for &scale in &[0.85_f32, 0.70, 0.55, 0.42, 0.30, 0.20] {
                    if cancel_flag.load(Ordering::Relaxed) {
                        return Err("Export cancelled.".to_string());
                    }
                    let nw = (((base_rgba.width() as f32 * scale).round() as u32).max(16) + 1) & !1;
                    let nh =
                        (((base_rgba.height() as f32 * scale).round() as u32).max(16) + 1) & !1;
                    let scaled = image::imageops::resize(
                        &base_rgba,
                        nw,
                        nh,
                        image::imageops::FilterType::Lanczos3,
                    );
                    encode_rgba_to_format_with_cached_png(
                        &scaled,
                        None,
                        req.format,
                        &adv,
                        avail,
                        &tmp_out,
                        &req.work_dir,
                    )?;
                    best_bytes = fs::metadata(&tmp_out).map(|m| m.len()).unwrap_or(best_bytes);
                    if best_bytes <= budget {
                        break;
                    }
                }
            }
        }
    }

    fs::copy(&tmp_out, &req.output_path)
        .map_err(|e| format!("Failed saving image to {}: {e}", req.output_path.display()))?;
    let final_bytes = fs::metadata(&req.output_path)
        .map(|m| m.len())
        .unwrap_or(best_bytes);

    send(ExportEvent::Status(format!(
        "Saved {} ({})",
        req.format.label(),
        format_file_size(final_bytes)
    )));
    send(ExportEvent::Progress(1.0));

    Ok(final_bytes)
}

/// Render the exact composited RGBA frame at `req.timestamp_secs` with EVERY modification applied:
/// multi-clip segment selection, resolution/aspect ratio, subtitles, pre-composite FX, image/GIF/video
/// overlays (at their exact animated frame + pose + per-item FX), all 4 text modes (Above, Top/Bottom,
/// Free Floating, Demotivational poster frame), and post-composite FX.
pub fn render_composited_still_frame(req: &StillImageExportRequest) -> Result<RgbaImage, String> {
    let _ = fs::create_dir_all(&req.work_dir);
    let ts = req.timestamp_secs.max(0.0);
    let clip_end = if req.trim_end_secs > req.trim_start_secs {
        req.trim_end_secs
    } else {
        req.media.duration_secs.max(ts + 0.1)
    };

    // 1) Resolve active clip segment & source timestamp inside that segment
    let (src_media, local_src_secs, is_still_img, seg_sub_idx) = if !req.segments.is_empty() {
        let spans = sequence_spans(&req.segments);
        let (seg_idx, seg_start, _seg_end) = spans
            .iter()
            .copied()
            .find(|(_, s, e)| ts >= *s - 1e-4 && ts <= *e + 1e-4)
            .or_else(|| spans.last().copied())
            .unwrap_or((0, 0.0, req.media.duration_secs));
        let seg = &req.segments[seg_idx];
        let local_tl = (ts - seg_start).max(0.0);
        let local_src = if let Some(ft) = seg.freeze_frame_secs {
            ft.max(0.0)
        } else if seg.is_still_image {
            0.0
        } else {
            let spd = seg.effective_speed();
            let raw = seg.trim_start_secs + local_tl * spd;
            let max_end = seg
                .trim_end_secs
                .unwrap_or(seg.media.duration_secs)
                .min(seg.media.duration_secs)
                .max(0.0);
            raw.clamp(0.0, (max_end - 0.005).max(0.0))
        };
        (
            seg.media.clone(),
            local_src,
            seg.is_still_image,
            seg.subtitle_track.or(req.subtitle_track_index),
        )
    } else {
        let max_t = (req.media.duration_secs - 0.005).max(0.0);
        (
            req.media.clone(),
            ts.clamp(0.0, max_t),
            req.media.duration_secs <= 0.05,
            req.subtitle_track_index,
        )
    };

    // 2) Compute exact output dimensions respecting ResolutionPreset + AspectRatioMode + Custom W/H/Aspect
    let (out_w, out_h) = compute_target_video_size(
        req.media.width.max(2),
        req.media.height.max(2),
        req.resolution,
        req.aspect_ratio,
        req.custom_aspect,
        req.custom_width,
        req.custom_height,
    );

    // 3) Extract exact frame from FFmpeg with resolution/aspect-ratio scaling & optional subtitles
    let base_png = req.work_dir.join("still_base.png");
    extract_single_frame_png(
        &src_media,
        local_src_secs,
        is_still_img,
        out_w,
        out_h,
        req.aspect_ratio,
        req.aspect_fit,
        seg_sub_idx,
        &base_png,
    )?;

    let mut frame = image::open(&base_png)
        .map_err(|e| format!("Failed reading extracted frame: {e}"))?
        .to_rgba8();
    if frame.width() != out_w || frame.height() != out_h {
        frame = image::imageops::resize(&frame, out_w, out_h, image::imageops::FilterType::Lanczos3);
    }

    // 4) Evaluate global FX at exact `ts`
    let fx_eval = evaluate_effects_preview(&req.effects, ts);
    let pre_fx = fx_eval.pre_composite_subset();
    let post_fx = fx_eval.post_composite_subset();

    // 4a) Pre-composite (`Main clip only`) visual FX
    if pre_fx.has_pixel_fx() {
        let (w, h) = (frame.width() as usize, frame.height() as usize);
        let processed = apply_pixel_effects_preview(frame.as_raw(), w, h, &pre_fx);
        if let Some(img) = RgbaImage::from_raw(frame.width(), frame.height(), processed) {
            frame = img;
        }
    }
    let pre_zoom_active = req.effects.iter().any(|f| {
        f.enabled
            && f.main_clip_only
            && f.progress_at(ts).is_some()
            && matches!(
                f.kind,
                crate::effects::EffectKind::Zoom
                    | crate::effects::EffectKind::ZoomIn
                    | crate::effects::EffectKind::ZoomOut
                    | crate::effects::EffectKind::Shake
                    | crate::effects::EffectKind::Bounce
            )
    });
    if pre_zoom_active {
        let pre_only_eval = evaluate_effects_preview(
            &req.effects
                .iter()
                .filter(|f| f.main_clip_only)
                .cloned()
                .collect::<Vec<_>>(),
            ts,
        );
        frame = apply_zoom_shake_rgba(
            &frame,
            pre_only_eval.zoom_factor,
            pre_only_eval.focus_x,
            pre_only_eval.focus_y,
            pre_only_eval.shake_offset_norm,
        );
    }
    if !fx_eval.color_wash_post_composite {
        if let Some((col, alpha)) = fx_eval.color_wash {
            apply_color_wash_rgba(&mut frame, col, alpha);
        }
    }
    if !fx_eval.vignette_post_composite && fx_eval.vignette_alpha > 0.01 {
        apply_vignette_rgba(&mut frame, fx_eval.vignette_alpha);
    }

    // 5) Composite all visible overlays (static images, animated GIFs/WebPs/APNGs, and video overlays!)
    for ov in &req.overlays {
        if !ov.is_visible_at_in_clip(ts, clip_end) {
            continue;
        }
        let mut pose = ov.evaluate_pose_at(ts, req.trim_start_secs, clip_end);
        let item_fx = if !ov.item_effects.is_empty() {
            Some(evaluate_effects_preview(&ov.item_effects, ts))
        } else {
            None
        };
        if let Some(ref ifx) = item_fx {
            pose.scale *= ifx.zoom_factor.clamp(1.0, 5.0);
            pose.pos_x += ifx.shake_offset_norm.0;
            pose.pos_y += ifx.shake_offset_norm.1;
        }
        if pose.opacity <= 0.005 {
            continue;
        }

        // Get full-resolution frame for this overlay at exact `ts`
        let mut ov_img: RgbaImage = if ov.is_video {
            extract_video_overlay_frame(ov, ts, req.trim_start_secs, &req.work_dir).unwrap_or_else(
                || {
                    let fi = ov.frame_index_at(ts, req.trim_start_secs);
                    ov.anim_frames
                        .get(fi)
                        .map(|f| (*f.image).clone())
                        .unwrap_or_else(|| (*ov.image).clone())
                },
            )
        } else if ov.is_animated() {
            let fi = ov.frame_index_at(ts, req.trim_start_secs);
            ov.anim_frames
                .get(fi)
                .map(|f| (*f.image).clone())
                .unwrap_or_else(|| (*ov.image).clone())
        } else {
            (*ov.image).clone()
        };

        if let Some(ref ifx) = item_fx {
            if ifx.has_pixel_fx() {
                let (w, h) = (ov_img.width() as usize, ov_img.height() as usize);
                let processed = apply_pixel_effects_preview(ov_img.as_raw(), w, h, ifx);
                if let Some(pimg) = RgbaImage::from_raw(ov_img.width(), ov_img.height(), processed) {
                    ov_img = pimg;
                }
            }
            if let Some((c, a)) = ifx.color_wash {
                apply_color_wash_rgba(&mut ov_img, c, a);
            }
        }

        let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(out_w as f32, out_h as f32, pose);
        let tw = dw.round().max(1.0) as u32;
        let th = dh.round().max(1.0) as u32;
        let resized = if ov_img.width() == tw && ov_img.height() == th {
            ov_img
        } else {
            image::imageops::resize(&ov_img, tw, th, image::imageops::FilterType::Lanczos3)
        };
        let norm_rot = pose.rotation_deg.rem_euclid(360.0);
        if norm_rot.abs() < 0.05 || (360.0 - norm_rot).abs() < 0.05 {
            blend_rgba_over(
                &mut frame,
                &resized,
                lx.round() as i32,
                ty.round() as i32,
                pose.opacity,
            );
        } else {
            let cx = lx + dw * 0.5;
            let cy = ty + dh * 0.5;
            blend_rgba_over_rotated(
                &mut frame,
                &resized,
                cx,
                cy,
                pose.rotation_deg.to_radians(),
                pose.opacity,
            );
        }
    }

    // 6) Composite ALL text layers at exact `ts` (On-Video, Above/Below/Left/Right banner, & Demotivational poster!)
    if req.caption.is_active() {
        let font = load_font_choice(&req.caption.font)
            .or_else(|| load_font_choice(&FontChoice::Builtin(BuiltinFont::CondensedBold)))
            .ok_or_else(|| "Failed to load caption font.".to_string())?;
        if let Some(rendered) =
            render_caption_preview_at(&req.caption, &font, out_w, out_h, Some(ts), clip_end)
        {
            if let Some(on_vid) = rendered.on_video {
                blend_rgba_over(&mut frame, &on_vid, 0, 0, 1.0);
            }
            if let Some(banner) = rendered.banner {
                frame = stack_banner_with_frame(&frame, &banner, req.caption.banner_position);
            }
            if let Some(poster) = rendered.poster {
                let mut canvas = poster.image;
                blend_rgba_over(
                    &mut canvas,
                    &frame,
                    poster.vid_x as i32,
                    poster.vid_y as i32,
                    1.0,
                );
                frame = canvas;
            }
        }
    }

    // 7) Post-composite (`All Layers`) visual FX over the final composited canvas!
    if post_fx.has_pixel_fx() {
        let (w, h) = (frame.width() as usize, frame.height() as usize);
        let processed = apply_pixel_effects_preview(frame.as_raw(), w, h, &post_fx);
        if let Some(img) = RgbaImage::from_raw(frame.width(), frame.height(), processed) {
            frame = img;
        }
    }
    if fx_eval.post_zoom_factor > 1.005
        || fx_eval.post_shake_offset_norm.0.abs() > 1e-4
        || fx_eval.post_shake_offset_norm.1.abs() > 1e-4
    {
        frame = apply_zoom_shake_rgba(
            &frame,
            fx_eval.post_zoom_factor,
            fx_eval.post_focus_x,
            fx_eval.post_focus_y,
            fx_eval.post_shake_offset_norm,
        );
    }
    if fx_eval.color_wash_post_composite {
        if let Some((col, alpha)) = fx_eval.color_wash {
            apply_color_wash_rgba(&mut frame, col, alpha);
        }
    }
    if fx_eval.vignette_post_composite && fx_eval.vignette_alpha > 0.01 {
        apply_vignette_rgba(&mut frame, fx_eval.vignette_alpha);
    }

    Ok(frame)
}

#[allow(clippy::too_many_arguments)]
fn extract_single_frame_png(
    media: &MediaInfo,
    local_secs: f64,
    is_still_image: bool,
    out_w: u32,
    out_h: u32,
    aspect_ratio: AspectRatioMode,
    aspect_fit: AspectFitMode,
    subtitle_track_index: Option<usize>,
    out_png: &Path,
) -> Result<(), String> {
    let resize_f = build_resize_filter(out_w, out_h, aspect_ratio, aspect_fit, false);
    let selected_sub = subtitle_track_index.and_then(|idx| media.subtitle_tracks.get(idx));
    let is_anim_img = !is_still_image && crate::media::is_animated_image_codec(&media.video_codec);

    let mut cmd = crate::platform::tool_command("ffmpeg");
    cmd.args(["-y", "-v", "error", "-nostdin"]);
    if !is_still_image && !is_anim_img && local_secs > 0.001 {
        cmd.args(["-ss", &format!("{:.6}", local_secs)]);
    }
    cmd.arg("-i").arg(&media.path);

    match selected_sub {
        Some(track) if track.is_bitmap_subtitle() => {
            let fc = format!(
                "[0:v:0][0:s:{}]overlay=eof_action=pass,{resize_f},format=rgba[vout]",
                track.track_index
            );
            cmd.args(["-filter_complex", &fc, "-map", "[vout]"]);
        }
        Some(track) => {
            let escaped = escape_ffmpeg_filter_path(&media.path);
            let sub_f = format!("subtitles=filename={escaped}:si={}", track.track_index);
            let mut vf = Vec::new();
            if is_anim_img && local_secs > 0.001 {
                vf.push(format!("trim=start={:.6},setpts=PTS-STARTPTS", local_secs));
            } else if local_secs > 0.001 {
                vf.push(format!("setpts=PTS+{:.6}/TB", local_secs));
            }
            vf.push(sub_f);
            vf.push(resize_f);
            vf.push("format=rgba".to_string());
            cmd.args(["-vf", &vf.join(",")]);
        }
        None => {
            let mut vf = Vec::new();
            if is_anim_img && local_secs > 0.001 {
                vf.push(format!("trim=start={:.6},setpts=PTS-STARTPTS", local_secs));
            }
            vf.push(resize_f);
            vf.push("format=rgba".to_string());
            cmd.args(["-vf", &vf.join(",")]);
        }
    }

    cmd.args(["-frames:v", "1", "-an"]).arg(out_png);
    let output = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("Failed running FFmpeg frame extraction: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(extract_meaningful_ffmpeg_error(&stderr));
    }
    Ok(())
}

fn extract_video_overlay_frame(
    ov: &ImageOverlay,
    timeline_secs: f64,
    clip_start_secs: f64,
    work_dir: &Path,
) -> Option<RgbaImage> {
    let ov_start = ov.start_secs.unwrap_or(clip_start_secs);
    let elapsed = (timeline_secs - ov_start).max(0.0);
    let spd = ov.playback_speed.clamp(0.05, 100.0) as f64;
    let src_s = ov.source_start_secs.max(0.0);
    let src_e = ov
        .source_end_secs
        .unwrap_or(ov.anim_duration_secs.max(src_s + 0.05))
        .max(src_s + 0.05);
    let span = (src_e - src_s).max(0.05);
    let mapped = if ov.loop_playback {
        src_s + ((elapsed * spd) % span)
    } else {
        src_s + (elapsed * spd).min((span - 0.01).max(0.0))
    };
    let tmp = work_dir.join(format!("still_ov_{}.png", ov.id));
    let output = crate::platform::tool_command("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-nostdin",
            "-ss",
            &format!("{mapped:.6}"),
            "-i",
        ])
        .arg(&ov.path)
        .args(["-vf", "format=rgba", "-frames:v", "1", "-an"])
        .arg(&tmp)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    image::open(&tmp).ok().map(|i| i.to_rgba8())
}

fn stack_banner_with_frame(
    frame: &RgbaImage,
    banner: &RgbaImage,
    pos: BannerPosition,
) -> RgbaImage {
    let fw = frame.width();
    let fh = frame.height();
    let bw = banner.width();
    let bh = banner.height();
    match pos {
        BannerPosition::Above => {
            let mut out = RgbaImage::from_pixel(fw.max(bw), fh + bh, Rgba([0, 0, 0, 255]));
            blend_rgba_over(&mut out, banner, 0, 0, 1.0);
            blend_rgba_over(&mut out, frame, 0, bh as i32, 1.0);
            out
        }
        BannerPosition::Below => {
            let mut out = RgbaImage::from_pixel(fw.max(bw), fh + bh, Rgba([0, 0, 0, 255]));
            blend_rgba_over(&mut out, frame, 0, 0, 1.0);
            blend_rgba_over(&mut out, banner, 0, fh as i32, 1.0);
            out
        }
        BannerPosition::Left => {
            let mut out = RgbaImage::from_pixel(fw + bw, fh.max(bh), Rgba([0, 0, 0, 255]));
            blend_rgba_over(&mut out, banner, 0, 0, 1.0);
            blend_rgba_over(&mut out, frame, bw as i32, 0, 1.0);
            out
        }
        BannerPosition::Right => {
            let mut out = RgbaImage::from_pixel(fw + bw, fh.max(bh), Rgba([0, 0, 0, 255]));
            blend_rgba_over(&mut out, frame, 0, 0, 1.0);
            blend_rgba_over(&mut out, banner, fw as i32, 0, 1.0);
            out
        }
    }
}

fn apply_zoom_shake_rgba(
    src: &RgbaImage,
    zoom_factor: f32,
    focus_x: f32,
    focus_y: f32,
    shake_offset: (f32, f32),
) -> RgbaImage {
    let w = src.width();
    let h = src.height();
    let z = zoom_factor.clamp(1.0, 5.0);
    let span = 1.0 / z;
    let u0 = ((focus_x.clamp(0.0, 1.0) * (1.0 - span)) + shake_offset.0).clamp(0.0, 1.0 - span);
    let v0 = ((focus_y.clamp(0.0, 1.0) * (1.0 - span)) + shake_offset.1).clamp(0.0, 1.0 - span);
    let cx = (u0 * w as f32).round().clamp(0.0, (w.saturating_sub(2)) as f32) as u32;
    let cy = (v0 * h as f32).round().clamp(0.0, (h.saturating_sub(2)) as f32) as u32;
    let cw = (span * w as f32).round().clamp(2.0, (w - cx) as f32) as u32;
    let ch = (span * h as f32).round().clamp(2.0, (h - cy) as f32) as u32;
    let cropped = image::imageops::crop_imm(src, cx, cy, cw, ch).to_image();
    image::imageops::resize(&cropped, w, h, image::imageops::FilterType::Lanczos3)
}

fn apply_color_wash_rgba(img: &mut RgbaImage, col: [u8; 3], alpha: f32) {
    let a = alpha.clamp(0.0, 1.0);
    if a <= 0.005 {
        return;
    }
    let raw = img.as_mut();
    for px in raw.chunks_exact_mut(4) {
        if px[3] > 0 {
            px[0] = (px[0] as f32 * (1.0 - a) + col[0] as f32 * a).clamp(0.0, 255.0) as u8;
            px[1] = (px[1] as f32 * (1.0 - a) + col[1] as f32 * a).clamp(0.0, 255.0) as u8;
            px[2] = (px[2] as f32 * (1.0 - a) + col[2] as f32 * a).clamp(0.0, 255.0) as u8;
        }
    }
}

fn apply_vignette_rgba(img: &mut RgbaImage, strength: f32) {
    let (iw, ih) = (img.width(), img.height());
    let w = iw as f32;
    let h = ih as f32;
    if w < 2.0 || h < 2.0 {
        return;
    }
    let s = strength.clamp(0.0, 1.0);
    let raw = img.as_mut();
    for y in 0..ih {
        let ny = (y as f32 / h - 0.5) * 2.0;
        for x in 0..iw {
            let nx = (x as f32 / w - 0.5) * 2.0;
            let r2 = (nx * nx + ny * ny).min(2.0);
            let dark = (1.0 - s * 0.65 * (r2 - 0.35).max(0.0)).clamp(0.08, 1.0);
            let o = ((y * iw + x) * 4) as usize;
            raw[o] = (raw[o] as f32 * dark).clamp(0.0, 255.0) as u8;
            raw[o + 1] = (raw[o + 1] as f32 * dark).clamp(0.0, 255.0) as u8;
            raw[o + 2] = (raw[o + 2] as f32 * dark).clamp(0.0, 255.0) as u8;
        }
    }
}

fn encode_rgba_to_format_with_cached_png(
    img: &RgbaImage,
    cached_src_png: Option<&Path>,
    format: StillImageFormat,
    adv: &StillImageAdvancedSettings,
    avail: &AvailableEncoders,
    out_path: &Path,
    work_dir: &Path,
) -> Result<(), String> {
    let extra = split_extra_args(&adv.extra_args);

    // Fast native JPEG when no custom FFmpeg extra args are set (exact 1..=100 quality!)
    if format == StillImageFormat::Jpg && extra.is_empty() {
        let mut rgb = image::RgbImage::new(img.width(), img.height());
        for (x, y, p) in img.enumerate_pixels() {
            let a = p[3] as f32 / 255.0;
            rgb.put_pixel(
                x,
                y,
                image::Rgb([
                    (p[0] as f32 * a).round() as u8,
                    (p[1] as f32 * a).round() as u8,
                    (p[2] as f32 * a).round() as u8,
                ]),
            );
        }
        let file = File::create(out_path)
            .map_err(|e| format!("Failed creating {}: {e}", out_path.display()))?;
        let mut enc =
            image::codecs::jpeg::JpegEncoder::new_with_quality(BufWriter::new(file), adv.jpg_quality.clamp(1, 100));
        enc.encode_image(&rgb)
            .map_err(|e| format!("JPEG encode failed: {e}"))?;
        return Ok(());
    }

    // Reuse pre-written lossless intermediate PNG when available, otherwise write once.
    let owned_png;
    let src_png: &Path = if let Some(cached) = cached_src_png {
        cached
    } else {
        owned_png = work_dir.join("still_encode_src.png");
        img.save(&owned_png)
            .map_err(|e| format!("Failed writing intermediate PNG: {e}"))?;
        &owned_png
    };

    let mut cmd = crate::platform::tool_command("ffmpeg");
    cmd.args(["-y", "-v", "error", "-nostdin", "-i"]).arg(src_png);

    match format {
        StillImageFormat::Png => {
            cmd.args([
                "-c:v",
                "png",
                "-compression_level",
                &adv.png_compression.clamp(0, 9).to_string(),
                "-frames:v",
                "1",
            ]);
        }
        StillImageFormat::WebP => {
            let enc = if avail.has("libwebp") {
                "libwebp"
            } else {
                "libwebp_anim"
            };
            cmd.args(["-c:v", enc]);
            if adv.webp_lossless {
                cmd.args(["-pix_fmt", "bgra", "-lossless", "1", "-quality", "100"]);
            } else {
                cmd.args([
                    "-lossless",
                    "0",
                    "-quality",
                    &adv.webp_quality.clamp(1, 100).to_string(),
                ]);
            }
            cmd.args([
                "-compression_level",
                &adv.webp_compression_level.clamp(0, 6).to_string(),
                "-frames:v",
                "1",
            ]);
        }
        StillImageFormat::Avif => {
            let enc = if avail.has("libaom-av1") {
                "libaom-av1"
            } else if avail.has("libsvtav1") {
                "libsvtav1"
            } else {
                return Err("No AV1 encoder (libaom-av1 / libsvtav1) found for AVIF.".to_string());
            };
            cmd.args(["-c:v", enc]);
            if enc == "libaom-av1" {
                cmd.args([
                    "-still-picture",
                    "1",
                    "-row-mt",
                    "1",
                    "-cpu-used",
                    &adv.avif_speed.clamp(0, 8).to_string(),
                ]);
                if adv.avif_lossless {
                    cmd.args(["-pix_fmt", "gbrp", "-crf", "0", "-aom-params", "lossless=1"]);
                } else {
                    cmd.args([
                        "-pix_fmt",
                        "yuv420p",
                        "-crf",
                        &adv.avif_crf.clamp(0, 63).to_string(),
                        "-b:v",
                        "0",
                    ]);
                }
            } else {
                if adv.avif_lossless {
                    cmd.args(["-pix_fmt", "yuv444p", "-svtav1-params", "lossless=1"]);
                } else {
                    cmd.args([
                        "-pix_fmt",
                        "yuv420p",
                        "-crf",
                        &adv.avif_crf.clamp(0, 63).to_string(),
                    ]);
                }
                cmd.args(["-preset", &adv.avif_speed.clamp(0, 12).to_string()]);
            }
            cmd.args(["-frames:v", "1", "-f", "avif"]);
        }
        StillImageFormat::Jpg => {
            // Map 1..=100 quality -> FFmpeg mjpeg qscale 31..=1
            let qv = (31.0 - (adv.jpg_quality.clamp(1, 100) as f32 / 100.0) * 30.0)
                .round()
                .clamp(1.0, 31.0) as u32;
            cmd.args(["-c:v", "mjpeg", "-q:v", &qv.to_string(), "-frames:v", "1"]);
        }
    }

    for arg in extra {
        cmd.arg(arg);
    }
    cmd.arg(out_path);

    let output = cmd
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("Failed running FFmpeg image encoder: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(extract_meaningful_ffmpeg_error(&stderr));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn still_image_export_supports_all_four_formats_and_demotivational_frame() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src_mp4 = dir.path().join("src.mp4");
        // Generate a 2-second test video
        let status = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=30:duration=2",
                "-c:v",
                "mpeg4",
                "-q:v",
                "3",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&src_mp4)
            .status()
            .expect("ffmpeg testsrc");
        assert!(status.success());

        let media = crate::media::probe_media(&src_mp4, None, None, false).expect("probe");
        let avail = AvailableEncoders::detect();

        let mut cap = CaptionConfig::default();
        cap.mode = crate::caption::CaptionMode::OnContent;
        cap.poster_enabled = true;
        cap.poster_title = "MOTIVATION".to_string();
        cap.poster_subtitle = "If you want to generate memes, you must first try.".to_string();

        let mut fx = VideoEffect::new(1, crate::effects::EffectKind::Invert, 0.5, 1.5);
        fx.main_clip_only = false;

        let cancel = AtomicBool::new(false);
        for fmt in StillImageFormat::ALL {
            if !fmt.is_available(&avail) {
                continue;
            }
            let out_path = dir.path().join(format!("out.{}", fmt.extension()));
            let req = StillImageExportRequest {
                media: media.clone(),
                segments: vec![ClipSegment::from_media(1, media.clone())],
                timestamp_secs: 1.0,
                trim_start_secs: 0.0,
                trim_end_secs: 2.0,
                output_path: out_path.clone(),
                format: fmt,
                resolution: ResolutionPreset::Original,
                aspect_ratio: AspectRatioMode::Original,
                custom_aspect: None,
                aspect_fit: AspectFitMode::Pad,
                custom_width: None,
                custom_height: None,
                advanced: StillImageAdvancedSettings::from_preset(fmt, QualityPreset::High),
                web_optimize: false,
                target_size_mb: 1.0,
                target_size_allow_resize: true,
                subtitle_track_index: None,
                caption: cap.clone(),
                overlays: Vec::new(),
                effects: vec![fx.clone()],
                work_dir: dir.path().join(format!("work_{}", fmt.extension())),
            };
            let bytes = run_still_image_export(&req, &avail, &cancel, &|_| {})
                .unwrap_or_else(|e| panic!("{} export failed: {e}", fmt.label()));
            assert!(bytes > 200, "{} output too small ({bytes} bytes)", fmt.label());
            assert!(out_path.exists());
            if matches!(fmt, StillImageFormat::Png | StillImageFormat::Jpg) {
                let decoded = image::open(&out_path).expect("decode still image");
                // Demotivational poster frame MUST be larger than the 320x180 inner video!
                assert!(
                    decoded.width() > 320 && decoded.height() > 180,
                    "Demotivational frame must pad around the video ({}x{})",
                    decoded.width(),
                    decoded.height()
                );
            }
        }
    }

    #[test]
    fn still_image_export_rotates_overlay_by_degrees_not_radians() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src_mp4 = dir.path().join("black.mp4");
        let status = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=200x200:r=10:d=1",
                "-c:v",
                "mpeg4",
                "-q:v",
                "2",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&src_mp4)
            .status()
            .expect("ffmpeg black clip");
        assert!(status.success());

        let media = crate::media::probe_media(&src_mp4, None, None, false).expect("probe");
        // Wide horizontal bright-red bar (120x16), rotated 90 degrees -> should become a vertical bar!
        let bar = RgbaImage::from_pixel(120, 16, Rgba([255, 0, 0, 255]));
        let mut ov = ImageOverlay::from_rgba_image(1, "bar.png".to_string(), dir.path().join("bar.png"), bar);
        ov.pos_x = 0.5;
        ov.pos_y = 0.5;
        ov.scale = 0.6;
        ov.rotation_deg = 90.0;

        let req = StillImageExportRequest {
            media: media.clone(),
            segments: vec![ClipSegment::from_media(1, media)],
            timestamp_secs: 0.2,
            trim_start_secs: 0.0,
            trim_end_secs: 1.0,
            output_path: dir.path().join("rot.png"),
            format: StillImageFormat::Png,
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Pad,
            custom_width: None,
            custom_height: None,
            advanced: StillImageAdvancedSettings::from_preset(StillImageFormat::Png, QualityPreset::High),
            web_optimize: false,
            target_size_mb: 1.0,
            target_size_allow_resize: true,
            subtitle_track_index: None,
            caption: CaptionConfig::default(),
            overlays: vec![ov],
            effects: Vec::new(),
            work_dir: dir.path().join("work_rot"),
        };

        std::fs::create_dir_all(&req.work_dir).unwrap();
        let frame = render_composited_still_frame(&req).expect("composite rotated overlay");
        // At 90 degrees, (100, 65) is on the vertical bar -> bright red; (135, 100) is off the bar -> black!
        let on_vertical = frame.get_pixel(100, 65);
        let off_horizontal = frame.get_pixel(135, 100);
        assert!(
            on_vertical[0] > 200 && on_vertical[1] < 40,
            "Expected red pixel on 90-degree rotated vertical bar at (100,65), got {:?}",
            on_vertical
        );
        assert!(
            off_horizontal[0] < 40 && off_horizontal[1] < 40 && off_horizontal[2] < 40,
            "Expected black background at (135,100) off rotated bar, got {:?}",
            off_horizontal
        );
    }
}
