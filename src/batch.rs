use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{mpsc, Arc};
use std::thread;

use eframe::egui;
use image::{AnimationDecoder, DynamicImage};

use crate::anim_export::{
    detect_alpha_crop_for_image_files, detect_alpha_crop_for_media, finalize_alpha_crop_box,
    run_anim_export_sync, update_alpha_bounds, AlphaCropBox, AnimAdvancedSettings,
    AnimExportRequest, AnimFormat,
};
use crate::caption::CaptionConfig;
use crate::export::{
    AspectFitMode, AspectRatioMode, AvailableEncoders, ExportError, ExportEvent, ResolutionPreset,
};
use crate::media::{format_timestamp, probe_media, MediaInfo};
use crate::overlay::ImageOverlay;

const BATCH_VIDEO_EXTS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "m4v", "flv", "wmv", "ts",
];
const BATCH_ANIM_IMAGE_EXTS: &[&str] = &["gif", "apng", "avif"];
const BATCH_SEQ_IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp"];
const MAX_SCAN_DEPTH: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchFilter {
    All,
    VideosOnly,
    AnimatedOnly,
    SequencesOnly,
}

impl BatchFilter {
    pub const ALL: [BatchFilter; 4] = [
        BatchFilter::All,
        BatchFilter::VideosOnly,
        BatchFilter::AnimatedOnly,
        BatchFilter::SequencesOnly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BatchFilter::All => "All",
            BatchFilter::VideosOnly => "Videos",
            BatchFilter::AnimatedOnly => "Animated Images",
            BatchFilter::SequencesOnly => "Image Sequences",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchOutputMode {
    NextToSource,
    SingleFolder,
}

#[derive(Debug, Clone)]
pub enum BatchItemKind {
    Video {
        path: PathBuf,
        file_size_bytes: u64,
    },
    AnimatedImage {
        path: PathBuf,
        file_size_bytes: u64,
        format_label: String,
    },
    ImageSequence {
        dir: PathBuf,
        frames: Vec<PathBuf>,
        excluded: BTreeSet<usize>,
        width: u32,
        height: u32,
        ext_summary: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum BatchItemStatus {
    Idle,
    Queued,
    Running { progress: f32, message: String },
    Done { output_path: PathBuf, size_bytes: u64 },
    Failed(String),
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct BatchItem {
    pub id: u64,
    pub selected: bool,
    pub display_name: String,
    pub rel_path: String,
    pub kind: BatchItemKind,
    pub status: BatchItemStatus,
    /// Optional custom output filename stem typed by the user (empty = use default/template).
    pub custom_output_name: String,
    /// Optional per-item text caption override (`None` = inherit shared batch caption).
    pub custom_caption: Option<CaptionConfig>,
    /// Optional per-item image overlay override (`(enabled, overlays)`; `None` = inherit shared batch overlays).
    pub custom_overlays: Option<(bool, Vec<ImageOverlay>)>,
}

impl BatchItem {
    pub fn is_video(&self) -> bool {
        matches!(self.kind, BatchItemKind::Video { .. })
    }

    pub fn is_animated_image(&self) -> bool {
        matches!(self.kind, BatchItemKind::AnimatedImage { .. })
    }

    pub fn is_sequence(&self) -> bool {
        matches!(self.kind, BatchItemKind::ImageSequence { .. })
    }

    pub fn has_custom_caption(&self) -> bool {
        self.custom_caption.is_some()
    }

    pub fn has_custom_overlays(&self) -> bool {
        self.custom_overlays.is_some()
    }

    pub fn default_stem(&self) -> String {
        match &self.kind {
            BatchItemKind::Video { path, .. } | BatchItemKind::AnimatedImage { path, .. } => path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "clip".to_string()),
            BatchItemKind::ImageSequence { .. } => self.display_name.clone(),
        }
    }

    pub fn parent_folder_name(&self, root: &Path) -> String {
        let p = match &self.kind {
            BatchItemKind::Video { path, .. } | BatchItemKind::AnimatedImage { path, .. } => {
                path.parent()
            }
            BatchItemKind::ImageSequence { dir, .. } => dir.parent(),
        };
        p.and_then(|d| d.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                root.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| "batch".to_string())
    }

    pub fn matches_filter(&self, filter: BatchFilter) -> bool {
        match filter {
            BatchFilter::All => true,
            BatchFilter::VideosOnly => self.is_video(),
            BatchFilter::AnimatedOnly => self.is_animated_image(),
            BatchFilter::SequencesOnly => self.is_sequence(),
        }
    }

    /// Returns `(included_count, total_count)` for an `ImageSequence`.
    pub fn sequence_frame_counts(&self) -> Option<(usize, usize)> {
        match &self.kind {
            BatchItemKind::ImageSequence {
                frames, excluded, ..
            } => {
                let total = frames.len();
                let excl = excluded.iter().filter(|&&i| i < total).count();
                Some((total.saturating_sub(excl), total))
            }
            _ => None,
        }
    }

    pub fn detail_summary(&self) -> String {
        match &self.kind {
            BatchItemKind::Video {
                file_size_bytes, ..
            }
            | BatchItemKind::AnimatedImage {
                file_size_bytes, ..
            } => crate::export::format_file_size(*file_size_bytes),
            BatchItemKind::ImageSequence {
                frames,
                excluded,
                width,
                height,
                ext_summary,
                ..
            } => {
                let total = frames.len();
                let excl = excluded.iter().filter(|&&i| i < total).count();
                let active = total.saturating_sub(excl);
                let first = frames
                    .iter()
                    .enumerate()
                    .find(|(i, _)| !excluded.contains(i))
                    .or_else(|| frames.first().map(|p| (0, p)))
                    .and_then(|(_, p)| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let last = frames
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|(i, _)| !excluded.contains(i))
                    .or_else(|| frames.last().map(|p| (total.saturating_sub(1), p)))
                    .and_then(|(_, p)| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let dims = if *width > 0 && *height > 0 {
                    format!("{width}×{height} • ")
                } else {
                    String::new()
                };
                if excl > 0 {
                    format!("{dims}{active}/{total} {ext_summary} ({first} → {last})")
                } else {
                    format!("{dims}{total} {ext_summary} ({first} → {last})")
                }
            }
        }
    }
}

/// Fast pure-Rust header check to distinguish animated WebP from static WebP images.
fn is_animated_webp(path: &Path) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    let Ok(decoder) = image::codecs::webp::WebPDecoder::new(BufReader::new(file)) else {
        return false;
    };
    decoder.has_animation()
}

/// Fast pure-Rust header check to distinguish animated PNG (APNG `acTL` chunk) from static PNGs.
fn is_animated_png(path: &Path) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    let Ok(decoder) = image::codecs::png::PngDecoder::new(BufReader::new(file)) else {
        return false;
    };
    decoder.is_apng().unwrap_or(false)
}

/// Natural numeric string comparison (`"2.png" < "10.png"`, `"frame_1.png" < "frame_50.png"`).
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.bytes().peekable();
    let mut bi = b.bytes().peekable();

    loop {
        match (ai.peek(), bi.peek()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&ac), Some(&bc)) => {
                if ac.is_ascii_digit() && bc.is_ascii_digit() {
                    let mut a_digits = Vec::new();
                    while let Some(&c) = ai.peek() {
                        if c.is_ascii_digit() {
                            a_digits.push(c);
                            ai.next();
                        } else {
                            break;
                        }
                    }
                    let mut b_digits = Vec::new();
                    while let Some(&c) = bi.peek() {
                        if c.is_ascii_digit() {
                            b_digits.push(c);
                            bi.next();
                        } else {
                            break;
                        }
                    }
                    let a_trim = trim_leading_zeros(&a_digits);
                    let b_trim = trim_leading_zeros(&b_digits);
                    let ord = a_trim
                        .len()
                        .cmp(&b_trim.len())
                        .then_with(|| a_trim.cmp(b_trim))
                        .then_with(|| a_digits.len().cmp(&b_digits.len()));
                    if ord != Ordering::Equal {
                        return ord;
                    }
                } else {
                    let ord = ac.to_ascii_lowercase().cmp(&bc.to_ascii_lowercase());
                    if ord != Ordering::Equal {
                        return ord;
                    }
                    ai.next();
                    bi.next();
                }
            }
        }
    }
}

