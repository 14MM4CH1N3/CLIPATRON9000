use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Instant;

use eframe::egui::{
    self, pos2, Align, Align2, Color32, ColorImage, CornerRadius, FontId, Frame, Id, Key, Layout,
    Margin, Modifiers, PointerButton, ProgressBar, Rect, RichText, ScrollArea, Sense, Stroke,
    TextureHandle, TextureOptions, Vec2,
};
use tempfile::TempDir;

use crate::anim_export::{
    start_anim_export, AlphaCropBox, AnimAdvancedSettings, AnimExportRequest, AnimFormat, LoopMode,
};
use crate::batch::{
    load_frame_thumbnail, preview_output_path, scan_directory, spawn_batch_preview_load,
    spawn_sequence_grid_thumbs, start_batch_export, BatchEvent, BatchExportSettings, BatchFilter,
    BatchHandle, BatchItem, BatchItemKind, BatchItemStatus, BatchOutputMode,
    BatchOutputPathConfig, BatchPreviewResult, SequenceGridLoader,
};
use crate::caption::{
    compute_dynamic_font_px, render_caption_image, render_caption_preview_at, BuiltinFont,
    CaptionConfig, CaptionMode, EmojiStyle, FloatingTextBox, FloatingTextItem, FontCatalog,
    FontChoice, TextOutlineSettings, TextVisualFx,
};
use crate::combine::{
    apply_item_transforms, composite_combine_frame, compute_sync_plan, start_combine_export,
    CombineExportRequest, CombineItem, CombineLayout, CombineLayoutOptions, LoopSyncMode,
    MirrorMode,
};
use crate::effects::{
    analyze_timeline_beat_envelope, apply_pixel_effects_preview, bpm_grid_beats,
    collect_timeline_beat_sources, evaluate_effects_preview_with_beats, BeatEnvelope, EffectKind,
    PhonkFlashMode, PhonkPulseMode, VideoEffect,
};
use crate::image_export::{
    start_still_image_export, StillImageAdvancedSettings, StillImageExportRequest, StillImageFormat,
};
use crate::export::{
    compute_bitrate_budget, compute_output_duration_with_speed_regions, compute_target_video_size,
    encoder_crf_max, encoder_supports_crf, encoder_supports_lossless, format_file_size,
    parse_aspect_ratio, preset_choices_for_encoder, preset_short_label, start_export,
    AdvancedExportSettings, AspectFitMode, AspectRatioMode, AudioEffectRegion, AudioEffectTarget,
    AudioFxSettings, AudioMuteRegion, AvailableEncoders,
    CodecPreset, ExportEvent, ExportHandle, ExportRequest, ExternalAudioConfig, ExternalAudioMode,
    QualityPreset, ResolutionPreset, SourceAudioSettings, SpeedRegion,
};
use crate::loader::{start_load, LoadEvent, LoadHandle};
use crate::media::{
    format_timestamp, parse_timestamp, probe_audio_duration, probe_media, sequence_spans,
    sequence_total_duration, ClipSegment, MediaInfo,
};
use crate::overlay::{
    evaluate_keyframes_pose, upsert_keyframe_in, EvaluatedOverlayPose, ImageOverlay,
    OverlayKeyframe, OverlayTransformEffect, OverlayTransformKind, ShapeKind,
};
use crate::platform::{load_app_settings, save_app_settings, AppSettings};
use crate::player::VideoPlayer;
use crate::project::{
    autosave_file_path, clear_autosave, last_autosave_file_path, load_project_from_path,
    save_project_to_path, ProjectState, SavedClipSegment, SavedCombineItem,
};
use crate::theme;


mod actions;
mod batch_ui;
mod canvas_gizmo;
mod combine_ui;
mod history;
mod modals;
mod panels;
mod project_io;
mod tasks;
mod timeline;
mod top_bar;
mod viewport;

#[cfg(test)]
mod tests;

use canvas_gizmo::*;
use panels::audio::render_audio_fx_controls;
use panels::text::TextTransformUiState;
use timeline::render_item_internal_timeline;

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "m4v", "flv", "wmv", "ts", "gif", "webp", "apng", "avif",
    "png", "jpg", "jpeg", "bmp",
];
const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "wav", "flac", "ogg", "opus", "m4a", "aac", "wma", "webm", "mkv", "mp4", "mov", "avi",
    "m4v", "ts",
];
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif", "apng"];
const OVERLAY_MEDIA_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "bmp", "gif", "apng", "avif", "tif", "tiff", "jfif", "mp4",
    "mkv", "mov", "avi", "m4v", "flv", "wmv", "ts", "webm", "mpeg", "mpg", "m2ts", "ogv", "3gp",
];
const DROP_IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif", "apng", "avif"];

