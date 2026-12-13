use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{mpsc, Arc};
use std::thread;

use eframe::egui;

use crate::anim_export::{run_anim_export_sync, AnimAdvancedSettings, AnimExportRequest, AnimFormat};
use crate::caption::CaptionConfig;
use crate::export::{
    AspectFitMode, AspectRatioMode, AvailableEncoders, ExportError, ExportEvent, ResolutionPreset,
};
use crate::media::{probe_media, MediaInfo};
use crate::overlay::ImageOverlay;

const BATCH_VIDEO_EXTS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "m4v", "flv", "wmv", "ts", "gif", "apng", "avif",
];
const BATCH_SEQ_IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp"];
const MAX_SCAN_DEPTH: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatchFilter {
    All,
    VideosOnly,
    SequencesOnly,
}

impl BatchFilter {
    pub const ALL: [BatchFilter; 3] = [
        BatchFilter::All,
        BatchFilter::VideosOnly,
        BatchFilter::SequencesOnly,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BatchFilter::All => "All",
            BatchFilter::VideosOnly => "Videos Only",
            BatchFilter::SequencesOnly => "Image Sequences Only",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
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
    ImageSequence {
        dir: PathBuf,
        frames: Vec<PathBuf>,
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
}

impl BatchItem {
    pub fn is_video(&self) -> bool {
        matches!(self.kind, BatchItemKind::Video { .. })
    }

    pub fn is_sequence(&self) -> bool {
        matches!(self.kind, BatchItemKind::ImageSequence { .. })
    }

    pub fn matches_filter(&self, filter: BatchFilter) -> bool {
        match filter {
            BatchFilter::All => true,
            BatchFilter::VideosOnly => self.is_video(),
            BatchFilter::SequencesOnly => self.is_sequence(),
        }
    }

    pub fn detail_summary(&self) -> String {
        match &self.kind {
            BatchItemKind::Video { file_size_bytes, .. } => {
                crate::export::format_file_size(*file_size_bytes)
            }
            BatchItemKind::ImageSequence {
                frames,
                width,
                height,
                ext_summary,
                ..
            } => {
                let first = frames
                    .first()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let last = frames
                    .last()
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let dims = if *width > 0 && *height > 0 {
                    format!("{width}×{height} • ")
                } else {
                    String::new()
                };
                format!("{dims}{} {ext_summary} ({first} → {last})", frames.len())
            }
        }
    }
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
                width,
                height,
                ext_summary,
            },
            status: BatchItemStatus::Idle,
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

        let output_path = match resolve_output_path(item, settings) {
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
        BatchItemKind::Video { path, .. } => {
            send(ExportEvent::Status("Probing video...".to_string()));
            let info = probe_media(path, None, None, false)
                .map_err(ExportError::Message)?;
            let dur = info.duration_secs;
            if dur <= 0.05 {
                return Err(ExportError::Message(
                    "Video has zero or unknown duration.".to_string(),
                ));
            }
            (info, dur)
        }
        BatchItemKind::ImageSequence {
            dir,
            frames,
            width,
            height,
            ..
        } => {
            if frames.is_empty() {
                return Err(ExportError::Message("Image sequence is empty.".to_string()));
            }
            send(ExportEvent::Status(format!(
                "Preparing {} frames...",
                frames.len()
            )));
            let (w, h) = if *width > 0 && *height > 0 {
                (*width, *height)
            } else {
                image::image_dimensions(&frames[0]).map_err(|e| {
                    ExportError::Message(format!("Could not read first image frame: {e}"))
                })?
            };

            let speed = settings.speed.clamp(0.25, 16.0);
            let effective_fps =
                (settings.advanced.fps * speed).clamp(1.0, settings.format.max_fps());
            let frame_dur = 1.0 / effective_fps;
            let total_dur = (frames.len() as f64) * frame_dur;

            let concat_path = work_dir.join("frames.txt");
            write_concat_manifest(frames, frame_dur, &concat_path)?;

            let info = MediaInfo {
                path: concat_path,
                source: dir.display().to_string(),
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

    let req = AnimExportRequest {
        media,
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
        caption: settings.caption.clone(),
        overlays: settings.overlays.clone(),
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

pub fn resolve_output_path(
    item: &BatchItem,
    settings: &BatchExportSettings,
) -> Result<PathBuf, String> {
    let ext = settings.format.extension();

    let base_path = match (&settings.output_mode, &settings.output_dir) {
        (BatchOutputMode::SingleFolder, Some(out_dir)) => {
            if settings.mirror_subdirs {
                match &item.kind {
                    BatchItemKind::Video { path, .. } => {
                        let rel = path.strip_prefix(&settings.root_dir).unwrap_or(path);
                        let mut p = out_dir.join(rel);
                        p.set_extension(ext);
                        p
                    }
                    BatchItemKind::ImageSequence { dir, .. } => {
                        let rel = dir.strip_prefix(&settings.root_dir).unwrap_or(dir);
                        if rel.as_os_str().is_empty() {
                            out_dir.join(format!("{}.{ext}", sanitize_stem(&item.display_name)))
                        } else {
                            let parent = rel.parent().unwrap_or_else(|| Path::new(""));
                            out_dir
                                .join(parent)
                                .join(format!("{}.{ext}", sanitize_stem(&item.display_name)))
                        }
                    }
                }
            } else {
                let flat_stem = match &item.kind {
                    BatchItemKind::Video { path, .. } => {
                        let rel = path.strip_prefix(&settings.root_dir).unwrap_or(path);
                        let mut p = rel.to_path_buf();
                        p.set_extension("");
                        sanitize_rel_stem(&p)
                    }
                    BatchItemKind::ImageSequence { dir, .. } => {
                        let rel = dir.strip_prefix(&settings.root_dir).unwrap_or(dir);
                        if rel.as_os_str().is_empty() {
                            sanitize_stem(&item.display_name)
                        } else {
                            sanitize_rel_stem(rel)
                        }
                    }
                };
                out_dir.join(format!("{flat_stem}.{ext}"))
            }
        }
        (BatchOutputMode::SingleFolder, None) => {
            return Err("Choose an output folder first (or switch to 'Next to source').".to_string());
        }
        (BatchOutputMode::NextToSource, _) => match &item.kind {
            BatchItemKind::Video { path, .. } => {
                let mut candidate = path.clone();
                candidate.set_extension(ext);
                // Never overwrite the source video itself (e.g. GIF -> GIF in place)
                if candidate == *path {
                    let stem = path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "clip".to_string());
                    candidate = path.with_file_name(format!("{stem}_out.{ext}"));
                }
                candidate
            }
            BatchItemKind::ImageSequence { dir, .. } => {
                // Save `dir_a.gif` right beside folder `dir_a/` (or inside root if scanning root itself)
                if dir == &settings.root_dir {
                    dir.join(format!("{}.{ext}", sanitize_stem(&item.display_name)))
                } else {
                    let parent = dir.parent().unwrap_or(dir);
                    parent.join(format!("{}.{ext}", sanitize_stem(&item.display_name)))
                }
            }
        },
    };

    if settings.overwrite_existing || !base_path.exists() {
        return Ok(base_path);
    }

    let stem = base_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".to_string());
    let parent = base_path.parent().unwrap_or_else(|| Path::new("."));
    for n in 1..=9999 {
        let candidate = parent.join(format!("{stem}_{n}.{ext}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Ok(base_path)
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

/// Load a resized RGBA thumbnail for previewing an image sequence frame in the verification strip.
pub fn load_frame_thumbnail(path: &Path, max_dim: u32) -> Result<(usize, usize, Vec<u8>), String> {
    let img = image::open(path)
        .map_err(|e| format!("Failed opening {}: {e}", path.display()))?;
    let thumb = img.thumbnail(max_dim, max_dim).to_rgba8();
    let w = thumb.width() as usize;
    let h = thumb.height() as usize;
    Ok((w, h, thumb.into_raw()))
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
}