fn trim_leading_zeros(digits: &[u8]) -> &[u8] {
    let first_non_zero = digits.iter().position(|&b| b != b'0');
    match first_non_zero {
        Some(idx) => &digits[idx..],
        None => &digits[digits.len().saturating_sub(1)..],
    }
}

/// Recursively crawl `root` and all subdirectories to discover both video files
/// and self-contained image sequence folders (`>= 2` images in a directory).
pub fn scan_directory(root: &Path) -> Result<Vec<BatchItem>, String> {
    if !root.is_dir() {
        return Err(format!("Folder does not exist: {}", root.display()));
    }

    let mut items = Vec::new();
    let mut next_id: u64 = 1;
    crawl_dir(root, root, 0, &mut next_id, &mut items);

    items.sort_by(|a, b| natural_cmp(&a.rel_path, &b.rel_path));
    Ok(items)
}

fn crawl_dir(
    root: &Path,
    dir: &Path,
    depth: usize,
    next_id: &mut u64,
    out: &mut Vec<BatchItem>,
) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }

    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };

    let mut subdirs: Vec<PathBuf> = Vec::new();
    let mut videos: Vec<(PathBuf, u64)> = Vec::new();
    let mut anim_images: Vec<(PathBuf, u64, String)> = Vec::new();
    let mut images: Vec<PathBuf> = Vec::new();

    for entry in read_dir.flatten() {
        let path = entry.path();
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy();
        if name_str.starts_with('.') {
            continue;
        }

        let Ok(meta) = entry.metadata() else {
            continue;
        };

        if meta.is_dir() {
            subdirs.push(path);
        } else if meta.is_file() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            if BATCH_VIDEO_EXTS.contains(&ext.as_str()) {
                videos.push((path, meta.len()));
            } else if BATCH_ANIM_IMAGE_EXTS.contains(&ext.as_str()) {
                anim_images.push((path, meta.len(), ext.to_ascii_uppercase()));
            } else if ext == "webp" && is_animated_webp(&path) {
                anim_images.push((path, meta.len(), "WEBP".to_string()));
            } else if ext == "png" && is_animated_png(&path) {
                anim_images.push((path, meta.len(), "APNG".to_string()));
            } else if BATCH_SEQ_IMAGE_EXTS.contains(&ext.as_str()) {
                images.push(path);
            }
        }
    }

    // Videos in this directory
    videos.sort_by(|(a, _), (b, _)| {
        let an = a.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        let bn = b.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        natural_cmp(&an, &bn)
    });
    for (path, size) in videos {
        let display_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "video".to_string());
        let rel_path = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let id = *next_id;
        *next_id += 1;
        out.push(BatchItem {
            id,
            selected: true,
            display_name,
            rel_path,
            kind: BatchItemKind::Video {
                path,
                file_size_bytes: size,
            },
            status: BatchItemStatus::Idle,
            custom_output_name: String::new(),
            custom_caption: None,
            custom_overlays: None,
        });
    }

    // Animated images (GIF / animated WebP / APNG / AVIF) in this directory
    anim_images.sort_by(|(a, _, _), (b, _, _)| {
        let an = a.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        let bn = b.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        natural_cmp(&an, &bn)
    });
    for (path, size, format_label) in anim_images {
        let display_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "animation".to_string());
        let rel_path = path
            .strip_prefix(root)
            .unwrap_or(&path)
            .display()
            .to_string();
        let id = *next_id;
        *next_id += 1;
        out.push(BatchItem {
            id,
            selected: true,
            display_name,
            rel_path,
            kind: BatchItemKind::AnimatedImage {
                path,
                file_size_bytes: size,
                format_label,
            },
            status: BatchItemStatus::Idle,
            custom_output_name: String::new(),
            custom_caption: None,
            custom_overlays: None,
        });
    }

    // Self-contained image sequence in this directory (>= 2 images)
    if images.len() >= 2 {
        images.sort_by(|a, b| {
            let an = a.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
            let bn = b.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
            natural_cmp(&an, &bn)
        });

        let (width, height) = images
            .first()
            .and_then(|p| image::image_dimensions(p).ok())
            .unwrap_or((0, 0));

        let mut exts = BTreeSet::new();
        for p in &images {
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                exts.insert(ext.to_ascii_uppercase());
            }
        }
        let ext_summary = if exts.len() == 1 {
            format!("{}s", exts.into_iter().next().unwrap())
        } else {
            "images".to_string()
        };

        let display_name = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "sequence".to_string());
        let rel_path = match dir.strip_prefix(root) {
            Ok(rel) if rel.as_os_str().is_empty() => format!("{display_name}/ (root)"),
            Ok(rel) => format!("{}/", rel.display()),
            Err(_) => dir.display().to_string(),
        };

        let id = *next_id;
        *next_id += 1;
        out.push(BatchItem {
            id,
            selected: true,
            display_name,
            rel_path,
            kind: BatchItemKind::ImageSequence {
                dir: dir.to_path_buf(),
                frames: images,
                excluded: BTreeSet::new(),
                width,
                height,
                ext_summary,
            },
            status: BatchItemStatus::Idle,
            custom_output_name: String::new(),
            custom_caption: None,
            custom_overlays: None,
        });
    }

    // Recurse into subdirectories in natural order
    subdirs.sort_by(|a, b| {
        let an = a.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        let bn = b.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        natural_cmp(&an, &bn)
    });
    for sub in subdirs {
        crawl_dir(root, &sub, depth + 1, next_id, out);
    }
}

#[derive(Debug, Clone)]
pub struct BatchExportSettings {
    pub root_dir: PathBuf,
    pub output_mode: BatchOutputMode,
    pub output_dir: Option<PathBuf>,
    pub mirror_subdirs: bool,
    pub overwrite_existing: bool,
    /// Optional filename template supporting `{name}`, `{parent}`, `{index}`, `{format}`.
    /// Empty or `"{name}"` uses default naming (overridden per item by `custom_output_name`).
    pub name_template: String,
    pub speed: f64,
    pub format: AnimFormat,
    pub advanced: AnimAdvancedSettings,
    pub resolution: ResolutionPreset,
    pub aspect_ratio: AspectRatioMode,
    pub custom_aspect: Option<f64>,
    pub aspect_fit: AspectFitMode,
    pub custom_width: Option<u32>,
    pub custom_height: Option<u32>,
    pub caption: CaptionConfig,
    pub overlays: Vec<ImageOverlay>,
    pub target_size_mb: Option<f64>,
    pub allow_resolution_resize: bool,
}

#[derive(Debug, Clone)]
pub enum BatchEvent {
    ItemStarted {
        id: u64,
        index: usize,
        total: usize,
        label: String,
    },
    ItemProgress {
        id: u64,
        progress: f32,
        message: String,
    },
    ItemFinished {
        id: u64,
        output_path: PathBuf,
        size_bytes: u64,
    },
    ItemFailed {
        id: u64,
        error: String,
    },
    AllDone {
        succeeded: usize,
        failed: usize,
        cancelled: bool,
    },
}

pub struct BatchHandle {
    cancel_flag: Arc<AtomicBool>,
    receiver: mpsc::Receiver<BatchEvent>,
}

impl BatchHandle {
    pub fn cancel(&self) {
        self.cancel_flag.store(true, AtomicOrdering::Relaxed);
    }

    pub fn try_recv(&self) -> Result<BatchEvent, mpsc::TryRecvError> {
        self.receiver.try_recv()
    }
}

pub fn start_batch_export(
    items: Vec<BatchItem>,
    settings: BatchExportSettings,
    avail: AvailableEncoders,
    work_root: PathBuf,
    ctx: egui::Context,
) -> BatchHandle {
    let (tx, rx) = mpsc::channel();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel_flag);

    thread::spawn(move || {
        let send = |ev: BatchEvent| {
            let _ = tx.send(ev);
            ctx.request_repaint();
        };
        run_batch_sync(&items, &settings, &avail, &work_root, &worker_cancel, &send);
    });

    BatchHandle {
        cancel_flag,
        receiver: rx,
    }
}