#[derive(Debug, Clone)]
struct PendingDropMedia {
    media_files: Vec<PathBuf>,
    audio_files: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SingleClipDropAction {
    LoadInitialSource(PathBuf),
    AddMedia {
        overlays: Vec<PathBuf>,
        audios: Vec<PathBuf>,
    },
    Unsupported,
}

fn classify_single_clip_drop(has_loaded_source: bool, paths: &[PathBuf]) -> SingleClipDropAction {
    if paths.is_empty() {
        return SingleClipDropAction::Unsupported;
    }
    if !has_loaded_source {
        return SingleClipDropAction::LoadInitialSource(paths[0].clone());
    }
    // When a source clip is already loaded, drag-and-drop NEVER replaces it:
    // images, GIFs, animated images, and videos are added as on-screen overlays,
    // and audio files are added as external audio tracks.
    let mut overlays = Vec::new();
    let mut audios = Vec::new();
    for p in paths {
        let lower = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(
            lower.as_str(),
            "mp3" | "wav" | "flac" | "ogg" | "opus" | "m4a" | "aac" | "wma"
        ) {
            audios.push(p.clone());
        } else if OVERLAY_MEDIA_EXTENSIONS.contains(&lower.as_str())
            || DROP_IMAGE_EXTENSIONS.contains(&lower.as_str())
        {
            overlays.push(p.clone());
        }
    }
    if overlays.is_empty() && audios.is_empty() {
        SingleClipDropAction::Unsupported
    } else {
        SingleClipDropAction::AddMedia { overlays, audios }
    }
}

/// Classify files dropped directly onto an "+ Add Clip" drop zone (bottom sequence strip or Project Bin).
/// Returns `(clip_media_paths, audio_paths)`.
fn classify_add_clip_drop(paths: &[PathBuf]) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut clips = Vec::new();
    let mut audios = Vec::new();
    for p in paths {
        let lower = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if matches!(
            lower.as_str(),
            "mp3" | "wav" | "flac" | "ogg" | "opus" | "m4a" | "aac" | "wma"
        ) {
            audios.push(p.clone());
        } else if OVERLAY_MEDIA_EXTENSIONS.contains(&lower.as_str())
            || DROP_IMAGE_EXTENSIONS.contains(&lower.as_str())
        {
            clips.push(p.clone());
        }
    }
    (clips, audios)
}

/// Extract a specific audio stream (`0:a:<audio_track_idx>`) from `media_path` into a standalone
/// 48kHz stereo PCM WAV file at `dest_wav` using the bundled FFmpeg so it becomes an independent
/// editable timeline audio track.
fn extract_segment_audio_to_wav(
    media_path: &Path,
    audio_track_idx: usize,
    dest_wav: &Path,
) -> Result<(), String> {
    if let Some(parent) = dest_wav.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating audio output folder: {e}"))?;
    }
    let map_arg = format!("0:a:{audio_track_idx}");
    let out = crate::platform::tool_command("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(media_path)
        .args([
            "-map", &map_arg, "-vn", "-c:a", "pcm_s16le", "-ar", "48000", "-ac", "2",
        ])
        .arg(dest_wav)
        .output()
        .map_err(|e| format!("Failed to run FFmpeg to decouple audio: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "Failed to decouple audio track: {}",
            stderr.trim()
        ));
    }
    if !dest_wav.is_file() || std::fs::metadata(dest_wav).map(|m| m.len()).unwrap_or(0) < 64 {
        return Err("Decoupled audio extraction produced an empty file.".to_string());
    }
    Ok(())
}

/// Pure helper: split an `ExternalAudioConfig` spanning `[cur_s, cur_e]` at `split_t`.
/// Mutates `left` in place and returns the newly created right-half `ExternalAudioConfig`
/// whose internal `offset_secs` continues seamlessly from the exact split point.
fn split_external_audio_config(
    left: &mut ExternalAudioConfig,
    new_id: u64,
    cur_s: f64,
    cur_e: f64,
    split_t: f64,
) -> Option<ExternalAudioConfig> {
    if split_t <= cur_s + 0.03 || split_t >= cur_e - 0.03 {
        return None;
    }
    let left_dur = (split_t - cur_s).max(0.03);
    let spd = left.playback_speed.clamp(0.05, 100.0);
    let src_start = left.offset_secs.max(0.0);
    let src_advance = left_dur * spd;
    let src_limit = left
        .source_end_secs
        .or(left.audio_duration_secs)
        .filter(|&d| d > src_start + 0.02);

    let right_offset = if left.loop_audio {
        if let Some(lim) = src_limit {
            let loop_len = (lim - src_start).max(0.05);
            src_start + (src_advance % loop_len)
        } else {
            src_start + src_advance
        }
    } else if let Some(lim) = src_limit {
        (src_start + src_advance).min((lim - 0.02).max(src_start))
    } else {
        src_start + src_advance
    };

    let mut right = left.clone();
    right.id = new_id;
    right.name = format!("{} (2)", left.name);
    right.play_at_secs = Some(split_t);
    right.end_at_secs = left.end_at_secs;
    right.offset_secs = right_offset;
    right.source_end_secs = left.source_end_secs;

    left.play_at_secs = Some(cur_s);
    left.end_at_secs = Some(split_t);
    Some(right)
}

/// Pure helper: split an `ImageOverlay` (still image, animated GIF/WebP/APNG/AVIF, or overlaid video)
/// spanning `[cur_s, cur_e]` at `split_t`. Mutates `left` in place and returns the newly created
/// right-half `ImageOverlay`, advancing `source_start_secs` seamlessly for animated/video overlays.
fn split_image_overlay_item(
    left: &mut ImageOverlay,
    new_id: u64,
    cur_s: f64,
    cur_e: f64,
    split_t: f64,
) -> Option<ImageOverlay> {
    if split_t <= cur_s + 0.03 || split_t >= cur_e - 0.03 {
        return None;
    }
    let left_dur = (split_t - cur_s).max(0.03);
    let spd = left.playback_speed.clamp(0.05, 100.0);

    let mut right = left.clone();
    right.id = new_id;
    right.name = format!("{} (2)", left.name);
    right.start_secs = Some(split_t);
    right.end_secs = left.end_secs;
    // Keep the seam frame-seamless (no duplicate entrance animation or mid-split fade dip)
    right.entrance_anim = crate::caption::TextAnimationKind::None;
    right.fade_in_secs = 0.0;
    left.fade_out_secs = 0.0;

    if left.is_animated() {
        let src_start = left.source_start_secs.max(0.0);
        let src_limit = left
            .source_end_secs
            .filter(|&e| e > src_start + 0.02)
            .unwrap_or(left.anim_duration_secs.max(src_start + 0.05));
        let src_advance = left_dur * spd;
        right.source_start_secs = if left.loop_playback && src_limit > src_start + 0.02 {
            let loop_len = (src_limit - src_start).max(0.05);
            src_start + (src_advance % loop_len)
        } else {
            (src_start + src_advance).min((src_limit - 0.02).max(src_start))
        };
    }

    left.start_secs = Some(cur_s);
    left.end_secs = Some(split_t);
    Some(right)
}

