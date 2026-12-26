use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;

use eframe::egui;
use gifski::progress::ProgressReporter;
use image::imageops::FilterType;
use image::{AnimationDecoder, DynamicImage, Rgba, RgbaImage};
use imgref::ImgVec;
use rgb::RGBA8;
use serde::{Deserialize, Serialize};

use crate::anim_export::{
    finalize_alpha_crop_box, update_alpha_bounds, AnimAdvancedSettings, AnimFormat, LoopMode,
};
use crate::export::{
    extract_meaningful_ffmpeg_error, format_file_size, split_extra_args, AvailableEncoders,
    ExportError, ExportEvent, ExportHandle, ResolutionPreset,
};
use crate::media::probe_media;
use crate::overlay::{blend_rgba_over, blend_rgba_over_rotated};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CombineLayout {
    SideBySide,
    StackedVertical,
    Grid,
    Freeform,
}

impl CombineLayout {
    pub const ALL: [CombineLayout; 4] = [
        CombineLayout::SideBySide,
        CombineLayout::StackedVertical,
        CombineLayout::Grid,
        CombineLayout::Freeform,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CombineLayout::SideBySide => "Side by Side",
            CombineLayout::StackedVertical => "Stacked (Top / Bottom)",
            CombineLayout::Grid => "Grid",
            CombineLayout::Freeform => "Freeform",
        }
    }

    pub fn supports_free_drag(self) -> bool {
        matches!(self, CombineLayout::Freeform)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CombineLayoutOptions {
    /// Columns for `CombineLayout::Grid` (`0` = Auto `ceil(sqrt(N))`).
    pub grid_columns: u32,
    /// Fixed canvas width for `CombineLayout::Freeform`.
    pub canvas_width: u32,
    /// Fixed canvas height for `CombineLayout::Freeform`.
    pub canvas_height: u32,
}

impl Default for CombineLayoutOptions {
    fn default() -> Self {
        Self {
            grid_columns: 0,
            canvas_width: 800,
            canvas_height: 600,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MirrorMode {
    Off,
    LeftToRight,
    RightToLeft,
    TopToBottom,
    BottomToTop,
}

impl MirrorMode {
    pub const ALL: [MirrorMode; 5] = [
        MirrorMode::Off,
        MirrorMode::LeftToRight,
        MirrorMode::RightToLeft,
        MirrorMode::TopToBottom,
        MirrorMode::BottomToTop,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MirrorMode::Off => "Off",
            MirrorMode::LeftToRight => "Mirror L → R",
            MirrorMode::RightToLeft => "Mirror R → L",
            MirrorMode::TopToBottom => "Mirror T → B",
            MirrorMode::BottomToTop => "Mirror B → T",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LoopSyncMode {
    MatchLongest,
    MatchShortest,
    SmartMultiple,
    MatchItem(usize),
    Manual,
}

impl LoopSyncMode {
    pub fn label(self) -> String {
        match self {
            LoopSyncMode::MatchLongest => "Sync to Longest (slow shorter)".to_string(),
            LoopSyncMode::MatchShortest => "Sync to Shortest (speed up longer)".to_string(),
            LoopSyncMode::SmartMultiple => "Smart Loop-Multiple Sync".to_string(),
            LoopSyncMode::MatchItem(idx) => format!("Match Item #{}", idx + 1),
            LoopSyncMode::Manual => "Manual Speed (no sync)".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DecodedCombineFrame {
    pub image: Arc<RgbaImage>,
    /// Cumulative start timestamp inside the item's single loop (seconds).
    pub start_secs: f64,
}

#[derive(Debug, Clone)]
pub struct CombineItem {
    pub id: u64,
    pub path: PathBuf,
    pub name: String,
    pub enabled: bool,
    pub src_width: u32,
    pub src_height: u32,
    pub duration_secs: f64,
    pub is_animated: bool,

    // Per-item visual transforms
    pub flip_h: bool,
    pub flip_v: bool,
    pub mirror: MirrorMode,
    pub manual_speed: f64,

    // Used when layout == CombineLayout::Freeform
    pub pos_x: f32,
    pub pos_y: f32,
    pub scale: f32,
    pub rotation_deg: f32,
    pub opacity: f32,

    // Preview frames (capped at <= 420px for smooth live animated preview)
    pub preview_frames: Vec<DecodedCombineFrame>,
}

impl CombineItem {
    /// Load metadata + capped preview frames for any static image, animated GIF/WebP, APNG, AVIF, or video.
    pub fn load_from_path(id: u64, path: PathBuf) -> Result<Self, String> {
        if !path.is_file() {
            return Err(format!("File not found: {}", path.display()));
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Item".to_string());

        let (src_w, src_h, duration_secs, preview_frames) =
            decode_media_frames(&path, Some(420), Some(120))?;
        let frame_count = preview_frames.len().max(1);
        let is_animated = frame_count > 1 && duration_secs > 0.05;

        Ok(Self {
            id,
            path,
            name,
            enabled: true,
            src_width: src_w,
            src_height: src_h,
            duration_secs: if is_animated { duration_secs } else { 0.0 },
            is_animated,
            flip_h: false,
            flip_v: false,
            mirror: MirrorMode::Off,
            manual_speed: 1.0,
            pos_x: 0.5,
            pos_y: 0.5,
            scale: 1.0,
            rotation_deg: 0.0,
            opacity: 1.0,
            preview_frames,
        })
    }

    /// Compute `(left, top, draw_w, draw_h)` of this item inside a Freeform canvas of size `(canvas_w, canvas_h)`.
    pub fn freeform_rect_in_canvas(&self, canvas_w: f32, canvas_h: f32) -> (f32, f32, f32, f32) {
        let iw = self.src_width.max(1) as f32;
        let ih = self.src_height.max(1) as f32;
        let fit_s = (canvas_w / iw).min(canvas_h / ih);
        let s = fit_s * self.scale.clamp(0.05, 4.0);
        let dw = (iw * s).max(2.0);
        let dh = (ih * s).max(2.0);
        let cx = self.pos_x * canvas_w;
        let cy = self.pos_y * canvas_h;
        (cx - dw * 0.5, cy - dh * 0.5, dw, dh)
    }

    /// Return the frame active at `loop_time_secs` (wrapped into `[0, duration_secs)`).
    pub fn sample_preview_frame(&self, loop_time_secs: f64) -> Option<&RgbaImage> {
        sample_frame_at(&self.preview_frames, self.duration_secs, loop_time_secs)
    }
}

#[derive(Debug, Clone)]
pub struct ItemSyncInfo {
    pub effective_speed: f64,
    pub loop_count: u32,
    pub is_animated: bool,
}

#[derive(Debug, Clone)]
pub struct SyncPlan {
    pub output_duration_secs: f64,
    pub per_item: Vec<ItemSyncInfo>,
}

/// Compute exact speed multipliers & loop counts so animated items end their loops simultaneously.
pub fn compute_sync_plan(
    items: &[CombineItem],
    sync_mode: LoopSyncMode,
    master_speed: f64,
) -> SyncPlan {
    let master = master_speed.clamp(0.25, 16.0);
    let active_anim_durs: Vec<(usize, f64)> = items
        .iter()
        .enumerate()
        .filter(|(_, it)| it.enabled && it.is_animated && it.duration_secs > 0.02)
        .map(|(idx, it)| (idx, it.duration_secs))
        .collect();

    if active_anim_durs.is_empty() {
        return SyncPlan {
            output_duration_secs: (1.0 / master).max(0.1),
            per_item: items
                .iter()
                .map(|_| ItemSyncInfo {
                    effective_speed: 1.0,
                    loop_count: 1,
                    is_animated: false,
                })
                .collect(),
        };
    }

    let longest = active_anim_durs
        .iter()
        .map(|(_, d)| *d)
        .fold(0.0_f64, f64::max);
    let shortest = active_anim_durs
        .iter()
        .map(|(_, d)| *d)
        .fold(f64::INFINITY, f64::min);

    let base_target_dur = match sync_mode {
        LoopSyncMode::MatchLongest | LoopSyncMode::SmartMultiple => longest,
        LoopSyncMode::MatchShortest => shortest,
        LoopSyncMode::MatchItem(ref_idx) => items
            .get(ref_idx)
            .filter(|it| it.enabled && it.is_animated && it.duration_secs > 0.02)
            .map(|it| it.duration_secs)
            .unwrap_or(longest),
        LoopSyncMode::Manual => items
            .iter()
            .filter(|it| it.enabled && it.is_animated && it.duration_secs > 0.02)
            .map(|it| it.duration_secs / it.manual_speed.clamp(0.1, 16.0))
            .fold(0.0_f64, f64::max)
            .max(0.1),
    };

    let mut per_item = Vec::with_capacity(items.len());
    for item in items {
        if !item.is_animated || item.duration_secs <= 0.02 {
            per_item.push(ItemSyncInfo {
                effective_speed: 1.0,
                loop_count: 1,
                is_animated: false,
            });
            continue;
        }
        let d = item.duration_secs;
        let (speed, loops) = match sync_mode {
            LoopSyncMode::MatchLongest
            | LoopSyncMode::MatchShortest
            | LoopSyncMode::MatchItem(_) => ((d / base_target_dur).clamp(0.05, 32.0), 1u32),
            LoopSyncMode::SmartMultiple => {
                let k = (base_target_dur / d).round().max(1.0) as u32;
                let s = ((k as f64) * d / base_target_dur).clamp(0.05, 32.0);
                (s, k)
            }
            LoopSyncMode::Manual => {
                let s = item.manual_speed.clamp(0.1, 16.0);
                let k = ((base_target_dur * s) / d).ceil().max(1.0) as u32;
                (s, k)
            }
        };
        per_item.push(ItemSyncInfo {
            effective_speed: speed * master,
            loop_count: loops,
            is_animated: true,
        });
    }

    SyncPlan {
        output_duration_secs: (base_target_dur / master).max(0.05),
        per_item,
    }
}

/// Apply Flip Horizontal, Flip Vertical, and symmetric Mirror transforms to an RGBA image.
pub fn apply_item_transforms(
    src: &RgbaImage,
    flip_h: bool,
    flip_v: bool,
    mirror: MirrorMode,
) -> RgbaImage {
    let w = src.width();
    let h = src.height();
    if !flip_h && !flip_v && mirror == MirrorMode::Off {
        return src.clone();
    }

    let mut out = RgbaImage::new(w, h);
    let src_raw = src.as_raw();
    let out_raw = out.as_mut();
    let wu = w as usize;
    let hu = h as usize;

    // Step 1: Flip H / V directly while copying
    for y in 0..hu {
        let sy = if flip_v { hu - 1 - y } else { y };
        for x in 0..wu {
            let sx = if flip_h { wu - 1 - x } else { x };
            let si = (sy * wu + sx) * 4;
            let di = (y * wu + x) * 4;
            out_raw[di..di + 4].copy_from_slice(&src_raw[si..si + 4]);
        }
    }

    // Step 2: Symmetric mirror in place
    match mirror {
        MirrorMode::Off => {}
        MirrorMode::LeftToRight => {
            let half = wu / 2;
            for y in 0..hu {
                for x in 0..half {
                    let src_i = (y * wu + x) * 4;
                    let dst_i = (y * wu + (wu - 1 - x)) * 4;
                    let px = [
                        out_raw[src_i],
                        out_raw[src_i + 1],
                        out_raw[src_i + 2],
                        out_raw[src_i + 3],
                    ];
                    out_raw[dst_i..dst_i + 4].copy_from_slice(&px);
                }
            }
        }
        MirrorMode::RightToLeft => {
            let half = wu / 2;
            for y in 0..hu {
                for x in 0..half {
                    let src_i = (y * wu + (wu - 1 - x)) * 4;
                    let dst_i = (y * wu + x) * 4;
                    let px = [
                        out_raw[src_i],
                        out_raw[src_i + 1],
                        out_raw[src_i + 2],
                        out_raw[src_i + 3],
                    ];
                    out_raw[dst_i..dst_i + 4].copy_from_slice(&px);
                }
            }
        }
        MirrorMode::TopToBottom => {
            let half = hu / 2;
            let row_bytes = wu * 4;
            for y in 0..half {
                let src_off = y * row_bytes;
                let dst_off = (hu - 1 - y) * row_bytes;
                let row_copy = out_raw[src_off..src_off + row_bytes].to_vec();
                out_raw[dst_off..dst_off + row_bytes].copy_from_slice(&row_copy);
            }
        }
        MirrorMode::BottomToTop => {
            let half = hu / 2;
            let row_bytes = wu * 4;
            for y in 0..half {
                let src_off = (hu - 1 - y) * row_bytes;
                let dst_off = y * row_bytes;
                let row_copy = out_raw[src_off..src_off + row_bytes].to_vec();
                out_raw[dst_off..dst_off + row_bytes].copy_from_slice(&row_copy);
            }
        }
    }

    out
}

/// Composite one frame of all enabled items according to `layout`, `opts`, `gap_px`, and `bg_rgba`.
/// Used identically by both Live Preview and Final Export!
pub fn composite_combine_frame(
    items: &[&CombineItem],
    frames: &[RgbaImage],
    layout: CombineLayout,
    opts: CombineLayoutOptions,
    gap_px: u32,
    bg_rgba: [u8; 4],
) -> Option<RgbaImage> {
    if items.is_empty() || items.len() != frames.len() {
        return None;
    }

    match layout {
        CombineLayout::SideBySide => {
            // Match height to the tallest item (capped cleanly by caller/scale), preserving aspect ratio.
            let target_h = frames
                .iter()
                .map(|f| f.height())
                .max()
                .unwrap_or(64)
                .max(2);
            let mut scaled: Vec<RgbaImage> = Vec::with_capacity(frames.len());
            let mut total_w: u32 = 0;
            for (i, f) in frames.iter().enumerate() {
                let w = ((f.width() as f64) * (target_h as f64) / (f.height().max(1) as f64))
                    .round()
                    .max(2.0) as u32;
                let img = if f.width() == w && f.height() == target_h {
                    f.clone()
                } else {
                    image::imageops::resize(f, w, target_h, FilterType::Lanczos3)
                };
                total_w += img.width();
                if i > 0 {
                    total_w += gap_px;
                }
                scaled.push(img);
            }
            let out_w = (total_w.max(2) + 1) & !1;
            let out_h = (target_h.max(2) + 1) & !1;
            let mut canvas = RgbaImage::from_pixel(out_w, out_h, Rgba(bg_rgba));
            let mut cursor_x: i32 = 0;
            for (item, img) in items.iter().zip(scaled.iter()) {
                blend_rgba_over(&mut canvas, img, cursor_x, 0, item.opacity.clamp(0.0, 1.0));
                cursor_x += img.width() as i32 + gap_px as i32;
            }
            Some(canvas)
        }
        CombineLayout::StackedVertical => {
            let target_w = frames
                .iter()
                .map(|f| f.width())
                .max()
                .unwrap_or(64)
                .max(2);
            let mut scaled: Vec<RgbaImage> = Vec::with_capacity(frames.len());
            let mut total_h: u32 = 0;
            for (i, f) in frames.iter().enumerate() {
                let h = ((f.height() as f64) * (target_w as f64) / (f.width().max(1) as f64))
                    .round()
                    .max(2.0) as u32;
                let img = if f.width() == target_w && f.height() == h {
                    f.clone()
                } else {
                    image::imageops::resize(f, target_w, h, FilterType::Lanczos3)
                };
                total_h += img.height();
                if i > 0 {
                    total_h += gap_px;
                }
                scaled.push(img);
            }
            let out_w = (target_w.max(2) + 1) & !1;
            let out_h = (total_h.max(2) + 1) & !1;
            let mut canvas = RgbaImage::from_pixel(out_w, out_h, Rgba(bg_rgba));
            let mut cursor_y: i32 = 0;
            for (item, img) in items.iter().zip(scaled.iter()) {
                blend_rgba_over(&mut canvas, img, 0, cursor_y, item.opacity.clamp(0.0, 1.0));
                cursor_y += img.height() as i32 + gap_px as i32;
            }
            Some(canvas)
        }
        CombineLayout::Grid => {
            let n = items.len();
            let cols = if opts.grid_columns > 0 {
                (opts.grid_columns as usize).min(n).max(1)
            } else {
                (n as f64).sqrt().ceil().max(1.0) as usize
            };
            let rows = n.div_ceil(cols).max(1);
            let cell_w = frames
                .iter()
                .map(|f| f.width())
                .max()
                .unwrap_or(64)
                .max(2);
            let cell_h = frames
                .iter()
                .map(|f| f.height())
                .max()
                .unwrap_or(64)
                .max(2);
            let total_w = (cols as u32) * cell_w + ((cols.saturating_sub(1)) as u32) * gap_px;
            let total_h = (rows as u32) * cell_h + ((rows.saturating_sub(1)) as u32) * gap_px;
            let out_w = (total_w.max(2) + 1) & !1;
            let out_h = (total_h.max(2) + 1) & !1;
            let mut canvas = RgbaImage::from_pixel(out_w, out_h, Rgba(bg_rgba));

            for (idx, (item, img)) in items.iter().zip(frames.iter()).enumerate() {
                let col = idx % cols;
                let row = idx / cols;
                let cell_x = (col as u32) * (cell_w + gap_px);
                let cell_y = (row as u32) * (cell_h + gap_px);
                let fit_s = ((cell_w as f32) / (img.width().max(1) as f32))
                    .min((cell_h as f32) / (img.height().max(1) as f32));
                let dw = ((img.width() as f32) * fit_s).round().max(2.0) as u32;
                let dh = ((img.height() as f32) * fit_s).round().max(2.0) as u32;
                let resized = if img.width() == dw && img.height() == dh {
                    img.clone()
                } else {
                    image::imageops::resize(img, dw, dh, FilterType::Lanczos3)
                };
                let left = cell_x as i32 + ((cell_w as i32 - dw as i32) / 2);
                let top = cell_y as i32 + ((cell_h as i32 - dh as i32) / 2);
                blend_rgba_over(&mut canvas, &resized, left, top, item.opacity.clamp(0.0, 1.0));
            }
            Some(canvas)
        }
        CombineLayout::Freeform => {
            let raw_w = if opts.canvas_width == 0 {
                frames[0].width().max(2)
            } else {
                opts.canvas_width.clamp(32, 4096)
            };
            let raw_h = if opts.canvas_height == 0 {
                frames[0].height().max(2)
            } else {
                opts.canvas_height.clamp(32, 4096)
            };
            let out_w = (raw_w + 1) & !1;
            let out_h = (raw_h + 1) & !1;
            let mut canvas = RgbaImage::from_pixel(out_w, out_h, Rgba(bg_rgba));

            for (item, img) in items.iter().zip(frames.iter()) {
                let fit_s = ((out_w as f32) / (img.width().max(1) as f32))
                    .min((out_h as f32) / (img.height().max(1) as f32));
                let s = fit_s * item.scale.clamp(0.05, 4.0);
                let dw = ((img.width() as f32) * s).round().max(2.0) as u32;
                let dh = ((img.height() as f32) * s).round().max(2.0) as u32;
                let resized = if img.width() == dw && img.height() == dh {
                    img.clone()
                } else {
                    image::imageops::resize(img, dw, dh, FilterType::Lanczos3)
                };
                let cx = item.pos_x * (out_w as f32);
                let cy = item.pos_y * (out_h as f32);
                let op = item.opacity.clamp(0.0, 1.0);
                let norm_rot = item.rotation_deg.rem_euclid(360.0);
                if norm_rot.abs() < 0.05 || (360.0 - norm_rot).abs() < 0.05 {
                    let left = (cx - (dw as f32) * 0.5).round() as i32;
                    let top = (cy - (dh as f32) * 0.5).round() as i32;
                    blend_rgba_over(&mut canvas, &resized, left, top, op);
                } else {
                    blend_rgba_over_rotated(
                        &mut canvas,
                        &resized,
                        cx,
                        cy,
                        item.rotation_deg.to_radians(),
                        op,
                    );
                }
            }
            Some(canvas)
        }
    }
}

#[derive(Debug, Clone)]
pub struct CombineExportRequest {
    pub items: Vec<CombineItem>,
    pub layout: CombineLayout,
    pub layout_opts: CombineLayoutOptions,
    pub sync_mode: LoopSyncMode,
    pub master_speed: f64,
    pub gap_px: u32,
    pub transparent_bg: bool,
    pub bg_color: [u8; 3],
    pub output_path: PathBuf,
    pub format: AnimFormat,
    pub advanced: AnimAdvancedSettings,
    pub resolution: ResolutionPreset,
    pub custom_width: Option<u32>,
    pub custom_height: Option<u32>,
    pub target_size_mb: Option<f64>,
    pub allow_resolution_resize: bool,
}

pub fn start_combine_export(
    request: CombineExportRequest,
    avail: AvailableEncoders,
    ctx: egui::Context,
) -> ExportHandle {
    let (tx, rx) = mpsc::channel();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel_flag);

    thread::spawn(move || {
        let send = |ev: ExportEvent| {
            let _ = tx.send(ev);
            ctx.request_repaint();
        };
        match run_combine_export_sync(&request, &avail, &worker_cancel, &send) {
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

pub fn run_combine_export_sync(
    req: &CombineExportRequest,
    avail: &AvailableEncoders,
    cancel_flag: &Arc<AtomicBool>,
    send: &(impl Fn(ExportEvent) + Sync),
) -> Result<(PathBuf, u64), ExportError> {
    if !req.format.is_available(avail) {
        return Err(ExportError::Message(format!(
            "{} encoder is not available in this FFmpeg build.",
            req.format.label()
        )));
    }

    let enabled_indices: Vec<usize> = req
        .items
        .iter()
        .enumerate()
        .filter(|(_, it)| it.enabled)
        .map(|(i, _)| i)
        .collect();
    if enabled_indices.is_empty() {
        return Err(ExportError::Message(
            "Add and enable at least one image or GIF to combine.".to_string(),
        ));
    }

    if let Some(parent) = req.output_path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    send(ExportEvent::Status("Decoding source frames...".to_string()));
    let mut full_items: Vec<CombineItem> = Vec::with_capacity(enabled_indices.len());
    let mut full_frames: Vec<Vec<DecodedCombineFrame>> = Vec::with_capacity(enabled_indices.len());
    let mut full_durs: Vec<f64> = Vec::with_capacity(enabled_indices.len());

    for &orig_idx in &enabled_indices {
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(ExportError::Cancelled);
        }
        let item = &req.items[orig_idx];
        let (_w, _h, dur, frames) =
            decode_media_frames(&item.path, None, None).map_err(ExportError::Message)?;
        let mut cloned = item.clone();
        if frames.len() > 1 && dur > 0.05 {
            cloned.duration_secs = dur;
            cloned.is_animated = true;
        }
        full_durs.push(if cloned.is_animated { dur } else { 0.0 });
        full_frames.push(frames);
        full_items.push(cloned);
    }

    // Remap MatchItem index if any earlier items were disabled
    let remapped_sync = match req.sync_mode {
        LoopSyncMode::MatchItem(orig_ref) => enabled_indices
            .iter()
            .position(|&i| i == orig_ref)
            .map(LoopSyncMode::MatchItem)
            .unwrap_or(LoopSyncMode::MatchLongest),
        other => other,
    };

    let sync_plan = compute_sync_plan(&full_items, remapped_sync, req.master_speed);
    let fps = req.advanced.fps.clamp(1.0, req.format.max_fps());
    let bg_rgba = if req.transparent_bg {
        [0, 0, 0, 0]
    } else {
        [req.bg_color[0], req.bg_color[1], req.bg_color[2], 255]
    };

    let render_frames = |target_fps: f64,
                         scale_mult: f64,
                         stage_label: &str|
     -> Result<(Vec<RgbaImage>, u32, u32), ExportError> {
        let num_frames = (sync_plan.output_duration_secs * target_fps)
            .round()
            .max(1.0) as usize;
        let item_refs: Vec<&CombineItem> = full_items.iter().collect();
        let mut out_frames: Vec<RgbaImage> = Vec::with_capacity(num_frames);

        for f_idx in 0..num_frames {
            if cancel_flag.load(Ordering::Relaxed) {
                return Err(ExportError::Cancelled);
            }
            let t = (f_idx as f64) / target_fps;
            let mut per_item_imgs: Vec<RgbaImage> = Vec::with_capacity(full_items.len());
            for (k, item) in full_items.iter().enumerate() {
                let item_t = if sync_plan.per_item[k].is_animated {
                    t * sync_plan.per_item[k].effective_speed
                } else {
                    0.0
                };
                let raw = sample_frame_at(&full_frames[k], full_durs[k], item_t)
                    .ok_or_else(|| ExportError::Message("Failed sampling source frame.".to_string()))?;
                let transformed =
                    apply_item_transforms(raw, item.flip_h, item.flip_v, item.mirror);
                per_item_imgs.push(transformed);
            }
            let comp = composite_combine_frame(
                &item_refs,
                &per_item_imgs,
                req.layout,
                req.layout_opts,
                req.gap_px,
                bg_rgba,
            )
            .ok_or_else(|| ExportError::Message("Failed compositing frame.".to_string()))?;
            out_frames.push(comp);
            let prog = 0.05 + 0.40 * ((f_idx + 1) as f32 / num_frames as f32);
            send(ExportEvent::Progress(prog));
            send(ExportEvent::Status(format!(
                "{stage_label}: compositing frame {}/{}...",
                f_idx + 1,
                num_frames
            )));
        }

        // Optional Trim Transparency (union alpha bbox across all rendered frames!)
        if req.advanced.trim_transparency && !out_frames.is_empty() {
            let (sw, sh) = out_frames[0].dimensions();
            let mut min_x = u32::MAX;
            let mut min_y = u32::MAX;
            let mut max_x = 0u32;
            let mut max_y = 0u32;
            let mut found = false;
            let mut hit_full = false;
            for f in &out_frames {
                if update_alpha_bounds(
                    f.as_raw(),
                    sw,
                    sh,
                    &mut min_x,
                    &mut min_y,
                    &mut max_x,
                    &mut max_y,
                    &mut found,
                ) {
                    hit_full = true;
                    break;
                }
            }
            if !hit_full {
                if let Some(crop) = finalize_alpha_crop_box(found, min_x, min_y, max_x, max_y, sw, sh)
                    .filter(|b| b.is_trimmed())
                {
                    for f in &mut out_frames {
                        *f = image::imageops::crop_imm(f, crop.x, crop.y, crop.w, crop.h).to_image();
                    }
                }
            }
        }

        // Apply Resolution preset + optional target-size scale multiplier
        let (base_w, base_h) = out_frames[0].dimensions();
        let (mut target_w, mut target_h) = resolve_combine_target_size(
            base_w,
            base_h,
            req.resolution,
            req.custom_width,
            req.custom_height,
        );
        if scale_mult < 0.999 {
            let even = |v: f64| -> u32 { ((v.round() as u32).max(48)) & !1 };
            target_w = even((target_w as f64) * scale_mult).min(target_w);
            target_h = even((target_h as f64) * scale_mult).min(target_h);
        }
        if target_w != base_w || target_h != base_h {
            for f in &mut out_frames {
                *f = image::imageops::resize(f, target_w, target_h, FilterType::Lanczos3);
            }
        }

        // Optional Ping-Pong bounce
        if req.advanced.ping_pong && out_frames.len() >= 3 {
            let rev: Vec<RgbaImage> = out_frames[1..out_frames.len() - 1]
                .iter()
                .rev()
                .cloned()
                .collect();
            out_frames.extend(rev);
        }

        Ok((out_frames, target_w, target_h))
    };

    let target_bytes_opt = req
        .target_size_mb
        .filter(|&mb| mb.is_finite() && mb > 0.0)
        .map(|mb| (mb * 1_000_000.0).max(5_000.0) as u64);

    let mut base_adv = req.advanced.clone();
    if target_bytes_opt.is_some() {
        // When Target Filesize is active, automatically override Lossless / max-quality settings
        // just like Video Target Filesize mode does.
        match req.format {
            AnimFormat::Gif => {
                base_adv.gif_extra_effort = false;
                base_adv.gif_quality = base_adv.gif_quality.min(82);
                base_adv.gif_motion_quality = base_adv.gif_motion_quality.min(78);
                base_adv.gif_lossy_quality = base_adv.gif_lossy_quality.min(78);
            }
            AnimFormat::WebP => {
                base_adv.webp_lossless = false;
                base_adv.webp_quality = base_adv.webp_quality.min(80);
            }
            AnimFormat::Avif => {
                base_adv.avif_lossless = false;
                base_adv.avif_crf = base_adv.avif_crf.max(28);
            }
            AnimFormat::Apng => {
                base_adv.apng_lossless_rgb24 = false;
                base_adv.apng_palette_colors = base_adv.apng_palette_colors.min(128);
            }
        }
    }

    let (frames0, w0, h0) = render_frames(fps, 1.0, "Combine")?;
    let mut size_bytes = encode_rgba_frames_to_anim(
        &frames0,
        w0,
        h0,
        fps,
        req.format,
        &base_adv,
        &req.output_path,
        avail,
        cancel_flag,
        send,
    )?;

    if let Some(target_bytes) = target_bytes_opt {
        let target_mb = (target_bytes as f64) / 1_000_000.0;
        if size_bytes > target_bytes {
            let mut cur_adv = base_adv;
            let mut cur_fps = fps;
            let mut cur_scale = 1.0_f64;
            let min_scale = (48.0 / w0.min(h0).max(48) as f64).clamp(0.06, 0.25);

            for attempt in 1..=8usize {
                if cancel_flag.load(Ordering::Relaxed) {
                    return Err(ExportError::Cancelled);
                }
                let ratio = (target_bytes as f64) / (size_bytes.max(1) as f64);
                match req.format {
                    AnimFormat::Gif => {
                        cur_adv.gif_extra_effort = false;
                        let drop_q = if ratio < 0.35 {
                            28
                        } else if attempt == 1 {
                            22
                        } else {
                            16
                        };
                        cur_adv.gif_quality = cur_adv.gif_quality.saturating_sub(drop_q).max(1);
                        cur_adv.gif_motion_quality =
                            cur_adv.gif_motion_quality.saturating_sub(drop_q).max(1);
                        cur_adv.gif_lossy_quality =
                            cur_adv.gif_lossy_quality.saturating_sub(drop_q).max(1);
                    }
                    AnimFormat::WebP => {
                        cur_adv.webp_lossless = false;
                        let drop_q = if ratio < 0.4 { 26 } else { 18 };
                        cur_adv.webp_quality = cur_adv.webp_quality.saturating_sub(drop_q).max(1);
                    }
                    AnimFormat::Avif => {
                        cur_adv.avif_lossless = false;
                        let bump_crf = if ratio < 0.4 { 10 } else { 7 };
                        cur_adv.avif_crf = (cur_adv.avif_crf + bump_crf).min(63);
                    }
                    AnimFormat::Apng => {
                        cur_adv.apng_lossless_rgb24 = false;
                        cur_adv.apng_palette_colors = match attempt {
                            1 => cur_adv.apng_palette_colors.min(128),
                            2 => cur_adv.apng_palette_colors.min(64),
                            3 => cur_adv.apng_palette_colors.min(32),
                            _ => cur_adv.apng_palette_colors.min(16),
                        };
                    }
                }
                if req.allow_resolution_resize && (ratio < 0.85 || attempt >= 2) {
                    let mul = (ratio.sqrt() * 0.90).clamp(0.42, 0.88);
                    cur_scale = (cur_scale * mul).max(min_scale);
                }
                if (attempt >= 2 || (!req.allow_resolution_resize && ratio < 0.65))
                    && cur_fps > 4.0
                    && ratio < 0.90
                {
                    let min_fps = if req.allow_resolution_resize { 4.0 } else { 2.0 };
                    let fps_mul = if !req.allow_resolution_resize && ratio < 0.45 {
                        0.60
                    } else {
                        0.76
                    };
                    cur_fps = (cur_fps * fps_mul).max(min_fps);
                }

                let lbl = format!(
                    "Optimizing to fit {:.2} MB (was {}, pass {}/8)",
                    target_mb,
                    format_file_size(size_bytes),
                    attempt
                );
                let (opt_frames, ow, oh) = render_frames(cur_fps, cur_scale, &lbl)?;
                size_bytes = encode_rgba_frames_to_anim(
                    &opt_frames,
                    ow,
                    oh,
                    cur_fps,
                    req.format,
                    &cur_adv,
                    &req.output_path,
                    avail,
                    cancel_flag,
                    send,
                )?;
                if size_bytes <= target_bytes {
                    break;
                }
            }
        }
    }

    send(ExportEvent::Progress(1.0));
    Ok((req.output_path.clone(), size_bytes))
}

fn resolve_combine_target_size(
    src_w: u32,
    src_h: u32,
    preset: ResolutionPreset,
    custom_w: Option<u32>,
    custom_h: Option<u32>,
) -> (u32, u32) {
    let sw = src_w.max(2) as f64;
    let sh = src_h.max(2) as f64;
    let ar = sw / sh;
    let even = |v: f64| -> u32 { ((v.round() as u32).max(2)) & !1 };

    if let Some(h) = preset.preset_height() {
        return (even(h as f64 * ar), h);
    }
    match preset {
        ResolutionPreset::Original => (even(sw), even(sh)),
        ResolutionPreset::Custom => match (
            custom_w.filter(|&w| w >= 2),
            custom_h.filter(|&h| h >= 2),
        ) {
            (Some(w), Some(h)) => (w & !1, h & !1),
            (Some(w), None) => (w & !1, even((w & !1) as f64 / ar)),
            (None, Some(h)) => (even((h & !1) as f64 * ar), h & !1),
            (None, None) => (even(sw), even(sh)),
        },
        _ => (even(sw), even(sh)),
    }
}

struct CombineGifskiProgress<'a, F: Fn(ExportEvent) + Sync> {
    written: usize,
    total: usize,
    cancel_flag: &'a AtomicBool,
    send: &'a F,
}

impl<F: Fn(ExportEvent) + Sync> ProgressReporter for CombineGifskiProgress<'_, F> {
    fn increase(&mut self) -> bool {
        if self.cancel_flag.load(Ordering::Relaxed) {
            return false;
        }
        self.written += 1;
        let ratio = (self.written as f32 / self.total.max(1) as f32).clamp(0.0, 0.99);
        (self.send)(ExportEvent::Progress(0.45 + 0.54 * ratio));
        (self.send)(ExportEvent::Status(format!(
            "Encoding combined GIF (gifski)... {:.0}%",
            ratio * 100.0
        )));
        true
    }

    fn written_bytes(&mut self, _bytes: u64) {}
}

#[allow(clippy::too_many_arguments)]
fn encode_rgba_frames_to_anim(
    frames: &[RgbaImage],
    width: u32,
    height: u32,
    fps: f64,
    format: AnimFormat,
    adv: &AnimAdvancedSettings,
    output_path: &Path,
    avail: &AvailableEncoders,
    cancel_flag: &Arc<AtomicBool>,
    send: &(impl Fn(ExportEvent) + Sync),
) -> Result<u64, ExportError> {
    if frames.is_empty() {
        return Err(ExportError::Message(
            "No frames to encode for combine export.".to_string(),
        ));
    }

    match format {
        AnimFormat::Gif => {
            let repeat = match adv.loop_mode {
                LoopMode::Infinite => gifski::Repeat::Infinite,
                LoopMode::Once => gifski::Repeat::Finite(0),
                LoopMode::Count(n) => gifski::Repeat::Finite(n.saturating_sub(1)),
            };
            let settings = gifski::Settings {
                width: Some(width),
                height: Some(height),
                quality: adv.gif_quality.clamp(1, 100),
                fast: adv.gif_fast,
                repeat,
            };
            let (collector, mut writer) = gifski::new(settings)
                .map_err(|e| ExportError::Message(format!("Failed initializing gifski: {e}")))?;
            #[allow(deprecated)]
            {
                writer.set_extra_effort(adv.gif_extra_effort);
                writer.set_motion_quality(adv.gif_motion_quality.clamp(1, 100));
                writer.set_lossy_quality(adv.gif_lossy_quality.clamp(1, 100));
            }

            let out_file = File::create(output_path)
                .map_err(|e| ExportError::Message(format!("Could not create output GIF: {e}")))?;
            let buf_writer = BufWriter::new(out_file);
            let fw = width as usize;
            let fh = height as usize;

            let mut feed_err: Option<ExportError> = None;
            let mut write_err: Option<ExportError> = None;

            thread::scope(|scope| {
                let feeder = scope.spawn(move || -> Result<(), ExportError> {
                    for (idx, frame) in frames.iter().enumerate() {
                        if cancel_flag.load(Ordering::Relaxed) {
                            drop(collector);
                            return Err(ExportError::Cancelled);
                        }
                        let pixels: Vec<RGBA8> = frame
                            .as_raw()
                            .chunks_exact(4)
                            .map(|c| RGBA8::new(c[0], c[1], c[2], c[3]))
                            .collect();
                        let img = ImgVec::new(pixels, fw, fh);
                        let pts = (idx as f64) / fps;
                        collector
                            .add_frame_rgba(idx, img, pts)
                            .map_err(|e| ExportError::Message(format!("gifski frame error: {e}")))?;
                    }
                    drop(collector);
                    Ok(())
                });

                let mut reporter = CombineGifskiProgress {
                    written: 0,
                    total: frames.len(),
                    cancel_flag,
                    send,
                };
                if let Err(err) = writer.write(buf_writer, &mut reporter) {
                    if cancel_flag.load(Ordering::Relaxed) {
                        write_err = Some(ExportError::Cancelled);
                    } else {
                        write_err = Some(ExportError::Message(format!("gifski write error: {err}")));
                    }
                }
                match feeder.join() {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => feed_err = Some(e),
                    Err(_) => {
                        feed_err = Some(ExportError::Message("GIF feeder panicked.".to_string()))
                    }
                }
            });

            if cancel_flag.load(Ordering::Relaxed) {
                return Err(ExportError::Cancelled);
            }
            if let Some(e) = feed_err.or(write_err) {
                return Err(e);
            }
        }
        AnimFormat::WebP | AnimFormat::Avif | AnimFormat::Apng => {
            send(ExportEvent::Status(format!(
                "Encoding combined {}...",
                format.short_name()
            )));
            let mut cmd = crate::platform::tool_command("ffmpeg");
            cmd.args([
                "-y",
                "-v",
                "error",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-s",
                &format!("{width}x{height}"),
                "-r",
                &format!("{fps:.4}"),
                "-i",
                "pipe:0",
                "-an",
            ]);

            match format {
                AnimFormat::WebP => {
                    if adv.webp_lossless {
                        cmd.args(["-pix_fmt", "bgra"]);
                    }
                    let q_str = if adv.webp_lossless {
                        "100".to_string()
                    } else {
                        adv.webp_quality.min(100).to_string()
                    };
                    cmd.args([
                        "-c:v",
                        "libwebp_anim",
                        "-lossless",
                        if adv.webp_lossless { "1" } else { "0" },
                        "-quality",
                        &q_str,
                        "-compression_level",
                        &adv.webp_compression_level.min(6).to_string(),
                    ]);
                    let loop_val: u16 = match adv.loop_mode {
                        LoopMode::Infinite => 0,
                        LoopMode::Once => 1,
                        LoopMode::Count(n) => n.max(1),
                    };
                    cmd.args(["-loop", &loop_val.to_string()]);
                    for tok in split_extra_args(&adv.extra_args) {
                        cmd.arg(tok);
                    }
                    cmd.args(["-f", "webp"]).arg(output_path);
                }
                AnimFormat::Avif => {
                    let enc = if avail.has("libsvtav1") {
                        "libsvtav1"
                    } else if avail.has("libaom-av1") {
                        "libaom-av1"
                    } else {
                        return Err(ExportError::Message(
                            "No AV1 encoder available for AVIF.".to_string(),
                        ));
                    };
                    cmd.args(["-c:v", enc]);
                    if enc == "libsvtav1" {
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
                        let crf = if adv.avif_lossless {
                            0
                        } else {
                            adv.avif_crf.min(63)
                        };
                        cmd.args(["-crf", &crf.to_string(), "-b:v", "0", "-cpu-used", "6"]);
                    }
                    let pix_fmt = if adv.avif_pix_fmt.trim().is_empty() {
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
                    cmd.args(["-f", "avif"]).arg(output_path);
                }
                AnimFormat::Apng => {
                    if adv.apng_lossless_rgb24 {
                        cmd.args(["-pix_fmt", "rgba"]);
                    } else {
                        let colors = adv.apng_palette_colors.clamp(16, 256);
                        let dither = if adv.apng_dither.trim().is_empty() {
                            "sierra2_4a"
                        } else {
                            adv.apng_dither.trim()
                        };
                        cmd.args([
                            "-filter_complex",
                            &format!(
                                "[0:v]split[p0][p1];[p0]palettegen=max_colors={colors}:stats_mode=diff[pal];[p1][pal]paletteuse=dither={dither}:diff_mode=rectangle[vout]"
                            ),
                            "-map",
                            "[vout]",
                        ]);
                    }
                    let plays: u16 = match adv.loop_mode {
                        LoopMode::Infinite => 0,
                        LoopMode::Once => 1,
                        LoopMode::Count(n) => n.max(1),
                    };
                    cmd.args([
                        "-c:v",
                        "apng",
                        "-compression_level",
                        &adv.apng_compression_level.min(9).to_string(),
                        "-plays",
                        &plays.to_string(),
                    ]);
                    for tok in split_extra_args(&adv.extra_args) {
                        cmd.arg(tok);
                    }
                    cmd.args(["-f", "apng"]).arg(output_path);
                }
                AnimFormat::Gif => unreachable!(),
            }

            cmd.stdin(Stdio::piped()).stderr(Stdio::piped());
            let mut child = cmd
                .spawn()
                .map_err(|e| ExportError::Message(format!("Failed spawning ffmpeg: {e}")))?;
            if let Some(mut stdin) = child.stdin.take() {
                for (i, frame) in frames.iter().enumerate() {
                    if cancel_flag.load(Ordering::Relaxed) {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(ExportError::Cancelled);
                    }
                    if stdin.write_all(frame.as_raw()).is_err() {
                        break;
                    }
                    let ratio = (i + 1) as f32 / frames.len() as f32;
                    send(ExportEvent::Progress(0.45 + 0.50 * ratio));
                }
            }
            let out = child
                .wait_with_output()
                .map_err(|e| ExportError::Message(format!("ffmpeg wait error: {e}")))?;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr);
                return Err(ExportError::Message(extract_meaningful_ffmpeg_error(&stderr)));
            }
        }
    }

    fs::metadata(output_path)
        .map(|m| m.len())
        .map_err(|e| ExportError::Message(format!("Output missing after combine export: {e}")))
}

fn sample_frame_at(
    frames: &[DecodedCombineFrame],
    duration_secs: f64,
    time_secs: f64,
) -> Option<&RgbaImage> {
    if frames.is_empty() {
        return None;
    }
    if frames.len() == 1 || duration_secs <= 0.001 {
        return Some(&frames[0].image);
    }
    let wrapped = time_secs.rem_euclid(duration_secs);
    // Binary search by start_secs
    let idx = frames
        .partition_point(|f| f.start_secs <= wrapped)
        .saturating_sub(1)
        .min(frames.len() - 1);
    Some(&frames[idx].image)
}

/// Decode frames for any GIF, animated/static WebP, PNG/JPG/BMP, APNG, AVIF, or video file.
/// If `max_dim` is `Some(d)`, frames are thumbnailed to fit `d×d` (used for smooth live UI preview).
/// If `max_frames` is `Some(n)`, evenly sub-samples very long animations for preview responsiveness.
fn decode_media_frames(
    path: &Path,
    max_dim: Option<u32>,
    max_frames: Option<usize>,
) -> Result<(u32, u32, f64, Vec<DecodedCombineFrame>), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    // 1) Pure-Rust GIF decoder
    if ext == "gif" {
        if let Ok(file) = File::open(path) {
            if let Ok(dec) = image::codecs::gif::GifDecoder::new(BufReader::new(file)) {
                return collect_image_frames(dec.into_frames(), max_dim, max_frames);
            }
        }
    }

    // 2) Pure-Rust WebP decoder (animated or static)
    if ext == "webp" {
        if let Ok(file) = File::open(path) {
            if let Ok(dec) = image::codecs::webp::WebPDecoder::new(BufReader::new(file)) {
                if dec.has_animation() {
                    return collect_image_frames(dec.into_frames(), max_dim, max_frames);
                }
            }
        }
    }

    // 3) Static images (PNG / JPG / BMP / static WebP)
    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp") {
        let img = image::open(path)
            .map_err(|e| format!("Could not open image '{}': {e}", path.display()))?;
        let src_w = img.width().max(1);
        let src_h = img.height().max(1);
        let rgba = match max_dim {
            Some(d) => img.thumbnail(d, d).to_rgba8(),
            None => img.to_rgba8(),
        };
        return Ok((
            src_w,
            src_h,
            0.0,
            vec![DecodedCombineFrame {
                image: Arc::new(rgba),
                start_secs: 0.0,
            }],
        ));
    }

    // 4) Fallback via FFmpeg (APNG, AVIF, MP4, WebM, MOV, etc.)
    decode_via_ffmpeg_rgba(path, max_dim, max_frames)
}

fn collect_image_frames(
    frames_iter: image::Frames<'_>,
    max_dim: Option<u32>,
    max_frames: Option<usize>,
) -> Result<(u32, u32, f64, Vec<DecodedCombineFrame>), String> {
    let mut raw_list: Vec<(RgbaImage, f64)> = Vec::new();
    let mut src_w = 0u32;
    let mut src_h = 0u32;

    for frame_res in frames_iter {
        let frame = frame_res.map_err(|e| format!("Failed decoding animation frame: {e}"))?;
        let (num, den) = frame.delay().numer_denom_ms();
        let ms = if den > 0 && num > 0 {
            (num as f64 / den as f64).max(10.0)
        } else {
            100.0
        };
        let buf = frame.into_buffer();
        if src_w == 0 {
            src_w = buf.width().max(1);
            src_h = buf.height().max(1);
        }
        let img = match max_dim {
            Some(d) if buf.width() > d || buf.height() > d => {
                DynamicImage::ImageRgba8(buf).thumbnail(d, d).to_rgba8()
            }
            _ => buf,
        };
        raw_list.push((img, ms / 1000.0));
    }

    if raw_list.is_empty() {
        return Err("Animation contained zero frames.".to_string());
    }

    let total_dur: f64 = raw_list.iter().map(|(_, d)| *d).sum();
    let mut out = Vec::new();
    let mut cursor = 0.0;

    if let Some(limit) = max_frames {
        if raw_list.len() > limit && limit >= 2 {
            let step = raw_list.len() as f64 / limit as f64;
            for k in 0..limit {
                let idx = ((k as f64) * step).floor() as usize;
                let idx = idx.min(raw_list.len() - 1);
                let dur = total_dur / (limit as f64);
                out.push(DecodedCombineFrame {
                    image: Arc::new(raw_list[idx].0.clone()),
                    start_secs: cursor,
                });
                cursor += dur;
            }
            return Ok((src_w, src_h, total_dur, out));
        }
    }

    for (img, dur) in raw_list {
        out.push(DecodedCombineFrame {
            image: Arc::new(img),
            start_secs: cursor,
        });
        cursor += dur;
    }
    Ok((src_w, src_h, total_dur, out))
}

fn decode_via_ffmpeg_rgba(
    path: &Path,
    max_dim: Option<u32>,
    max_frames: Option<usize>,
) -> Result<(u32, u32, f64, Vec<DecodedCombineFrame>), String> {
    let info = probe_media(path, None, None, false)?;
    let src_w = info.width.max(2);
    let src_h = info.height.max(2);
    let dur = info.duration_secs.clamp(0.1, 30.0);
    let mut sample_fps = if info.fps > 0.0 {
        info.fps.clamp(5.0, 30.0)
    } else {
        15.0
    };
    if let Some(limit) = max_frames {
        if dur * sample_fps > limit as f64 {
            sample_fps = (limit as f64 / dur).clamp(2.0, 30.0);
        }
    }

    let (dec_w, dec_h) = if let Some(d) = max_dim {
        if src_w > d || src_h > d {
            let s = (d as f64 / src_w as f64).min(d as f64 / src_h as f64);
            (
                ((src_w as f64 * s).round() as u32).max(2) & !1,
                ((src_h as f64 * s).round() as u32).max(2) & !1,
            )
        } else {
            (src_w, src_h)
        }
    } else {
        (src_w, src_h)
    };

    let mut cmd = crate::platform::tool_command("ffmpeg");
    cmd.args(["-v", "error", "-nostdin"])
        .arg("-i")
        .arg(path)
        .args([
            "-t",
            &format!("{dur:.4}"),
            "-vf",
            &format!("fps={sample_fps:.4},scale={dec_w}:{dec_h}:flags=lanczos"),
            "-an",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let out = cmd
        .output()
        .map_err(|e| format!("Could not decode {} via ffmpeg: {e}", path.display()))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err(format!("Could not decode frames from {}", path.display()));
    }

    let frame_bytes = (dec_w as usize) * (dec_h as usize) * 4;
    let frame_dur = 1.0 / sample_fps;
    let mut frames = Vec::new();
    for (i, chunk) in out.stdout.chunks_exact(frame_bytes).enumerate() {
        if let Some(img) = RgbaImage::from_raw(dec_w, dec_h, chunk.to_vec()) {
            frames.push(DecodedCombineFrame {
                image: Arc::new(img),
                start_secs: (i as f64) * frame_dur,
            });
        }
    }
    if frames.is_empty() {
        return Err("Decoded zero frames.".to_string());
    }
    let total_dur = (frames.len() as f64) * frame_dur;
    Ok((src_w, src_h, total_dur, frames))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::QualityPreset;

    fn make_test_gif(path: &Path, w: u32, h: u32, frame_count: u8, delay_ms: u32, color: [u8; 4]) {
        let mut frames = Vec::new();
        for i in 0..frame_count {
            let mut img = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 0]));
            // Draw a distinctive bar on the left side so flip/mirror is pixel-verifiable
            for y in 0..h {
                for x in 0..(w / 2) {
                    img.put_pixel(
                        x,
                        y,
                        Rgba([
                            color[0].saturating_sub(i * 15),
                            color[1],
                            color[2],
                            color[3],
                        ]),
                    );
                }
            }
            frames.push(image::Frame::from_parts(
                img,
                0,
                0,
                image::Delay::from_numer_denom_ms(delay_ms, 1),
            ));
        }
        let f = File::create(path).unwrap();
        let mut enc = image::codecs::gif::GifEncoder::new(f);
        enc.encode_frames(frames.into_iter()).unwrap();
    }

    #[test]
    fn flip_and_mirror_transforms_work_pixel_accurately() {
        let mut img = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 255]));
        img.put_pixel(0, 0, Rgba([255, 0, 0, 255])); // top-left red

        let fh = apply_item_transforms(&img, true, false, MirrorMode::Off);
        assert_eq!(fh.get_pixel(3, 0)[0], 255, "hflip moves top-left to top-right");
        assert_eq!(fh.get_pixel(0, 0)[0], 0);

        let fv = apply_item_transforms(&img, false, true, MirrorMode::Off);
        assert_eq!(fv.get_pixel(0, 3)[0], 255, "vflip moves top-left to bottom-left");

        let mlr = apply_item_transforms(&img, false, false, MirrorMode::LeftToRight);
        assert_eq!(mlr.get_pixel(0, 0)[0], 255);
        assert_eq!(mlr.get_pixel(3, 0)[0], 255, "mirror L->R duplicates left onto right");
    }

    #[test]
    fn combines_two_gifs_side_by_side_stacked_and_on_top_with_loop_sync_and_target_size() {
        let dir = tempfile::tempdir().expect("tempdir");
        let gif_a = dir.path().join("a.gif"); // 0.6s (6 frames @ 100ms)
        let gif_b = dir.path().join("b.gif"); // 1.2s (12 frames @ 100ms)
        make_test_gif(&gif_a, 80, 60, 6, 100, [240, 40, 40, 255]);
        make_test_gif(&gif_b, 80, 60, 12, 100, [40, 220, 60, 255]);

        let mut item_a = CombineItem::load_from_path(1, gif_a).expect("load a");
        let mut item_b = CombineItem::load_from_path(2, gif_b).expect("load b");
        item_b.flip_h = true;

        // Verify SmartMultiple sync: 0.6s loops 2x to match 1.2s at 1.0x speed!
        let plan_smart = compute_sync_plan(&[item_a.clone(), item_b.clone()], LoopSyncMode::SmartMultiple, 1.0);
        assert!((plan_smart.output_duration_secs - 1.2).abs() < 0.05);
        assert_eq!(plan_smart.per_item[0].loop_count, 2);
        assert_eq!(plan_smart.per_item[1].loop_count, 1);

        // Verify MatchShortest sync: 1.2s speeds up 2.0x to match 0.6s!
        let plan_short = compute_sync_plan(&[item_a.clone(), item_b.clone()], LoopSyncMode::MatchShortest, 1.0);
        assert!((plan_short.output_duration_secs - 0.6).abs() < 0.05);
        assert!((plan_short.per_item[1].effective_speed - 2.0).abs() < 0.05);

        let avail = AvailableEncoders::detect();
        let cancel = Arc::new(AtomicBool::new(false));
        let noop = |_ev: ExportEvent| {};

        // 1) Side by Side export (80+80 = 160x60)
        let out_sbs = dir.path().join("sbs.gif");
        let req_sbs = CombineExportRequest {
            items: vec![item_a.clone(), item_b.clone()],
            layout: CombineLayout::SideBySide,
            layout_opts: CombineLayoutOptions::default(),
            sync_mode: LoopSyncMode::MatchLongest,
            master_speed: 1.0,
            gap_px: 0,
            transparent_bg: false,
            bg_color: [0, 0, 0],
            output_path: out_sbs.clone(),
            format: AnimFormat::Gif,
            advanced: AnimAdvancedSettings::from_preset(AnimFormat::Gif, QualityPreset::Medium, 10.0),
            resolution: ResolutionPreset::Original,
            custom_width: None,
            custom_height: None,
            target_size_mb: Some(1.0),
            allow_resolution_resize: true,
        };
        let (p_sbs, sz_sbs) =
            run_combine_export_sync(&req_sbs, &avail, &cancel, &noop).expect("sbs combine");
        assert!(sz_sbs > 100 && sz_sbs <= 1_000_000);
        let probed_sbs = probe_media(&p_sbs, None, None, false).expect("probe sbs");
        assert_eq!((probed_sbs.width, probed_sbs.height), (160, 60));

        // 2) Stacked Vertically (80 x 120)
        let out_stack = dir.path().join("stacked.gif");
        let req_stack = CombineExportRequest {
            layout: CombineLayout::StackedVertical,
            output_path: out_stack,
            ..req_sbs.clone()
        };
        let (p_stack, _) =
            run_combine_export_sync(&req_stack, &avail, &cancel, &noop).expect("stack combine");
        let probed_stack = probe_media(&p_stack, None, None, false).expect("probe stack");
        assert_eq!((probed_stack.width, probed_stack.height), (80, 120));

        // 3) Freeform / Layered (matching Item #1's 80 x 60) with mirror mode enabled on item_a
        item_a.mirror = MirrorMode::LeftToRight;
        let out_top = dir.path().join("ontop.gif");
        let req_top = CombineExportRequest {
            items: vec![item_a, item_b],
            layout: CombineLayout::Freeform,
            layout_opts: CombineLayoutOptions {
                grid_columns: 0,
                canvas_width: 80,
                canvas_height: 60,
            },
            sync_mode: LoopSyncMode::SmartMultiple,
            output_path: out_top,
            ..req_sbs
        };
        let (p_top, sz_top) =
            run_combine_export_sync(&req_top, &avail, &cancel, &noop).expect("ontop combine");
        assert!(sz_top > 100);
        let probed_top = probe_media(&p_top, None, None, false).expect("probe ontop");
        assert_eq!((probed_top.width, probed_top.height), (80, 60));
    }

    #[test]
    fn grid_and_freeform_canvas_layouts_composite_exact_dimensions() {
        let mk = |id: u64, rgba: [u8; 4]| {
            let img = RgbaImage::from_pixel(40, 30, Rgba(rgba));
            let item = CombineItem {
                id,
                path: PathBuf::from("m.png"),
                name: format!("m{id}"),
                enabled: true,
                src_width: 40,
                src_height: 30,
                duration_secs: 0.0,
                is_animated: false,
                flip_h: false,
                flip_v: false,
                mirror: MirrorMode::Off,
                manual_speed: 1.0,
                pos_x: 0.25 * id as f32,
                pos_y: 0.5,
                scale: 0.5,
                rotation_deg: if id == 2 { 30.0 } else { 0.0 },
                opacity: 1.0,
                preview_frames: vec![DecodedCombineFrame {
                    image: Arc::new(img.clone()),
                    start_secs: 0.0,
                }],
            };
            (item, img)
        };
        let (i1, f1) = mk(1, [255, 0, 0, 255]);
        let (i2, f2) = mk(2, [0, 255, 0, 255]);
        let (i3, f3) = mk(3, [0, 0, 255, 255]);
        let items = [&i1, &i2, &i3];
        let frames = vec![f1, f2, f3];

        // Grid (auto 2x2 for 3 items, gap=4): width = 2*40+4 = 84, height = 2*30+4 = 64
        let grid = composite_combine_frame(
            &items,
            &frames,
            CombineLayout::Grid,
            CombineLayoutOptions::default(),
            4,
            [0, 0, 0, 0],
        )
        .expect("grid");
        assert_eq!(grid.dimensions(), (84, 64));

        // Freeform Canvas with explicit 320x200 size
        let free = composite_combine_frame(
            &items,
            &frames,
            CombineLayout::Freeform,
            CombineLayoutOptions {
                grid_columns: 0,
                canvas_width: 320,
                canvas_height: 200,
            },
            0,
            [10, 10, 10, 255],
        )
        .expect("freeform");
        assert_eq!(free.dimensions(), (320, 200));
    }
}