fn run_batch_sync(
    items: &[BatchItem],
    settings: &BatchExportSettings,
    avail: &AvailableEncoders,
    work_root: &Path,
    cancel_flag: &Arc<AtomicBool>,
    send: &(impl Fn(BatchEvent) + Sync),
) {
    let total = items.len();
    let mut succeeded = 0usize;
    let mut failed = 0usize;
    let mut cancelled = false;
    let mut claimed_outputs: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();

    for (idx, item) in items.iter().enumerate() {
        if cancel_flag.load(AtomicOrdering::Relaxed) {
            cancelled = true;
            break;
        }

        send(BatchEvent::ItemStarted {
            id: item.id,
            index: idx,
            total,
            label: item.rel_path.clone(),
        });

        let item_work = work_root.join(format!("item_{:04}", item.id));
        if let Err(err) = fs::create_dir_all(&item_work) {
            failed += 1;
            send(BatchEvent::ItemFailed {
                id: item.id,
                error: format!("Could not create temp dir: {err}"),
            });
            continue;
        }

        let output_path =
            match resolve_output_path_unique(item, settings, Some(idx), &mut claimed_outputs) {
                Ok(p) => p,
                Err(err) => {
                    failed += 1;
                    send(BatchEvent::ItemFailed {
                        id: item.id,
                        error: err,
                    });
                    continue;
                }
            };

        let item_id = item.id;
        let sub_send = |ev: ExportEvent| match ev {
            ExportEvent::Progress(p) => send(BatchEvent::ItemProgress {
                id: item_id,
                progress: p,
                message: format!("Encoding... {:.0}%", p * 100.0),
            }),
            ExportEvent::Status(msg) => send(BatchEvent::ItemProgress {
                id: item_id,
                progress: 0.0,
                message: msg,
            }),
            _ => {}
        };

        let result = export_single_batch_item(
            item,
            settings,
            avail,
            &output_path,
            &item_work,
            cancel_flag,
            &sub_send,
        );
        let _ = fs::remove_dir_all(&item_work);

        match result {
            Ok((path, size_bytes)) => {
                succeeded += 1;
                send(BatchEvent::ItemFinished {
                    id: item.id,
                    output_path: path,
                    size_bytes,
                });
            }
            Err(ExportError::Cancelled) => {
                let _ = fs::remove_file(&output_path);
                cancelled = true;
                break;
            }
            Err(ExportError::Message(err)) => {
                let _ = fs::remove_file(&output_path);
                failed += 1;
                send(BatchEvent::ItemFailed {
                    id: item.id,
                    error: err,
                });
            }
        }
    }

    send(BatchEvent::AllDone {
        succeeded,
        failed,
        cancelled,
    });
}

fn export_single_batch_item(
    item: &BatchItem,
    settings: &BatchExportSettings,
    avail: &AvailableEncoders,
    output_path: &Path,
    work_dir: &Path,
    cancel_flag: &Arc<AtomicBool>,
    send: &(impl Fn(ExportEvent) + Sync),
) -> Result<(PathBuf, u64), ExportError> {
    if let Some(parent) = output_path.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            ExportError::Message(format!("Could not create output folder {}: {e}", parent.display()))
        })?;
    }

    let (media, end_secs) = match &item.kind {
        BatchItemKind::Video { path, .. } | BatchItemKind::AnimatedImage { path, .. } => {
            let label = if item.is_animated_image() {
                "Probing animated image..."
            } else {
                "Probing video..."
            };
            send(ExportEvent::Status(label.to_string()));
            let info = probe_media(path, None, None, false)
                .map_err(ExportError::Message)?;
            let dur = info.duration_secs;
            if dur <= 0.05 {
                return Err(ExportError::Message(
                    "Media has zero or unknown duration.".to_string(),
                ));
            }
            (info, dur)
        }
        BatchItemKind::ImageSequence {
            frames,
            excluded,
            width,
            height,
            ..
        } => {
            let active_frames: Vec<PathBuf> = frames
                .iter()
                .enumerate()
                .filter(|(i, _)| !excluded.contains(i))
                .map(|(_, p)| p.clone())
                .collect();
            if active_frames.is_empty() {
                return Err(ExportError::Message(
                    "All frames in this image sequence are excluded.".to_string(),
                ));
            }
            send(ExportEvent::Status(format!(
                "Preparing {} frames...",
                active_frames.len()
            )));
            let (w, h) = image::image_dimensions(&active_frames[0])
                .ok()
                .filter(|&(w, h)| w > 0 && h > 0)
                .or_else(|| (*width > 0 && *height > 0).then_some((*width, *height)))
                .ok_or_else(|| {
                    ExportError::Message("Could not read first image frame dimensions.".to_string())
                })?;

            let speed = settings.speed.clamp(0.25, 16.0);
            let effective_fps =
                (settings.advanced.fps * speed).clamp(1.0, settings.format.max_fps());
            let frame_dur = 1.0 / effective_fps;
            let total_dur = (active_frames.len() as f64) * frame_dur;

            let concat_path = work_dir.join("frames.txt");
            write_concat_manifest(&active_frames, frame_dur, &concat_path)?;

            let info = MediaInfo {
                path: concat_path,
                title: item.display_name.clone(),
                width: w,
                height: h,
                duration_secs: total_dur,
                fps: effective_fps,
                video_codec: "image_sequence".to_string(),
                audio_tracks: Vec::new(),
                subtitle_tracks: Vec::new(),
                is_remote: false,
            };
            (info, total_dur)
        }
    };

    let resolved_caption = item
        .custom_caption
        .as_ref()
        .unwrap_or(&settings.caption)
        .clone();
    let resolved_overlays = match &item.custom_overlays {
        Some((true, ovs)) => ovs.clone(),
        Some((false, _)) => Vec::new(),
        None => settings.overlays.clone(),
    };

    let req = AnimExportRequest {
        media,
        segments: Vec::new(),
        output_path: output_path.to_path_buf(),
        start_secs: 0.0,
        end_secs,
        speed: settings.speed,
        format: settings.format,
        advanced: settings.advanced.clone(),
        resolution: settings.resolution,
        aspect_ratio: settings.aspect_ratio,
        custom_aspect: settings.custom_aspect,
        aspect_fit: settings.aspect_fit,
        custom_width: settings.custom_width,
        custom_height: settings.custom_height,
        subtitle_track: None,
        caption: resolved_caption,
        overlays: resolved_overlays,
        effects: Vec::new(),
        speed_regions: Vec::new(),
        target_size_mb: settings.target_size_mb,
        allow_resolution_resize: settings.allow_resolution_resize,
    };

    run_anim_export_sync(&req, avail, work_dir, cancel_flag, send)
}

fn write_concat_manifest(
    frames: &[PathBuf],
    frame_dur_secs: f64,
    manifest_path: &Path,
) -> Result<(), ExportError> {
    let mut file = File::create(manifest_path)
        .map_err(|e| ExportError::Message(format!("Could not write frame manifest: {e}")))?;

    for frame in frames {
        let abs = fs::canonicalize(frame).unwrap_or_else(|_| frame.clone());
        let escaped = escape_concat_path(&abs);
        writeln!(file, "file '{escaped}'")
            .and_then(|_| writeln!(file, "duration {frame_dur_secs:.6}"))
            .map_err(|e| ExportError::Message(format!("Failed writing frame manifest: {e}")))?;
    }
    // FFmpeg concat demuxer quirk: repeat the last frame so it holds its full duration.
    if let Some(last) = frames.last() {
        let abs = fs::canonicalize(last).unwrap_or_else(|_| last.clone());
        let escaped = escape_concat_path(&abs);
        writeln!(file, "file '{escaped}'")
            .map_err(|e| ExportError::Message(format!("Failed finalizing frame manifest: {e}")))?;
    }
    file.flush()
        .map_err(|e| ExportError::Message(format!("Failed flushing frame manifest: {e}")))?;
    Ok(())
}

fn escape_concat_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    // On Windows, forward slashes work cleanly in FFmpeg concat files; escape single quotes.
    let normalized = if cfg!(windows) {
        raw.replace('\\', "/")
    } else {
        raw.into_owned()
    };
    normalized.replace('\'', "'\\''")
}

/// Lightweight borrowed view of output-path resolution settings so the UI can preview
/// output filenames every frame with ZERO `CaptionConfig`/`RgbaImage` clones and ZERO disk `stat()` syscalls.
pub struct BatchOutputPathConfig<'a> {
    pub root_dir: &'a Path,
    pub output_mode: BatchOutputMode,
    pub output_dir: Option<&'a Path>,
    pub mirror_subdirs: bool,
    pub overwrite_existing: bool,
    pub name_template: &'a str,
    pub format: AnimFormat,
}