enum BannerState {
    Hidden,
    Loading { message: String, progress: Option<f32> },
    Success(String),
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AppMode {
    SingleClip,
    BatchCrawler,
    Combine,
}

/// Sentinel value for `selected_free_text_id` meaning NO freeform text block is selected
/// (`0` represents the primary freeform text block, while `1..` represent extra freeform blocks).
const FREE_TEXT_NONE: u64 = u64::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SideTab {
    Export,
    Text,
    Images,
    Effects,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ExportKind {
    Video,
    AnimatedImage,
    StillImage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    General,
    ExportDefaults,
    ThemeColors,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum OverlayDragMode {
    Move { grab_offset: (f32, f32) },
    Resize { orig_scale: f32, orig_dist_px: f32 },
    Rotate { orig_rot_deg: f32, start_angle_rad: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimelinePaintTarget {
    Audio(u64),
    Overlay(u64),
    MuteRegion(u64),
    Effect(u64),
    SpeedRegion(u64),
    AudioEffect(u64),
    CutOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KdenliveLeftTab {
    ProjectBin,
    Effects,
    Titles,
    Overlays,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KdenliveTimelineTool {
    Select,
    Razor,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum TimedTextTarget {
    TopBottom,
    FreePrimary,
    ExtraFree(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ItemTimelineTarget {
    Overlay(u64),
    FreePrimaryText,
    ExtraFreeText(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum TimelineGroupMember {
    Audio(u64),
    Overlay(u64),
    Effect(u64),
    MuteRegion(u64),
    SpeedRegion(u64),
    AudioEffect(u64),
    TimedText(TimedTextTarget),
}

#[derive(Debug, Clone)]
enum ClipboardItem {
    Overlay(ImageOverlay),
    ExternalAudio(ExternalAudioConfig),
    Effect(VideoEffect),
    FreeText(FloatingTextItem),
    MuteRegion(AudioMuteRegion),
    SpeedRegion(SpeedRegion),
    AudioEffect(AudioEffectRegion),
}

#[derive(Debug, Clone)]
struct EditorSnapshot {
    trim_start_secs: f64,
    trim_end_secs: f64,
    segments: Vec<ClipSegment>,
    timeline_markers: Vec<f64>,
    source_audio: SourceAudioSettings,
    external_audios: Vec<ExternalAudioConfig>,
    mute_video_audio: bool,
    images_enabled: bool,
    overlays: Vec<ImageOverlay>,
    caption: CaptionConfig,
    effects: Vec<VideoEffect>,
    speed_regions: Vec<SpeedRegion>,
    audio_effect_regions: Vec<AudioEffectRegion>,
    timeline_groups: HashMap<TimelineGroupMember, u64>,
    export_speed_input: String,
    output_fps: Option<f64>,
    export_kind: ExportKind,
    export_codec: CodecPreset,
    export_quality: QualityPreset,
    export_include_video: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HoveredTimelineItem {
    Segment(usize),
    ExternalAudio(u64),
    Overlay(u64),
    MuteRegion(u64),
    TimedText(TimedTextTarget),
    Effect(u64),
    SpeedRegion(u64),
    AudioEffect(u64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum TimelineDragOp {
    Scrub,
    Pan {
        anchor_x: f32,
        orig_view_start: f64,
    },
    ClipStart,
    ClipEnd,
    CutOutPaint {
        anchor_secs: f64,
        cur_secs: f64,
    },
    AudioMove {
        id: u64,
        grab_offset_secs: f64,
        span_secs: f64,
    },
    AudioResizeStart {
        id: u64,
    },
    AudioResizeEnd {
        id: u64,
    },
    AudioPaint {
        id: u64,
        anchor_secs: f64,
    },
    OverlayMove {
        id: u64,
        grab_offset_secs: f64,
        span_secs: f64,
    },
    OverlayResizeStart {
        id: u64,
    },
    OverlayResizeEnd {
        id: u64,
    },
    OverlayPaint {
        id: u64,
        anchor_secs: f64,
    },
    MuteMove {
        id: u64,
        grab_offset_secs: f64,
        span_secs: f64,
    },
    MuteResizeStart {
        id: u64,
    },
    MuteResizeEnd {
        id: u64,
    },
    MutePaint {
        id: u64,
        anchor_secs: f64,
    },
    TextMove {
        target: TimedTextTarget,
        grab_offset_secs: f64,
        span_secs: f64,
    },
    TextResizeStart {
        target: TimedTextTarget,
    },
    TextResizeEnd {
        target: TimedTextTarget,
    },
    EffectMove {
        id: u64,
        grab_offset_secs: f64,
        span_secs: f64,
    },
    EffectResizeStart {
        id: u64,
    },
    EffectResizeEnd {
        id: u64,
    },
    EffectPaint {
        id: u64,
        anchor_secs: f64,
    },
    SpeedMove {
        id: u64,
        grab_offset_secs: f64,
        span_secs: f64,
    },
    SpeedResizeStart {
        id: u64,
    },
    SpeedResizeEnd {
        id: u64,
    },
    SpeedPaint {
        id: u64,
        anchor_secs: f64,
    },
    AudioEffectMove {
        id: u64,
        grab_offset_secs: f64,
        span_secs: f64,
    },
    AudioEffectResizeStart {
        id: u64,
    },
    AudioEffectResizeEnd {
        id: u64,
    },
    AudioEffectPaint {
        id: u64,
        anchor_secs: f64,
    },
}

struct ExportStatus {
    message: String,
    progress: f32,
}

struct BatchRunProgress {
    current_index: usize,
    total: usize,
    current_label: String,
    current_item_progress: f32,
    current_item_msg: String,
}

struct LoadedPreviewThumb {
    label: String,
    subtitle: String,
    frame_index: Option<usize>,
    texture: TextureHandle,
}

struct LoadedBatchPreview {
    item_id: u64,
    width: u32,
    height: u32,
    duration_secs: Option<f64>,
    fps: Option<f64>,
    format_desc: String,
    frame_count: Option<usize>,
    trim_bounds: Option<AlphaCropBox>,
    thumbs: Vec<LoadedPreviewThumb>,
    error: Option<String>,
}

enum BatchLightboxState {
    PreviewThumb {
        item_id: u64,
        thumb_index: usize,
    },
    SequenceFrame {
        item_id: u64,
        frame_index: usize,
        loaded_frame_index: Option<usize>,
        texture: Option<TextureHandle>,
    },
}

pub struct ClipatronApp {
    app_mode: AppMode,

    source_input: String,
    focus_source_next_frame: bool,

    temp_dir: Option<TempDir>,
    job_counter: u32,

    active_load: Option<LoadHandle>,
    append_mode_load: bool,
    banner: BannerState,

    file_dialog_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    add_clips_dialog_rx: Option<mpsc::Receiver<Option<Vec<PathBuf>>>>,
    insert_clips_dialog_rx: Option<mpsc::Receiver<Option<Vec<PathBuf>>>>,
    save_dialog_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    font_dialog_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    audio_dialog_rx: Option<mpsc::Receiver<Option<Vec<PathBuf>>>>,
    image_dialog_rx: Option<mpsc::Receiver<Option<Vec<PathBuf>>>>,
    last_browse_dir: Option<PathBuf>,
    last_export_dir: Option<PathBuf>,

    player: VideoPlayer,
    segments: Vec<ClipSegment>,
    next_segment_id: u64,
    selected_segment_idx: usize,
    seg_trim_synced_id: Option<u64>,
    seg_trim_start_input: String,
    seg_trim_start_valid: bool,
    seg_trim_end_input: String,
    seg_trim_end_valid: bool,
    scrubbing: bool,
    scrub_value: f64,
    was_playing_before_scrub: bool,
    hovered_seek_secs: Option<f64>,

    // Zoomable multi-track timeline state
    timeline_zoom: f64,
    timeline_view_start: f64,
    timeline_drag: Option<TimelineDragOp>,
    timeline_paint_target: Option<TimelinePaintTarget>,

    // Source clip audio volume, pitch, and mute regions + multi-track external audio
    source_audio: SourceAudioSettings,
    next_mute_region_id: u64,
    selected_mute_region_id: Option<u64>,
    external_audios: Vec<ExternalAudioConfig>,
    mute_video_audio: bool,
    next_audio_id: u64,
    selected_audio_id: Option<u64>,
    audio_edit_synced_id: Option<u64>,
    ext_audio_offset_input: String,
    ext_audio_offset_valid: bool,
    ext_audio_source_end_input: String,
    ext_audio_source_end_valid: bool,
    ext_audio_start_input: String,
    ext_audio_start_valid: bool,
    ext_audio_end_input: String,
    ext_audio_end_valid: bool,

    // Multi-image overlays & live drag + timing state
    images_enabled: bool,
    overlays: Vec<ImageOverlay>,
    overlay_textures: HashMap<u64, TextureHandle>,
    next_overlay_id: u64,
    selected_overlay_id: Option<u64>,
    hovered_timeline_item: Option<HoveredTimelineItem>,
    overlay_time_synced_id: Option<u64>,
    overlay_start_input: String,
    overlay_start_valid: bool,
    overlay_end_input: String,
    overlay_end_valid: bool,
    dragging_overlay_id: Option<u64>,
    overlay_drag_mode: OverlayDragMode,
    selected_free_text_id: u64,
    dragging_free_text_id: Option<u64>,
    free_text_drag_mode: OverlayDragMode,
    next_free_text_id: u64,

    // Timed video effects scene & live pixel-FX preview texture cache
    effects: Vec<VideoEffect>,
    fx_preview_texture: Option<TextureHandle>,
    fx_preview_key: Option<u64>,
    overlay_fx_keys: HashMap<u64, u64>,
    viewport_zone_select_effect_id: Option<u64>,
    viewport_zone_drag_start: Option<[f32; 2]>,
    viewport_focus_pick_effect_id: Option<u64>,
    item_timeline_target: Option<ItemTimelineTarget>,

    // Timed Transform ("From X -> Y") builder state for selected image/video overlay
    ov_xf_kind: OverlayTransformKind,
    ov_xf_from_secs: f64,
    ov_xf_to_secs: f64,
    ov_xf_start_rot: f32,
    ov_xf_end_rot: f32,
    ov_xf_start_x: f32,
    ov_xf_start_y: f32,
    ov_xf_end_x: f32,
    ov_xf_end_y: f32,
    ov_xf_start_scale: f32,
    ov_xf_end_scale: f32,
    ov_xf_start_opacity: f32,
    ov_xf_end_opacity: f32,

    // Timed Transform ("From X -> Y") builder state for "On Timeline" text blocks
    txt_xf: TextTransformUiState,
    next_effect_id: u64,
    selected_effect_id: Option<u64>,
    audio_effect_regions: Vec<AudioEffectRegion>,
    next_audio_effect_id: u64,
    selected_audio_effect_id: Option<u64>,

    // Timeline grouping mode (group multiple tracks and move in lockstep)
    group_mode: bool,
    group_selection: HashSet<TimelineGroupMember>,
    timeline_groups: HashMap<TimelineGroupMember, u64>,
    next_group_id: u64,
    // Timeline snap markers & clip editing
    timeline_markers: Vec<f64>,
    freeze_duration_input: String,
    output_fps: Option<f64>,
    output_fps_custom: String,

    // Undo / Redo history + Copy / Paste clipboard for tracks & overlays
    undo_stack: Vec<EditorSnapshot>,
    redo_stack: Vec<EditorSnapshot>,
    last_committed_snapshot: Option<EditorSnapshot>,
    last_committed_hash: u64,
    last_edit_observed_hash: u64,
    last_edit_observed_at: Instant,
    clipboard: Option<ClipboardItem>,

    // Trim state
    trim_start_secs: f64,
    trim_end_secs: f64,
    trim_start_input: String,
    trim_end_input: String,
    trim_start_valid: bool,
    trim_end_valid: bool,

    // Right panel tab
    side_tab: SideTab,

    // Caption / Meme text state & live preview cache
    font_catalog: FontCatalog,
    font_filter: String,
    caption: CaptionConfig,
    caption_preview_key: Option<u64>,
    caption_banner_texture: Option<TextureHandle>,
    caption_poster_texture: Option<TextureHandle>,
    caption_poster_layout: Option<(u32, u32, u32, u32, u32, u32)>,
    caption_preview_texture: Option<TextureHandle>,
    caption_preview_mode: CaptionMode,
    font_scan_status: Option<String>,
    caption_floating_boxes: Vec<FloatingTextBox>,

    // Export settings & state
    available_encoders: AvailableEncoders,
    export_kind: ExportKind,
    export_codec: CodecPreset,
    export_quality: QualityPreset,
    export_advanced: AdvancedExportSettings,
    anim_format: AnimFormat,
    anim_quality: QualityPreset,
    anim_advanced: AnimAdvancedSettings,
    still_format: StillImageFormat,
    still_quality: QualityPreset,
    still_advanced: StillImageAdvancedSettings,
    still_use_current_time: bool,
    still_time_input: String,
    still_time_secs: f64,
    still_time_valid: bool,
    export_speed_input: String,
    export_resolution: ResolutionPreset,
    export_aspect_ratio: AspectRatioMode,
    export_custom_aspect_input: String,
    export_aspect_fit: AspectFitMode,
    export_custom_w_input: String,
    export_custom_h_input: String,
    export_web_optimize: bool,
    export_target_mb_input: String,
    export_allow_resize: bool,
    export_include_video: bool,
    export_audio_only_ext: String,

    // Timed Speed Regions (speed up / slow down specific ranges of the clip)
    speed_regions: Vec<SpeedRegion>,
    next_speed_region_id: u64,
    selected_speed_region_id: Option<u64>,

    // Project Save/Load & Autosave state
    project_save_dialog_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    project_load_dialog_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    last_project_path: Option<PathBuf>,
    last_autosave_hash: u64,
    last_autosave_time: Instant,
    autosave_in_flight: Arc<AtomicBool>,
    autosave_pending_restore: bool,
    exported_since_last_edit: bool,
    last_exported_hash: u64,
    batch_last_toggle_idx: Option<usize>,

    active_export: Option<ExportHandle>,
    export_status: Option<ExportStatus>,

    // Batch Crawler mode state
    batch_root_input: String,
    batch_root_dialog_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    batch_out_dialog_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    batch_filter: BatchFilter,
    batch_search: String,
    batch_items: Vec<BatchItem>,
    batch_inspected_id: Option<u64>,
    batch_preview_item_id: Option<u64>,
    batch_preview_rx: Option<mpsc::Receiver<BatchPreviewResult>>,
    batch_preview_data: Option<LoadedBatchPreview>,
    batch_frame_manager_item_id: Option<u64>,
    batch_grid_loader: Option<SequenceGridLoader>,
    batch_grid_thumbs: HashMap<usize, TextureHandle>,
    batch_grid_thumb_size: f32,
    batch_lightbox: Option<BatchLightboxState>,
    batch_output_mode: BatchOutputMode,
    batch_output_dir_input: String,
    batch_mirror_subdirs: bool,
    batch_overwrite: bool,
    batch_name_template: String,
    batch_edit_per_item: bool,
    batch_selected_overlay_id: Option<u64>,
    batch_dragging_overlay_id: Option<u64>,
    batch_dragging_free_text: bool,
    batch_overlay_drag_mode: OverlayDragMode,
    batch_caption_preview_key: Option<u64>,
    batch_caption_preview_texture: Option<TextureHandle>,
    batch_caption_preview_mode: CaptionMode,
    active_batch: Option<BatchHandle>,
    batch_progress: Option<BatchRunProgress>,

    // Global application settings & output directory (persisted across sessions in settings.json)
    app_settings: AppSettings,
    settings_tab: SettingsTab,
    global_output_dir: Option<PathBuf>,
    global_output_dir_input: String,
    quick_save_to_output_dir: bool,
    global_output_dir_dialog_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    show_output_dir_window: bool,

    // Pending dropped media awaiting user action choice in the 3-box Drop Action popup
    pending_drop_media: Option<PendingDropMedia>,

    // Kdenlive UI layout state
    kdenlive_left_tab: KdenliveLeftTab,
    kdenlive_tool: KdenliveTimelineTool,

    // Cached timeline audio beat envelope for Phonk "Audio Beat Sync" mode & Beat Editor popup
    phonk_beat_envelope_key: u64,
    phonk_beat_envelope: Option<std::sync::Arc<BeatEnvelope>>,
    phonk_beat_rx: Option<(u64, mpsc::Receiver<BeatEnvelope>)>,
    phonk_beat_editor_effect_id: Option<u64>,
    phonk_beat_editor_dragging_idx: Option<usize>,
    phonk_beat_editor_zoom: f32,
    phonk_beat_editor_view_start: f64,

    // Combine GIFs / Images mode state
    combine_items: Vec<CombineItem>,
    combine_next_id: u64,
    combine_selected_id: Option<u64>,
    combine_layout: CombineLayout,
    combine_layout_opts: CombineLayoutOptions,
    combine_sync_mode: LoopSyncMode,
    combine_gap_px: u32,
    combine_transparent_bg: bool,
    combine_bg_color: [u8; 3],
    combine_output_name: String,
    combine_playing: bool,
    combine_play_clock: f64,
    combine_last_tick: Option<Instant>,
    combine_preview_tex: Option<TextureHandle>,
    combine_last_render_key: u64,
    combine_dialog_rx: Option<mpsc::Receiver<Option<Vec<PathBuf>>>>,
    combine_save_dialog_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    combine_dragging_id: Option<u64>,
    combine_drag_mode: OverlayDragMode,
}

impl ClipatronApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let saved_settings = load_app_settings();
        theme::set_ui_layout(saved_settings.ui_layout);
        theme::set_colors(saved_settings.theme_colors);
        theme::apply_futuristic_theme(&cc.egui_ctx);

        let temp_dir = tempfile::Builder::new()
            .prefix("clipatron9000_")
            .tempdir()
            .ok();

        let home_dir = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        let initial_global_out = saved_settings
            .global_output_dir
            .clone()
            .filter(|p| !p.as_os_str().is_empty());
        let initial_export_dir = initial_global_out.clone().or_else(|| home_dir.clone());
        let initial_batch_out_mode = if initial_global_out.is_some() {
            BatchOutputMode::SingleFolder
        } else {
            BatchOutputMode::NextToSource
        };
        let initial_batch_out_input = initial_global_out
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let initial_global_out_input = initial_batch_out_input.clone();

        let available_encoders = AvailableEncoders::detect();
        let default_export_kind = match saved_settings.default_export_kind.as_str() {
            "anim" => ExportKind::AnimatedImage,
            "image" => ExportKind::StillImage,
            _ => ExportKind::Video,
        };
        let default_codec = if saved_settings.default_video_codec.is_available(&available_encoders) {
            saved_settings.default_video_codec
        } else {
            CodecPreset::ALL
                .into_iter()
                .find(|c| c.is_available(&available_encoders))
                .unwrap_or(CodecPreset::H264)
        };
        let default_quality = saved_settings.default_video_quality;
        let default_advanced = AdvancedExportSettings::from_preset(
            default_codec,
            default_quality,
            &available_encoders,
        );
        let default_anim_format =
            if saved_settings.default_anim_format.is_available(&available_encoders) {
                saved_settings.default_anim_format
            } else {
                AnimFormat::Gif
            };
        let default_anim_quality = saved_settings.default_anim_quality;
        let default_anim_advanced =
            AnimAdvancedSettings::from_preset(default_anim_format, default_anim_quality, 24.0);
        let default_still_format =
            if saved_settings.default_still_format.is_available(&available_encoders) {
                saved_settings.default_still_format
            } else {
                StillImageFormat::Png
            };
        let default_still_quality = saved_settings.default_still_quality;
        let default_still_advanced =
            StillImageAdvancedSettings::from_preset(default_still_format, default_still_quality);
        let default_res = saved_settings.default_resolution;
        let default_ar = saved_settings.default_aspect_ratio;
        let default_web_opt = saved_settings.default_web_optimize;
        let default_target_mb = if saved_settings.default_target_mb.trim().is_empty() {
            "8.0".to_string()
        } else {
            saved_settings.default_target_mb.clone()
        };
        let default_allow_resize = saved_settings.default_allow_resize;

        let mut app = Self {
            app_mode: AppMode::SingleClip,
            source_input: String::new(),
            focus_source_next_frame: false,
            temp_dir,
            job_counter: 0,
            active_load: None,
            append_mode_load: false,
            banner: BannerState::Hidden,
            file_dialog_rx: None,
            add_clips_dialog_rx: None,
            insert_clips_dialog_rx: None,
            save_dialog_rx: None,
            font_dialog_rx: None,
            audio_dialog_rx: None,
            image_dialog_rx: None,
            last_browse_dir: home_dir.clone(),
            last_export_dir: initial_export_dir,
            player: VideoPlayer::new(),
            segments: Vec::new(),
            next_segment_id: 1,
            selected_segment_idx: 0,
            seg_trim_synced_id: None,
            seg_trim_start_input: "00:00.000".to_string(),
            seg_trim_start_valid: true,
            seg_trim_end_input: "00:00.000".to_string(),
            seg_trim_end_valid: true,
            scrubbing: false,
            scrub_value: 0.0,
            was_playing_before_scrub: false,
            hovered_seek_secs: None,
            timeline_zoom: 1.0,
            timeline_view_start: 0.0,
            timeline_drag: None,
            timeline_paint_target: None,
            source_audio: SourceAudioSettings::default(),
            next_mute_region_id: 1,
            selected_mute_region_id: None,
            external_audios: Vec::new(),
            mute_video_audio: false,
            next_audio_id: 1,
            selected_audio_id: None,
            audio_edit_synced_id: None,
            ext_audio_offset_input: "00:00.000".to_string(),
            ext_audio_offset_valid: true,
            ext_audio_source_end_input: String::new(),
            ext_audio_source_end_valid: true,
            ext_audio_start_input: "00:00.000".to_string(),
            ext_audio_start_valid: true,
            ext_audio_end_input: String::new(),
            ext_audio_end_valid: true,
            images_enabled: true,
            overlays: Vec::new(),
            overlay_textures: HashMap::new(),
            next_overlay_id: 1,
            selected_overlay_id: None,
            hovered_timeline_item: None,
            overlay_time_synced_id: None,
            overlay_start_input: String::new(),
            overlay_start_valid: true,
            overlay_end_input: String::new(),
            overlay_end_valid: true,
            dragging_overlay_id: None,
            overlay_drag_mode: OverlayDragMode::Move {
                grab_offset: (0.0, 0.0),
            },
            selected_free_text_id: 0,
            dragging_free_text_id: None,
            free_text_drag_mode: OverlayDragMode::Move {
                grab_offset: (0.0, 0.0),
            },
            next_free_text_id: 1,
            effects: Vec::new(),
            fx_preview_texture: None,
            fx_preview_key: None,
            overlay_fx_keys: HashMap::new(),
            viewport_zone_select_effect_id: None,
            viewport_zone_drag_start: None,
            viewport_focus_pick_effect_id: None,
            item_timeline_target: None,
            ov_xf_kind: OverlayTransformKind::Rotate,
            ov_xf_from_secs: 0.0,
            ov_xf_to_secs: 2.0,
            ov_xf_start_rot: 0.0,
            ov_xf_end_rot: 360.0,
            ov_xf_start_x: 0.2,
            ov_xf_start_y: 0.5,
            ov_xf_end_x: 0.8,
            ov_xf_end_y: 0.5,
            ov_xf_start_scale: 0.25,
            ov_xf_end_scale: 0.55,
            ov_xf_start_opacity: 1.0,
            ov_xf_end_opacity: 0.0,
            txt_xf: TextTransformUiState::default(),
            next_effect_id: 1,
            selected_effect_id: None,
            audio_effect_regions: Vec::new(),
            next_audio_effect_id: 1,
            selected_audio_effect_id: None,
            group_mode: false,
            group_selection: HashSet::new(),
            timeline_groups: HashMap::new(),
            next_group_id: 1,
            timeline_markers: Vec::new(),
            freeze_duration_input: "3.0".to_string(),
            output_fps: None,
            output_fps_custom: "60".to_string(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            last_committed_snapshot: None,
            last_committed_hash: 0,
            last_edit_observed_hash: 0,
            last_edit_observed_at: Instant::now(),
            clipboard: None,
            trim_start_secs: 0.0,
            trim_end_secs: 0.0,
            trim_start_input: "00:00.000".to_string(),
            trim_end_input: "00:00.000".to_string(),
            trim_start_valid: true,
            trim_end_valid: true,
            side_tab: SideTab::Export,
            font_catalog: FontCatalog::discover(),
            font_filter: String::new(),
            caption: CaptionConfig::default(),
            caption_preview_key: None,
            caption_banner_texture: None,
            caption_poster_texture: None,
            caption_poster_layout: None,
            caption_preview_texture: None,
            caption_preview_mode: CaptionMode::Off,
            font_scan_status: None,
            caption_floating_boxes: Vec::new(),
            available_encoders,
            export_kind: default_export_kind,
            export_codec: default_codec,
            export_quality: default_quality,
            export_advanced: default_advanced,
            anim_format: default_anim_format,
            anim_quality: default_anim_quality,
            anim_advanced: default_anim_advanced,
            still_format: default_still_format,
            still_quality: default_still_quality,
            still_advanced: default_still_advanced,
            still_use_current_time: true,
            still_time_input: "00:00.000".to_string(),
            still_time_secs: 0.0,
            still_time_valid: true,
            export_speed_input: "1.0".to_string(),
            export_resolution: default_res,
            export_aspect_ratio: default_ar,
            export_custom_aspect_input: "9:16".to_string(),
            export_aspect_fit: AspectFitMode::Crop,
            export_custom_w_input: String::new(),
            export_custom_h_input: String::new(),
            export_web_optimize: default_web_opt,
            export_target_mb_input: default_target_mb,
            export_allow_resize: default_allow_resize,
            export_include_video: true,
            export_audio_only_ext: "mp3".to_string(),
            speed_regions: Vec::new(),
            next_speed_region_id: 1,
            selected_speed_region_id: None,
            project_save_dialog_rx: None,
            project_load_dialog_rx: None,
            last_project_path: None,
            last_autosave_hash: 0,
            last_autosave_time: Instant::now(),
            autosave_in_flight: Arc::new(AtomicBool::new(false)),
            autosave_pending_restore: autosave_file_path().is_file(),
            exported_since_last_edit: false,
            last_exported_hash: 0,
            batch_last_toggle_idx: None,
            active_export: None,
            export_status: None,
            batch_root_input: String::new(),
            batch_root_dialog_rx: None,
            batch_out_dialog_rx: None,
            batch_filter: BatchFilter::All,
            batch_search: String::new(),
            batch_items: Vec::new(),
            batch_inspected_id: None,
            batch_preview_item_id: None,
            batch_preview_rx: None,
            batch_preview_data: None,
            batch_frame_manager_item_id: None,
            batch_grid_loader: None,
            batch_grid_thumbs: HashMap::new(),
            batch_grid_thumb_size: 128.0,
            batch_lightbox: None,
            batch_output_mode: initial_batch_out_mode,
            batch_output_dir_input: initial_batch_out_input,
            batch_mirror_subdirs: true,
            batch_overwrite: false,
            batch_name_template: String::new(),
            batch_edit_per_item: false,
            batch_selected_overlay_id: None,
            batch_dragging_overlay_id: None,
            batch_dragging_free_text: false,
            batch_overlay_drag_mode: OverlayDragMode::Move {
                grab_offset: (0.0, 0.0),
            },
            batch_caption_preview_key: None,
            batch_caption_preview_texture: None,
            batch_caption_preview_mode: CaptionMode::Off,
            active_batch: None,
            batch_progress: None,
            global_output_dir: initial_global_out,
            global_output_dir_input: initial_global_out_input,
            quick_save_to_output_dir: saved_settings.quick_save_to_output_dir,
            app_settings: saved_settings,
            settings_tab: SettingsTab::General,
            global_output_dir_dialog_rx: None,
            show_output_dir_window: false,
            pending_drop_media: None,
            kdenlive_left_tab: KdenliveLeftTab::ProjectBin,
            kdenlive_tool: KdenliveTimelineTool::Select,
            phonk_beat_envelope_key: 0,
            phonk_beat_envelope: None,
            phonk_beat_rx: None,
            phonk_beat_editor_effect_id: None,
            phonk_beat_editor_dragging_idx: None,
            phonk_beat_editor_zoom: 1.0,
            phonk_beat_editor_view_start: 0.0,
            combine_items: Vec::new(),
            combine_next_id: 1,
            combine_selected_id: None,
            combine_layout: CombineLayout::SideBySide,
            combine_layout_opts: CombineLayoutOptions::default(),
            combine_sync_mode: LoopSyncMode::MatchLongest,
            combine_gap_px: 0,
            combine_transparent_bg: true,
            combine_bg_color: [0, 0, 0],
            combine_output_name: "combined".to_string(),
            combine_playing: true,
            combine_play_clock: 0.0,
            combine_last_tick: None,
            combine_preview_tex: None,
            combine_last_render_key: 0,
            combine_dialog_rx: None,
            combine_save_dialog_rx: None,
            combine_dragging_id: None,
            combine_drag_mode: OverlayDragMode::Move {
                grab_offset: (0.0, 0.0),
            },
        };
        if let Some(arg) = std::env::args().nth(1) {
            let trimmed = arg.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('-') {
                app.autosave_pending_restore = false;
                app.source_input = trimmed.to_string();
                app.trigger_load(trimmed.to_string(), &cc.egui_ctx);
            }
        }
        app
    }
}

impl eframe::App for ClipatronApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_tasks(ctx);
        self.handle_shortcuts_and_drops(ctx);

        self.render_top_panel(ctx);

        if self.autosave_pending_restore {
            egui::Window::new("Restore Previous Session?")
                .id(Id::new("autosave_restore_modal"))
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(
                            "An unsaved previous session was found. Would you like to restore it?",
                        )
                        .size(13.0)
                        .color(theme::text_primary()),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Clicking 'No — Start Fresh' will wipe the saved session.")
                            .size(11.0)
                            .color(theme::text_secondary()),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Yes — Restore Session")
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(theme::cyan_fill())
                                .stroke(Stroke::new(1.0_f32, theme::cyan()))
                                .min_size(Vec2::new(150.0, 28.0)),
                            )
                            .clicked()
                        {
                            self.autosave_pending_restore = false;
                            if let Ok(saved) = load_project_from_path(&autosave_file_path()) {
                                self.apply_project_state(saved, ctx, true);
                            }
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("No — Start Fresh (Wipe)")
                                        .strong()
                                        .color(theme::crimson_text()),
                                )
                                .fill(theme::crimson_bg())
                                .stroke(Stroke::new(1.0_f32, theme::crimson()))
                                .min_size(Vec2::new(160.0, 28.0)),
                            )
                            .clicked()
                        {
                            self.autosave_pending_restore = false;
                            clear_autosave();
                            let _ = std::fs::remove_file(last_autosave_file_path());
                        }
                    });
                });
        }

        if theme::is_kdenlive_ui() {
            self.render_kdenlive_status_bar(ctx);
        }

        match self.app_mode {
            AppMode::SingleClip => {
                let live_speed = self.parsed_speed().unwrap_or(1.0);
                self.player
                    .set_playback_speed_profile(live_speed, &self.speed_regions, ctx);
                self.player.set_playback_audio_effects(&self.effects, ctx);
                self.player
                    .set_playback_audio_effect_regions(&self.audio_effect_regions, ctx);
                self.player.tick(ctx);
                // Auto-pause cleanly at Clip Finish while keeping the displayed final frame
                // (never fire a failing EOF seek right at `duration`!).
                if self.player.is_playing()
                    && !self.scrubbing
                    && self.trim_end_secs > self.trim_start_secs + 0.02
                    && self.player.position_secs() >= self.trim_end_secs - 0.015
                {
                    let clamped_end = self.trim_end_secs.clamp(0.0, self.player.duration_secs());
                    self.player.pause_at(clamped_end);
                }
                self.render_bottom_panel(ctx);
                if theme::is_kdenlive_ui() {
                    self.render_kdenlive_left_dock(ctx);
                }
                self.render_export_panel(ctx);
                self.refresh_phonk_beat_envelope(ctx);
                self.refresh_caption_preview(ctx);
                self.render_viewport(ctx);
                self.render_item_timeline_window(ctx);
                self.render_phonk_beat_editor_window(ctx);
                self.render_clip_drop_target_popup(ctx);
                self.record_undo_checkpoint_if_needed();
            }
            AppMode::BatchCrawler => {
                self.refresh_batch_preview(ctx);
                self.render_batch_panel(ctx);
                self.render_batch_inspector_panel(ctx);
                self.render_batch_workspace(ctx);
                self.render_batch_frame_manager(ctx);
                self.render_batch_lightbox(ctx);
            }
            AppMode::Combine => {
                self.tick_combine_preview(ctx);
                self.render_combine_panel(ctx);
                self.render_combine_items_panel(ctx);
                self.render_combine_viewport(ctx);
            }
        }

        self.maybe_autosave();
        self.render_global_output_dir_window(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let has_work = !self.segments.is_empty()
            || !self.overlays.is_empty()
            || !self.external_audios.is_empty()
            || !self.combine_items.is_empty()
            || self.caption.is_active();
        if has_work {
            let state = self.build_project_state();
            let _ = save_project_to_path(&last_autosave_file_path(), &state);
            if self.exported_since_last_edit {
                // Clean exit after export: start fresh on next launch while keeping
                // `last_autosave.clipatron.json` available via the top-right button.
                clear_autosave();
            } else {
                let _ = save_project_to_path(&autosave_file_path(), &state);
            }
        }
        if let Some(handle) = &self.active_load {
            handle.cancel();
        }
        if let Some(handle) = &self.active_export {
            handle.cancel();
        }
        if let Some(handle) = &self.active_batch {
            handle.cancel();
        }
        if let Some(loader) = &self.batch_grid_loader {
            loader.cancel();
        }
        self.player.unload();
        self.temp_dir.take();
    }
}
