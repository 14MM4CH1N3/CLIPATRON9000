use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

use eframe::egui;
use gifski::progress::ProgressReporter;
use image::AnimationDecoder;
use imgref::ImgVec;
use rgb::RGBA8;
use serde::{Deserialize, Serialize};

use crate::caption::CaptionConfig;
use crate::export::{
    append_overlay_layer_filter, attach_overlay_layer_input, build_resize_filter,
    compute_target_video_size, extract_meaningful_ffmpeg_error, format_file_size,
    prepare_visual_layers, resolve_active_clip_slices, run_ffmpeg_with_progress, split_extra_args,
    ActiveClipSlice, AspectFitMode, AspectRatioMode, AvailableEncoders, ExportError, ExportEvent,
    ExportHandle, PreparedVisualLayers, QualityPreset, ResolutionPreset, TimedOverlayLayer,
};
use crate::media::{ClipSegment, MediaInfo};
use crate::overlay::ImageOverlay;
use crate::player::escape_ffmpeg_filter_path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnimFormat {
    Gif,
    WebP,
    Avif,
    Apng,
}

impl AnimFormat {
    pub const ALL: [AnimFormat; 4] = [
        AnimFormat::Gif,
        AnimFormat::WebP,
        AnimFormat::Avif,
        AnimFormat::Apng,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AnimFormat::Gif => "GIF (gifski)",
            AnimFormat::WebP => "Animated WebP",
            AnimFormat::Avif => "Animated AVIF",
            AnimFormat::Apng => "Animated PNG (APNG)",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            AnimFormat::Gif => "GIF",
            AnimFormat::WebP => "WebP",
            AnimFormat::Avif => "AVIF",
            AnimFormat::Apng => "APNG",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            AnimFormat::Gif => "gif",
            AnimFormat::WebP => "webp",
            AnimFormat::Avif => "avif",
            AnimFormat::Apng => "apng",
        }
    }

    pub fn max_fps(self) -> f64 {
        match self {
            AnimFormat::Gif => 50.0,
            AnimFormat::WebP | AnimFormat::Avif | AnimFormat::Apng => 60.0,
        }
    }

    pub fn is_available(self, avail: &AvailableEncoders) -> bool {
        match self {
            AnimFormat::Gif => true, // Built-in native Rust gifski crate!
            AnimFormat::WebP => avail.has("libwebp_anim"),
            AnimFormat::Avif => avail.has("libsvtav1") || avail.has("libaom-av1"),
            AnimFormat::Apng => avail.has("apng"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LoopMode {
    Infinite,
    Once,
    Count(u16),
}

impl LoopMode {
    pub fn label(self) -> String {
        match self {
            LoopMode::Infinite => "Infinite".to_string(),
            LoopMode::Once => "Play Once".to_string(),
            LoopMode::Count(n) => format!("{n}× Loop"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AlphaCropBox {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    pub src_w: u32,
    pub src_h: u32,
}

impl AlphaCropBox {
    pub fn is_trimmed(&self) -> bool {
        self.x > 0 || self.y > 0 || self.w < self.src_w || self.h < self.src_h
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnimAdvancedSettings {
    pub fps: f64,
    pub loop_mode: LoopMode,
    pub ping_pong: bool,
    pub trim_transparency: bool,

    // GIF (gifski)
    pub gif_quality: u8,
    pub gif_motion_quality: u8,
    pub gif_lossy_quality: u8,
    pub gif_fast: bool,
    pub gif_extra_effort: bool,

    // Animated WebP (libwebp_anim)
    pub webp_lossless: bool,
    pub webp_quality: u32,
    pub webp_compression_level: u32,
    pub webp_preset: String,

    // Animated AVIF (libsvtav1 / libaom-av1)
    pub avif_lossless: bool,
    pub avif_crf: u32,
    pub avif_preset: String,
    pub avif_pix_fmt: String,

    // APNG
    pub apng_lossless_rgb24: bool,
    pub apng_palette_colors: u32,
    pub apng_dither: String,
    pub apng_pred: String,
    pub apng_compression_level: u32,

    // Extra FFmpeg args (WebP / AVIF / APNG)
    pub extra_args: String,
}

impl AnimAdvancedSettings {
    pub fn from_preset(format: AnimFormat, quality: QualityPreset, default_fps: f64) -> Self {
        let clamped_fps = default_fps.clamp(1.0, format.max_fps());
        let (gif_q, gif_mq, gif_lq, gif_fast, gif_extra) = match quality {
            QualityPreset::Lossless => (100, 100, 100, false, true),
            QualityPreset::High => (90, 90, 90, false, false),
            QualityPreset::Medium => (75, 75, 75, false, false),
            QualityPreset::Low => (55, 50, 55, true, false),
        };
        let (webp_ll, webp_q, webp_comp) = match quality {
            QualityPreset::Lossless => (true, 100, 5),
            QualityPreset::High => (false, 88, 4),
            QualityPreset::Medium => (false, 75, 4),
            QualityPreset::Low => (false, 55, 3),
        };
        let (avif_ll, avif_crf, avif_preset) = match quality {
            QualityPreset::Lossless => (true, 0, "6"),
            QualityPreset::High => (false, 24, "6"),
            QualityPreset::Medium => (false, 34, "7"),
            QualityPreset::Low => (false, 44, "8"),
        };
        let (apng_ll, apng_colors, apng_pred, apng_comp) = match quality {
            QualityPreset::Lossless => (true, 256, "mixed", 9),
            QualityPreset::High => (false, 256, "mixed", 6),
            QualityPreset::Medium => (false, 128, "mixed", 6),
            QualityPreset::Low => (false, 64, "paeth", 5),
        };

        Self {
            fps: clamped_fps,
            loop_mode: LoopMode::Infinite,
            ping_pong: false,
            trim_transparency: false,
            gif_quality: gif_q,
            gif_motion_quality: gif_mq,
            gif_lossy_quality: gif_lq,
            gif_fast,
            gif_extra_effort: gif_extra,
            webp_lossless: webp_ll,
            webp_quality: webp_q,
            webp_compression_level: webp_comp,
            webp_preset: "default".to_string(),
            avif_lossless: avif_ll,
            avif_crf,
            avif_preset: avif_preset.to_string(),
            avif_pix_fmt: "yuv420p".to_string(),
            apng_lossless_rgb24: apng_ll,
            apng_palette_colors: apng_colors,
            apng_dither: "sierra2_4a".to_string(),
            apng_pred: apng_pred.to_string(),
            apng_compression_level: apng_comp,
            extra_args: String::new(),
        }
    }

    pub fn summary(&self, format: AnimFormat, avail: &AvailableEncoders) -> String {
        let mut parts = Vec::new();
        match format {
            AnimFormat::Gif => {
                parts.push("gifski (native)".to_string());
                parts.push(format!("Q {}", self.gif_quality));
                if self.gif_motion_quality != self.gif_quality {
                    parts.push(format!("motion {}", self.gif_motion_quality));
                }
                if self.gif_extra_effort {
                    parts.push("extra effort".to_string());
                } else if self.gif_fast {
                    parts.push("fast".to_string());
                }
            }
            AnimFormat::WebP => {
                parts.push("libwebp_anim".to_string());
                if self.webp_lossless {
                    parts.push("lossless".to_string());
                } else {
                    parts.push(format!("Q {}", self.webp_quality));
                }
                parts.push(format!("comp {}", self.webp_compression_level));
            }
            AnimFormat::Avif => {
                let enc = if avail.has("libsvtav1") {
                    "libsvtav1"
                } else if avail.has("libaom-av1") {
                    "libaom-av1"
                } else {
                    "unavailable"
                };
                parts.push(enc.to_string());
                if self.avif_lossless {
                    parts.push("lossless".to_string());
                } else {
                    parts.push(format!("CRF {}", self.avif_crf));
                }
                parts.push(format!("preset {}", self.avif_preset));
                parts.push(self.avif_pix_fmt.clone());
            }
            AnimFormat::Apng => {
                parts.push("apng".to_string());
                if self.apng_lossless_rgb24 {
                    parts.push("24-bit lossless".to_string());
                } else {
                    parts.push(format!("{} colors", self.apng_palette_colors));
                }
                parts.push(format!("pred {}", self.apng_pred));
            }
        }
        parts.push(format!("{:.0} fps", self.fps));
        if self.ping_pong {
            parts.push("ping-pong".to_string());
        }
        if self.trim_transparency {
            parts.push("trim alpha".to_string());
        }
        parts.join(" • ")
    }
}

#[derive(Debug, Clone)]
pub struct AnimExportRequest {
    pub media: MediaInfo,
    /// Optional multi-clip sequence played back-to-back. If empty, falls back to single `media`.
    pub segments: Vec<ClipSegment>,
    pub output_path: PathBuf,
    pub start_secs: f64,
    pub end_secs: f64,
    pub speed: f64,
    pub format: AnimFormat,
    pub advanced: AnimAdvancedSettings,
    pub resolution: ResolutionPreset,
    pub aspect_ratio: AspectRatioMode,
    pub custom_aspect: Option<f64>,
    pub aspect_fit: AspectFitMode,
    pub custom_width: Option<u32>,
    pub custom_height: Option<u32>,
    pub subtitle_track: Option<usize>,
    pub caption: CaptionConfig,
    pub overlays: Vec<ImageOverlay>,
    pub effects: Vec<crate::effects::VideoEffect>,
    pub speed_regions: Vec<crate::export::SpeedRegion>,
    pub target_size_mb: Option<f64>,
    pub allow_resolution_resize: bool,
}

pub fn start_anim_export(
    request: AnimExportRequest,
    avail: AvailableEncoders,
    work_dir: PathBuf,
    ctx: egui::Context,
) -> ExportHandle {
    let (tx, rx) = mpsc::channel();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel_flag);

    thread::spawn(move || {
        let send = |event: ExportEvent| {
            let _ = tx.send(event);
            ctx.request_repaint();
        };

        match run_anim_export_sync(&request, &avail, &work_dir, &worker_cancel, &send) {
            Ok((path, size_bytes)) => send(ExportEvent::Finished { path, size_bytes }),
            Err(ExportError::Cancelled) => {
                let _ = fs::remove_file(&request.output_path);
                send(ExportEvent::Cancelled);
            }
            Err(ExportError::Message(msg)) => {
                let _ = fs::remove_file(&request.output_path);
                send(ExportEvent::Failed(msg));
            }
        }
    });

    ExportHandle {
        cancel_flag,
        receiver: rx,
    }
}

pub(crate) fn run_anim_export_sync(
    req: &AnimExportRequest,
    avail: &AvailableEncoders,
    work_dir: &Path,
    cancel_flag: &Arc<AtomicBool>,
    send: &(impl Fn(ExportEvent) + Sync),
) -> Result<(PathBuf, u64), ExportError> {
    let is_image_seq = req.media.video_codec == "image_sequence";
    let clip_duration = req.end_secs - req.start_secs;
    if !clip_duration.is_finite() || clip_duration <= 0.01 {
        return Err(ExportError::Message(
            "Finish timestamp must be greater than Start timestamp.".to_string(),
        ));
    }

    if !req.format.is_available(avail) {
        return Err(ExportError::Message(format!(
            "{} encoder is not available in this FFmpeg build.",
            req.format.label()
        )));
    }

    let speed = req.speed.clamp(0.25, 16.0);
    let fps = if is_image_seq {
        (req.advanced.fps * speed).clamp(1.0, req.format.max_fps())
    } else {
        req.advanced.fps.clamp(1.0, req.format.max_fps())
    };
    let base_out_duration = if is_image_seq {
        clip_duration
    } else {
        crate::export::compute_output_duration_with_speed_regions(
            req.start_secs,
            req.end_secs,
            speed,
            &req.speed_regions,
        )
    };
    let total_out_duration = if req.advanced.ping_pong {
        base_out_duration * 2.0
    } else {
        base_out_duration
    };

    let alpha_crop = if req.advanced.trim_transparency {
        send(ExportEvent::Status(
            "Detecting transparency bounds...".to_string(),
        ));
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(ExportError::Cancelled);
        }
        detect_alpha_crop_for_media(&req.media, req.start_secs, req.end_secs, Some(cancel_flag))
            .filter(|b| b.is_trimmed())
    } else {
        None
    };

    let (eff_src_w, eff_src_h) = alpha_crop
        .map(|b| (b.w, b.h))
        .unwrap_or((req.media.width, req.media.height));

    let (base_out_w, base_out_h) = compute_target_video_size(
        eff_src_w,
        eff_src_h,
        req.resolution,
        req.aspect_ratio,
        req.custom_aspect,
        req.custom_width,
        req.custom_height,
    );

    let has_speed_regions = !is_image_seq
        && crate::export::has_active_speed_regions(
            req.start_secs,
            req.end_secs,
            speed,
            &req.speed_regions,
        );
    let comp_speed = if has_speed_regions { 1.0 } else { speed };

    let encode_pass = |pass_req: &AnimExportRequest,
                       pass_fps: f64,
                       pass_w: u32,
                       pass_h: u32,
                       pass_dir: &Path,
                       gif_palette_colors: Option<u32>|
     -> Result<u64, ExportError> {
        let layers = prepare_visual_layers(
            &pass_req.caption,
            &pass_req.overlays,
            pass_w,
            pass_h,
            pass_req.start_secs,
            pass_req.end_secs,
            comp_speed,
            pass_dir,
        )?;

        match pass_req.format {
            AnimFormat::Gif => {
                if let Some(max_colors) = gif_palette_colors {
                    let mut cmd = build_ffmpeg_compact_gif_command(
                        pass_req,
                        clip_duration,
                        speed,
                        pass_fps,
                        alpha_crop,
                        &layers,
                        max_colors,
                    )?;
                    let label = format!("Optimizing GIF ({max_colors}-color palette)");
                    send(ExportEvent::Status(format!("{label}...")));
                    run_ffmpeg_with_progress(
                        &mut cmd,
                        total_out_duration,
                        0.0,
                        1.0,
                        &label,
                        cancel_flag,
                        send,
                    )?;
                } else {
                    run_gifski_export(
                        pass_req,
                        clip_duration,
                        speed,
                        pass_fps,
                        total_out_duration,
                        alpha_crop,
                        &layers,
                        cancel_flag,
                        send,
                    )?;
                }
            }
            AnimFormat::WebP | AnimFormat::Avif | AnimFormat::Apng => {
                let mut cmd = build_ffmpeg_anim_command(
                    pass_req,
                    avail,
                    clip_duration,
                    speed,
                    pass_fps,
                    alpha_crop,
                    &layers,
                )?;
                let label = format!("Encoding {}", pass_req.format.short_name());
                send(ExportEvent::Status(format!("{label}...")));
                run_ffmpeg_with_progress(
                    &mut cmd,
                    total_out_duration,
                    0.0,
                    1.0,
                    &label,
                    cancel_flag,
                    send,
                )?;
            }
        }

        fs::metadata(&pass_req.output_path)
            .map(|m| m.len())
            .map_err(|err| {
                ExportError::Message(format!("Output file missing after export: {err}"))
            })
    };

    let even_dim = |v: f64| -> u32 { ((v.round() as u32).max(48)) & !1 };

    let mut size_bytes = if let Some(target_mb) =
        req.target_size_mb.filter(|&mb| mb.is_finite() && mb > 0.0)
    {
        let target_bytes = (target_mb * 1_000_000.0).max(5_000.0) as u64;
        let mut cur_req = req.clone();
        // When Target filesize is enabled, override manual Quality / Lossless settings automatically
        // (matching Video target-size behavior so Lossless never breaks target filesize!).
        match cur_req.format {
            AnimFormat::Gif => {
                cur_req.advanced.gif_extra_effort = false;
                cur_req.advanced.gif_fast = false;
                cur_req.advanced.gif_quality = 85;
                cur_req.advanced.gif_motion_quality = 80;
                cur_req.advanced.gif_lossy_quality = 80;
            }
            AnimFormat::WebP => {
                cur_req.advanced.webp_lossless = false;
                cur_req.advanced.webp_quality = 82;
                cur_req.advanced.webp_compression_level = 6;
            }
            AnimFormat::Avif => {
                cur_req.advanced.avif_lossless = false;
                cur_req.advanced.avif_crf = 30;
            }
            AnimFormat::Apng => {
                cur_req.advanced.apng_lossless_rgb24 = false;
                cur_req.advanced.apng_palette_colors = 256;
            }
        }

        let mut cur_fps = fps;
        let mut cur_scale: f64 = 1.0;

        // Smart Pass-0 dimension pre-estimate for GIF/APNG when resizing is allowed so huge
        // 1080p clips targeting small sizes don't waste time on a giant initial pass.
        if cur_req.allow_resolution_resize
            && matches!(cur_req.format, AnimFormat::Gif | AnimFormat::Apng)
        {
            let est_frames = (total_out_duration * cur_fps).max(1.0);
            let bytes_per_px_frame = if cur_req.format == AnimFormat::Gif {
                0.15
            } else {
                0.22
            };
            let est_bytes = (base_out_w as f64)
                * (base_out_h as f64)
                * est_frames
                * bytes_per_px_frame;
            if est_bytes > (target_bytes as f64) * 1.4 {
                cur_scale = (((target_bytes as f64) * 1.15) / est_bytes)
                    .sqrt()
                    .clamp(0.18, 1.0);
            }
        }

        let init_w = even_dim((base_out_w as f64) * cur_scale).min(base_out_w);
        let init_h = even_dim((base_out_h as f64) * cur_scale).min(base_out_h);
        let mut cur_size = encode_pass(&cur_req, cur_fps, init_w, init_h, work_dir, None)?;

        if cur_size > target_bytes {
            const MAX_ATTEMPTS: usize = 8;
            for attempt in 1..=MAX_ATTEMPTS {
                if cancel_flag.load(Ordering::Relaxed) {
                    return Err(ExportError::Cancelled);
                }
                let ratio = (target_bytes as f64) / (cur_size.max(1) as f64);
                let mut gif_palette_fallback: Option<u32> = None;

                // Step down quality smoothly proportional to overshoot, all the way down to 1 if needed.
                match cur_req.format {
                    AnimFormat::Gif => {
                        cur_req.advanced.gif_extra_effort = false;
                        let q_drop: u8 = if ratio < 0.35 {
                            30
                        } else if ratio < 0.65 {
                            22
                        } else {
                            15
                        };
                        cur_req.advanced.gif_quality =
                            cur_req.advanced.gif_quality.saturating_sub(q_drop).max(1);
                        cur_req.advanced.gif_motion_quality = cur_req
                            .advanced
                            .gif_motion_quality
                            .saturating_sub(q_drop)
                            .max(1);
                        cur_req.advanced.gif_lossy_quality = cur_req
                            .advanced
                            .gif_lossy_quality
                            .saturating_sub(q_drop)
                            .max(1);
                        // If gifski is already crushed low and still over target, switch to ultra-compact
                        // FFmpeg diff-palette GIF encoding (64 -> 32 -> 16 colors).
                        if (cur_req.advanced.gif_quality <= 10 && attempt >= 4)
                            || (!cur_req.allow_resolution_resize && attempt >= 3 && ratio < 0.75)
                        {
                            gif_palette_fallback = Some(match attempt {
                                0..=4 => 64,
                                5..=6 => 32,
                                _ => 16,
                            });
                        }
                    }
                    AnimFormat::WebP => {
                        cur_req.advanced.webp_lossless = false;
                        cur_req.advanced.webp_compression_level = 6;
                        let q_drop: u32 = if ratio < 0.4 { 26 } else { 18 };
                        cur_req.advanced.webp_quality =
                            cur_req.advanced.webp_quality.saturating_sub(q_drop).max(1);
                    }
                    AnimFormat::Avif => {
                        cur_req.advanced.avif_lossless = false;
                        let crf_step: u32 = if ratio < 0.4 { 10 } else { 6 };
                        cur_req.advanced.avif_crf = (cur_req.advanced.avif_crf + crf_step).min(63);
                    }
                    AnimFormat::Apng => {
                        cur_req.advanced.apng_lossless_rgb24 = false;
                        cur_req.advanced.apng_palette_colors = match attempt {
                            1 => cur_req.advanced.apng_palette_colors.min(128),
                            2 => cur_req.advanced.apng_palette_colors.min(64),
                            3 => cur_req.advanced.apng_palette_colors.min(32),
                            4 => cur_req.advanced.apng_palette_colors.min(16),
                            _ => cur_req.advanced.apng_palette_colors.min(8),
                        };
                    }
                }

                if cur_req.allow_resolution_resize && (ratio < 0.85 || attempt >= 2) {
                    let min_scale = (48.0 / (base_out_w.min(base_out_h).max(48) as f64)).min(1.0);
                    let step_scale = (ratio.sqrt() * 0.90).clamp(0.35, 0.92);
                    cur_scale = (cur_scale * step_scale).max(min_scale);
                }

                let min_fps = if cur_req.allow_resolution_resize {
                    4.0
                } else {
                    2.0
                };
                if cur_fps > min_fps && ((attempt >= 2 && ratio < 0.85) || (!cur_req.allow_resolution_resize && ratio < 0.92)) {
                    let fps_mul = if !cur_req.allow_resolution_resize && ratio < 0.5 {
                        0.60
                    } else {
                        0.75
                    };
                    cur_fps = (cur_fps * fps_mul).max(min_fps);
                }

                let pass_w = even_dim((base_out_w as f64) * cur_scale).min(base_out_w);
                let pass_h = even_dim((base_out_h as f64) * cur_scale).min(base_out_h);

                send(ExportEvent::Status(format!(
                    "Optimizing to fit {:.2} MB (was {}, pass {attempt}/{MAX_ATTEMPTS} @ {pass_w}×{pass_h}, {:.0} fps)...",
                    target_mb,
                    format_file_size(cur_size),
                    cur_fps
                )));

                let pass_dir = work_dir.join(format!("opt_{attempt}"));
                let new_size = encode_pass(
                    &cur_req,
                    cur_fps,
                    pass_w,
                    pass_h,
                    &pass_dir,
                    gif_palette_fallback,
                )?;
                let _ = fs::remove_dir_all(&pass_dir);
                cur_size = new_size;

                if cur_size <= target_bytes {
                    break;
                }
            }
        }
        cur_size
    } else {
        encode_pass(req, fps, base_out_w, base_out_h, work_dir, None)?
    };
    let _ = &mut size_bytes;

    send(ExportEvent::Progress(1.0));
    Ok((req.output_path.clone(), size_bytes))
}

fn attach_anim_source_inputs(
    cmd: &mut Command,
    req: &AnimExportRequest,
    clip_duration: f64,
    fps: f64,
) -> (Vec<ActiveClipSlice>, usize) {
    if req.media.video_codec == "image_sequence" {
        cmd.args(["-f", "concat", "-safe", "0"])
            .arg("-i")
            .arg(&req.media.path);
        let mut s = ClipSegment::from_media(1, req.media.clone());
        s.subtitle_track = req.subtitle_track;
        return (
            vec![ActiveClipSlice {
                seg: s,
                local_start: req.start_secs,
                local_dur: clip_duration,
            }],
            1,
        );
    }

    let slices = resolve_active_clip_slices(
        &req.segments,
        &req.media,
        None,
        req.subtitle_track,
        req.start_secs,
        req.end_secs,
    );
    let is_multi_or_still = slices.len() > 1 || slices[0].seg.is_still_image;
    let src_fps = fps.clamp(1.0, 60.0);
    if is_multi_or_still {
        for sl in &slices {
            if sl.seg.is_still_image {
                cmd.args([
                    "-loop",
                    "1",
                    "-framerate",
                    &format!("{src_fps:.4}"),
                    "-t",
                    &format!("{:.6}", sl.local_dur),
                ])
                .arg("-i")
                .arg(&sl.seg.media.path);
            } else if crate::media::is_animated_image_codec(&sl.seg.media.video_codec) {
                cmd.arg("-i").arg(&sl.seg.media.path);
            } else {
                let raw_dur = (sl.local_dur * sl.seg.effective_speed()).max(0.05);
                cmd.args(["-ss", &format!("{:.6}", sl.local_start)])
                    .args(["-t", &format!("{raw_dur:.6}")])
                    .arg("-i")
                    .arg(&sl.seg.media.path);
            }
        }
        let n = slices.len();
        (slices, n)
    } else {
        let sl0 = &slices[0];
        if !crate::media::is_animated_image_codec(&sl0.seg.media.video_codec) {
            cmd.args(["-ss", &format!("{:.6}", sl0.local_start)])
                .args(["-t", &format!("{:.6}", sl0.local_dur)]);
        }
        cmd.arg("-i").arg(&sl0.seg.media.path);
        (slices, 1)
    }
}

/// Build the shared video filter_complex that handles subtitles, speed, fps, optional alpha trim
/// crop, exact scale/aspect, multi-clip concat, optional overlays, optional top banner, and optional
/// ping-pong bounce -> `[vpre]`.
#[allow(clippy::too_many_arguments)]
fn build_anim_video_graph(
    req: &AnimExportRequest,
    slices: &[ActiveClipSlice],
    speed: f64,
    fps: f64,
    alpha_crop: Option<AlphaCropBox>,
    layers: &PreparedVisualLayers,
    banner_idx: Option<usize>,
    poster_idx: Option<(usize, u32, u32)>,
    overlay_inputs: &[(usize, &TimedOverlayLayer)],
) -> String {
    let is_image_seq = req.media.video_codec == "image_sequence";
    let speed_segs = crate::export::build_speed_segments(
        req.start_secs,
        req.end_secs,
        speed,
        &req.speed_regions,
    );
    let has_speed_regions = !is_image_seq
        && (speed_segs.len() > 1
            || (speed_segs.len() == 1 && (speed_segs[0].2 - speed).abs() > 0.001));
    let comp_speed = if has_speed_regions { 1.0 } else { speed };
    let speed_changed = (comp_speed - 1.0).abs() > 0.001;
    let min_seg_spd = speed_segs
        .iter()
        .map(|s| s.2)
        .fold(1.0_f64, f64::min)
        .max(0.05);
    // When slow-mo speed regions (<1.0x) are active, keep a higher working framerate before
    // the final speed-region split/concat so slow-mo zones + Shake stay smooth at full output FPS.
    let work_fps = if has_speed_regions && min_seg_spd < 0.999 {
        (fps / min_seg_spd).clamp(fps, 60.0)
    } else {
        fps
    };
    let is_multi_or_still = !is_image_seq
        && (slices.len() > 1
            || slices[0].seg.is_still_image
            || (slices[0].seg.effective_speed() - 1.0).abs() > 0.001);

    let resize_filter = build_resize_filter(
        layers.out_w,
        layers.out_h,
        req.aspect_ratio,
        req.aspect_fit,
        true,
    );
    let crop_then_resize = if let Some(c) = alpha_crop {
        format!("crop={}:{}:{}:{},{resize_filter}", c.w, c.h, c.x, c.y)
    } else {
        resize_filter.clone()
    };

    let mut parts: Vec<String> = Vec::new();

    if is_multi_or_still {
        let slice_resize = if req.aspect_ratio == AspectRatioMode::Original {
            format!(
                "scale={0}:{1}:force_original_aspect_ratio=decrease:flags=lanczos,pad={0}:{1}:(ow-iw)/2:(oh-ih)/2:color=0x00000000,setsar=1",
                layers.out_w, layers.out_h
            )
        } else {
            resize_filter
        };
        let mut seg_labels = Vec::with_capacity(slices.len());
        for (si, sl) in slices.iter().enumerate() {
            let lbl = format!("[sv{si}]");
            let sub = sl
                .seg
                .subtitle_track
                .and_then(|idx| sl.seg.media.subtitle_tracks.get(idx));
            let chain = match sub {
                Some(track) if track.is_bitmap_subtitle() => {
                    format!(
                        "[{si}:v:0][{si}:s:{}]overlay=eof_action=pass,setpts=PTS-STARTPTS,fps={work_fps:.4},{slice_resize},format=rgba,trim=duration={:.6},setpts=PTS-STARTPTS{lbl}",
                        track.track_index, sl.local_dur
                    )
                }
                Some(track) => {
                    let escaped = escape_ffmpeg_filter_path(&sl.seg.media.path);
                    let sub_f = format!("subtitles=filename={escaped}:si={}", track.track_index);
                    let mut f = Vec::new();
                    if sl.local_start > 0.0001 {
                        f.push(format!("setpts=PTS+{:.6}/TB", sl.local_start));
                    }
                    f.push(sub_f);
                    f.push("setpts=PTS-STARTPTS".to_string());
                    f.push(format!("fps={work_fps:.4}"));
                    f.push(slice_resize.clone());
                    f.push("format=rgba".to_string());
                    f.push(format!("trim=duration={:.6},setpts=PTS-STARTPTS", sl.local_dur));
                    format!("[{si}:v:0]{}{lbl}", f.join(","))
                }
                None => {
                    let mut f = Vec::new();
                    let seg_spd = sl.seg.effective_speed();
                    if !sl.seg.is_still_image
                        && crate::media::is_animated_image_codec(&sl.seg.media.video_codec)
                    {
                        let raw_dur = (sl.local_dur * seg_spd).max(0.05);
                        f.push(format!(
                            "trim=start={:.6}:duration={raw_dur:.6},setpts=PTS-STARTPTS",
                            sl.local_start
                        ));
                    }
                    if !sl.seg.is_still_image && (seg_spd - 1.0).abs() > 0.001 {
                        f.push(format!("setpts=(PTS-STARTPTS)/{seg_spd:.6}"));
                    } else {
                        f.push("setpts=PTS-STARTPTS".to_string());
                    }
                    f.push(format!("fps={work_fps:.4}"));
                    f.push(slice_resize.clone());
                    f.push("format=rgba".to_string());
                    f.push(format!("trim=duration={:.6},setpts=PTS-STARTPTS", sl.local_dur));
                    format!("[{si}:v:0]{}{lbl}", f.join(","))
                }
            };
            parts.push(chain);
            seg_labels.push(lbl);
        }
        if seg_labels.len() == 1 {
            if speed_changed {
                parts.push(format!(
                    "{}setpts=(PTS-STARTPTS)/{speed:.6},fps={fps:.4}[vbase]",
                    seg_labels[0]
                ));
            } else {
                parts.push(format!("{}null[vbase]", seg_labels[0]));
            }
        } else {
            let mut cat = format!(
                "{}concat=n={}:v=1:a=0",
                seg_labels.join(""),
                seg_labels.len()
            );
            if speed_changed {
                cat.push_str(&format!(",setpts=(PTS-STARTPTS)/{speed:.6},fps={fps:.4}"));
            }
            cat.push_str("[vbase]");
            parts.push(cat);
        }
    } else {
        let sl0 = &slices[0];
        let selected_sub = sl0
            .seg
            .subtitle_track
            .and_then(|idx| sl0.seg.media.subtitle_tracks.get(idx));

        let base_chain = match selected_sub {
            Some(track) if track.is_bitmap_subtitle() => {
                let mut c = format!("[0:v:0][0:s:{}]overlay=eof_action=pass", track.track_index);
                if speed_changed {
                    c.push_str(&format!(",setpts=(PTS-STARTPTS)/{speed:.6}"));
                }
                c.push_str(&format!(",fps={work_fps:.4},{crop_then_resize}[vbase]"));
                c
            }
            Some(track) => {
                let escaped = escape_ffmpeg_filter_path(&sl0.seg.media.path);
                let sub_filter = format!("subtitles=filename={escaped}:si={}", track.track_index);
                let mut f = Vec::new();
                if sl0.local_start > 0.0001 {
                    f.push(format!("setpts=PTS+{:.6}/TB", sl0.local_start));
                }
                f.push(sub_filter);
                if speed_changed {
                    f.push(format!("setpts=(PTS-STARTPTS)/{speed:.6}"));
                } else if sl0.local_start > 0.0001 {
                    f.push("setpts=PTS-STARTPTS".to_string());
                }
                f.push(format!("fps={work_fps:.4}"));
                f.push(crop_then_resize);
                format!("[0:v:0]{}[vbase]", f.join(","))
            }
            None => {
                let mut f = Vec::new();
                if !is_image_seq && crate::media::is_animated_image_codec(&sl0.seg.media.video_codec)
                {
                    f.push(format!(
                        "trim=start={:.6}:duration={:.6},setpts=PTS-STARTPTS",
                        sl0.local_start, sl0.local_dur
                    ));
                }
                if !is_image_seq && speed_changed {
                    f.push(format!("setpts=(PTS-STARTPTS)/{speed:.6}"));
                } else if !is_image_seq
                    && !crate::media::is_animated_image_codec(&sl0.seg.media.video_codec)
                {
                    f.push("setpts=PTS-STARTPTS".to_string());
                }
                f.push(format!("fps={work_fps:.4}"));
                f.push(crop_then_resize);
                format!("[0:v:0]{}[vbase]", f.join(","))
            }
        };
        parts.push(base_chain);
    }

    let mut cur = "[vbase]".to_string();
    let effect_filters = crate::effects::compile_effects_ffmpeg_filters(
        &req.effects,
        req.start_secs,
        req.end_secs,
        comp_speed,
        layers.out_w,
        layers.out_h,
    );
    if !effect_filters.is_empty() {
        parts.push(format!("{cur}{}[vfx]", effect_filters.join(",")));
        cur = "[vfx]".to_string();
    }

    let mut has_anim_ov = false;
    for (k, (ov_idx, layer)) in overlay_inputs.iter().enumerate() {
        if layer.is_animated() {
            has_anim_ov = true;
        }
        cur = append_overlay_layer_filter(&mut parts, &cur, *ov_idx, k, layer);
    }
    if let Some(ban_idx) = banner_idx {
        let stack_expr = match req.caption.banner_position {
            crate::caption::BannerPosition::Above => "[cap][vb]vstack=inputs=2:shortest=1[vcap]",
            crate::caption::BannerPosition::Below => "[vb][cap]vstack=inputs=2:shortest=1[vcap]",
            crate::caption::BannerPosition::Left => "[cap][vb]hstack=inputs=2:shortest=1[vcap]",
            crate::caption::BannerPosition::Right => "[vb][cap]hstack=inputs=2:shortest=1[vcap]",
        };
        parts.push(format!(
            "[{ban_idx}:v]format=rgba[cap];{cur}format=rgba[vb];{stack_expr}"
        ));
        cur = "[vcap]".to_string();
    }
    if let Some((p_idx, vx, vy)) = poster_idx {
        parts.push(format!(
            "[{p_idx}:v]format=rgba[poster];{cur}format=rgba[vinner];[poster][vinner]overlay=x={vx}:y={vy}:shortest=1[vposter]"
        ));
        cur = "[vposter]".to_string();
    }
    let post_fx = crate::effects::compile_post_composite_effects_ffmpeg_filters(
        &req.effects,
        req.start_secs,
        req.end_secs,
        comp_speed,
        layers.final_w,
        layers.final_h,
    );
    if !post_fx.is_empty() {
        parts.push(format!("{cur}{}[vpostfx]", post_fx.join(",")));
        cur = "[vpostfx]".to_string();
    }

    // Apply unified timed Speed Regions AFTER all overlays, captions & effects so every layer
    // speeds up and slows down together in lockstep with live preview!
    if has_speed_regions {
        let k = speed_segs.len();
        let split_outs: Vec<String> = (0..k).map(|i| format!("[asv{i}]")).collect();
        parts.push(format!("{cur}split={k}{}", split_outs.join("")));
        let mut cat_ins = Vec::with_capacity(k);
        for (i, &(s0, s1, seg_spd)) in speed_segs.iter().enumerate() {
            let rel_s = (s0 - req.start_secs).max(0.0);
            let rel_e = (s1 - req.start_secs).max(rel_s + 0.005);
            let out_lbl = format!("[asvo{i}]");
            parts.push(format!(
                "[asv{i}]trim=start={rel_s:.6}:end={rel_e:.6},setpts=(PTS-STARTPTS)/{seg_spd:.6},fps={fps:.4},setpts=PTS-STARTPTS{out_lbl}"
            ));
            cat_ins.push(out_lbl);
        }
        parts.push(format!(
            "{}concat=n={k}:v=1:a=0,fps={fps:.4}[vspd]",
            cat_ins.join("")
        ));
        cur = "[vspd]".to_string();
    }

    // Re-lock clean CFR after animated/video overlays so AVIF (SVT-AV1) and WebP/APNG
    // never inherit mismatched timebases or VFR timestamps.
    if has_anim_ov && !has_speed_regions {
        parts.push(format!("{cur}fps={fps:.4}[vcfr]"));
        cur = "[vcfr]".to_string();
    }

    if req.advanced.ping_pong {
        parts.push(format!(
            "{cur}split[vfwd][vrevsrc];[vrevsrc]reverse,trim=start_frame=1,setpts=PTS-STARTPTS[vrev];[vfwd][vrev]concat=n=2:v=1:a=0[vpre]"
        ));
    } else {
        parts.push(format!("{cur}null[vpre]"));
    }

    parts.join(";")
}

fn attach_visual_layer_inputs<'a>(
    cmd: &mut Command,
    start_input_idx: usize,
    layers: &'a PreparedVisualLayers,
) -> (Option<usize>, Option<(usize, u32, u32)>, Vec<(usize, &'a TimedOverlayLayer)>) {
    let mut next_input: usize = start_input_idx;
    let banner_idx = if let Some(banner_path) = &layers.banner_png {
        cmd.args(["-loop", "1"]).arg("-i").arg(banner_path);
        let idx = next_input;
        next_input += 1;
        Some(idx)
    } else {
        None
    };
    let poster_idx = if let Some((poster_path, vx, vy)) = &layers.poster_png {
        cmd.args(["-loop", "1"]).arg("-i").arg(poster_path);
        let idx = next_input;
        next_input += 1;
        Some((idx, *vx, *vy))
    } else {
        None
    };
    let mut overlay_inputs = Vec::new();
    for layer in &layers.overlay_layers {
        attach_overlay_layer_input(cmd, layer);
        let idx = next_input;
        next_input += 1;
        overlay_inputs.push((idx, layer));
    }
    (banner_idx, poster_idx, overlay_inputs)
}

struct GifskiProgress<'a, F: Fn(ExportEvent) + Sync> {
    written_frames: usize,
    estimated_total_frames: usize,
    written_bytes: u64,
    cancel_flag: &'a AtomicBool,
    send: &'a F,
}

impl<F: Fn(ExportEvent) + Sync> ProgressReporter for GifskiProgress<'_, F> {
    fn increase(&mut self) -> bool {
        if self.cancel_flag.load(Ordering::Relaxed) {
            return false;
        }
        self.written_frames += 1;
        let ratio = if self.estimated_total_frames > 0 {
            (self.written_frames as f32 / self.estimated_total_frames as f32).clamp(0.0, 0.99)
        } else {
            0.0
        };
        (self.send)(ExportEvent::Progress(ratio));
        let size_note = if self.written_bytes > 0 {
            format!("  •  {}", format_file_size(self.written_bytes))
        } else {
            String::new()
        };
        (self.send)(ExportEvent::Status(format!(
            "Encoding GIF (gifski)... {:.0}%{size_note}",
            ratio * 100.0
        )));
        true
    }

    fn written_bytes(&mut self, current_file_size_in_bytes: u64) {
        self.written_bytes = current_file_size_in_bytes;
    }
}

#[allow(clippy::too_many_arguments)]
fn run_gifski_export(
    req: &AnimExportRequest,
    clip_duration: f64,
    speed: f64,
    fps: f64,
    total_out_duration: f64,
    alpha_crop: Option<AlphaCropBox>,
    layers: &PreparedVisualLayers,
    cancel_flag: &Arc<AtomicBool>,
    send: &(impl Fn(ExportEvent) + Sync),
) -> Result<(), ExportError> {
    send(ExportEvent::Status("Encoding GIF (gifski)...".to_string()));

    let repeat = match req.advanced.loop_mode {
        LoopMode::Infinite => gifski::Repeat::Infinite,
        LoopMode::Once => gifski::Repeat::Finite(0),
        LoopMode::Count(n) => gifski::Repeat::Finite(n.saturating_sub(1)),
    };

    let settings = gifski::Settings {
        width: Some(layers.final_w),
        height: Some(layers.final_h),
        quality: req.advanced.gif_quality.clamp(1, 100),
        fast: req.advanced.gif_fast,
        repeat,
    };

    let (collector, mut writer) = gifski::new(settings)
        .map_err(|err| ExportError::Message(format!("Failed to initialize gifski: {err}")))?;
    #[allow(deprecated)]
    {
        writer.set_extra_effort(req.advanced.gif_extra_effort);
        writer.set_motion_quality(req.advanced.gif_motion_quality.clamp(1, 100));
        writer.set_lossy_quality(req.advanced.gif_lossy_quality.clamp(1, 100));
    }

    // Spawn FFmpeg frame decoder piping raw RGBA directly into memory (zero temp PNGs!)
    let mut cmd = crate::platform::tool_command("ffmpeg");
    cmd.args(["-v", "error", "-nostdin"]);
    let (slices, next_in) = attach_anim_source_inputs(&mut cmd, req, clip_duration, fps);
    let (banner_idx, poster_idx, overlay_inputs) = attach_visual_layer_inputs(&mut cmd, next_in, layers);
    let graph = build_anim_video_graph(
        req,
        &slices,
        speed,
        fps,
        alpha_crop,
        layers,
        banner_idx,
        poster_idx,
        &overlay_inputs,
    );
    cmd.args([
        "-filter_complex",
        &graph,
        "-map",
        "[vpre]",
        "-an",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "pipe:1",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|err| ExportError::Message(format!("Failed to start ffmpeg for GIF: {err}")))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| ExportError::Message("Failed to open ffmpeg RGBA pipe.".to_string()))?;
    let stderr = child.stderr.take();

    let captured_stderr = Arc::new(Mutex::new(String::new()));
    let stderr_thread = {
        let captured = Arc::clone(&captured_stderr);
        thread::spawn(move || {
            if let Some(mut s) = stderr {
                let mut buf = String::new();
                let _ = s.read_to_string(&mut buf);
                if let Ok(mut g) = captured.lock() {
                    *g = buf;
                }
            }
        })
    };

    let out_file = File::create(&req.output_path)
        .map_err(|err| ExportError::Message(format!("Could not create output GIF: {err}")))?;
    let buf_writer = BufWriter::new(out_file);

    let frame_w = layers.final_w as usize;
    let frame_h = layers.final_h as usize;
    let frame_bytes = frame_w * frame_h * 4;
    let est_frames = (total_out_duration * fps).round().max(1.0) as usize;

    let mut feed_error: Option<ExportError> = None;
    let mut write_error: Option<ExportError> = None;

    thread::scope(|scope| {
        let cancel_ref = Arc::clone(cancel_flag);
        let feeder = scope.spawn(move || -> Result<usize, ExportError> {
            let mut frame_idx: usize = 0;
            loop {
                if cancel_ref.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    let _ = child.wait();
                    drop(collector);
                    return Err(ExportError::Cancelled);
                }

                let mut raw = vec![0u8; frame_bytes];
                if !read_full_frame(&mut stdout, &mut raw) {
                    break;
                }

                let pixels: Vec<RGBA8> = raw
                    .chunks_exact(4)
                    .map(|c| RGBA8::new(c[0], c[1], c[2], c[3]))
                    .collect();
                let img = ImgVec::new(pixels, frame_w, frame_h);
                let pts = (frame_idx as f64) / fps;

                if let Err(err) = collector.add_frame_rgba(frame_idx, img, pts) {
                    let _ = child.kill();
                    let _ = child.wait();
                    if cancel_ref.load(Ordering::Relaxed) {
                        return Err(ExportError::Cancelled);
                    }
                    return Err(ExportError::Message(format!("gifski frame error: {err}")));
                }
                frame_idx += 1;
            }

            let status = child
                .wait()
                .map_err(|err| ExportError::Message(format!("ffmpeg wait error: {err}")))?;
            drop(collector);

            if cancel_ref.load(Ordering::Relaxed) {
                return Err(ExportError::Cancelled);
            }
            if !status.success() && frame_idx == 0 {
                return Err(ExportError::Message("ffmpeg failed decoding GIF frames.".to_string()));
            }
            if frame_idx == 0 {
                return Err(ExportError::Message(
                    "No video frames were decoded for GIF export.".to_string(),
                ));
            }
            Ok(frame_idx)
        });

        let mut reporter = GifskiProgress {
            written_frames: 0,
            estimated_total_frames: est_frames,
            written_bytes: 0,
            cancel_flag,
            send,
        };
        if let Err(err) = writer.write(buf_writer, &mut reporter) {
            if cancel_flag.load(Ordering::Relaxed) {
                write_error = Some(ExportError::Cancelled);
            } else {
                write_error = Some(ExportError::Message(format!("gifski write error: {err}")));
            }
        }

        match feeder.join() {
            Ok(Ok(_)) => {}
            Ok(Err(err)) => feed_error = Some(err),
            Err(_) => {
                feed_error = Some(ExportError::Message(
                    "GIF frame feeder thread panicked.".to_string(),
                ))
            }
        }
    });

    let _ = stderr_thread.join();

    if cancel_flag.load(Ordering::Relaxed) {
        return Err(ExportError::Cancelled);
    }
    if let Some(err) = feed_error {
        if let Ok(stderr_text) = captured_stderr.lock() {
            let detail = extract_meaningful_ffmpeg_error(&stderr_text);
            if detail != "FFmpeg export failed." {
                return Err(ExportError::Message(detail));
            }
        }
        return Err(err);
    }
    if let Some(err) = write_error {
        return Err(err);
    }

    Ok(())
}

fn read_full_frame(reader: &mut impl Read, buf: &mut [u8]) -> bool {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) | Err(_) => return false,
            Ok(n) => filled += n,
        }
    }
    true
}

fn build_ffmpeg_compact_gif_command(
    req: &AnimExportRequest,
    clip_duration: f64,
    speed: f64,
    fps: f64,
    alpha_crop: Option<AlphaCropBox>,
    layers: &PreparedVisualLayers,
    max_colors: u32,
) -> Result<Command, ExportError> {
    let mut cmd = crate::platform::tool_command("ffmpeg");
    cmd.args(["-y", "-v", "error", "-nostdin", "-nostats", "-progress", "pipe:1"]);
    let (slices, next_in) = attach_anim_source_inputs(&mut cmd, req, clip_duration, fps);
    let (banner_idx, poster_idx, overlay_inputs) =
        attach_visual_layer_inputs(&mut cmd, next_in, layers);
    let base_graph = build_anim_video_graph(
        req,
        &slices,
        speed,
        fps,
        alpha_crop,
        layers,
        banner_idx,
        poster_idx,
        &overlay_inputs,
    );
    let colors = max_colors.clamp(8, 256);
    let graph = format!(
        "{base_graph};[vpre]split[ga][gb];[ga]palettegen=max_colors={colors}:stats_mode=diff[pal];[gb][pal]paletteuse=dither=none:diff_mode=rectangle[gout]"
    );
    let loop_val = match req.advanced.loop_mode {
        LoopMode::Infinite => "0".to_string(),
        LoopMode::Once => "-1".to_string(),
        LoopMode::Count(n) => n.saturating_sub(1).to_string(),
    };
    cmd.args([
        "-filter_complex",
        &graph,
        "-map",
        "[gout]",
        "-an",
        "-loop",
        &loop_val,
        "-f",
        "gif",
    ])
    .arg(&req.output_path);
    Ok(cmd)
}

fn build_ffmpeg_anim_command(
    req: &AnimExportRequest,
    avail: &AvailableEncoders,
    clip_duration: f64,
    speed: f64,
    fps: f64,
    alpha_crop: Option<AlphaCropBox>,
    layers: &PreparedVisualLayers,
) -> Result<Command, ExportError> {
    let mut cmd = crate::platform::tool_command("ffmpeg");
    // libwebp_anim buffers all frames until EOF before emitting any muxer packets, so `-progress`
    // stays silent until 100%. Use `-v info` + `showinfo` on WebP so `run_ffmpeg_with_progress`
    // streams smooth real-time frame progress!
    let log_level = if req.format == AnimFormat::WebP {
        "info"
    } else {
        "error"
    };
    cmd.args([
        "-y",
        "-v",
        log_level,
        "-nostdin",
        "-nostats",
        "-progress",
        "pipe:1",
    ]);
    let (slices, next_in) = attach_anim_source_inputs(&mut cmd, req, clip_duration, fps);
    let (banner_idx, poster_idx, overlay_inputs) = attach_visual_layer_inputs(&mut cmd, next_in, layers);
    let base_graph = build_anim_video_graph(
        req,
        &slices,
        speed,
        fps,
        alpha_crop,
        layers,
        banner_idx,
        poster_idx,
        &overlay_inputs,
    );
    let adv = &req.advanced;

    match req.format {
        AnimFormat::WebP => {
            let webp_graph = format!("{base_graph};[vpre]showinfo[vwebp]");
            cmd.args(["-filter_complex", &webp_graph, "-map", "[vwebp]", "-an"]);
            if adv.webp_lossless {
                // Force BGRA (RGB + alpha) so libwebp_anim performs true bit-exact lossless coding
                // instead of silently converting through lossy 4:2:0 YUVA chroma subsampling.
                cmd.args(["-pix_fmt", "bgra"]);
            } else {
                cmd.args(["-pix_fmt", "yuva420p"]);
            }
            cmd.args(["-c:v", "libwebp_anim"]);
            cmd.args(["-lossless", if adv.webp_lossless { "1" } else { "0" }]);
            let webp_q_str = if adv.webp_lossless {
                "100".to_string()
            } else {
                adv.webp_quality.min(100).to_string()
            };
            cmd.args(["-quality", &webp_q_str]);
            cmd.args([
                "-compression_level",
                &adv.webp_compression_level.min(6).to_string(),
            ]);
            if !adv.webp_lossless && !adv.webp_preset.trim().is_empty() {
                cmd.args(["-preset", adv.webp_preset.trim()]);
            }
            let loop_val: u16 = match adv.loop_mode {
                LoopMode::Infinite => 0,
                LoopMode::Once => 1,
                LoopMode::Count(n) => n.max(1),
            };
            cmd.args(["-loop", &loop_val.to_string()]);
            for tok in split_extra_args(&adv.extra_args) {
                cmd.arg(tok);
            }
            cmd.args(["-f", "webp"]).arg(&req.output_path);
        }
        AnimFormat::Avif => {
            cmd.args(["-filter_complex", &base_graph, "-map", "[vpre]", "-an"]);
            let encoder = if adv.avif_lossless && avail.has("libaom-av1") {
                "libaom-av1"
            } else if avail.has("libsvtav1") {
                "libsvtav1"
            } else if avail.has("libaom-av1") {
                "libaom-av1"
            } else {
                return Err(ExportError::Message(
                    "No AV1 encoder (libsvtav1 / libaom-av1) available for AVIF.".to_string(),
                ));
            };
            cmd.args(["-c:v", encoder]);
            if encoder == "libsvtav1" {
                if adv.avif_lossless {
                    cmd.args(["-svtav1-params", "lossless=1"]);
                } else {
                    cmd.args(["-crf", &adv.avif_crf.min(63).to_string()]);
                }
                let preset = if adv.avif_preset.trim().is_empty() {
                    "6"
                } else {
                    adv.avif_preset.trim()
                };
                cmd.args(["-preset", preset]);
            } else {
                if adv.avif_lossless {
                    cmd.args(["-lossless", "1", "-crf", "0", "-b:v", "0", "-cpu-used", "6"]);
                } else {
                    cmd.args([
                        "-crf",
                        &adv.avif_crf.min(63).to_string(),
                        "-b:v",
                        "0",
                        "-cpu-used",
                        "6",
                    ]);
                }
            }
            let pix_fmt = if adv.avif_lossless && encoder == "libaom-av1" {
                "gbrp"
            } else if adv.avif_lossless {
                "yuv444p"
            } else if adv.avif_pix_fmt.trim().is_empty() {
                "yuv420p"
            } else {
                adv.avif_pix_fmt.trim()
            };
            cmd.args(["-pix_fmt", pix_fmt]);
            let loop_val: u16 = match adv.loop_mode {
                LoopMode::Infinite => 0,
                LoopMode::Once => 1,
                LoopMode::Count(n) => n.max(1),
            };
            cmd.args(["-loop", &loop_val.to_string()]);
            for tok in split_extra_args(&adv.extra_args) {
                cmd.arg(tok);
            }
            cmd.args(["-f", "avif"]).arg(&req.output_path);
        }
        AnimFormat::Apng => {
            if adv.apng_lossless_rgb24 {
                cmd.args(["-filter_complex", &base_graph, "-map", "[vpre]", "-an"]);
                cmd.args(["-pix_fmt", "rgba"]);
            } else {
                let colors = adv.apng_palette_colors.clamp(16, 256);
                let dither = if adv.apng_dither.trim().is_empty() {
                    "sierra2_4a"
                } else {
                    adv.apng_dither.trim()
                };
                let pal_graph = format!(
                    "{base_graph};[vpre]split[p0][p1];[p0]palettegen=max_colors={colors}:stats_mode=diff[pal];[p1][pal]paletteuse=dither={dither}:diff_mode=rectangle[vout]"
                );
                cmd.args(["-filter_complex", &pal_graph, "-map", "[vout]", "-an"]);
            }
            cmd.args(["-c:v", "apng"]);
            let pred = if adv.apng_pred.trim().is_empty() {
                "mixed"
            } else {
                adv.apng_pred.trim()
            };
            cmd.args(["-pred", pred]);
            cmd.args([
                "-compression_level",
                &adv.apng_compression_level.min(9).to_string(),
            ]);
            let plays: u16 = match adv.loop_mode {
                LoopMode::Infinite => 0,
                LoopMode::Once => 1,
                LoopMode::Count(n) => n.max(1),
            };
            cmd.args(["-plays", &plays.to_string()]);
            for tok in split_extra_args(&adv.extra_args) {
                cmd.arg(tok);
            }
            cmd.args(["-f", "apng"]).arg(&req.output_path);
        }
        AnimFormat::Gif => unreachable!("GIF is encoded natively via gifski"),
    }

    Ok(cmd)
}

/// Alpha threshold (`> 2` out of 255) used to distinguish visible pixels from transparent margin.
const ALPHA_VISIBLE_THRESHOLD: u8 = 2;

/// Update running union bounding box from one RGBA frame. Returns `true` if the bounding box now
/// covers the full frame (allowing immediate early exit!).
pub(crate) fn update_alpha_bounds(
    rgba: &[u8],
    w: u32,
    h: u32,
    min_x: &mut u32,
    min_y: &mut u32,
    max_x: &mut u32,
    max_y: &mut u32,
    found_any: &mut bool,
) -> bool {
    let w_usize = w as usize;
    let h_usize = h as usize;
    if w == 0 || h == 0 || rgba.len() < w_usize * h_usize * 4 {
        return false;
    }

    for y in 0..h_usize {
        let row = &rgba[y * w_usize * 4..(y + 1) * w_usize * 4];
        let y32 = y as u32;
        let row_inside_y = *found_any && y32 >= *min_y && y32 <= *max_y;

        if !row_inside_y {
            // Find leftmost and rightmost visible pixel in this row
            let mut left = None;
            for x in 0..w_usize {
                if row[x * 4 + 3] > ALPHA_VISIBLE_THRESHOLD {
                    left = Some(x as u32);
                    break;
                }
            }
            if let Some(lx) = left {
                let mut rx = lx;
                for x in (lx as usize..w_usize).rev() {
                    if row[x * 4 + 3] > ALPHA_VISIBLE_THRESHOLD {
                        rx = x as u32;
                        break;
                    }
                }
                if !*found_any {
                    *found_any = true;
                    *min_x = lx;
                    *max_x = rx;
                    *min_y = y32;
                    *max_y = y32;
                } else {
                    if lx < *min_x {
                        *min_x = lx;
                    }
                    if rx > *max_x {
                        *max_x = rx;
                    }
                    if y32 < *min_y {
                        *min_y = y32;
                    }
                    if y32 > *max_y {
                        *max_y = y32;
                    }
                }
            }
        } else {
            // Only need to expand horizontally outside [*min_x, *max_x]
            if *min_x > 0 {
                for x in 0..(*min_x as usize) {
                    if row[x * 4 + 3] > ALPHA_VISIBLE_THRESHOLD {
                        *min_x = x as u32;
                        break;
                    }
                }
            }
            if *max_x + 1 < w {
                for x in ((*max_x as usize + 1)..w_usize).rev() {
                    if row[x * 4 + 3] > ALPHA_VISIBLE_THRESHOLD {
                        *max_x = x as u32;
                        break;
                    }
                }
            }
        }

        if *found_any && *min_x == 0 && *min_y == 0 && *max_x + 1 == w && *max_y + 1 == h {
            return true;
        }
    }

    *found_any && *min_x == 0 && *min_y == 0 && *max_x + 1 == w && *max_y + 1 == h
}

pub(crate) fn finalize_alpha_crop_box(
    found_any: bool,
    min_x: u32,
    min_y: u32,
    max_x: u32,
    max_y: u32,
    src_w: u32,
    src_h: u32,
) -> Option<AlphaCropBox> {
    if !found_any || src_w < 2 || src_h < 2 || max_x < min_x || max_y < min_y {
        return None;
    }
    let mut x = min_x;
    let mut y = min_y;
    let mut w = (max_x - min_x + 1).max(2).min(src_w);
    let mut h = (max_y - min_y + 1).max(2).min(src_h);
    if x + w > src_w {
        x = src_w - w;
    }
    if y + h > src_h {
        y = src_h - h;
    }
    // Align odd crop dimensions to even within source bounds so codecs like AVIF / scale stay crisp.
    if w % 2 == 1 && w < src_w {
        if x + w < src_w {
            w += 1;
        } else if x > 0 {
            x -= 1;
            w += 1;
        }
    }
    if h % 2 == 1 && h < src_h {
        if y + h < src_h {
            h += 1;
        } else if y > 0 {
            y -= 1;
            h += 1;
        }
    }
    Some(AlphaCropBox {
        x,
        y,
        w,
        h,
        src_w,
        src_h,
    })
}

/// Detect the union non-transparent crop box across a list of image files.
/// Pass `max_samples: None` to scan every frame (used during export), or `Some(n)` for fast UI preview.
pub fn detect_alpha_crop_for_image_files(
    frames: &[PathBuf],
    max_samples: Option<usize>,
) -> Option<AlphaCropBox> {
    if frames.is_empty() {
        return None;
    }

    let indices: Vec<usize> = match max_samples {
        Some(limit) if frames.len() > limit && limit >= 2 => (0..limit)
            .map(|i| i * (frames.len() - 1) / (limit - 1))
            .collect(),
        _ => (0..frames.len()).collect(),
    };

    let mut src_w = 0u32;
    let mut src_h = 0u32;
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found_any = false;

    for idx in indices {
        let Ok(img) = image::open(&frames[idx]) else {
            continue;
        };
        if !img.color().has_alpha() {
            // An opaque frame fills the entire canvas -> no transparent border to trim.
            return None;
        }
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        if src_w == 0 {
            src_w = w;
            src_h = h;
        } else if w != src_w || h != src_h {
            // Mixed frame dimensions: skip auto-crop to avoid mismatched coordinates.
            return None;
        }
        if update_alpha_bounds(
            rgba.as_raw(),
            w,
            h,
            &mut min_x,
            &mut min_y,
            &mut max_x,
            &mut max_y,
            &mut found_any,
        ) {
            return None;
        }
    }

    finalize_alpha_crop_box(found_any, min_x, min_y, max_x, max_y, src_w, src_h)
}

/// Pure-Rust union alpha bounding box detector for animated GIF or WebP files.
pub fn detect_alpha_crop_for_gif_or_webp(path: &Path) -> Option<AlphaCropBox> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);

    let mut src_w = 0u32;
    let mut src_h = 0u32;
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found_any = false;

    let mut scan_frames = |frames: image::Frames<'_>| -> Option<bool> {
        for frame in frames {
            let frame = frame.ok()?;
            let buf = frame.into_buffer();
            let (w, h) = buf.dimensions();
            if src_w == 0 {
                src_w = w;
                src_h = h;
            }
            if update_alpha_bounds(
                buf.as_raw(),
                w,
                h,
                &mut min_x,
                &mut min_y,
                &mut max_x,
                &mut max_y,
                &mut found_any,
            ) {
                return Some(true);
            }
        }
        Some(false)
    };

    let hit_full = match ext.as_str() {
        "gif" => {
            let decoder = image::codecs::gif::GifDecoder::new(reader).ok()?;
            scan_frames(decoder.into_frames())?
        }
        "webp" => {
            let decoder = image::codecs::webp::WebPDecoder::new(reader).ok()?;
            if !decoder.has_animation() {
                drop(decoder);
                return detect_alpha_crop_for_image_files(&[path.to_path_buf()], None);
            }
            scan_frames(decoder.into_frames())?
        }
        _ => return None,
    };

    if hit_full {
        return None;
    }
    finalize_alpha_crop_box(found_any, min_x, min_y, max_x, max_y, src_w, src_h)
}