fn resolve_base_output_path(
    item: &BatchItem,
    cfg: &BatchOutputPathConfig<'_>,
    batch_index: Option<usize>,
) -> Result<(PathBuf, &'static str), String> {
    let ext = cfg.format.extension();

    // 1) Resolve target directory
    let target_dir: PathBuf = match (cfg.output_mode, cfg.output_dir) {
        (BatchOutputMode::SingleFolder, Some(out_dir)) => {
            if cfg.mirror_subdirs {
                match &item.kind {
                    BatchItemKind::Video { path, .. }
                    | BatchItemKind::AnimatedImage { path, .. } => {
                        let rel = path.strip_prefix(cfg.root_dir).unwrap_or(path);
                        let parent = rel.parent().unwrap_or_else(|| Path::new(""));
                        out_dir.join(parent)
                    }
                    BatchItemKind::ImageSequence { dir, .. } => {
                        let rel = dir.strip_prefix(cfg.root_dir).unwrap_or(dir);
                        if rel.as_os_str().is_empty() {
                            out_dir.to_path_buf()
                        } else {
                            let parent = rel.parent().unwrap_or_else(|| Path::new(""));
                            out_dir.join(parent)
                        }
                    }
                }
            } else {
                out_dir.to_path_buf()
            }
        }
        (BatchOutputMode::SingleFolder, None) => {
            return Err("Choose an output folder first (or switch to 'Next to source').".to_string());
        }
        (BatchOutputMode::NextToSource, _) => match &item.kind {
            BatchItemKind::Video { path, .. } | BatchItemKind::AnimatedImage { path, .. } => {
                path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf()
            }
            BatchItemKind::ImageSequence { dir, .. } => {
                if dir == cfg.root_dir {
                    dir.clone()
                } else {
                    dir.parent().unwrap_or(dir).to_path_buf()
                }
            }
        },
    };

    // 2) Resolve filename stem (per-item custom name > batch name template > default)
    let custom_trim = item.custom_output_name.trim();
    let tmpl_trim = cfg.name_template.trim();

    let stem = if !custom_trim.is_empty() {
        let stripped = strip_matching_ext(custom_trim, ext);
        sanitize_user_filename(stripped)
    } else if !tmpl_trim.is_empty() && tmpl_trim != "{name}" {
        let name_val = item.default_stem();
        let parent_val = item.parent_folder_name(cfg.root_dir);
        let idx_num = batch_index
            .unwrap_or_else(|| item.id.saturating_sub(1) as usize)
            + 1;
        let idx_val = format!("{idx_num:02}");
        let has_unique_token = tmpl_trim.contains("{name}") || tmpl_trim.contains("{index}");
        let mut expanded = tmpl_trim
            .replace("{name}", &name_val)
            .replace("{parent}", &parent_val)
            .replace("{index}", &idx_val)
            .replace("{format}", ext);
        if !has_unique_token {
            expanded.push_str(&format!("_{idx_val}"));
        }
        let stripped = strip_matching_ext(&expanded, ext);
        sanitize_user_filename(stripped)
    } else {
        let is_flat_single =
            matches!(cfg.output_mode, BatchOutputMode::SingleFolder) && !cfg.mirror_subdirs;
        if is_flat_single {
            match &item.kind {
                BatchItemKind::Video { path, .. } | BatchItemKind::AnimatedImage { path, .. } => {
                    let rel = path.strip_prefix(cfg.root_dir).unwrap_or(path);
                    let mut p = rel.to_path_buf();
                    p.set_extension("");
                    sanitize_rel_stem(&p)
                }
                BatchItemKind::ImageSequence { dir, .. } => {
                    let rel = dir.strip_prefix(cfg.root_dir).unwrap_or(dir);
                    if rel.as_os_str().is_empty() {
                        sanitize_stem(&item.display_name)
                    } else {
                        sanitize_rel_stem(rel)
                    }
                }
            }
        } else {
            match &item.kind {
                BatchItemKind::Video { path, .. } | BatchItemKind::AnimatedImage { path, .. } => {
                    path.file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "clip".to_string())
                }
                BatchItemKind::ImageSequence { .. } => sanitize_stem(&item.display_name),
            }
        }
    };

    let mut base_path = target_dir.join(format!("{stem}.{ext}"));

    // Never overwrite the source file itself (e.g. GIF -> GIF in place)
    let source_path = match &item.kind {
        BatchItemKind::Video { path, .. } | BatchItemKind::AnimatedImage { path, .. } => Some(path),
        BatchItemKind::ImageSequence { .. } => None,
    };
    if source_path.is_some_and(|sp| base_path == *sp) {
        base_path = target_dir.join(format!("{stem}_out.{ext}"));
    }
    Ok((base_path, ext))
}

/// Pure, non-blocking UI preview of an item's target output path (performs ZERO filesystem `stat()` calls).
pub fn preview_output_path(
    item: &BatchItem,
    cfg: &BatchOutputPathConfig<'_>,
    batch_index: Option<usize>,
) -> Result<PathBuf, String> {
    resolve_base_output_path(item, cfg, batch_index).map(|(p, _)| p)
}

fn resolve_output_path_unique(
    item: &BatchItem,
    settings: &BatchExportSettings,
    batch_index: Option<usize>,
    claimed: &mut std::collections::HashSet<PathBuf>,
) -> Result<PathBuf, String> {
    let cfg = BatchOutputPathConfig {
        root_dir: &settings.root_dir,
        output_mode: settings.output_mode,
        output_dir: settings.output_dir.as_deref(),
        mirror_subdirs: settings.mirror_subdirs,
        overwrite_existing: settings.overwrite_existing,
        name_template: &settings.name_template,
        format: settings.format,
    };
    let (base_path, ext) = resolve_base_output_path(item, &cfg, batch_index)?;
    let is_taken = |p: &Path| {
        claimed.contains(p) || (!cfg.overwrite_existing && p.exists())
    };
    if !is_taken(&base_path) {
        claimed.insert(base_path.clone());
        return Ok(base_path);
    }

    let final_stem = base_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".to_string());
    let parent = base_path.parent().unwrap_or_else(|| Path::new("."));
    for n in 1..=9999 {
        let candidate = parent.join(format!("{final_stem}_{n}.{ext}"));
        if !is_taken(&candidate) {
            claimed.insert(candidate.clone());
            return Ok(candidate);
        }
    }
    claimed.insert(base_path.clone());
    Ok(base_path)
}

fn strip_matching_ext<'a>(raw: &'a str, ext: &str) -> &'a str {
    let dot_ext = format!(".{ext}");
    if raw.len() > dot_ext.len()
        && raw[raw.len() - dot_ext.len()..].eq_ignore_ascii_case(&dot_ext)
    {
        &raw[..raw.len() - dot_ext.len()]
    } else {
        raw
    }
}

/// Sanitize a user-typed filename stem while preserving readable spaces, dots, hyphens, and underscores.
fn sanitize_user_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "clip".to_string()
    } else {
        trimmed.to_string()
    }
}

fn sanitize_stem(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        "clip".to_string()
    } else {
        trimmed.to_string()
    }
}

fn sanitize_rel_stem(rel: &Path) -> String {
    let parts: Vec<String> = rel
        .components()
        .map(|c| sanitize_stem(&c.as_os_str().to_string_lossy()))
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        "clip".to_string()
    } else {
        parts.join("__")
    }
}

/// A single decoded RGBA preview thumbnail ready to upload as an egui texture.
#[derive(Debug, Clone)]
pub struct RawThumb {
    pub label: String,
    pub subtitle: String,
    pub frame_index: Option<usize>,
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// Complete preview & metadata snapshot produced asynchronously for the inspected batch item.
#[derive(Debug, Clone)]
pub struct BatchPreviewResult {
    pub item_id: u64,
    pub width: u32,
    pub height: u32,
    pub duration_secs: Option<f64>,
    pub fps: Option<f64>,
    pub format_desc: String,
    pub frame_count: Option<usize>,
    pub trim_bounds: Option<AlphaCropBox>,
    pub thumbs: Vec<RawThumb>,
    pub error: Option<String>,
}

/// Load a resized RGBA thumbnail for previewing an image frame.
pub fn load_frame_thumbnail(path: &Path, max_dim: u32) -> Result<(usize, usize, Vec<u8>), String> {
    let img = image::open(path)
        .map_err(|e| format!("Failed opening {}: {e}", path.display()))?;
    let thumb = img.thumbnail(max_dim, max_dim).to_rgba8();
    let w = thumb.width() as usize;
    let h = thumb.height() as usize;
    Ok((w, h, thumb.into_raw()))
}

fn dynamic_to_raw_thumb(
    img: &DynamicImage,
    max_dim: u32,
    label: String,
    subtitle: String,
    frame_index: Option<usize>,
) -> RawThumb {
    let thumb = img.thumbnail(max_dim, max_dim).to_rgba8();
    let w = thumb.width() as usize;
    let h = thumb.height() as usize;
    RawThumb {
        label,
        subtitle,
        frame_index,
        width: w,
        height: h,
        rgba: thumb.into_raw(),
    }
}

/// Extract a single PNG frame from `path` at `time_secs` using FFmpeg, preserving alpha.
fn extract_ffmpeg_frame(
    path: &Path,
    time_secs: f64,
    is_animated_img: bool,
    max_dim: u32,
) -> Option<DynamicImage> {
    let mut cmd = crate::platform::tool_command("ffmpeg");
    cmd.args(["-v", "error", "-nostdin"]);
    if !is_animated_img && time_secs > 0.01 {
        cmd.args(["-ss", &format!("{time_secs:.3}")]);
    }
    cmd.arg("-i").arg(path);
    let scale = format!("scale={max_dim}:{max_dim}:force_original_aspect_ratio=decrease");
    let vf = if is_animated_img && time_secs > 0.01 {
        format!("trim=start={time_secs:.3},setpts=PTS-STARTPTS,{scale}")
    } else {
        scale
    };
    cmd.args([
        "-vf",
        &vf,
        "-frames:v",
        "1",
        "-c:v",
        "png",
        "-f",
        "image2pipe",
        "pipe:1",
    ]);
    let out = cmd.output().ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    image::load_from_memory(&out.stdout).ok()
}

fn extract_ffmpeg_preview_thumbs(
    path: &Path,
    duration_secs: f64,
    is_animated_img: bool,
    max_dim: u32,
) -> Vec<RawThumb> {
    let samples: Vec<(&str, f64)> = if duration_secs <= 0.15 {
        vec![("Frame", 0.0)]
    } else if duration_secs <= 0.5 {
        vec![("Start", 0.0), ("End", (duration_secs * 0.85).max(0.05))]
    } else {
        vec![
            ("Start", (duration_secs * 0.05).min(0.5)),
            ("Middle", duration_secs * 0.5),
            ("End", (duration_secs * 0.92).max(duration_secs - 0.5)),
        ]
    };

    let mut thumbs = Vec::new();
    for (tag, ts) in samples {
        if let Some(img) = extract_ffmpeg_frame(path, ts, is_animated_img, max_dim) {
            thumbs.push(dynamic_to_raw_thumb(
                &img,
                max_dim,
                tag.to_string(),
                format_timestamp(ts, false),
                None,
            ));
        }
    }
    if thumbs.is_empty() {
        if let Some(img) = extract_ffmpeg_frame(path, 0.0, is_animated_img, max_dim) {
            thumbs.push(dynamic_to_raw_thumb(
                &img,
                max_dim,
                "Frame #1".to_string(),
                "00:00".to_string(),
                None,
            ));
        }
    }
    thumbs
}

/// Single-pass pure-Rust preview + union alpha-bounds extractor for GIF and animated WebP.
fn decode_gif_or_webp_preview(
    path: &Path,
    format_label: &str,
    max_dim: u32,
) -> Option<(u32, u32, usize, Option<AlphaCropBox>, Vec<RawThumb>)> {
    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);

    let scan = |frames: image::Frames<'_>| -> Option<(u32, u32, usize, Option<AlphaCropBox>, Vec<RawThumb>)> {
        let mut src_w = 0u32;
        let mut src_h = 0u32;
        let mut min_x = u32::MAX;
        let mut min_y = u32::MAX;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        let mut found_any = false;
        let mut hit_full = false;
        let mut total_frames = 0usize;

        // Keep sampled downscaled thumbnails so memory stays small even for huge GIFs.
        let mut stride: usize = 1;
        let mut sampled: Vec<(usize, DynamicImage)> = Vec::new();
        let mut last_raw: Option<(usize, image::RgbaImage)> = None;

        for frame_res in frames {
            let frame = frame_res.ok()?;
            let rgba = frame.into_buffer();
            let (w, h) = rgba.dimensions();
            if src_w == 0 {
                src_w = w;
                src_h = h;
            }
            if !hit_full {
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
                    hit_full = true;
                }
            }

            let idx = total_frames;
            total_frames += 1;

            let keep_sample = idx == 0 || (idx % stride == 0);
            if keep_sample {
                let thumb = DynamicImage::ImageRgba8(rgba).thumbnail(max_dim, max_dim);
                last_raw = None;
                sampled.push((idx, thumb));
                if sampled.len() > 64 {
                    stride *= 2;
                    let mut thinned = Vec::with_capacity(34);
                    for (k, item) in sampled.into_iter().enumerate() {
                        if k == 0 || item.0 % stride == 0 {
                            thinned.push(item);
                        }
                    }
                    sampled = thinned;
                }
            } else {
                // Keep only the raw last frame and thumbnail it once after the loop.
                last_raw = Some((idx, rgba));
            }
        }

        let last_frame: Option<(usize, DynamicImage)> = last_raw
            .map(|(idx, rgba)| (idx, DynamicImage::ImageRgba8(rgba).thumbnail(max_dim, max_dim)))
            .or_else(|| sampled.last().cloned());

        if total_frames == 0 {
            return None;
        }

        let trim_bounds = if hit_full {
            None
        } else {
            finalize_alpha_crop_box(found_any, min_x, min_y, max_x, max_y, src_w, src_h)
                .filter(|b| b.is_trimmed())
        };

        let mut thumbs = Vec::new();
        if total_frames == 1 {
            if let Some((idx, img)) = sampled.first() {
                thumbs.push(dynamic_to_raw_thumb(
                    img,
                    max_dim,
                    "Frame #1".to_string(),
                    format!("#{}", idx + 1),
                    Some(*idx),
                ));
            }
        } else if total_frames == 2 {
            if let Some((idx, img)) = sampled.first() {
                thumbs.push(dynamic_to_raw_thumb(
                    img,
                    max_dim,
                    "First".to_string(),
                    format!("#{}", idx + 1),
                    Some(*idx),
                ));
            }
            if let Some((idx, img)) = last_frame.as_ref() {
                thumbs.push(dynamic_to_raw_thumb(
                    img,
                    max_dim,
                    "Last".to_string(),
                    format!("#{}", idx + 1),
                    Some(*idx),
                ));
            }
        } else {
            if let Some((idx, img)) = sampled.first() {
                thumbs.push(dynamic_to_raw_thumb(
                    img,
                    max_dim,
                    "First".to_string(),
                    format!("#{}", idx + 1),
                    Some(*idx),
                ));
            }
            let target_mid = total_frames / 2;
            if let Some((idx, img)) = sampled
                .iter()
                .min_by_key(|(i, _)| i.abs_diff(target_mid))
            {
                thumbs.push(dynamic_to_raw_thumb(
                    img,
                    max_dim,
                    "Middle".to_string(),
                    format!("#{}", idx + 1),
                    Some(*idx),
                ));
            }
            if let Some((idx, img)) = last_frame.as_ref() {
                thumbs.push(dynamic_to_raw_thumb(
                    img,
                    max_dim,
                    "Last".to_string(),
                    format!("#{}", idx + 1),
                    Some(*idx),
                ));
            }
        }

        Some((src_w, src_h, total_frames, trim_bounds, thumbs))
    };

    match format_label {
        "GIF" => {
            let dec = image::codecs::gif::GifDecoder::new(reader).ok()?;
            scan(dec.into_frames())
        }
        "WEBP" => {
            let dec = image::codecs::webp::WebPDecoder::new(reader).ok()?;
            if !dec.has_animation() {
                return None;
            }
            scan(dec.into_frames())
        }
        _ => None,
    }
}