fn pix_fmt_has_alpha(pix_fmt: &str) -> bool {
    let p = pix_fmt.trim().to_ascii_lowercase();
    if p.is_empty() {
        return true;
    }
    p == "pal8"
        || p.starts_with("rgba")
        || p.starts_with("bgra")
        || p.starts_with("argb")
        || p.starts_with("abgr")
        || p.starts_with("yuva")
        || p.starts_with("gbra")
        || p.starts_with("ayuv")
        || p.starts_with("ya")
        || p.contains("alpha")
}

fn ffprobe_pix_fmt(path: &Path) -> Option<String> {
    let output = crate::platform::tool_command("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=pix_fmt",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn parse_concat_manifest_paths(manifest_path: &Path) -> Vec<PathBuf> {
    let Ok(text) = fs::read_to_string(manifest_path) else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("file '").and_then(|s| s.strip_suffix('\'')) {
            let unescaped = rest.replace("'\\''", "'");
            paths.push(PathBuf::from(unescaped));
        }
    }
    // Concat manifests repeat the last frame once; remove the duplicate tail entry.
    if paths.len() >= 2 && paths.last() == paths.get(paths.len() - 2) {
        paths.pop();
    }
    paths
}

/// Detect the union non-transparent crop box for any `MediaInfo` (image sequence, GIF, WebP,
/// APNG, AVIF, or alpha video) over `[start_secs, end_secs]`.
pub fn detect_alpha_crop_for_media(
    media: &MediaInfo,
    start_secs: f64,
    end_secs: f64,
    cancel_flag: Option<&AtomicBool>,
) -> Option<AlphaCropBox> {
    if media.width < 2 || media.height < 2 {
        return None;
    }

    if media.video_codec == "image_sequence" {
        let paths = parse_concat_manifest_paths(&media.path);
        return detect_alpha_crop_for_image_files(&paths, None);
    }

    let full_range = start_secs <= 0.01 && end_secs >= media.duration_secs - 0.05;
    if full_range && matches!(media.video_codec.as_str(), "gif" | "webp") {
        if let Some(crop) = detect_alpha_crop_for_gif_or_webp(&media.path) {
            return Some(crop);
        }
        // If pure-Rust decoded cleanly and found no trim needed, skip FFmpeg fallback for gif/webp.
        return None;
    }

    // Fast path: skip opaque codecs like h264/yuv420p without decoding a single frame.
    if let Some(pix_fmt) = ffprobe_pix_fmt(&media.path) {
        if !pix_fmt_has_alpha(&pix_fmt) {
            return None;
        }
    }

    let clip_duration = (end_secs - start_secs).max(0.05);
    let mut cmd = crate::platform::tool_command("ffmpeg");
    cmd.args(["-v", "error", "-nostdin"]);
    if !crate::media::is_animated_image_codec(&media.video_codec) {
        cmd.args(["-ss", &format!("{start_secs:.6}")])
            .args(["-t", &format!("{clip_duration:.6}")]);
    }
    cmd.arg("-i").arg(&media.path);
    if crate::media::is_animated_image_codec(&media.video_codec) && !full_range {
        cmd.args([
            "-vf",
            &format!("trim=start={start_secs:.6}:duration={clip_duration:.6},setpts=PTS-STARTPTS"),
        ]);
    }
    cmd.args(["-an", "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;

    let frame_bytes = (media.width as usize) * (media.height as usize) * 4;
    let mut buf = vec![0u8; frame_bytes];
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found_any = false;
    let mut hit_full = false;

    while read_full_frame(&mut stdout, &mut buf) {
        if cancel_flag.is_some_and(|c| c.load(Ordering::Relaxed)) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        if update_alpha_bounds(
            &buf,
            media.width,
            media.height,
            &mut min_x,
            &mut min_y,
            &mut max_x,
            &mut max_y,
            &mut found_any,
        ) {
            hit_full = true;
            let _ = child.kill();
            break;
        }
    }
    let _ = child.wait();

    if hit_full {
        return None;
    }
    finalize_alpha_crop_box(found_any, min_x, min_y, max_x, max_y, media.width, media.height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caption::CaptionMode;
    use crate::media::probe_media;

    #[test]
    fn exports_all_four_animated_formats_gif_webp_avif_apng() {
        let avail = AvailableEncoders::detect();
        let dir = tempfile::tempdir().expect("tempdir");
        let source = dir.path().join("src.mp4");

        let st = crate::platform::tool_command("ffmpeg")
            .args([
                "-y", "-v", "error",
                "-f", "lavfi", "-i", "testsrc=duration=1.5:size=320x180:rate=24",
                "-c:v", "mpeg4", "-pix_fmt", "yuv420p",
            ])
            .arg(&source)
            .status();
        let Ok(st) = st else { return };
        assert!(st.success());

        let info = probe_media(&source, None, None, false).expect("probe source");
        let cancel = Arc::new(AtomicBool::new(false));
        let noop = |_ev: ExportEvent| {};

        // 1) Native Rust gifski GIF with AboveContent text banner + 1.5x speed
        let gif_out = dir.path().join("out.gif");
        let mut cap_above = CaptionConfig::default();
        cap_above.switch_mode(CaptionMode::AboveContent);
        cap_above.caption_text = "NATIVE GIFSKI TEST".to_string();
        let req_gif = AnimExportRequest {
            media: info.clone(),
            segments: Vec::new(),
            output_path: gif_out.clone(),
            start_secs: 0.0,
            end_secs: 1.0,
            speed: 1.5,
            format: AnimFormat::Gif,
            advanced: AnimAdvancedSettings::from_preset(AnimFormat::Gif, QualityPreset::High, 15.0),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            subtitle_track: None,
            caption: cap_above,
            overlays: Vec::new(),
            effects: Vec::new(),
            speed_regions: Vec::new(),
            target_size_mb: None,
            allow_resolution_resize: true,
        };
        let (p_gif, sz_gif) =
            run_anim_export_sync(&req_gif, &avail, &dir.path().join("gif"), &cancel, &noop)
                .expect("gifski export");
        assert!(sz_gif > 100);
        let gif_bytes = fs::read(&p_gif).expect("read gif");
        assert!(gif_bytes.starts_with(b"GIF89a") || gif_bytes.starts_with(b"GIF87a"));

        // 2) Animated WebP with OnContent outlined text + ping-pong bounce
        if AnimFormat::WebP.is_available(&avail) {
            let webp_out = dir.path().join("out.webp");
            let mut cap_on = CaptionConfig::default();
            cap_on.switch_mode(CaptionMode::OnContent);
            cap_on.top_text = "WEBP TEST".to_string();
            let mut adv =
                AnimAdvancedSettings::from_preset(AnimFormat::WebP, QualityPreset::Medium, 15.0);
            adv.ping_pong = true;
            let req_webp = AnimExportRequest {
                media: info.clone(),
            segments: Vec::new(),
                output_path: webp_out,
                start_secs: 0.0,
                end_secs: 0.8,
                speed: 1.0,
                format: AnimFormat::WebP,
                advanced: adv,
                resolution: ResolutionPreset::Original,
                aspect_ratio: AspectRatioMode::Original,
                custom_aspect: None,
                aspect_fit: AspectFitMode::Crop,
                custom_width: None,
                custom_height: None,
                subtitle_track: None,
                caption: cap_on,
                overlays: Vec::new(),
                effects: Vec::new(),
                speed_regions: Vec::new(),
                target_size_mb: None,
                allow_resolution_resize: true,
            };
            let (p_webp, sz_webp) =
                run_anim_export_sync(&req_webp, &avail, &dir.path().join("webp"), &cancel, &noop)
                    .expect("webp export");
            assert!(sz_webp > 100);
            let wb = fs::read(&p_webp).expect("read webp");
            assert!(wb.starts_with(b"RIFF") && &wb[8..12] == b"WEBP");
        }

        // 3) Animated AVIF
        if AnimFormat::Avif.is_available(&avail) {
            let avif_out = dir.path().join("out.avif");
            let req_avif = AnimExportRequest {
                media: info.clone(),
            segments: Vec::new(),
                output_path: avif_out,
                start_secs: 0.0,
                end_secs: 0.8,
                speed: 1.0,
                format: AnimFormat::Avif,
                advanced: AnimAdvancedSettings::from_preset(
                    AnimFormat::Avif,
                    QualityPreset::Medium,
                    15.0,
                ),
                resolution: ResolutionPreset::Original,
                aspect_ratio: AspectRatioMode::Original,
                custom_aspect: None,
                aspect_fit: AspectFitMode::Crop,
                custom_width: None,
                custom_height: None,
                subtitle_track: None,
                caption: CaptionConfig::default(),
                overlays: Vec::new(),
                effects: Vec::new(),
                speed_regions: Vec::new(),
                target_size_mb: None,
                allow_resolution_resize: true,
            };
            let (p_avif, sz_avif) =
                run_anim_export_sync(&req_avif, &avail, &dir.path().join("avif"), &cancel, &noop)
                    .expect("avif export");
            assert!(sz_avif > 100);
            let ab = fs::read(&p_avif).expect("read avif");
            assert!(&ab[4..8] == b"ftyp");
        }

        // 4) APNG (quantized palette + lossless)
        if AnimFormat::Apng.is_available(&avail) {
            for q in [QualityPreset::Medium, QualityPreset::Lossless] {
                let apng_out = dir.path().join(format!("out_{}.apng", q.label()));
                let req_apng = AnimExportRequest {
                    media: info.clone(),
            segments: Vec::new(),
                    output_path: apng_out,
                    start_secs: 0.0,
                    end_secs: 0.6,
                    speed: 1.0,
                    format: AnimFormat::Apng,
                    advanced: AnimAdvancedSettings::from_preset(AnimFormat::Apng, q, 12.0),
                    resolution: ResolutionPreset::Original,
                    aspect_ratio: AspectRatioMode::Original,
                    custom_aspect: None,
                    aspect_fit: AspectFitMode::Crop,
                    custom_width: None,
                    custom_height: None,
                    subtitle_track: None,
                    caption: CaptionConfig::default(),
                    overlays: Vec::new(),
                    effects: Vec::new(),
                    speed_regions: Vec::new(),
                    target_size_mb: None,
                    allow_resolution_resize: true,
                };
                let (p_apng, sz_apng) = run_anim_export_sync(
                    &req_apng,
                    &avail,
                    &dir.path().join(format!("apng_{}", q.label())),
                    &cancel,
                    &noop,
                )
                .expect("apng export");
                assert!(sz_apng > 100);
                let pb = fs::read(&p_apng).expect("read apng");
                assert!(pb.starts_with(b"\x89PNG\r\n\x1a\n"));
            }
        }
    }

    #[test]
    fn webp_export_reports_live_intermediate_progress_and_valid_output() {
        let avail = AvailableEncoders::detect();
        if !AnimFormat::WebP.is_available(&avail) {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let src_path = dir.path().join("src_webp.mp4");
        let status = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=24:duration=1.5",
                "-c:v",
                "mpeg4",
                "-q:v",
                "5",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&src_path)
            .status()
            .expect("ffmpeg gen");
        assert!(status.success());

        let info = probe_media(&src_path, None, None, false).expect("probe");
        let cancel = Arc::new(AtomicBool::new(false));
        let progress_vals = Arc::new(std::sync::Mutex::new(Vec::<f32>::new()));
        let pv_cb = Arc::clone(&progress_vals);
        let on_evt = move |ev: ExportEvent| {
            if let ExportEvent::Progress(p) = ev {
                if let Ok(mut g) = pv_cb.lock() {
                    g.push(p);
                }
            }
        };

        let out_path = dir.path().join("live_prog.webp");
        let req = AnimExportRequest {
            media: info,
            segments: Vec::new(),
            output_path: out_path,
            start_secs: 0.0,
            end_secs: 1.5,
            speed: 1.0,
            format: AnimFormat::WebP,
            advanced: AnimAdvancedSettings::from_preset(AnimFormat::WebP, QualityPreset::Medium, 20.0),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            subtitle_track: None,
            caption: CaptionConfig::default(),
            overlays: Vec::new(),
            effects: Vec::new(),
            speed_regions: Vec::new(),
            target_size_mb: None,
            allow_resolution_resize: true,
        };
        let (p, sz) =
            run_anim_export_sync(&req, &avail, &dir.path().join("w_webp"), &cancel, &on_evt)
                .expect("webp export must succeed");
        assert!(sz > 200);
        let bytes = fs::read(&p).expect("read webp");
        assert!(&bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP");

        let ticks = progress_vals.lock().unwrap();
        let intermediate = ticks.iter().filter(|&&v| v > 0.01 && v < 0.995).count();
        assert!(
            intermediate >= 3,
            "WebP export must emit smooth live intermediate progress ticks (got {:?})",
            *ticks
        );
    }

    #[test]
    fn gif_target_filesize_hits_budget_and_speed_regions_apply_to_all_layers() {
        let avail = AvailableEncoders::detect();
        let dir = tempfile::tempdir().expect("tempdir");
        let src_path = dir.path().join("src_gif_target.mp4");
        let status = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=480x270:rate=20:duration=3.0",
                "-c:v",
                "mpeg4",
                "-q:v",
                "4",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&src_path)
            .status()
            .expect("ffmpeg gen");
        assert!(status.success());

        let info = probe_media(&src_path, None, None, false).expect("probe");
        let cancel = Arc::new(AtomicBool::new(false));

        // 1) Target filesize 0.15 MB (150 KB) even when advanced settings start at High/100 quality
        let mut adv_hi = AnimAdvancedSettings::from_preset(AnimFormat::Gif, QualityPreset::Lossless, 20.0);
        adv_hi.gif_quality = 100;
        let out_gif_small = dir.path().join("target_150kb.gif");
        let req_small = AnimExportRequest {
            media: info.clone(),
            segments: Vec::new(),
            output_path: out_gif_small,
            start_secs: 0.0,
            end_secs: 3.0,
            speed: 1.0,
            format: AnimFormat::Gif,
            advanced: adv_hi,
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            subtitle_track: None,
            caption: CaptionConfig::default(),
            overlays: Vec::new(),
            effects: Vec::new(),
            speed_regions: Vec::new(),
            target_size_mb: Some(0.15),
            allow_resolution_resize: true,
        };
        let (p_small, sz_small) = run_anim_export_sync(
            &req_small,
            &avail,
            &dir.path().join("w_gif_small"),
            &cancel,
            &|_| {},
        )
        .expect("target-size GIF export must succeed");
        let bytes_small = fs::read(&p_small).expect("read small gif");
        assert!(bytes_small.starts_with(b"GIF89a") || bytes_small.starts_with(b"GIF87a"));
        assert!(
            sz_small <= 150_000,
            "GIF target filesize (0.15 MB) must be respected (got {} bytes)",
            sz_small
        );

        // 2) Speed region (2.0x on 1.0..3.0 -> expected 2.0s output) with a Shape overlay
        let arrow = crate::overlay::ImageOverlay::from_shape(
            1,
            crate::overlay::ShapeKind::Arrow.default_config(),
        );
        let speed_reg = vec![crate::export::SpeedRegion {
            id: 1,
            start_secs: 1.0,
            end_secs: 3.0,
            speed: 2.0,
            enabled: true,
        }];
        let out_gif_spd = dir.path().join("speed_zone_all.gif");
        let req_spd = AnimExportRequest {
            media: info,
            segments: Vec::new(),
            output_path: out_gif_spd,
            start_secs: 0.0,
            end_secs: 3.0,
            speed: 1.0,
            format: AnimFormat::Gif,
            advanced: AnimAdvancedSettings::from_preset(AnimFormat::Gif, QualityPreset::Medium, 12.0),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            subtitle_track: None,
            caption: CaptionConfig::default(),
            overlays: vec![arrow],
            effects: Vec::new(),
            speed_regions: speed_reg,
            target_size_mb: None,
            allow_resolution_resize: true,
        };
        let (p_spd, sz_spd) = run_anim_export_sync(
            &req_spd,
            &avail,
            &dir.path().join("w_gif_spd"),
            &cancel,
            &|_| {},
        )
        .expect("speed-zone animated GIF export must succeed");
        assert!(sz_spd > 500);
        let probed_spd = probe_media(&p_spd, None, None, false).expect("probe speed gif");
        assert!(
            (probed_spd.duration_secs - 2.0).abs() <= 0.35,
            "GIF with 2x speed region on 1..3s should have ~2.0s duration (got {:.2}s)",
            probed_spd.duration_secs
        );
    }

    #[test]
    fn multi_segment_shake_speed_tuff_heaven_and_slowmo_speed_regions_export_cleanly() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src_path = dir.path().join("src_multi_shake.mp4");
        let st = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=240x320:rate=30:duration=6.0",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=6.0",
                "-c:v",
                "mpeg4",
                "-q:v",
                "5",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
            ])
            .arg(&src_path)
            .status()
            .expect("gen src");
        assert!(st.success());

        // Also verify rotated phone video metadata (Display Matrix 90 deg) reports portrait dimensions
        let rot_raw = dir.path().join("rotated_phone_raw.mp4");
        let rot_path = dir.path().join("rotated_phone.mp4");
        let st_rot0 = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=24:duration=1.0",
                "-c:v",
                "mpeg4",
                "-q:v",
                "5",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&rot_raw)
            .status()
            .expect("gen rotated raw");
        assert!(st_rot0.success());
        let st_rot = crate::platform::tool_command("ffmpeg")
            .args(["-y", "-v", "error", "-display_rotation", "90", "-i"])
            .arg(&rot_raw)
            .args(["-c", "copy"])
            .arg(&rot_path)
            .status()
            .expect("apply display_rotation");
        assert!(st_rot.success());
        let rot_info = probe_media(&rot_path, None, None, false).expect("probe rotated");
        assert_eq!(
            (rot_info.width, rot_info.height),
            (180, 320),
            "90-degree rotated phone video must report portrait display dimensions"
        );

        let info = probe_media(&src_path, None, None, false).expect("probe");
        let mut s0 = crate::media::ClipSegment::from_media(1, info.clone());
        s0.trim_start_secs = 0.5;
        s0.trim_end_secs = Some(2.0);
        let mut s1 = crate::media::ClipSegment::from_media(2, info.clone());
        s1.trim_start_secs = 2.0;
        s1.trim_end_secs = Some(3.8);
        let mut s2 = crate::media::ClipSegment::from_media(3, info.clone());
        s2.trim_start_secs = 3.8;
        s2.trim_end_secs = Some(4.5);
        let segs = vec![s0, s1, s2]; // total 4.0s

        let mut fx_shake1 = crate::effects::VideoEffect::new(1, crate::effects::EffectKind::Shake, 1.0, 1.8);
        fx_shake1.intensity = 1.95;
        fx_shake1.shake_speed = 0.2;
        let fx_tuff = crate::effects::VideoEffect::new(2, crate::effects::EffectKind::Tuff, 1.3, 3.2);
        let fx_shake2 = crate::effects::VideoEffect::new(3, crate::effects::EffectKind::Shake, 3.0, 3.5);
        let mut fx_heaven = crate::effects::VideoEffect::new(4, crate::effects::EffectKind::Heaven, 3.2, 4.0);
        fx_heaven.intensity = 2.0;
        let effects = vec![fx_shake1, fx_tuff, fx_shake2, fx_heaven];

        // Verify Shake never uses dynamic `scale=eval=frame` (prevents mid-stream reconfig glitches)
        let compiled_fx = crate::effects::compile_post_composite_effects_ffmpeg_filters(
            &effects, 0.0, 4.0, 1.0, 240, 320,
        );
        assert!(
            !compiled_fx.iter().any(|f| f.contains("eval=frame")),
            "Shake/Tuff/Heaven chain must not use mid-stream eval=frame resizing: {compiled_fx:?}"
        );

        let speed_regions = vec![
            crate::export::SpeedRegion {
                id: 1,
                start_secs: 0.0,
                end_secs: 1.0,
                speed: 0.5,
                enabled: true,
            },
            crate::export::SpeedRegion {
                id: 2,
                start_secs: 3.2,
                end_secs: 4.0,
                speed: 0.5,
                enabled: true,
            },
        ];
        // Expected duration: 1.0/0.5 + 2.2/1.0 + 0.8/0.5 = 2.0 + 2.2 + 1.6 = 5.8s
        let avail = AvailableEncoders::detect();
        let cancel = Arc::new(AtomicBool::new(false));

        // 1) GIF export
        let out_gif = dir.path().join("multi_shake_slowmo.gif");
        let greq = AnimExportRequest {
            media: info.clone(),
            segments: segs.clone(),
            output_path: out_gif,
            start_secs: 0.0,
            end_secs: 4.0,
            speed: 1.0,
            format: AnimFormat::Gif,
            advanced: AnimAdvancedSettings::from_preset(AnimFormat::Gif, QualityPreset::Medium, 20.0),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            subtitle_track: None,
            caption: CaptionConfig::default(),
            overlays: Vec::new(),
            effects: effects.clone(),
            speed_regions: speed_regions.clone(),
            target_size_mb: Some(10.0),
            allow_resolution_resize: true,
        };
        let (gp, gsz) = run_anim_export_sync(
            &greq,
            &avail,
            &dir.path().join("w_gif_ms"),
            &cancel,
            &|_| {},
        )
        .expect("multi-segment shake + slow-mo GIF export must succeed");
        assert!(gsz > 1000);
        let gprobed = probe_media(&gp, None, None, false).expect("probe gif");
        assert!(
            (gprobed.duration_secs - 5.8).abs() <= 0.45,
            "GIF duration should match ~5.8s (got {:.2}s)",
            gprobed.duration_secs
        );

        // 2) MP4 export — intentionally pass a libx264 `"slow"` preset to verify cross-encoder safety!
        let mut adv_x264_preset = crate::export::AdvancedExportSettings::from_preset(
            crate::export::CodecPreset::H264,
            QualityPreset::High,
            &avail,
        );
        adv_x264_preset.encoder_preset = "slow".to_string();
        let out_mp4 = dir.path().join("multi_shake_slowmo.mp4");
        let vreq = crate::export::ExportRequest {
            media: info,
            segments: segs,
            output_path: out_mp4,
            start_secs: 0.0,
            end_secs: 4.0,
            speed: 1.0,
            codec: crate::export::CodecPreset::H264,
            advanced: adv_x264_preset,
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            web_optimize: false,
            target_size_mb: None,
            allow_resolution_resize: true,
            include_video: true,
            audio_track: Some(0),
            source_audio: crate::export::SourceAudioSettings::default(),
            external_audios: Vec::new(),
            subtitle_track: None,
            caption: CaptionConfig::default(),
            overlays: Vec::new(),
            effects,
            speed_regions,
            audio_effect_regions: Vec::new(),
            output_fps: None,
        };
        let (vp, vsz) = crate::export::run_export_sync(
            &vreq,
            &avail,
            &dir.path().join("w_mp4_ms"),
            &cancel,
            &|_| {},
        )
        .expect("multi-segment shake + slow-mo MP4 export must succeed even with cross-encoder preset");
        assert!(vsz > 2000);
        let vprobed = probe_media(&vp, None, None, false).expect("probe mp4");
        assert!(
            (vprobed.duration_secs - 5.8).abs() <= 0.35 && !vprobed.audio_tracks.is_empty(),
            "MP4 duration should match ~5.8s with audio (got {:.2}s)",
            vprobed.duration_secs
        );
    }
}