/// Synchronously build preview thumbnails + metadata + trim bounds for any `BatchItem`.
pub fn load_batch_preview(item: &BatchItem) -> BatchPreviewResult {
    const PREVIEW_MAX_DIM: u32 = 480;
    match &item.kind {
        BatchItemKind::ImageSequence {
            frames,
            excluded,
            width,
            height,
            ext_summary,
            ..
        } => {
            let active: Vec<(usize, &PathBuf)> = frames
                .iter()
                .enumerate()
                .filter(|(i, _)| !excluded.contains(i))
                .collect();
            let pool: Vec<(usize, &PathBuf)> = if active.is_empty() {
                frames.iter().enumerate().collect()
            } else {
                active
            };

            let n = pool.len();
            let picks: Vec<(&str, usize, &PathBuf)> = if n == 0 {
                Vec::new()
            } else if n == 1 {
                vec![("Frame", pool[0].0, pool[0].1)]
            } else if n == 2 {
                vec![
                    ("First", pool[0].0, pool[0].1),
                    ("Last", pool[1].0, pool[1].1),
                ]
            } else {
                vec![
                    ("First", pool[0].0, pool[0].1),
                    ("Middle", pool[n / 2].0, pool[n / 2].1),
                    ("Last", pool[n - 1].0, pool[n - 1].1),
                ]
            };

            let mut thumbs = Vec::new();
            for (tag, orig_idx, path) in picks {
                if let Ok((w, h, rgba)) = load_frame_thumbnail(path, PREVIEW_MAX_DIM) {
                    let fname = path
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    thumbs.push(RawThumb {
                        label: format!("{tag} (#{})", orig_idx + 1),
                        subtitle: fname,
                        frame_index: Some(orig_idx),
                        width: w,
                        height: h,
                        rgba,
                    });
                }
            }

            let active_paths: Vec<PathBuf> = pool.iter().map(|(_, p)| (*p).clone()).collect();
            let trim_bounds = detect_alpha_crop_for_image_files(&active_paths, Some(24))
                .filter(|b| b.is_trimmed());

            BatchPreviewResult {
                item_id: item.id,
                width: *width,
                height: *height,
                duration_secs: None,
                fps: None,
                format_desc: format!("Image Sequence ({ext_summary})"),
                frame_count: Some(frames.len()),
                trim_bounds,
                thumbs,
                error: None,
            }
        }
        BatchItemKind::AnimatedImage {
            path, format_label, ..
        } => {
            let probed = probe_media(path, None, None, false).ok();
            let mut width = probed.as_ref().map(|m| m.width).unwrap_or(0);
            let mut height = probed.as_ref().map(|m| m.height).unwrap_or(0);
            let duration_secs = probed.as_ref().map(|m| m.duration_secs);
            let fps = probed.as_ref().map(|m| m.fps).filter(|&f| f > 0.0);

            if let Some((dw, dh, fcount, trim, thumbs)) =
                decode_gif_or_webp_preview(path, format_label, PREVIEW_MAX_DIM)
            {
                if width == 0 {
                    width = dw;
                }
                if height == 0 {
                    height = dh;
                }
                return BatchPreviewResult {
                    item_id: item.id,
                    width,
                    height,
                    duration_secs,
                    fps,
                    format_desc: format!("Animated {format_label}"),
                    frame_count: Some(fcount),
                    trim_bounds: trim,
                    thumbs,
                    error: None,
                };
            }

            let dur = duration_secs.unwrap_or(0.0);
            let thumbs = extract_ffmpeg_preview_thumbs(path, dur, true, PREVIEW_MAX_DIM);
            let trim_bounds = probed
                .as_ref()
                .and_then(|m| detect_alpha_crop_for_media(m, 0.0, m.duration_secs, None))
                .filter(|b| b.is_trimmed());

            let err = if probed.is_none() && thumbs.is_empty() {
                Some("Could not decode animated image preview.".to_string())
            } else {
                None
            };
            BatchPreviewResult {
                item_id: item.id,
                width,
                height,
                duration_secs,
                fps,
                format_desc: format!("Animated {format_label}"),
                frame_count: None,
                trim_bounds,
                thumbs,
                error: err,
            }
        }
        BatchItemKind::Video { path, .. } => match probe_media(path, None, None, false) {
            Ok(info) => {
                let thumbs =
                    extract_ffmpeg_preview_thumbs(path, info.duration_secs, false, PREVIEW_MAX_DIM);
                let trim_bounds = detect_alpha_crop_for_media(&info, 0.0, info.duration_secs, None)
                    .filter(|b| b.is_trimmed());
                let codec_up = if info.video_codec.is_empty() {
                    "Video".to_string()
                } else {
                    format!("Video ({})", info.video_codec.to_uppercase())
                };
                BatchPreviewResult {
                    item_id: item.id,
                    width: info.width,
                    height: info.height,
                    duration_secs: Some(info.duration_secs),
                    fps: (info.fps > 0.0).then_some(info.fps),
                    format_desc: codec_up,
                    frame_count: None,
                    trim_bounds,
                    thumbs,
                    error: None,
                }
            }
            Err(err) => BatchPreviewResult {
                item_id: item.id,
                width: 0,
                height: 0,
                duration_secs: None,
                fps: None,
                format_desc: "Video".to_string(),
                frame_count: None,
                trim_bounds: None,
                thumbs: Vec::new(),
                error: Some(err),
            },
        },
    }
}

/// Spawn a background worker to load preview thumbnails + metadata for one inspected `BatchItem`.
pub fn spawn_batch_preview_load(
    item: BatchItem,
    ctx: egui::Context,
) -> mpsc::Receiver<BatchPreviewResult> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let res = load_batch_preview(&item);
        let _ = tx.send(res);
        ctx.request_repaint();
    });
    rx
}

/// Progressive background loader for all frames in an `ImageSequence` frame-picker modal.
pub struct SequenceGridLoader {
    pub item_id: u64,
    cancel: Arc<AtomicBool>,
    pub receiver: mpsc::Receiver<(usize, usize, usize, Vec<u8>)>,
}

impl SequenceGridLoader {
    pub fn cancel(&self) {
        self.cancel.store(true, AtomicOrdering::Relaxed);
    }
}

pub fn spawn_sequence_grid_thumbs(
    item_id: u64,
    frames: Vec<PathBuf>,
    max_dim: u32,
    ctx: egui::Context,
) -> SequenceGridLoader {
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);

    thread::spawn(move || {
        for (idx, path) in frames.iter().enumerate() {
            if worker_cancel.load(AtomicOrdering::Relaxed) {
                break;
            }
            if let Ok((w, h, rgba)) = load_frame_thumbnail(path, max_dim) {
                if tx.send((idx, w, h, rgba)).is_err() {
                    break;
                }
                if idx % 4 == 0 || idx + 1 == frames.len() {
                    ctx.request_repaint();
                }
            }
        }
        ctx.request_repaint();
    });

    SequenceGridLoader {
        item_id,
        cancel,
        receiver: rx,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::QualityPreset;
    use image::{Rgba, RgbaImage};

    #[test]
    fn natural_sort_orders_numeric_filenames_properly() {
        let mut names = vec![
            "10.png",
            "2.png",
            "1.png",
            "50.png",
            "6.png",
            "frame_100.png",
            "frame_2.png",
            "frame_12.png",
        ];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            vec![
                "1.png",
                "2.png",
                "6.png",
                "10.png",
                "50.png",
                "frame_2.png",
                "frame_12.png",
                "frame_100.png",
            ]
        );
    }

    #[test]
    fn crawls_nested_videos_and_self_contained_image_sequences_and_exports_gifs() {
        let root = tempfile::tempdir().expect("tempdir");
        let dir_a = root.path().join("dir_a");
        let dir_b = root.path().join("nested").join("dir_b");
        let clips = root.path().join("clips");
        let out_dir = root.path().join("batch_out");
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();
        fs::create_dir_all(&clips).unwrap();
        fs::create_dir_all(&out_dir).unwrap();

        // dir_a: 6 PNGs (1.png .. 6.png)
        for i in 1..=6u8 {
            let img = RgbaImage::from_pixel(120, 90, Rgba([i * 40, 80, 200, 255]));
            img.save(dir_a.join(format!("{i}.png"))).unwrap();
        }
        // dir_b: 12 PNGs (frame_1.png .. frame_12.png) to verify natural sort across 9 -> 10
        for i in 1..=12u8 {
            let img = RgbaImage::from_pixel(100, 80, Rgba([40, i * 20, 180, 255]));
            img.save(dir_b.join(format!("frame_{i}.png"))).unwrap();
        }
        // clips/sample.mp4: 1s video
        let vid_path = clips.join("sample.mp4");
        let st = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=1:size=160x120:rate=12",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&vid_path)
            .status()
            .expect("generate video");
        assert!(st.success());

        // 1) Scan directory recursively
        let items = scan_directory(root.path()).expect("scan");
        assert_eq!(items.len(), 3, "expected 1 video + 2 image sequences, got {items:?}");

        let seq_a = items
            .iter()
            .find(|i| i.display_name == "dir_a")
            .expect("dir_a sequence");
        match &seq_a.kind {
            BatchItemKind::ImageSequence {
                frames,
                width,
                height,
                ..
            } => {
                assert_eq!(frames.len(), 6);
                assert_eq!((*width, *height), (120, 90));
                assert!(frames[0].ends_with("1.png"));
                assert!(frames[5].ends_with("6.png"));
            }
            _ => panic!("expected ImageSequence for dir_a"),
        }

        let seq_b = items
            .iter()
            .find(|i| i.display_name == "dir_b")
            .expect("dir_b sequence");
        match &seq_b.kind {
            BatchItemKind::ImageSequence { frames, .. } => {
                assert_eq!(frames.len(), 12);
                assert!(frames[0].ends_with("frame_1.png"));
                assert!(frames[9].ends_with("frame_10.png"));
                assert!(frames[11].ends_with("frame_12.png"));
            }
            _ => panic!("expected ImageSequence for dir_b"),
        }

        assert!(items.iter().any(|i| i.is_video() && i.display_name == "sample.mp4"));

        // 2) Batch export all 3 items to GIF via gifski into out_dir
        let avail = AvailableEncoders::detect();
        let settings = BatchExportSettings {
            root_dir: root.path().to_path_buf(),
            output_mode: BatchOutputMode::SingleFolder,
            output_dir: Some(out_dir.clone()),
            mirror_subdirs: false,
            overwrite_existing: true,
            name_template: String::new(),
            speed: 1.0,
            format: AnimFormat::Gif,
            advanced: AnimAdvancedSettings::from_preset(AnimFormat::Gif, QualityPreset::Medium, 10.0),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            caption: CaptionConfig::default(),
            overlays: Vec::new(),
            target_size_mb: None,
            allow_resolution_resize: true,
        };

        let work_dir = root.path().join("_work");
        let cancel = Arc::new(AtomicBool::new(false));
        let done_count = std::sync::Mutex::new((0usize, 0usize));
        run_batch_sync(&items, &settings, &avail, &work_dir, &cancel, &|ev| {
            if let BatchEvent::AllDone {
                succeeded, failed, ..
            } = ev
            {
                *done_count.lock().unwrap() = (succeeded, failed);
            }
        });

        let (ok, err) = *done_count.lock().unwrap();
        assert_eq!(err, 0, "batch export had {err} failures");
        assert_eq!(ok, 3, "expected all 3 batch GIFs to succeed");

        for expected in ["dir_a.gif", "nested__dir_b.gif", "clips__sample.gif"] {
            let p = out_dir.join(expected);
            assert!(p.is_file(), "missing expected batch output: {}", p.display());
            let probed = probe_media(&p, None, None, false).expect("probe exported gif");
            assert_eq!(probed.video_codec, "gif");
            assert!(probed.duration_secs > 0.3);
        }
    }

    #[test]
    fn classifies_animated_images_previews_all_kinds_exclusions_and_trim_transparency() {
        let root = tempfile::tempdir().expect("tempdir");
        let seq_dir = root.path().join("sprites");
        let anims_dir = root.path().join("anims");
        let vids_dir = root.path().join("vids");
        let out_dir = root.path().join("out");
        fs::create_dir_all(&seq_dir).unwrap();
        fs::create_dir_all(&anims_dir).unwrap();
        fs::create_dir_all(&vids_dir).unwrap();
        fs::create_dir_all(&out_dir).unwrap();

        // 1) 6 transparent 200x200 PNGs where visible pixels span union x=[40..140), y=[50..130) => 100x80
        for i in 0..6u32 {
            let mut img = RgbaImage::from_pixel(200, 200, Rgba([0, 0, 0, 0]));
            let x_start = if i < 3 { 40 } else { 60 };
            for y in 50..130 {
                for x in x_start..(x_start + 80) {
                    img.put_pixel(x, y, Rgba([20 + (i as u8) * 35, 220, 255, 255]));
                }
            }
            img.save(seq_dir.join(format!("{}.png", i + 1))).unwrap();
        }

        // 2) Create a 200x200 transparent animated GIF whose visible content is 100x100 centered at (50,50)
        let gif_path = anims_dir.join("sticker.gif");
        {
            let mut frames_vec = Vec::new();
            for i in 0..4u8 {
                let mut img = RgbaImage::from_pixel(200, 200, Rgba([0, 0, 0, 0]));
                for y in 50..150 {
                    for x in 50..150 {
                        img.put_pixel(x, y, Rgba([255, i * 60, 80, 255]));
                    }
                }
                frames_vec.push(image::Frame::from_parts(
                    img,
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(100, 1),
                ));
            }
            let f = File::create(&gif_path).unwrap();
            let mut enc = image::codecs::gif::GifEncoder::new(f);
            enc.encode_frames(frames_vec.into_iter()).unwrap();
        }

        // 3) Create a 1s opaque MP4 video
        let vid_path = vids_dir.join("clip.mp4");
        let st = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=1:size=160x120:rate=12",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&vid_path)
            .status()
            .expect("generate video");
        assert!(st.success());

        // Scan and verify proper classification (Video vs AnimatedImage vs ImageSequence)
        let mut items = scan_directory(root.path()).expect("scan");
        assert_eq!(items.len(), 3);
        let gif_item = items
            .iter()
            .find(|i| i.display_name == "sticker.gif")
            .expect("sticker.gif");
        assert!(gif_item.is_animated_image(), "GIF must be classified as AnimatedImage, not Video");
        assert!(!gif_item.is_video());

        let vid_item = items
            .iter()
            .find(|i| i.display_name == "clip.mp4")
            .expect("clip.mp4");
        assert!(vid_item.is_video());

        let seq_item = items
            .iter()
            .find(|i| i.display_name == "sprites")
            .expect("sprites");
        assert!(seq_item.is_sequence());

        // Verify previews work for ALL three kinds + trim bounds detected on transparent GIF & PNG sequence
        let vid_prev = load_batch_preview(vid_item);
        assert!(vid_prev.error.is_none());
        assert!(!vid_prev.thumbs.is_empty(), "video preview should return frames");
        assert_eq!((vid_prev.width, vid_prev.height), (160, 120));
        assert!(vid_prev.trim_bounds.is_none(), "opaque video should not report trim bounds");

        let gif_prev = load_batch_preview(gif_item);
        assert!(gif_prev.error.is_none());
        assert!(!gif_prev.thumbs.is_empty(), "GIF preview should return frames");
        assert_eq!((gif_prev.width, gif_prev.height), (200, 200));
        let gif_crop = gif_prev.trim_bounds.expect("transparent GIF should detect trim bounds");
        assert_eq!((gif_crop.x, gif_crop.y, gif_crop.w, gif_crop.h), (50, 50, 100, 100));

        let seq_prev = load_batch_preview(seq_item);
        assert!(seq_prev.error.is_none());
        assert_eq!(seq_prev.thumbs.len(), 3);
        let seq_crop = seq_prev.trim_bounds.expect("transparent PNG sequence should detect trim bounds");
        assert_eq!((seq_crop.x, seq_crop.y, seq_crop.w, seq_crop.h), (40, 50, 100, 80));

        // Exclude frames 3, 4, 5 (the shifted frames at x=60..140) so only frames 0, 1, 2 (x=40..120 -> 80x80) remain!
        if let Some(seq_mut) = items.iter_mut().find(|i| i.display_name == "sprites") {
            if let BatchItemKind::ImageSequence { excluded, .. } = &mut seq_mut.kind {
                excluded.insert(3);
                excluded.insert(4);
                excluded.insert(5);
            }
            assert_eq!(seq_mut.sequence_frame_counts(), Some((3, 6)));
        }

        // Batch export all 3 with trim_transparency = true
        let avail = AvailableEncoders::detect();
        let mut adv =
            AnimAdvancedSettings::from_preset(AnimFormat::Gif, QualityPreset::Medium, 10.0);
        adv.trim_transparency = true;
        let settings = BatchExportSettings {
            root_dir: root.path().to_path_buf(),
            output_mode: BatchOutputMode::SingleFolder,
            output_dir: Some(out_dir.clone()),
            mirror_subdirs: false,
            overwrite_existing: true,
            name_template: String::new(),
            speed: 1.0,
            format: AnimFormat::Gif,
            advanced: adv,
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            caption: CaptionConfig::default(),
            overlays: Vec::new(),
            target_size_mb: None,
            allow_resolution_resize: true,
        };

        let work_dir = root.path().join("_work");
        let cancel = Arc::new(AtomicBool::new(false));
        let done_count = std::sync::Mutex::new((0usize, 0usize));
        run_batch_sync(&items, &settings, &avail, &work_dir, &cancel, &|ev| {
            if let BatchEvent::AllDone {
                succeeded, failed, ..
            } = ev
            {
                *done_count.lock().unwrap() = (succeeded, failed);
            }
        });

        let (ok, err) = *done_count.lock().unwrap();
        assert_eq!(err, 0, "expected 0 failures");
        assert_eq!(ok, 3, "expected all 3 items to export cleanly");

        // Verify trimmed dimensions!
        let trimmed_gif = probe_media(&out_dir.join("anims__sticker.gif"), None, None, false)
            .expect("probe trimmed sticker.gif");
        assert_eq!((trimmed_gif.width, trimmed_gif.height), (100, 100));

        // Only frames 0..3 remained (all 80x80 at x=40..120, y=50..130), proving BOTH frame exclusion AND alpha trim!
        let trimmed_seq = probe_media(&out_dir.join("sprites.gif"), None, None, false)
            .expect("probe trimmed sprites.gif");
        assert_eq!((trimmed_seq.width, trimmed_seq.height), (80, 80));

        // Opaque video stayed 160x120
        let opaque_vid = probe_media(&out_dir.join("vids__clip.gif"), None, None, false)
            .expect("probe opaque clip.gif");
        assert_eq!((opaque_vid.width, opaque_vid.height), (160, 120));
    }

    #[test]
    fn batch_custom_output_names_templates_and_per_item_text_and_images() {
        use crate::caption::CaptionMode;

        let root = tempfile::tempdir().expect("tempdir");
        let seq_a = root.path().join("pack").join("alpha");
        let seq_b = root.path().join("pack").join("beta");
        let out_dir = root.path().join("named_out");
        fs::create_dir_all(&seq_a).unwrap();
        fs::create_dir_all(&seq_b).unwrap();
        fs::create_dir_all(&out_dir).unwrap();

        for dir in [&seq_a, &seq_b] {
            for i in 1..=3u8 {
                let img = RgbaImage::from_pixel(160, 120, Rgba([20, 20, 80 + i * 20, 255]));
                img.save(dir.join(format!("{i}.png"))).unwrap();
            }
        }

        let mut items = scan_directory(root.path()).expect("scan");
        assert_eq!(items.len(), 2);

        // Item 0 (alpha): custom filename + custom AboveContent text banner (increases height!)
        items[0].custom_output_name = "my_hero_gif".to_string();
        let mut cap_a = CaptionConfig::default();
        cap_a.switch_mode(CaptionMode::AboveContent);
        cap_a.caption_text = "ALPHA CUSTOM".to_string();
        items[0].custom_caption = Some(cap_a);

        // Item 1 (beta): inherits template `{parent}_{name}_{index}` + custom bright green image overlay (no banner -> stays 120px tall!)
        let mut green_ov = ImageOverlay::from_rgba_image(
            99,
            "dot.png".to_string(),
            root.path().join("dot.png"),
            RgbaImage::from_pixel(40, 40, Rgba([20, 255, 40, 255])),
        );
        green_ov.scale = 0.6;
        items[1].custom_overlays = Some((true, vec![green_ov]));

        let avail = AvailableEncoders::detect();
        let settings = BatchExportSettings {
            root_dir: root.path().to_path_buf(),
            output_mode: BatchOutputMode::SingleFolder,
            output_dir: Some(out_dir.clone()),
            mirror_subdirs: false,
            overwrite_existing: true,
            name_template: "{parent}_{name}_{index}".to_string(),
            speed: 1.0,
            format: AnimFormat::Gif,
            advanced: AnimAdvancedSettings::from_preset(AnimFormat::Gif, QualityPreset::Medium, 10.0),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            caption: CaptionConfig::default(),
            overlays: Vec::new(),
            target_size_mb: None,
            allow_resolution_resize: true,
        };

        let work_dir = root.path().join("_work");
        let cancel = Arc::new(AtomicBool::new(false));
        let done_count = std::sync::Mutex::new((0usize, 0usize));
        run_batch_sync(&items, &settings, &avail, &work_dir, &cancel, &|ev| {
            if let BatchEvent::AllDone {
                succeeded, failed, ..
            } = ev
            {
                *done_count.lock().unwrap() = (succeeded, failed);
            }
        });

        let (ok, err) = *done_count.lock().unwrap();
        assert_eq!((ok, err), (2, 0));

        // Verify custom filename for alpha + taller height from AboveContent banner
        let p_alpha = out_dir.join("my_hero_gif.gif");
        assert!(p_alpha.is_file(), "expected custom-named output {}", p_alpha.display());
        let probed_a = probe_media(&p_alpha, None, None, false).expect("probe alpha");
        assert_eq!(probed_a.width, 160);
        assert!(
            probed_a.height > 120,
            "alpha should have per-item banner height > 120, got {}",
            probed_a.height
        );

        // Verify template-named output for beta + no banner (120px tall) + green center pixel from per-item image overlay!
        let p_beta = out_dir.join("pack_beta_02.gif");
        assert!(p_beta.is_file(), "expected template-named output {}", p_beta.display());
        let probed_b = probe_media(&p_beta, None, None, false).expect("probe beta");
        assert_eq!((probed_b.width, probed_b.height), (160, 120));
        let beta_img = image::open(&p_beta).expect("open beta gif").to_rgba8();
        let center_px = beta_img.get_pixel(80, 60);
        assert!(
            center_px[1] > 180 && center_px[0] < 80,
            "beta center pixel should be green from per-item image overlay, got {:?}",
            center_px
        );
    }

    #[test]
    fn preview_output_path_and_unique_collision_avoidance() {
        let root = PathBuf::from("/tmp/batch_root");
        let out_dir = PathBuf::from("/tmp/batch_out");

        let mk_video = |id: u64, fname: &str| BatchItem {
            id,
            kind: BatchItemKind::Video {
                path: root.join("sub").join(fname),
                file_size_bytes: 100,
            },
            rel_path: format!("sub/{fname}"),
            display_name: fname.to_string(),
            selected: true,
            status: BatchItemStatus::Idle,
            custom_output_name: String::new(),
            custom_caption: None,
            custom_overlays: None,
        };

        let mut item_mp4 = mk_video(1, "clip.mp4");
        let item_webm = mk_video(2, "clip.webm");

        let cfg = BatchOutputPathConfig {
            root_dir: &root,
            output_mode: BatchOutputMode::SingleFolder,
            output_dir: Some(&out_dir),
            mirror_subdirs: true,
            overwrite_existing: true,
            name_template: "",
            format: AnimFormat::Gif,
        };

        let p1 = preview_output_path(&item_mp4, &cfg, Some(0)).expect("preview path");
        assert_eq!(p1, out_dir.join("sub").join("clip.gif"));

        item_mp4.custom_output_name = "custom_hero.gif".to_string();
        let p_custom = preview_output_path(&item_mp4, &cfg, Some(0)).expect("custom preview");
        assert_eq!(p_custom, out_dir.join("sub").join("custom_hero.gif"));

        // Two distinct inputs with identical stems in the same run must not clobber each other
        item_mp4.custom_output_name.clear();
        let settings = BatchExportSettings {
            root_dir: root.clone(),
            output_mode: BatchOutputMode::SingleFolder,
            output_dir: Some(out_dir.clone()),
            mirror_subdirs: true,
            overwrite_existing: true,
            name_template: String::new(),
            speed: 1.0,
            format: AnimFormat::Gif,
            advanced: AnimAdvancedSettings::from_preset(AnimFormat::Gif, QualityPreset::Medium, 15.0),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            caption: CaptionConfig::default(),
            overlays: Vec::new(),
            target_size_mb: None,
            allow_resolution_resize: true,
        };
        let mut claimed = std::collections::HashSet::new();
        let u1 = resolve_output_path_unique(&item_mp4, &settings, Some(0), &mut claimed).unwrap();
        let u2 = resolve_output_path_unique(&item_webm, &settings, Some(1), &mut claimed).unwrap();
        assert_eq!(u1, out_dir.join("sub").join("clip.gif"));
        assert_eq!(u2, out_dir.join("sub").join("clip_1.gif"));
    }
}
