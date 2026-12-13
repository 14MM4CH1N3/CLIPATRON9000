use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
#[cfg(not(target_os = "macos"))]
use std::thread;
use std::time::Instant;

use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, CornerRadius, Frame, Id, Key, Layout, Margin,
    Modifiers, ProgressBar, RichText, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions,
    Vec2,
};
use tempfile::TempDir;

use crate::anim_export::{
    start_anim_export, AlphaCropBox, AnimAdvancedSettings, AnimExportRequest, AnimFormat, LoopMode,
};
use crate::batch::{
    load_frame_thumbnail, resolve_output_path, scan_directory, spawn_batch_preview_load,
    spawn_sequence_grid_thumbs, start_batch_export, BatchEvent, BatchExportSettings, BatchFilter,
    BatchHandle, BatchItem, BatchItemKind, BatchItemStatus, BatchOutputMode, BatchPreviewResult,
    SequenceGridLoader,
};
use crate::caption::{
    compute_dynamic_font_px, render_caption_image, render_caption_preview_at, BuiltinFont,
    CaptionConfig, CaptionMode, EmojiStyle, FloatingTextBox, FloatingTextItem, FontCatalog,
    FontChoice,
};
use crate::combine::{
    apply_item_transforms, composite_combine_frame, compute_sync_plan, start_combine_export,
    CombineExportRequest, CombineItem, CombineLayout, CombineLayoutOptions, LoopSyncMode,
    MirrorMode,
};
use crate::effects::{
    apply_pixel_effects_preview, evaluate_effects_preview, EffectKind, VideoEffect,
};
use crate::export::{
    compute_bitrate_budget, compute_target_video_size, encoder_crf_max, encoder_supports_crf,
    encoder_supports_lossless, format_file_size, parse_aspect_ratio, preset_choices_for_encoder,
    preset_short_label, start_export, AdvancedExportSettings, AspectFitMode, AspectRatioMode,
    AudioMuteRegion, AvailableEncoders, CodecPreset, ExportEvent, ExportHandle, ExportRequest,
    ExternalAudioConfig, ExternalAudioMode, QualityPreset, ResolutionPreset, SourceAudioSettings,
};
use crate::loader::{start_load, LoadEvent, LoadHandle};
use crate::media::{
    format_timestamp, parse_timestamp, probe_audio_duration, probe_media, sequence_spans,
    sequence_total_duration, ClipSegment, MediaInfo,
};
use crate::overlay::{
    apply_timed_transform_to_keyframes, evaluate_keyframes_pose, upsert_keyframe_in,
    EvaluatedOverlayPose, ImageOverlay, OverlayKeyframe, OverlayTransformKind,
};
use crate::platform::{load_app_settings, save_app_settings, AppSettings};
use crate::player::VideoPlayer;
use crate::theme;

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "m4v", "flv", "wmv", "ts", "gif", "webp", "apng", "avif",
];
const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "wav", "flac", "ogg", "opus", "m4a", "aac", "wma", "webm", "mkv", "mp4",
];
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif", "apng"];
const OVERLAY_MEDIA_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "bmp", "gif", "apng", "avif", "tif", "tiff", "jfif", "mp4",
    "mkv", "mov", "avi", "m4v", "flv", "wmv", "ts", "webm", "mpeg", "mpg", "m2ts", "ogv", "3gp",
];
const DROP_IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif", "apng", "avif"];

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SideTab {
    Export,
    Text,
    Images,
    Effects,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportKind {
    Video,
    AnimatedImage,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum TimedTextTarget {
    TopBottom,
    FreePrimary,
    ExtraFree(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum TimelineGroupMember {
    Audio(u64),
    Overlay(u64),
    Effect(u64),
    MuteRegion(u64),
    TimedText(TimedTextTarget),
}

#[derive(Debug, Clone)]
enum ClipboardItem {
    Overlay(ImageOverlay),
    ExternalAudio(ExternalAudioConfig),
    Effect(VideoEffect),
    FreeText(FloatingTextItem),
    MuteRegion(AudioMuteRegion),
}

#[derive(Debug, Clone)]
struct EditorSnapshot {
    trim_start_secs: f64,
    trim_end_secs: f64,
    segment_trims: Vec<(u64, f64, Option<f64>, f64)>,
    source_audio: SourceAudioSettings,
    external_audios: Vec<ExternalAudioConfig>,
    mute_video_audio: bool,
    images_enabled: bool,
    overlays: Vec<ImageOverlay>,
    caption: CaptionConfig,
    effects: Vec<VideoEffect>,
    timeline_groups: HashMap<TimelineGroupMember, u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HoveredTimelineItem {
    Segment(usize),
    ExternalAudio(u64),
    Overlay(u64),
    MuteRegion(u64),
    TimedText(TimedTextTarget),
    Effect(u64),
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
    overlay_texture_frame: HashMap<u64, usize>,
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

    // Timeline grouping mode (group multiple tracks and move in lockstep)
    group_mode: bool,
    group_selection: HashSet<TimelineGroupMember>,
    timeline_groups: HashMap<TimelineGroupMember, u64>,
    next_group_id: u64,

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
    caption_preview_texture: Option<TextureHandle>,
    caption_preview_mode: CaptionMode,
    caption_preview_font_px: f32,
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
    export_speed_input: String,
    export_resolution: ResolutionPreset,
    export_aspect_ratio: AspectRatioMode,
    export_custom_aspect_input: String,
    export_aspect_fit: AspectFitMode,
    export_custom_w_input: String,
    export_custom_h_input: String,
    export_web_optimize: bool,
    export_target_mb_input: String,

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

    // Global output directory (persisted across sessions)
    global_output_dir: Option<PathBuf>,
    global_output_dir_input: String,
    quick_save_to_output_dir: bool,
    global_output_dir_dialog_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    show_output_dir_window: bool,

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
    combine_drag_offset: (f32, f32),
}

impl ClipatronApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply_futuristic_theme(&cc.egui_ctx);

        let temp_dir = tempfile::Builder::new()
            .prefix("clipatron9000_")
            .tempdir()
            .ok();

        let home_dir = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
        let saved_settings = load_app_settings();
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
        let default_codec = CodecPreset::ALL
            .into_iter()
            .find(|c| c.is_available(&available_encoders))
            .unwrap_or(CodecPreset::H264);
        let default_quality = QualityPreset::High;
        let default_advanced = AdvancedExportSettings::from_preset(
            default_codec,
            default_quality,
            &available_encoders,
        );
        let default_anim_format = AnimFormat::Gif;
        let default_anim_quality = QualityPreset::High;
        let default_anim_advanced =
            AnimAdvancedSettings::from_preset(default_anim_format, default_anim_quality, 24.0);

        Self {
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
            overlay_texture_frame: HashMap::new(),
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
            group_mode: false,
            group_selection: HashSet::new(),
            timeline_groups: HashMap::new(),
            next_group_id: 1,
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
            caption_preview_texture: None,
            caption_preview_mode: CaptionMode::Off,
            caption_preview_font_px: 0.0,
            font_scan_status: None,
            caption_floating_boxes: Vec::new(),
            available_encoders,
            export_kind: ExportKind::Video,
            export_codec: default_codec,
            export_quality: default_quality,
            export_advanced: default_advanced,
            anim_format: default_anim_format,
            anim_quality: default_anim_quality,
            anim_advanced: default_anim_advanced,
            export_speed_input: "1.0".to_string(),
            export_resolution: ResolutionPreset::Original,
            export_aspect_ratio: AspectRatioMode::Original,
            export_custom_aspect_input: "9:16".to_string(),
            export_aspect_fit: AspectFitMode::Crop,
            export_custom_w_input: String::new(),
            export_custom_h_input: String::new(),
            export_web_optimize: false,
            export_target_mb_input: "8.0".to_string(),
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
            global_output_dir_dialog_rx: None,
            show_output_dir_window: false,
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
            combine_drag_offset: (0.0, 0.0),
        }
    }

    fn is_loading(&self) -> bool {
        self.active_load.is_some()
    }

    fn is_exporting(&self) -> bool {
        self.active_export.is_some() || self.active_batch.is_some()
    }

    fn is_batch_running(&self) -> bool {
        self.active_batch.is_some()
    }

    fn next_job_dir(&mut self, prefix: &str) -> PathBuf {
        self.job_counter += 1;
        if let Some(root) = &self.temp_dir {
            root.path().join(format!("{prefix}_{:03}", self.job_counter))
        } else {
            std::env::temp_dir().join(format!("clipatron9000_{prefix}_{:03}", self.job_counter))
        }
    }

    fn parsed_speed(&self) -> Option<f64> {
        self.export_speed_input
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.25 && *v <= 16.0)
    }

    fn parsed_target_mb(&self) -> Option<f64> {
        self.export_target_mb_input
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.25 && *v <= 10_000.0)
    }

    fn parsed_custom_aspect(&self) -> Result<f64, String> {
        parse_aspect_ratio(&self.export_custom_aspect_input)
    }

    fn resolved_custom_aspect(&self) -> Option<f64> {
        if self.export_aspect_ratio == AspectRatioMode::Custom {
            self.parsed_custom_aspect().ok()
        } else {
            None
        }
    }

    fn custom_aspect_is_valid(&self) -> bool {
        self.export_aspect_ratio != AspectRatioMode::Custom
            || self.parsed_custom_aspect().is_ok()
    }

    fn has_export_audio(&self) -> bool {
        self.external_audios.iter().any(|e| e.enabled)
            || (!self.mute_video_audio && self.player.selected_audio_track().is_some())
    }

    fn sync_external_audios_to_player(&mut self, ctx: &egui::Context) {
        let mode = if self.mute_video_audio {
            ExternalAudioMode::Replace
        } else {
            ExternalAudioMode::Mix
        };
        for ext in &mut self.external_audios {
            ext.mode = mode;
        }
        let mut combined = self.external_audios.clone();
        if self.images_enabled {
            for ov in &self.overlays {
                if ov.enabled
                    && ov.is_video
                    && ov.has_audio
                    && ov.audio_enabled
                    && ov.audio_volume > 0.001
                {
                    combined.push(ExternalAudioConfig {
                        id: 1_000_000 + ov.id,
                        path: ov.path.clone(),
                        name: ov.name.clone(),
                        enabled: true,
                        mode: ExternalAudioMode::Mix,
                        volume: ov.audio_volume,
                        offset_secs: 0.0,
                        source_end_secs: None,
                        play_at_secs: ov.start_secs,
                        end_at_secs: ov.end_secs,
                        audio_duration_secs: Some(ov.anim_duration_secs),
                        playback_speed: ov.playback_speed,
                        pitch_semitones: ov.audio_pitch_semitones,
                        loop_audio: ov.loop_playback,
                    });
                }
            }
        }
        self.player.set_external_audios(combined, ctx);
    }

    fn sync_source_audio_to_player(&mut self, ctx: &egui::Context) {
        self.player.set_source_audio(self.source_audio.clone(), ctx);
    }

    fn add_mute_region_at_playhead(&mut self, ctx: &egui::Context) {
        let dur = self.player.duration_secs().max(0.1);
        let cur = self.player.position_secs().clamp(0.0, (dur - 0.1).max(0.0));
        let end = (cur + 2.0).min(dur).max((cur + 0.1).min(dur));
        let id = self.next_mute_region_id;
        self.next_mute_region_id += 1;
        self.source_audio.mute_regions.push(AudioMuteRegion {
            id,
            start_secs: cur,
            end_secs: end,
            enabled: true,
        });
        self.selected_mute_region_id = Some(id);
        self.sync_source_audio_to_player(ctx);
    }

    fn remove_mute_region_by_id(&mut self, id: u64, ctx: &egui::Context) {
        self.source_audio.mute_regions.retain(|m| m.id != id);
        if self.selected_mute_region_id == Some(id) {
            self.selected_mute_region_id = self.source_audio.mute_regions.first().map(|m| m.id);
        }
        if self.timeline_paint_target == Some(TimelinePaintTarget::MuteRegion(id)) {
            self.timeline_paint_target = None;
        }
        self.sync_source_audio_to_player(ctx);
    }

    fn refresh_selected_audio_inputs(&mut self, force: bool) {
        if !force && self.audio_edit_synced_id == self.selected_audio_id {
            return;
        }
        self.audio_edit_synced_id = self.selected_audio_id;
        if let Some(ext) = self
            .selected_audio_id
            .and_then(|id| self.external_audios.iter().find(|e| e.id == id))
        {
            self.ext_audio_offset_input = format_timestamp(ext.offset_secs, true);
            self.ext_audio_offset_valid = true;
            self.ext_audio_source_end_input = ext
                .source_end_secs
                .map(|t| format_timestamp(t, true))
                .unwrap_or_default();
            self.ext_audio_source_end_valid = true;
            self.ext_audio_start_input =
                format_timestamp(ext.play_at_secs.unwrap_or(0.0), true);
            self.ext_audio_start_valid = true;
            self.ext_audio_end_input = ext
                .end_at_secs
                .map(|t| format_timestamp(t, true))
                .unwrap_or_default();
            self.ext_audio_end_valid = true;
        } else {
            self.ext_audio_offset_input = "00:00.000".to_string();
            self.ext_audio_offset_valid = true;
            self.ext_audio_source_end_input.clear();
            self.ext_audio_source_end_valid = true;
            self.ext_audio_start_input = "00:00.000".to_string();
            self.ext_audio_start_valid = true;
            self.ext_audio_end_input.clear();
            self.ext_audio_end_valid = true;
        }
    }

    fn add_external_audio_paths(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        let vid_dur = self.player.duration_secs().max(0.0);
        let cur_pos = self.player.position_secs().max(0.0);
        let mode = if self.mute_video_audio {
            ExternalAudioMode::Replace
        } else {
            ExternalAudioMode::Mix
        };

        let mut last_added_id = None;
        for path in paths {
            if let Some(parent) = path.parent() {
                self.last_browse_dir = Some(parent.to_path_buf());
            }
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Audio Track".to_string());
            let audio_dur = probe_audio_duration(&path);
            let clip_s = self.trim_start_secs;
            let clip_e = if self.trim_end_secs > clip_s {
                self.trim_end_secs
            } else {
                vid_dur
            };
            // If playhead is inside the active clip after clip start, place at playhead;
            // otherwise leave Start unspecified so it tracks Clip Start.
            // Always leave End unspecified (None) so it defaults to Clip Finish and grows with it!
            let start = if cur_pos > clip_s + 0.05 && cur_pos < clip_e - 0.05 {
                Some(cur_pos)
            } else {
                None
            };

            let id = self.next_audio_id;
            self.next_audio_id += 1;
            self.external_audios.push(ExternalAudioConfig {
                id,
                path,
                name,
                enabled: true,
                mode,
                volume: 1.0,
                offset_secs: 0.0,
                source_end_secs: None,
                play_at_secs: start,
                end_at_secs: None,
                audio_duration_secs: audio_dur,
                playback_speed: 1.0,
                pitch_semitones: 0.0,
                loop_audio: false,
            });
            last_added_id = Some(id);
        }

        if let Some(id) = last_added_id {
            self.selected_audio_id = Some(id);
            self.refresh_selected_audio_inputs(true);
            self.sync_external_audios_to_player(ctx);
        }
    }

    fn sync_ext_audio_offset_from_text(&mut self, reformat: bool, ctx: &egui::Context) {
        let Some(sel_id) = self.selected_audio_id else {
            return;
        };
        match parse_timestamp(&self.ext_audio_offset_input) {
            Ok(val) => {
                let clamped = val.max(0.0);
                self.ext_audio_offset_valid = true;
                if reformat {
                    self.ext_audio_offset_input = format_timestamp(clamped, true);
                }
                let mut changed = false;
                if let Some(ext) = self.external_audios.iter_mut().find(|e| e.id == sel_id) {
                    if (ext.offset_secs - clamped).abs() > 0.001 {
                        ext.offset_secs = clamped;
                        changed = true;
                    }
                }
                if changed {
                    self.sync_external_audios_to_player(ctx);
                }
            }
            Err(_) => {
                self.ext_audio_offset_valid = false;
            }
        }
    }

    fn sync_ext_audio_source_end_from_text(&mut self, reformat: bool, ctx: &egui::Context) {
        let Some(sel_id) = self.selected_audio_id else {
            return;
        };
        let trimmed = self.ext_audio_source_end_input.trim();
        if trimmed.is_empty() {
            self.ext_audio_source_end_valid = true;
            let mut changed = false;
            if let Some(ext) = self.external_audios.iter_mut().find(|e| e.id == sel_id) {
                if ext.source_end_secs.is_some() {
                    ext.source_end_secs = None;
                    changed = true;
                }
            }
            if changed {
                self.sync_external_audios_to_player(ctx);
            }
            return;
        }
        match parse_timestamp(trimmed) {
            Ok(val) => {
                let mut changed = false;
                let mut formatted = val.max(0.05);
                if let Some(ext) = self.external_audios.iter_mut().find(|e| e.id == sel_id) {
                    let max_d = ext.audio_duration_secs.unwrap_or(f64::INFINITY);
                    let clamped = val.clamp(ext.offset_secs + 0.05, max_d.max(ext.offset_secs + 0.05));
                    formatted = clamped;
                    if ext.source_end_secs.map(|v| (v - clamped).abs()).unwrap_or(1.0) > 0.001 {
                        ext.source_end_secs = Some(clamped);
                        changed = true;
                    }
                }
                self.ext_audio_source_end_valid = true;
                if reformat {
                    self.ext_audio_source_end_input = format_timestamp(formatted, true);
                }
                if changed {
                    self.sync_external_audios_to_player(ctx);
                }
            }
            Err(_) => {
                self.ext_audio_source_end_valid = false;
            }
        }
    }

    fn set_selected_audio_start(&mut self, secs: f64, ctx: &egui::Context) {
        let Some(sel_id) = self.selected_audio_id else {
            return;
        };
        let duration = self.player.duration_secs().max(0.0);
        let clamped = if duration > 0.0 {
            secs.clamp(0.0, duration)
        } else {
            secs.max(0.0)
        };
        let mut changed = false;
        if let Some(ext) = self.external_audios.iter_mut().find(|e| e.id == sel_id) {
            if ext.play_at_secs != Some(clamped) {
                ext.play_at_secs = Some(clamped);
                if let Some(end) = ext.end_at_secs {
                    if end <= clamped + 0.05 {
                        ext.end_at_secs = Some(if duration > 0.0 {
                            (clamped + 0.5).min(duration)
                        } else {
                            clamped + 0.5
                        });
                    }
                }
                changed = true;
            }
        }
        self.refresh_selected_audio_inputs(true);
        if changed {
            self.sync_external_audios_to_player(ctx);
        }
    }

    fn set_selected_audio_end(&mut self, secs: Option<f64>, ctx: &egui::Context) {
        let Some(sel_id) = self.selected_audio_id else {
            return;
        };
        let duration = self.player.duration_secs().max(0.0);
        let mut changed = false;
        if let Some(ext) = self.external_audios.iter_mut().find(|e| e.id == sel_id) {
            let start = ext.play_at_secs.unwrap_or(0.0);
            let clamped = secs.map(|s| {
                let min_e = start + 0.05;
                if duration > 0.0 {
                    s.clamp(min_e.min(duration), duration)
                } else {
                    s.max(min_e)
                }
            });
            if ext.end_at_secs != clamped {
                ext.end_at_secs = clamped;
                changed = true;
            }
        }
        self.refresh_selected_audio_inputs(true);
        if changed {
            self.sync_external_audios_to_player(ctx);
        }
    }

    fn sync_ext_audio_start_from_text(&mut self, reformat: bool, ctx: &egui::Context) {
        let Some(sel_id) = self.selected_audio_id else {
            return;
        };
        let trimmed = self.ext_audio_start_input.trim();
        let duration = self.player.duration_secs().max(0.0);
        match parse_timestamp(if trimmed.is_empty() { "0" } else { trimmed }) {
            Ok(val) => {
                let clamped = if duration > 0.0 {
                    val.clamp(0.0, duration)
                } else {
                    val.max(0.0)
                };
                self.ext_audio_start_valid = true;
                if reformat {
                    self.ext_audio_start_input = format_timestamp(clamped, true);
                }
                let mut changed = false;
                if let Some(ext) = self.external_audios.iter_mut().find(|e| e.id == sel_id) {
                    if ext
                        .play_at_secs
                        .map(|p| (p - clamped).abs() > 0.001)
                        .unwrap_or(true)
                    {
                        ext.play_at_secs = Some(clamped);
                        if let Some(end) = ext.end_at_secs {
                            if end <= clamped + 0.05 {
                                ext.end_at_secs = Some(if duration > 0.0 {
                                    (clamped + 0.5).min(duration)
                                } else {
                                    clamped + 0.5
                                });
                                self.ext_audio_end_input =
                                    format_timestamp(ext.end_at_secs.unwrap(), true);
                            }
                        }
                        changed = true;
                    }
                }
                if changed {
                    self.sync_external_audios_to_player(ctx);
                }
            }
            Err(_) => {
                self.ext_audio_start_valid = false;
            }
        }
    }

    fn sync_ext_audio_end_from_text(&mut self, reformat: bool, ctx: &egui::Context) {
        let Some(sel_id) = self.selected_audio_id else {
            return;
        };
        let trimmed = self.ext_audio_end_input.trim();
        if trimmed.is_empty() {
            self.ext_audio_end_valid = true;
            let mut changed = false;
            if let Some(ext) = self.external_audios.iter_mut().find(|e| e.id == sel_id) {
                if ext.end_at_secs.is_some() {
                    ext.end_at_secs = None;
                    changed = true;
                }
            }
            if changed {
                self.sync_external_audios_to_player(ctx);
            }
            return;
        }
        let duration = self.player.duration_secs().max(0.0);
        match parse_timestamp(trimmed) {
            Ok(val) => {
                self.ext_audio_end_valid = true;
                let mut changed = false;
                let mut formatted = val;
                if let Some(ext) = self.external_audios.iter_mut().find(|e| e.id == sel_id) {
                    let start = ext.play_at_secs.unwrap_or(0.0);
                    let clamped = if duration > 0.0 {
                        val.clamp((start + 0.05).min(duration), duration)
                    } else {
                        val.max(start + 0.05)
                    };
                    formatted = clamped;
                    if ext
                        .end_at_secs
                        .map(|p| (p - clamped).abs() > 0.001)
                        .unwrap_or(true)
                    {
                        ext.end_at_secs = Some(clamped);
                        changed = true;
                    }
                }
                if reformat {
                    self.ext_audio_end_input = format_timestamp(formatted, true);
                }
                if changed {
                    self.sync_external_audios_to_player(ctx);
                }
            }
            Err(_) => {
                self.ext_audio_end_valid = false;
            }
        }
    }

    fn refresh_selected_overlay_time_inputs(&mut self, force: bool) {
        if !force && self.overlay_time_synced_id == self.selected_overlay_id {
            return;
        }
        self.overlay_time_synced_id = self.selected_overlay_id;
        if let Some(ov) = self
            .selected_overlay_id
            .and_then(|id| self.overlays.iter().find(|o| o.id == id))
        {
            self.overlay_start_input = ov
                .start_secs
                .map(|t| format_timestamp(t, true))
                .unwrap_or_default();
            self.overlay_start_valid = true;
            self.overlay_end_input = ov
                .end_secs
                .map(|t| format_timestamp(t, true))
                .unwrap_or_default();
            self.overlay_end_valid = true;
        } else {
            self.overlay_start_input.clear();
            self.overlay_start_valid = true;
            self.overlay_end_input.clear();
            self.overlay_end_valid = true;
        }
    }

    fn timeline_view_window(&self, duration: f64) -> (f64, f64) {
        if duration <= 0.0 {
            return (0.0, 1.0);
        }
        let zoom = self.timeline_zoom.clamp(1.0, 64.0);
        let view_dur = (duration / zoom).max(0.1_f64.min(duration));
        let max_start = (duration - view_dur).max(0.0);
        let start = self.timeline_view_start.clamp(0.0, max_start);
        (start, (start + view_dur).min(duration))
    }

    fn zoom_timeline_around(&mut self, new_zoom: f64, anchor_secs: f64, duration: f64) {
        if duration <= 0.0 {
            self.timeline_zoom = 1.0;
            self.timeline_view_start = 0.0;
            return;
        }
        let (old_start, old_end) = self.timeline_view_window(duration);
        let old_dur = (old_end - old_start).max(1e-6);
        let frac = ((anchor_secs - old_start) / old_dur).clamp(0.0, 1.0);

        let clamped_zoom = new_zoom.clamp(1.0, 64.0);
        self.timeline_zoom = clamped_zoom;
        let new_dur = (duration / clamped_zoom).max(0.1_f64.min(duration));
        let max_start = (duration - new_dur).max(0.0);
        self.timeline_view_start = (anchor_secs - frac * new_dur).clamp(0.0, max_start);
    }

    fn remove_selected_overlay(&mut self, ctx: &egui::Context) {
        if self.app_mode == AppMode::BatchCrawler && self.batch_edit_per_item {
            if let (Some(item_id), Some(sel_id)) =
                (self.batch_inspected_id, self.batch_selected_overlay_id)
            {
                if let Some(item) = self.batch_items.iter_mut().find(|i| i.id == item_id) {
                    if let Some((_, ovs)) = &mut item.custom_overlays {
                        if let Some(pos) = ovs.iter().position(|o| o.id == sel_id) {
                            let removed = ovs.remove(pos);
                            self.overlay_textures.remove(&removed.id);
                            self.overlay_texture_frame.remove(&removed.id);
                            if self.batch_dragging_overlay_id == Some(removed.id) {
                                self.batch_dragging_overlay_id = None;
                            }
                            self.batch_selected_overlay_id = if ovs.is_empty() {
                                None
                            } else {
                                Some(ovs[pos.min(ovs.len() - 1)].id)
                            };
                        }
                    }
                }
            }
            return;
        }
        let Some(sel_id) = self.selected_overlay_id else {
            return;
        };
        if let Some(pos) = self.overlays.iter().position(|o| o.id == sel_id) {
            let removed = self.overlays.remove(pos);
            self.overlay_textures.remove(&removed.id);
            self.overlay_texture_frame.remove(&removed.id);
            if self.dragging_overlay_id == Some(removed.id) {
                self.dragging_overlay_id = None;
            }
            if self.timeline_paint_target == Some(TimelinePaintTarget::Overlay(removed.id)) {
                self.timeline_paint_target = None;
            }
            self.selected_overlay_id = if self.overlays.is_empty() {
                None
            } else {
                let next_idx = pos.min(self.overlays.len() - 1);
                Some(self.overlays[next_idx].id)
            };
            self.refresh_selected_overlay_time_inputs(true);
            self.sync_external_audios_to_player(ctx);
        }
    }

    fn open_external_audio_picker(&mut self, ctx: &egui::Context) {
        if self.is_exporting() || self.audio_dialog_rx.is_some() {
            return;
        }
        let initial_dir = self.last_browse_dir.clone();
        self.audio_dialog_rx = Some(run_file_dialog(ctx, move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Add External Audio Track(s)")
                .add_filter("Audio Files", AUDIO_EXTENSIONS)
                .add_filter("All Files", &["*"]);
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            dialog.pick_files()
        }));
    }

    fn open_image_overlay_picker(&mut self, ctx: &egui::Context) {
        if self.is_exporting() || self.image_dialog_rx.is_some() {
            return;
        }
        let initial_dir = self.last_browse_dir.clone();
        self.image_dialog_rx = Some(run_file_dialog(ctx, move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Load Image, GIF, or Video Overlay(s)")
                .add_filter("Images, GIFs & Videos", OVERLAY_MEDIA_EXTENSIONS)
                .add_filter("Images & Animated Images", IMAGE_EXTENSIONS)
                .add_filter("Videos", VIDEO_EXTENSIONS)
                .add_filter("All Files", &["*"]);
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            dialog.pick_files()
        }));
    }

    fn add_image_overlay_paths(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        let mut errors = Vec::new();
        let mut added_count = 0usize;

        let target_batch_item_idx = if self.app_mode == AppMode::BatchCrawler
            && self.batch_edit_per_item
        {
            self.batch_inspected_id
                .and_then(|id| self.batch_items.iter().position(|i| i.id == id))
        } else {
            None
        };

        let existing_len = if let Some(b_idx) = target_batch_item_idx {
            self.batch_items[b_idx]
                .custom_overlays
                .as_ref()
                .map(|(_, v)| v.len())
                .unwrap_or(0)
        } else {
            self.overlays.len()
        };

        let mut loaded_ovs = Vec::new();
        for (i, path) in paths.into_iter().enumerate() {
            if let Some(parent) = path.parent() {
                self.last_browse_dir = Some(parent.to_path_buf());
            }
            let id = self.next_overlay_id;
            self.next_overlay_id += 1;
            match ImageOverlay::load_from_path(id, path) {
                Ok(mut ov) => {
                    let offset_step = ((existing_len + i) % 5) as f32;
                    ov.pos_x = (0.5 + (offset_step - 2.0) * 0.05).clamp(0.15, 0.85);
                    ov.pos_y = (0.5 + (offset_step - 2.0) * 0.04).clamp(0.15, 0.85);

                    let w = ov.image.width() as usize;
                    let h = ov.image.height() as usize;
                    let color_img = ColorImage::from_rgba_unmultiplied([w, h], ov.image.as_raw());
                    let tex = ctx.load_texture(
                        format!("image_overlay_{id}"),
                        color_img,
                        TextureOptions::LINEAR,
                    );
                    self.overlay_textures.insert(id, tex);
                    loaded_ovs.push(ov);
                    added_count += 1;
                }
                Err(err) => errors.push(err),
            }
        }

        if added_count > 0 {
            if let Some(b_idx) = target_batch_item_idx {
                let last_id = loaded_ovs.last().map(|o| o.id);
                let default_enabled = self.images_enabled;
                let default_ovs = self.overlays.clone();
                let entry = self.batch_items[b_idx]
                    .custom_overlays
                    .get_or_insert_with(|| (default_enabled, default_ovs));
                entry.0 = true;
                entry.1.extend(loaded_ovs);
                self.batch_selected_overlay_id = last_id;
            } else {
                self.selected_overlay_id = loaded_ovs.last().map(|o| o.id);
                self.overlays.extend(loaded_ovs);
                self.images_enabled = true;
                self.sync_external_audios_to_player(ctx);
            }
            self.side_tab = SideTab::Images;
        }
        if !errors.is_empty() {
            self.banner = BannerState::Error(errors.join(" | "));
        }
    }

    fn set_trim_start(&mut self, secs: f64) {
        let duration = self.player.duration_secs().max(0.0);
        let clamped = if duration > 0.0 {
            secs.clamp(0.0, duration)
        } else {
            secs.max(0.0)
        };
        self.trim_start_secs = clamped;
        self.trim_start_input = format_timestamp(clamped, true);
        self.trim_start_valid = true;
        self.player.set_clip_bounds(self.trim_start_secs, self.trim_end_secs);
    }

    fn set_trim_end(&mut self, secs: f64) {
        let duration = self.player.duration_secs().max(0.0);
        let clamped = if duration > 0.0 {
            secs.clamp(0.0, duration)
        } else {
            secs.max(0.0)
        };
        self.trim_end_secs = clamped;
        self.trim_end_input = format_timestamp(clamped, true);
        self.trim_end_valid = true;
        self.player.set_clip_bounds(self.trim_start_secs, self.trim_end_secs);
    }

    fn reset_trim(&mut self) {
        let duration = self.player.duration_secs().max(0.0);
        self.set_trim_start(0.0);
        self.set_trim_end(duration);
    }

    fn sync_trim_start_from_text(&mut self, reformat: bool) {
        let duration = self.player.duration_secs().max(0.0);
        match parse_timestamp(&self.trim_start_input) {
            Ok(val) => {
                let clamped = if duration > 0.0 {
                    val.clamp(0.0, duration)
                } else {
                    val.max(0.0)
                };
                self.trim_start_secs = clamped;
                self.trim_start_valid = true;
                if reformat {
                    self.trim_start_input = format_timestamp(clamped, true);
                }
                self.player
                    .set_clip_bounds(self.trim_start_secs, self.trim_end_secs);
            }
            Err(_) => {
                self.trim_start_valid = false;
            }
        }
    }

    fn sync_trim_end_from_text(&mut self, reformat: bool) {
        let duration = self.player.duration_secs().max(0.0);
        match parse_timestamp(&self.trim_end_input) {
            Ok(val) => {
                let clamped = if duration > 0.0 {
                    val.clamp(0.0, duration)
                } else {
                    val.max(0.0)
                };
                self.trim_end_secs = clamped;
                self.trim_end_valid = true;
                if reformat {
                    self.trim_end_input = format_timestamp(clamped, true);
                }
                self.player
                    .set_clip_bounds(self.trim_start_secs, self.trim_end_secs);
            }
            Err(_) => {
                self.trim_end_valid = false;
            }
        }
    }

    fn trigger_load(&mut self, source: String, ctx: &egui::Context) {
        self.trigger_load_with_mode(source, false, ctx);
    }

    fn trigger_append_load(&mut self, source: String, ctx: &egui::Context) {
        let append = !self.segments.is_empty();
        self.trigger_load_with_mode(source, append, ctx);
    }

    fn trigger_load_with_mode(&mut self, source: String, append: bool, ctx: &egui::Context) {
        if self.is_loading() || self.is_exporting() {
            return;
        }
        let cleaned = source.trim().to_string();
        if cleaned.is_empty() {
            self.banner = BannerState::Error(
                "Enter a local file path or video URL first.".to_string(),
            );
            return;
        }

        let job_dir = self.next_job_dir("source");
        self.append_mode_load = append;
        self.banner = BannerState::Loading {
            message: if append {
                "Appending clip...".to_string()
            } else {
                "Preparing video...".to_string()
            },
            progress: None,
        };
        self.active_load = Some(start_load(cleaned, job_dir, ctx.clone()));
    }

    fn refresh_selected_segment_trim_inputs(&mut self, force: bool) {
        let Some(seg) = self.segments.get(self.selected_segment_idx) else {
            self.seg_trim_synced_id = None;
            return;
        };
        if !force && self.seg_trim_synced_id == Some(seg.id) {
            return;
        }
        self.seg_trim_synced_id = Some(seg.id);
        let (s, e) = seg.resolved_trim_bounds();
        self.seg_trim_start_input = format_timestamp(s, true);
        self.seg_trim_start_valid = true;
        self.seg_trim_end_input = format_timestamp(e, true);
        self.seg_trim_end_valid = true;
    }

    fn set_selected_segment_trim_start(&mut self, start_secs: f64, reformat: bool, ctx: &egui::Context) {
        let idx = self.selected_segment_idx;
        if idx >= self.segments.len() || self.segments[idx].is_still_image {
            return;
        }
        let old_total = sequence_total_duration(&self.segments);
        let raw_dur = self.segments[idx].media.duration_secs.max(0.05);
        let (_, cur_end) = self.segments[idx].resolved_trim_bounds();
        let clamped_s = start_secs.clamp(0.0, (cur_end - 0.05).max(0.0));
        self.segments[idx].trim_start_secs = clamped_s;
        if self.segments[idx].trim_end_secs.is_some_and(|e| e < clamped_s + 0.05) {
            self.segments[idx].trim_end_secs = Some((clamped_s + 0.05).min(raw_dur));
        }
        self.seg_trim_start_valid = true;
        if reformat {
            self.refresh_selected_segment_trim_inputs(true);
        }
        self.sync_segments_after_edit(old_total, ctx);
    }

    fn set_selected_segment_trim_end(&mut self, end_secs: Option<f64>, reformat: bool, ctx: &egui::Context) {
        let idx = self.selected_segment_idx;
        if idx >= self.segments.len() || self.segments[idx].is_still_image {
            return;
        }
        let old_total = sequence_total_duration(&self.segments);
        let raw_dur = self.segments[idx].media.duration_secs.max(0.05);
        let (cur_start, _) = self.segments[idx].resolved_trim_bounds();
        self.segments[idx].trim_end_secs = end_secs.map(|e| e.clamp((cur_start + 0.05).min(raw_dur), raw_dur));
        self.seg_trim_end_valid = true;
        if reformat {
            self.refresh_selected_segment_trim_inputs(true);
        }
        self.sync_segments_after_edit(old_total, ctx);
    }

    fn sync_segments_after_edit(&mut self, old_total: f64, ctx: &egui::Context) {
        let was_at_end = self.trim_end_secs >= (old_total - 0.15).max(0.0);
        let new_total = sequence_total_duration(&self.segments);
        if self.segments.is_empty() {
            self.selected_segment_idx = 0;
        } else {
            self.selected_segment_idx = self.selected_segment_idx.min(self.segments.len() - 1);
        }
        self.player.set_segments(self.segments.clone(), ctx);
        if was_at_end || self.trim_end_secs > new_total {
            self.set_trim_end(new_total);
        }
        if self.trim_start_secs >= self.trim_end_secs && new_total > 0.0 {
            self.set_trim_start(0.0);
        }
        self.sync_external_audios_to_player(ctx);
        self.update_window_title_for_sequence(ctx);
    }

    fn remove_segment_at(&mut self, idx: usize, ctx: &egui::Context) {
        if self.segments.len() <= 1 || idx >= self.segments.len() {
            return;
        }
        let old_total = sequence_total_duration(&self.segments);
        self.segments.remove(idx);
        if self.selected_segment_idx >= self.segments.len() {
            self.selected_segment_idx = self.segments.len().saturating_sub(1);
        }
        self.sync_segments_after_edit(old_total, ctx);
    }

    fn move_segment(&mut self, idx: usize, delta: isize, ctx: &egui::Context) {
        let len = self.segments.len();
        if len <= 1 || idx >= len {
            return;
        }
        let target = idx as isize + delta;
        if target < 0 || target >= len as isize {
            return;
        }
        let target = target as usize;
        let old_total = sequence_total_duration(&self.segments);
        self.segments.swap(idx, target);
        self.selected_segment_idx = target;
        self.sync_segments_after_edit(old_total, ctx);
    }

    fn append_media_segment(&mut self, info: MediaInfo, ctx: &egui::Context) {
        let old_total = sequence_total_duration(&self.segments);
        let was_at_end = self.segments.is_empty() || self.trim_end_secs >= (old_total - 0.15).max(0.0);

        let id = self.next_segment_id;
        self.next_segment_id += 1;
        let seg = ClipSegment::from_media(id, info);
        self.segments.push(seg);
        let new_total = sequence_total_duration(&self.segments);
        self.selected_segment_idx = self.segments.len() - 1;

        self.player.set_segments(self.segments.clone(), ctx);
        if was_at_end {
            // Grow Clip Finish automatically so any audio/image tracks without a specified end time
            // seamlessly continue into the newly appended clip's playtime.
            self.set_trim_end(new_total);
        }
        self.sync_external_audios_to_player(ctx);
        self.update_window_title_for_sequence(ctx);
    }

    fn append_local_clip_paths(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        let mut errors = Vec::new();
        for path in paths {
            if let Some(parent) = path.parent() {
                self.last_browse_dir = Some(parent.to_path_buf());
            }
            match probe_media(&path, None, None, false) {
                Ok(info) => {
                    if self.segments.is_empty() {
                        let id = self.next_segment_id;
                        self.next_segment_id += 1;
                        let seg = ClipSegment::from_media(id, info);
                        let dur = seg.duration_secs();
                        self.segments = vec![seg];
                        self.selected_segment_idx = 0;
                        self.scrubbing = false;
                        self.scrub_value = 0.0;
                        self.timeline_zoom = 1.0;
                        self.timeline_view_start = 0.0;
                        self.timeline_drag = None;
                        self.timeline_paint_target = None;
                        self.player.load_segments(self.segments.clone(), ctx);
                        self.set_trim_start(0.0);
                        self.set_trim_end(dur);
                        self.sync_external_audios_to_player(ctx);
                        self.update_window_title_for_sequence(ctx);
                    } else {
                        self.append_media_segment(info, ctx);
                    }
                }
                Err(err) => errors.push(err),
            }
        }
        if !errors.is_empty() {
            self.banner = BannerState::Error(errors.join(" | "));
        } else {
            self.banner = BannerState::Hidden;
        }
    }

    fn update_window_title_for_sequence(&self, ctx: &egui::Context) {
        let title = if self.segments.len() > 1 {
            format!(
                "CLIPATRON9000 — {} (+{} more)",
                self.segments[0].display_name(),
                self.segments.len() - 1
            )
        } else if let Some(first) = self.segments.first() {
            format!("CLIPATRON9000 — {}", first.display_name())
        } else {
            "CLIPATRON9000".to_string()
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
    }

    fn cancel_load(&mut self) {
        if let Some(handle) = &self.active_load {
            handle.cancel();
            self.banner = BannerState::Loading {
                message: "Cancelling...".to_string(),
                progress: None,
            };
        }
    }

    fn open_file_picker(&mut self, ctx: &egui::Context) {
        if self.is_loading() || self.is_exporting() || self.file_dialog_rx.is_some() {
            return;
        }

        let initial_dir = self.last_browse_dir.clone();
        self.file_dialog_rx = Some(run_file_dialog(ctx, move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Select Video, GIF, or Image File")
                .add_filter("Videos, GIFs & Images", OVERLAY_MEDIA_EXTENSIONS)
                .add_filter("Video & GIF Files", VIDEO_EXTENSIONS)
                .add_filter("Image Files", IMAGE_EXTENSIONS)
                .add_filter("All Files", &["*"]);
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            dialog.pick_file()
        }));
    }

    fn open_add_clips_picker(&mut self, ctx: &egui::Context) {
        if self.is_loading() || self.is_exporting() || self.add_clips_dialog_rx.is_some() {
            return;
        }

        let initial_dir = self.last_browse_dir.clone();
        self.add_clips_dialog_rx = Some(run_file_dialog(ctx, move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Add Clip(s) to Sequence (Videos, GIFs, or Images)")
                .add_filter("Videos, GIFs & Images", OVERLAY_MEDIA_EXTENSIONS)
                .add_filter("Video & GIF Files", VIDEO_EXTENSIONS)
                .add_filter("Image Files", IMAGE_EXTENSIONS)
                .add_filter("All Files", &["*"]);
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            dialog.pick_files()
        }));
    }

    fn open_export_save_dialog(&mut self, ctx: &egui::Context) {
        if !self.player.has_media() || self.is_exporting() || self.save_dialog_rx.is_some() {
            return;
        }

        self.sync_trim_start_from_text(true);
        self.sync_trim_end_from_text(true);
        if self.selected_audio_id.is_some() {
            self.sync_ext_audio_offset_from_text(true, ctx);
            self.sync_ext_audio_start_from_text(true, ctx);
            self.sync_ext_audio_end_from_text(true, ctx);
            if !self.ext_audio_start_valid || !self.ext_audio_end_valid {
                self.banner = BannerState::Error(
                    "Fix invalid External Audio start/end timestamp first.".to_string(),
                );
                return;
            }
        }

        if !self.trim_start_valid || !self.trim_end_valid {
            self.banner = BannerState::Error("Fix invalid Start or Finish timestamps first.".to_string());
            return;
        }
        if self.trim_end_secs <= self.trim_start_secs + 0.05 {
            self.banner = BannerState::Error(
                "Finish timestamp must be greater than Start timestamp.".to_string(),
            );
            return;
        }
        if self.parsed_speed().is_none() {
            self.banner = BannerState::Error(
                "Speed must be a number between 0.25 and 16.0.".to_string(),
            );
            return;
        }
        if self.export_aspect_ratio == AspectRatioMode::Custom {
            if let Err(err) = self.parsed_custom_aspect() {
                self.banner = BannerState::Error(err);
                return;
            }
        }
        if self.export_web_optimize
            && (self.export_kind == ExportKind::AnimatedImage
                || self.export_codec != CodecPreset::Ffv1)
            && self.parsed_target_mb().is_none()
        {
            self.banner = BannerState::Error(
                "Target file size must be a valid number in MB (e.g. 8.0).".to_string(),
            );
            return;
        }

        let (ext, title, filter_label) = match self.export_kind {
            ExportKind::Video => {
                let ext = self.export_codec.extension();
                (ext, "Export Clipped Video".to_string(), format!("{} Video", ext.to_uppercase()))
            }
            ExportKind::AnimatedImage => {
                let ext = self.anim_format.extension();
                (
                    ext,
                    format!("Export {}", self.anim_format.label()),
                    format!("{} Image", self.anim_format.short_name()),
                )
            }
        };
        let default_name = self.build_default_export_filename(ext);

        // If Global Output Directory + Auto-save is active, save straight into it!
        if self.quick_save_to_output_dir {
            if let Some(dir) = self.global_output_dir.clone() {
                let _ = std::fs::create_dir_all(&dir);
                let out_path = unique_path_in_dir(&dir, &default_name);
                self.begin_export_to_path(out_path, ctx);
                return;
            }
        }

        let initial_dir = self
            .global_output_dir
            .clone()
            .or_else(|| self.last_export_dir.clone())
            .or_else(|| {
                self.player
                    .media_info()
                    .and_then(|m| (!m.is_remote).then(|| m.path.parent().map(PathBuf::from)))
                    .flatten()
            });

        self.save_dialog_rx = Some(run_file_dialog(ctx, move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title(&title)
                .set_file_name(&default_name)
                .add_filter(&filter_label, &[ext])
                .add_filter("All Files", &["*"]);
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            dialog.save_file()
        }));
    }

    fn build_default_export_filename(&self, ext: &str) -> String {
        let stem = self
            .player
            .media_info()
            .map(|m| {
                m.path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "clip".to_string())
            })
            .unwrap_or_else(|| "clip".to_string());
        let safe_stem: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .take(40)
            .collect();
        let start_tag = format_timestamp(self.trim_start_secs, false).replace(':', "-");
        let end_tag = format_timestamp(self.trim_end_secs, false).replace(':', "-");
        format!("{safe_stem}_[{start_tag}_{end_tag}].{ext}")
    }

    fn begin_export_to_path(&mut self, mut output_path: PathBuf, ctx: &egui::Context) {
        let Some(media) = self.player.media_info().cloned() else {
            return;
        };

        let expected_ext = match self.export_kind {
            ExportKind::Video => self.export_codec.extension(),
            ExportKind::AnimatedImage => self.anim_format.extension(),
        };
        if output_path.extension().is_none() {
            output_path.set_extension(expected_ext);
        }

        if let Some(parent) = output_path.parent() {
            self.last_export_dir = Some(parent.to_path_buf());
        }

        let custom_width = self.export_custom_w_input.trim().parse::<u32>().ok();
        let custom_height = self.export_custom_h_input.trim().parse::<u32>().ok();
        let custom_aspect = self.resolved_custom_aspect();
        let speed = self.parsed_speed().unwrap_or(1.0);
        let work_dir = self.next_job_dir("export");

        self.export_status = Some(ExportStatus {
            message: "Starting export...".to_string(),
            progress: 0.0,
        });
        self.banner = BannerState::Hidden;

        match self.export_kind {
            ExportKind::Video => {
                let target_size_mb =
                    if self.export_web_optimize && self.export_codec != CodecPreset::Ffv1 {
                        self.parsed_target_mb()
                    } else {
                        None
                    };
                let request = ExportRequest {
                    media,
                    segments: self.segments.clone(),
                    output_path,
                    start_secs: self.trim_start_secs,
                    end_secs: self.trim_end_secs,
                    speed,
                    codec: self.export_codec,
                    advanced: self.export_advanced.clone(),
                    resolution: self.export_resolution,
                    aspect_ratio: self.export_aspect_ratio,
                    custom_aspect,
                    aspect_fit: self.export_aspect_fit,
                    custom_width,
                    custom_height,
                    audio_track: self.player.selected_audio_track(),
                    source_audio: self.source_audio.clone(),
                    external_audios: self.external_audios.clone(),
                    subtitle_track: self.player.selected_subtitle_track(),
                    caption: self.caption.clone(),
                    overlays: if self.images_enabled {
                        self.overlays.clone()
                    } else {
                        Vec::new()
                    },
                    effects: self.effects.clone(),
                    web_optimize: self.export_web_optimize,
                    target_size_mb,
                };
                self.active_export = Some(start_export(
                    request,
                    self.available_encoders.clone(),
                    work_dir,
                    ctx.clone(),
                ));
            }
            ExportKind::AnimatedImage => {
                let request = AnimExportRequest {
                    media,
                    segments: self.segments.clone(),
                    output_path,
                    start_secs: self.trim_start_secs,
                    end_secs: self.trim_end_secs,
                    speed,
                    format: self.anim_format,
                    advanced: self.anim_advanced.clone(),
                    resolution: self.export_resolution,
                    aspect_ratio: self.export_aspect_ratio,
                    custom_aspect,
                    aspect_fit: self.export_aspect_fit,
                    custom_width,
                    custom_height,
                    subtitle_track: self.player.selected_subtitle_track(),
                    caption: self.caption.clone(),
                    overlays: if self.images_enabled {
                        self.overlays.clone()
                    } else {
                        Vec::new()
                    },
                    effects: self.effects.clone(),
                    target_size_mb: if self.export_web_optimize {
                        self.parsed_target_mb()
                    } else {
                        None
                    },
                };
                self.active_export = Some(start_anim_export(
                    request,
                    self.available_encoders.clone(),
                    work_dir,
                    ctx.clone(),
                ));
            }
        }
    }

    fn cancel_export(&mut self) {
        if let Some(handle) = &self.active_export {
            handle.cancel();
            if let Some(st) = &mut self.export_status {
                st.message = "Cancelling export...".to_string();
            }
        }
    }

    fn open_custom_font_picker(&mut self, ctx: &egui::Context) {
        if self.font_dialog_rx.is_some() {
            return;
        }
        self.font_dialog_rx = Some(run_file_dialog(ctx, || {
            rfd::FileDialog::new()
                .set_title("Choose Font File")
                .add_filter("Font Files", &["ttf", "otf"])
                .pick_file()
        }));
    }

    fn open_batch_root_picker(&mut self, ctx: &egui::Context) {
        if self.is_batch_running() || self.batch_root_dialog_rx.is_some() {
            return;
        }
        let initial_dir = self
            .batch_root_input
            .trim()
            .is_empty()
            .then(|| self.last_browse_dir.clone())
            .flatten()
            .or_else(|| {
                let p = PathBuf::from(self.batch_root_input.trim());
                p.is_dir().then_some(p)
            });
        self.batch_root_dialog_rx = Some(run_file_dialog(ctx, move || {
            let mut dialog = rfd::FileDialog::new().set_title("Choose Root Folder to Crawl");
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            dialog.pick_folder()
        }));
    }

    fn open_batch_output_picker(&mut self, ctx: &egui::Context) {
        if self.is_batch_running() || self.batch_out_dialog_rx.is_some() {
            return;
        }
        let initial_dir = {
            let cur = PathBuf::from(self.batch_output_dir_input.trim());
            if cur.is_dir() {
                Some(cur)
            } else {
                self.last_export_dir.clone()
            }
        };
        self.batch_out_dialog_rx = Some(run_file_dialog(ctx, move || {
            let mut dialog = rfd::FileDialog::new().set_title("Choose Batch Output Folder");
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            dialog.pick_folder()
        }));
    }

    fn trigger_batch_scan(&mut self) {
        if self.is_batch_running() {
            return;
        }
        let raw = self.batch_root_input.trim();
        if raw.is_empty() {
            self.banner = BannerState::Error("Choose or paste a folder path to crawl first.".to_string());
            return;
        }
        let root = crate::loader::normalize_local_path(raw);
        self.batch_root_input = root.display().to_string();
        match scan_directory(&root) {
            Ok(items) => {
                let vids = items.iter().filter(|i| i.is_video()).count();
                let anims = items.iter().filter(|i| i.is_animated_image()).count();
                let seqs = items.iter().filter(|i| i.is_sequence()).count();
                self.batch_inspected_id = items.first().map(|i| i.id);
                self.batch_preview_item_id = None;
                self.batch_preview_rx = None;
                self.batch_preview_data = None;
                self.close_sequence_frame_manager();
                self.batch_lightbox = None;
                self.batch_items = items;
                if vids == 0 && anims == 0 && seqs == 0 {
                    self.banner = BannerState::Error(
                        "No videos, animated images, or image sequences (2+ images in a folder) found in this directory tree."
                            .to_string(),
                    );
                } else {
                    self.banner = BannerState::Success(format!(
                        "Found {vids} video(s), {anims} animated image(s), and {seqs} image sequence(s)."
                    ));
                }
            }
            Err(err) => {
                self.banner = BannerState::Error(err);
            }
        }
    }

    fn build_batch_settings(&self) -> Result<BatchExportSettings, String> {
        let root = crate::loader::normalize_local_path(self.batch_root_input.trim());
        if !root.is_dir() {
            return Err("Select a valid root folder first.".to_string());
        }
        let speed = self
            .parsed_speed()
            .ok_or_else(|| "Speed must be a number between 0.25 and 16.0.".to_string())?;
        if self.export_aspect_ratio == AspectRatioMode::Custom {
            self.parsed_custom_aspect()?;
        }
        let output_dir = if self.batch_output_mode == BatchOutputMode::SingleFolder {
            let trimmed = self.batch_output_dir_input.trim();
            if trimmed.is_empty() {
                return Err("Choose a single output folder (or switch to 'Next to source').".to_string());
            }
            Some(crate::loader::normalize_local_path(trimmed))
        } else {
            None
        };
        let target_size_mb = if self.export_web_optimize {
            Some(self.parsed_target_mb().ok_or_else(|| {
                "Target file size must be a valid number in MB (e.g. 8.0).".to_string()
            })?)
        } else {
            None
        };
        Ok(BatchExportSettings {
            root_dir: root,
            output_mode: self.batch_output_mode.clone(),
            output_dir,
            mirror_subdirs: self.batch_mirror_subdirs,
            overwrite_existing: self.batch_overwrite,
            name_template: self.batch_name_template.clone(),
            speed,
            format: self.anim_format,
            advanced: self.anim_advanced.clone(),
            resolution: self.export_resolution,
            aspect_ratio: self.export_aspect_ratio,
            custom_aspect: self.resolved_custom_aspect(),
            aspect_fit: self.export_aspect_fit,
            custom_width: self.export_custom_w_input.trim().parse::<u32>().ok(),
            custom_height: self.export_custom_h_input.trim().parse::<u32>().ok(),
            caption: self.caption.clone(),
            overlays: if self.images_enabled {
                self.overlays.clone()
            } else {
                Vec::new()
            },
            target_size_mb,
        })
    }

    fn apply_global_output_dir(&mut self, dir: Option<PathBuf>) {
        self.global_output_dir = dir.clone();
        self.global_output_dir_input = dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        if let Some(d) = &dir {
            self.last_export_dir = Some(d.clone());
            self.batch_output_dir_input = d.display().to_string();
            self.batch_output_mode = BatchOutputMode::SingleFolder;
        }
        save_app_settings(&AppSettings {
            global_output_dir: self.global_output_dir.clone(),
            quick_save_to_output_dir: self.quick_save_to_output_dir,
        });
    }

    fn persist_global_settings(&self) {
        save_app_settings(&AppSettings {
            global_output_dir: self.global_output_dir.clone(),
            quick_save_to_output_dir: self.quick_save_to_output_dir,
        });
    }

    fn open_global_output_dir_picker(&mut self, ctx: &egui::Context) {
        if self.global_output_dir_dialog_rx.is_some() {
            return;
        }
        let initial_dir = self
            .global_output_dir
            .clone()
            .or_else(|| self.last_export_dir.clone());
        self.global_output_dir_dialog_rx = Some(run_file_dialog(ctx, move || {
            let mut dialog = rfd::FileDialog::new().set_title("Choose Global Output Directory");
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            dialog.pick_folder()
        }));
    }

    fn open_combine_file_picker(&mut self, ctx: &egui::Context) {
        if self.is_exporting() || self.combine_dialog_rx.is_some() {
            return;
        }
        let initial_dir = self.last_browse_dir.clone();
        self.combine_dialog_rx = Some(run_file_dialog(ctx, move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Add Images / GIFs to Combine")
                .add_filter(
                    "Images, GIFs & Videos",
                    &[
                        "gif", "webp", "png", "jpg", "jpeg", "bmp", "apng", "avif", "mp4", "webm",
                        "mov", "mkv",
                    ],
                )
                .add_filter("All Files", &["*"]);
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            dialog.pick_files()
        }));
    }

    fn add_combine_paths(&mut self, paths: Vec<PathBuf>) {
        let mut errors = Vec::new();
        let mut added = 0usize;
        for path in paths {
            if let Some(parent) = path.parent() {
                self.last_browse_dir = Some(parent.to_path_buf());
            }
            let id = self.combine_next_id;
            self.combine_next_id += 1;
            match CombineItem::load_from_path(id, path) {
                Ok(mut item) => {
                    if !self.combine_items.is_empty() && self.combine_layout.supports_free_drag() {
                        let step = (self.combine_items.len() % 5) as f32;
                        item.pos_x = (0.5 + (step - 1.5) * 0.06).clamp(0.15, 0.85);
                        item.pos_y = (0.5 + (step - 1.5) * 0.05).clamp(0.15, 0.85);
                        item.scale = 0.55;
                    }
                    self.combine_selected_id = Some(id);
                    self.combine_items.push(item);
                    added += 1;
                }
                Err(e) => errors.push(e),
            }
        }
        if added > 0 {
            self.combine_last_render_key = 0;
            self.combine_play_clock = 0.0;
            self.combine_last_tick = Some(Instant::now());
        }
        if !errors.is_empty() {
            self.banner = BannerState::Error(errors.join(" | "));
        }
    }

    fn trigger_combine_export(&mut self, ctx: &egui::Context) {
        if self.is_exporting() || self.combine_save_dialog_rx.is_some() {
            return;
        }
        if !self.combine_items.iter().any(|it| it.enabled) {
            self.banner = BannerState::Error(
                "Add and enable at least one image or GIF to combine.".to_string(),
            );
            return;
        }
        if !self.anim_format.is_available(&self.available_encoders) {
            self.banner = BannerState::Error(format!(
                "{} encoder is unavailable.",
                self.anim_format.label()
            ));
            return;
        }
        if self.parsed_speed().is_none() {
            self.banner = BannerState::Error(
                "Speed must be a number between 0.25 and 16.0.".to_string(),
            );
            return;
        }
        if self.export_web_optimize && self.parsed_target_mb().is_none() {
            self.banner = BannerState::Error(
                "Target file size must be a valid number in MB (e.g. 8.0).".to_string(),
            );
            return;
        }

        let ext = self.anim_format.extension();
        let raw_stem = self.combine_output_name.trim();
        let clean_stem = if raw_stem.is_empty() {
            "combined".to_string()
        } else {
            let dot_ext = format!(".{ext}");
            let s = if raw_stem.len() > dot_ext.len()
                && raw_stem[raw_stem.len() - dot_ext.len()..].eq_ignore_ascii_case(&dot_ext)
            {
                &raw_stem[..raw_stem.len() - dot_ext.len()]
            } else {
                raw_stem
            };
            s.chars()
                .map(|c| match c {
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
                    _ => c,
                })
                .collect::<String>()
        };
        let default_name = format!("{clean_stem}.{ext}");

        if self.quick_save_to_output_dir {
            if let Some(dir) = self.global_output_dir.clone() {
                let _ = std::fs::create_dir_all(&dir);
                let out_path = unique_path_in_dir(&dir, &default_name);
                self.begin_combine_export_to_path(out_path, ctx);
                return;
            }
        }

        let initial_dir = self
            .global_output_dir
            .clone()
            .or_else(|| self.last_export_dir.clone())
            .or_else(|| {
                self.combine_items
                    .first()
                    .and_then(|i| i.path.parent().map(PathBuf::from))
            });
        let title = format!("Export Combined {}", self.anim_format.label());
        let filter_label = format!("{} Image", self.anim_format.short_name());

        self.combine_save_dialog_rx = Some(run_file_dialog(ctx, move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title(&title)
                .set_file_name(&default_name)
                .add_filter(&filter_label, &[ext])
                .add_filter("All Files", &["*"]);
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            dialog.save_file()
        }));
    }

    fn begin_combine_export_to_path(&mut self, mut output_path: PathBuf, ctx: &egui::Context) {
        let ext = self.anim_format.extension();
        if output_path.extension().is_none() {
            output_path.set_extension(ext);
        }
        if let Some(parent) = output_path.parent() {
            self.last_export_dir = Some(parent.to_path_buf());
        }
        let speed = self.parsed_speed().unwrap_or(1.0);
        let custom_width = self.export_custom_w_input.trim().parse::<u32>().ok();
        let custom_height = self.export_custom_h_input.trim().parse::<u32>().ok();
        let target_size_mb = if self.export_web_optimize {
            self.parsed_target_mb()
        } else {
            None
        };

        let req = CombineExportRequest {
            items: self.combine_items.clone(),
            layout: self.combine_layout,
            layout_opts: self.combine_layout_opts,
            sync_mode: self.combine_sync_mode,
            master_speed: speed,
            gap_px: self.combine_gap_px,
            transparent_bg: self.combine_transparent_bg,
            bg_color: self.combine_bg_color,
            output_path,
            format: self.anim_format,
            advanced: self.anim_advanced.clone(),
            resolution: self.export_resolution,
            custom_width,
            custom_height,
            target_size_mb,
        };

        self.export_status = Some(ExportStatus {
            message: "Starting combine export...".to_string(),
            progress: 0.0,
        });
        self.banner = BannerState::Hidden;
        self.active_export = Some(start_combine_export(
            req,
            self.available_encoders.clone(),
            ctx.clone(),
        ));
    }

    fn batch_selected_visible_items(&self) -> Vec<BatchItem> {
        let q = self.batch_search.trim().to_ascii_lowercase();
        self.batch_items
            .iter()
            .filter(|item| {
                item.selected
                    && item.matches_filter(self.batch_filter)
                    && (q.is_empty()
                        || item.rel_path.to_ascii_lowercase().contains(&q)
                        || item.display_name.to_ascii_lowercase().contains(&q))
            })
            .cloned()
            .collect()
    }

    fn start_batch_run(&mut self, ctx: &egui::Context) {
        if self.is_exporting() {
            return;
        }
        if !self.anim_format.is_available(&self.available_encoders) {
            self.banner = BannerState::Error(format!(
                "{} encoder is unavailable.",
                self.anim_format.label()
            ));
            return;
        }
        let settings = match self.build_batch_settings() {
            Ok(s) => s,
            Err(err) => {
                self.banner = BannerState::Error(err);
                return;
            }
        };
        let queue = self.batch_selected_visible_items();
        if queue.is_empty() {
            self.banner = BannerState::Error(
                "Select at least one detected video or image sequence to export.".to_string(),
            );
            return;
        }

        let queued_ids: std::collections::HashSet<u64> = queue.iter().map(|i| i.id).collect();
        for item in &mut self.batch_items {
            if queued_ids.contains(&item.id) {
                item.status = BatchItemStatus::Queued;
            }
        }

        let work_root = self.next_job_dir("batch");
        self.banner = BannerState::Hidden;
        self.batch_progress = Some(BatchRunProgress {
            current_index: 0,
            total: queue.len(),
            current_label: queue[0].rel_path.clone(),
            current_item_progress: 0.0,
            current_item_msg: "Starting batch...".to_string(),
        });
        self.active_batch = Some(start_batch_export(
            queue,
            settings,
            self.available_encoders.clone(),
            work_root,
            ctx.clone(),
        ));
    }

    fn cancel_batch_run(&mut self) {
        if let Some(handle) = &self.active_batch {
            handle.cancel();
            if let Some(p) = &mut self.batch_progress {
                p.current_item_msg = "Cancelling batch...".to_string();
            }
        }
    }

    fn invalidate_batch_preview_if(&mut self, item_id: u64) {
        if self.batch_preview_item_id == Some(item_id) {
            self.batch_preview_item_id = None;
            self.batch_preview_rx = None;
        }
    }

    fn open_sequence_frame_manager(&mut self, item_id: u64, ctx: &egui::Context) {
        if self.batch_frame_manager_item_id == Some(item_id) {
            return;
        }
        self.close_sequence_frame_manager();
        let Some(item) = self.batch_items.iter().find(|i| i.id == item_id) else {
            return;
        };
        if let BatchItemKind::ImageSequence { frames, .. } = &item.kind {
            self.batch_inspected_id = Some(item_id);
            self.batch_frame_manager_item_id = Some(item_id);
            self.batch_grid_thumbs.clear();
            self.batch_grid_loader = Some(spawn_sequence_grid_thumbs(
                item_id,
                frames.clone(),
                180,
                ctx.clone(),
            ));
        }
    }

    fn close_sequence_frame_manager(&mut self) {
        if let Some(loader) = self.batch_grid_loader.take() {
            loader.cancel();
        }
        self.batch_frame_manager_item_id = None;
        self.batch_grid_thumbs.clear();
    }

    fn refresh_batch_preview(&mut self, ctx: &egui::Context) {
        if self.batch_preview_item_id == self.batch_inspected_id {
            return;
        }
        self.batch_preview_item_id = self.batch_inspected_id;
        self.batch_preview_rx = None;
        self.batch_preview_data = None;

        let Some(sel_id) = self.batch_inspected_id else {
            return;
        };
        let Some(item) = self.batch_items.iter().find(|i| i.id == sel_id).cloned() else {
            return;
        };
        self.batch_preview_rx = Some(spawn_batch_preview_load(item, ctx.clone()));
    }

    fn refresh_caption_preview(&mut self, ctx: &egui::Context) {
        if !self.caption.is_active() {
            self.caption_preview_key = None;
            self.caption_banner_texture = None;
            self.caption_preview_texture = None;
            self.caption_preview_mode = CaptionMode::Off;
            self.caption_floating_boxes.clear();
            return;
        }

        let (vw, vh) = if let Some(tex) = self.player.texture() {
            let s = tex.size();
            (s[0] as u32, s[1] as u32)
        } else if let Some(info) = self.player.media_info() {
            crate::player::compute_preview_size(info.width, info.height)
        } else {
            (640, 360)
        };

        let cur_time = if self.scrubbing {
            self.scrub_value
        } else {
            self.player.position_secs()
        };
        let key = self
            .caption
            .render_key_at(vw, vh, Some(cur_time), self.trim_end_secs);
        if self.caption_preview_key == Some(key) {
            return;
        }

        let font = self.font_catalog.resolve_font(&self.caption.font);
        if let Some(rendered) = render_caption_preview_at(
            &self.caption,
            &font,
            vw,
            vh,
            Some(cur_time),
            self.trim_end_secs,
        ) {
            if let Some(banner) = rendered.banner {
                let w = banner.width() as usize;
                let h = banner.height() as usize;
                let img = ColorImage::from_rgba_unmultiplied([w, h], banner.as_raw());
                match &mut self.caption_banner_texture {
                    Some(tex) => tex.set(img, TextureOptions::LINEAR),
                    None => {
                        self.caption_banner_texture = Some(ctx.load_texture(
                            "live_caption_banner_preview",
                            img,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
            } else {
                self.caption_banner_texture = None;
            }

            if let Some(on_vid) = rendered.on_video {
                let w = on_vid.width() as usize;
                let h = on_vid.height() as usize;
                let img = ColorImage::from_rgba_unmultiplied([w, h], on_vid.as_raw());
                match &mut self.caption_preview_texture {
                    Some(tex) => tex.set(img, TextureOptions::LINEAR),
                    None => {
                        self.caption_preview_texture = Some(ctx.load_texture(
                            "live_caption_preview",
                            img,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
            } else {
                self.caption_preview_texture = None;
            }

            self.caption_preview_mode = if self.caption_preview_texture.is_some() {
                CaptionMode::OnContent
            } else if self.caption_banner_texture.is_some() {
                CaptionMode::AboveContent
            } else {
                CaptionMode::Off
            };
            self.caption_preview_font_px = rendered.font_px;
            self.caption_floating_boxes = rendered.floating_boxes;
            self.caption_preview_key = Some(key);
        } else {
            self.caption_banner_texture = None;
            self.caption_preview_texture = None;
            self.caption_preview_mode = CaptionMode::Off;
            self.caption_floating_boxes.clear();
            self.caption_preview_key = Some(key);
        }
    }

    fn poll_background_tasks(&mut self, ctx: &egui::Context) {
        // Poll custom font picker
        if let Some(rx) = &self.font_dialog_rx {
            match rx.try_recv() {
                Ok(Some(path)) => {
                    self.font_dialog_rx = None;
                    let name = path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "Custom Font".to_string());
                    let choice = FontChoice::System { name, path };
                    if self.app_mode == AppMode::BatchCrawler && self.batch_edit_per_item {
                        if let Some(sel_id) = self.batch_inspected_id {
                            let default_cap = self.caption.clone();
                            if let Some(item) = self.batch_items.iter_mut().find(|i| i.id == sel_id) {
                                let cap = item.custom_caption.get_or_insert(default_cap);
                                cap.font = choice;
                                self.batch_caption_preview_key = None;
                            }
                        }
                    } else {
                        self.caption.font = choice;
                        self.caption_preview_key = None;
                        self.batch_caption_preview_key = None;
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.font_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll external audio picker
        if let Some(rx) = &self.audio_dialog_rx {
            match rx.try_recv() {
                Ok(Some(paths)) => {
                    self.audio_dialog_rx = None;
                    if !paths.is_empty() {
                        self.add_external_audio_paths(paths, ctx);
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.audio_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll multi-clip append picker
        if let Some(rx) = &self.add_clips_dialog_rx {
            match rx.try_recv() {
                Ok(Some(paths)) => {
                    self.add_clips_dialog_rx = None;
                    if !paths.is_empty() {
                        self.append_local_clip_paths(paths, ctx);
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.add_clips_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll image overlay picker (supports multi-select)
        if let Some(rx) = &self.image_dialog_rx {
            match rx.try_recv() {
                Ok(Some(paths)) => {
                    self.image_dialog_rx = None;
                    if !paths.is_empty() {
                        self.add_image_overlay_paths(paths, ctx);
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.image_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll global output directory picker
        if let Some(rx) = &self.global_output_dir_dialog_rx {
            match rx.try_recv() {
                Ok(Some(dir)) => {
                    self.global_output_dir_dialog_rx = None;
                    self.apply_global_output_dir(Some(dir.clone()));
                    self.banner = BannerState::Success(format!(
                        "Global output directory set to {}",
                        dir.display()
                    ));
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.global_output_dir_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll combine mode file picker (multi-select)
        if let Some(rx) = &self.combine_dialog_rx {
            match rx.try_recv() {
                Ok(Some(paths)) => {
                    self.combine_dialog_rx = None;
                    if !paths.is_empty() {
                        self.add_combine_paths(paths);
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.combine_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll combine mode save dialog
        if let Some(rx) = &self.combine_save_dialog_rx {
            match rx.try_recv() {
                Ok(Some(path)) => {
                    self.combine_save_dialog_rx = None;
                    self.begin_combine_export_to_path(path, ctx);
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.combine_save_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll batch root folder picker
        if let Some(rx) = &self.batch_root_dialog_rx {
            match rx.try_recv() {
                Ok(Some(dir)) => {
                    self.batch_root_dialog_rx = None;
                    self.last_browse_dir = Some(dir.clone());
                    self.batch_root_input = dir.display().to_string();
                    self.trigger_batch_scan();
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.batch_root_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll batch output folder picker
        if let Some(rx) = &self.batch_out_dialog_rx {
            match rx.try_recv() {
                Ok(Some(dir)) => {
                    self.batch_out_dialog_rx = None;
                    self.last_export_dir = Some(dir.clone());
                    self.batch_output_dir_input = dir.display().to_string();
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.batch_out_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll open file picker
        if let Some(rx) = &self.file_dialog_rx {
            match rx.try_recv() {
                Ok(Some(path)) => {
                    self.file_dialog_rx = None;
                    if let Some(parent) = path.parent() {
                        self.last_browse_dir = Some(parent.to_path_buf());
                    }
                    let path_str = path.display().to_string();
                    self.source_input = path_str.clone();
                    self.trigger_load(path_str, ctx);
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.file_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll export save dialog
        if let Some(rx) = &self.save_dialog_rx {
            match rx.try_recv() {
                Ok(Some(path)) => {
                    self.save_dialog_rx = None;
                    self.begin_export_to_path(path, ctx);
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.save_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll active video loader
        let mut finish_load = false;
        let mut loaded_media = None;
        let mut failed_msg = None;
        let mut was_cancelled = false;

        if let Some(handle) = &self.active_load {
            loop {
                match handle.try_recv() {
                    Ok(LoadEvent::Status(msg)) => {
                        let current_prog = match &self.banner {
                            BannerState::Loading { progress, .. } => *progress,
                            _ => None,
                        };
                        self.banner = BannerState::Loading {
                            message: msg,
                            progress: current_prog,
                        };
                    }
                    Ok(LoadEvent::Progress(prog)) => {
                        let current_msg = match &self.banner {
                            BannerState::Loading { message, .. } => message.clone(),
                            _ => "Loading...".to_string(),
                        };
                        self.banner = BannerState::Loading {
                            message: current_msg,
                            progress: prog,
                        };
                    }
                    Ok(LoadEvent::Loaded(info)) => {
                        loaded_media = Some(info);
                        finish_load = true;
                        break;
                    }
                    Ok(LoadEvent::Failed(err)) => {
                        failed_msg = Some(err);
                        finish_load = true;
                        break;
                    }
                    Ok(LoadEvent::Cancelled) => {
                        was_cancelled = true;
                        finish_load = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        finish_load = true;
                        break;
                    }
                }
            }
        }

        if finish_load {
            self.active_load = None;
        }

        if let Some(info) = loaded_media {
            self.banner = BannerState::Hidden;
            let append = self.append_mode_load && !self.segments.is_empty();
            self.append_mode_load = false;
            if append {
                self.append_media_segment(info, ctx);
            } else {
                let id = self.next_segment_id;
                self.next_segment_id += 1;
                let seg = ClipSegment::from_media(id, info);
                let duration = seg.duration_secs();
                self.segments = vec![seg];
                self.selected_segment_idx = 0;
                self.scrubbing = false;
                self.scrub_value = 0.0;
                self.timeline_zoom = 1.0;
                self.timeline_view_start = 0.0;
                self.timeline_drag = None;
                self.timeline_paint_target = None;
                self.player.load_segments(self.segments.clone(), ctx);
                self.set_trim_start(0.0);
                self.set_trim_end(duration);
                self.sync_external_audios_to_player(ctx);
                self.update_window_title_for_sequence(ctx);
            }
        } else if let Some(err) = failed_msg {
            self.append_mode_load = false;
            self.banner = BannerState::Error(err);
        } else if was_cancelled {
            self.append_mode_load = false;
            self.banner = BannerState::Hidden;
        }

        // Poll active video export
        let mut finish_export = false;
        let mut export_done: Option<(PathBuf, u64)> = None;
        let mut export_err: Option<String> = None;

        if let Some(handle) = &self.active_export {
            loop {
                match handle.try_recv() {
                    Ok(ExportEvent::Status(msg)) => {
                        let prev_p = self.export_status.as_ref().map(|s| s.progress).unwrap_or(0.0);
                        self.export_status = Some(ExportStatus {
                            message: msg,
                            progress: prev_p,
                        });
                    }
                    Ok(ExportEvent::Progress(p)) => {
                        let prev_msg = self
                            .export_status
                            .as_ref()
                            .map(|s| s.message.clone())
                            .unwrap_or_else(|| "Encoding...".to_string());
                        self.export_status = Some(ExportStatus {
                            message: prev_msg,
                            progress: p,
                        });
                    }
                    Ok(ExportEvent::Finished { path, size_bytes }) => {
                        export_done = Some((path, size_bytes));
                        finish_export = true;
                        break;
                    }
                    Ok(ExportEvent::Failed(err)) => {
                        export_err = Some(err);
                        finish_export = true;
                        break;
                    }
                    Ok(ExportEvent::Cancelled) => {
                        finish_export = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        finish_export = true;
                        break;
                    }
                }
            }
        }

        if finish_export {
            self.active_export = None;
            self.export_status = None;
        }
        if let Some((path, size_bytes)) = export_done {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            self.banner = BannerState::Success(format!(
                "Exported {} ({})  →  {}",
                name,
                format_file_size(size_bytes),
                path.display()
            ));
        } else if let Some(err) = export_err {
            self.banner = BannerState::Error(format!("Export failed: {err}"));
        }

        if let Some(err) = self.player.take_error() {
            self.banner = BannerState::Error(err);
        }

        // Poll async batch item preview loader (Video / AnimatedImage / ImageSequence)
        if let Some(rx) = &self.batch_preview_rx {
            match rx.try_recv() {
                Ok(res) => {
                    self.batch_preview_rx = None;
                    if self.batch_inspected_id == Some(res.item_id) {
                        let thumbs: Vec<LoadedPreviewThumb> = res
                            .thumbs
                            .into_iter()
                            .enumerate()
                            .map(|(i, raw)| {
                                let color_img = ColorImage::from_rgba_unmultiplied(
                                    [raw.width, raw.height],
                                    &raw.rgba,
                                );
                                let tex = ctx.load_texture(
                                    format!("batch_prev_{}_{i}", res.item_id),
                                    color_img,
                                    TextureOptions::LINEAR,
                                );
                                LoadedPreviewThumb {
                                    label: raw.label,
                                    subtitle: raw.subtitle,
                                    frame_index: raw.frame_index,
                                    texture: tex,
                                }
                            })
                            .collect();
                        self.batch_preview_data = Some(LoadedBatchPreview {
                            item_id: res.item_id,
                            width: res.width,
                            height: res.height,
                            duration_secs: res.duration_secs,
                            fps: res.fps,
                            format_desc: res.format_desc,
                            frame_count: res.frame_count,
                            trim_bounds: res.trim_bounds,
                            thumbs,
                            error: res.error,
                        });
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.batch_preview_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll progressive thumbnails for the Sequence Frame Manager modal
        let mut grid_done = false;
        if let Some(loader) = &self.batch_grid_loader {
            let item_id = loader.item_id;
            for _ in 0..16 {
                match loader.receiver.try_recv() {
                    Ok((idx, w, h, rgba)) => {
                        if self.batch_frame_manager_item_id == Some(item_id) {
                            let color_img = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                            let tex = ctx.load_texture(
                                format!("batch_grid_{item_id}_{idx}"),
                                color_img,
                                TextureOptions::LINEAR,
                            );
                            self.batch_grid_thumbs.insert(idx, tex);
                        }
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        grid_done = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
        }
        if grid_done {
            self.batch_grid_loader = None;
        }

        // Poll active batch export runner
        let mut batch_finished: Option<(usize, usize, bool)> = None;
        let mut batch_events: Vec<BatchEvent> = Vec::new();
        if let Some(handle) = &self.active_batch {
            loop {
                match handle.try_recv() {
                    Ok(ev) => batch_events.push(ev),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        batch_finished = Some((0, 0, true));
                        break;
                    }
                }
            }
        }
        for ev in batch_events {
            match ev {
                BatchEvent::ItemStarted {
                    id,
                    index,
                    total,
                    label,
                } => {
                    self.batch_progress = Some(BatchRunProgress {
                        current_index: index,
                        total,
                        current_label: label,
                        current_item_progress: 0.0,
                        current_item_msg: "Starting...".to_string(),
                    });
                    if let Some(item) = self.batch_items.iter_mut().find(|i| i.id == id) {
                        item.status = BatchItemStatus::Running {
                            progress: 0.0,
                            message: "Starting...".to_string(),
                        };
                    }
                }
                BatchEvent::ItemProgress {
                    id,
                    progress,
                    message,
                } => {
                    if let Some(p) = &mut self.batch_progress {
                        if progress > 0.0 {
                            p.current_item_progress = progress;
                        }
                        p.current_item_msg = message.clone();
                    }
                    if let Some(item) = self.batch_items.iter_mut().find(|i| i.id == id) {
                        let next_p = match &item.status {
                            BatchItemStatus::Running { progress: prev, .. } if progress <= 0.0 => {
                                *prev
                            }
                            _ => progress,
                        };
                        item.status = BatchItemStatus::Running {
                            progress: next_p,
                            message,
                        };
                    }
                }
                BatchEvent::ItemFinished {
                    id,
                    output_path,
                    size_bytes,
                } => {
                    if let Some(item) = self.batch_items.iter_mut().find(|i| i.id == id) {
                        item.status = BatchItemStatus::Done {
                            output_path,
                            size_bytes,
                        };
                    }
                }
                BatchEvent::ItemFailed { id, error } => {
                    if let Some(item) = self.batch_items.iter_mut().find(|i| i.id == id) {
                        item.status = BatchItemStatus::Failed(error);
                    }
                }
                BatchEvent::AllDone {
                    succeeded,
                    failed,
                    cancelled,
                } => {
                    batch_finished = Some((succeeded, failed, cancelled));
                }
            }
        }
        if let Some((succeeded, failed, cancelled)) = batch_finished {
            self.active_batch = None;
            self.batch_progress = None;
            if cancelled {
                for item in &mut self.batch_items {
                    if matches!(
                        item.status,
                        BatchItemStatus::Queued | BatchItemStatus::Running { .. }
                    ) {
                        item.status = BatchItemStatus::Cancelled;
                    }
                }
                self.banner = BannerState::Error(format!(
                    "Batch cancelled ({succeeded} exported, {failed} failed)."
                ));
            } else if failed > 0 {
                self.banner = BannerState::Error(format!(
                    "Batch finished: {succeeded} exported, {failed} failed (click failed items for details)."
                ));
            } else {
                self.banner = BannerState::Success(format!(
                    "Batch complete: exported {succeeded} {} file(s)!",
                    self.anim_format.short_name()
                ));
            }
        }
    }

    fn toggle_play_pause_in_clip(&mut self, ctx: &egui::Context) {
        if !self.player.has_media() {
            return;
        }
        if self.player.is_playing() {
            self.player.pause();
        } else {
            // If paused at or past Clip Finish, restart cleanly from Clip Start
            if self.trim_end_secs > self.trim_start_secs + 0.02
                && self.player.position_secs() >= self.trim_end_secs - 0.03
            {
                self.player.seek_to(self.trim_start_secs, ctx);
            }
            self.player.play(ctx);
        }
    }

    fn delete_hovered_timeline_item(&mut self, item: HoveredTimelineItem, ctx: &egui::Context) {
        match item {
            HoveredTimelineItem::Segment(idx) => {
                if self.segments.len() > 1 {
                    self.remove_segment_at(idx, ctx);
                }
            }
            HoveredTimelineItem::ExternalAudio(id) => {
                self.remove_external_audio_by_id(id, ctx);
            }
            HoveredTimelineItem::Overlay(id) => {
                self.selected_overlay_id = Some(id);
                self.remove_selected_overlay(ctx);
            }
            HoveredTimelineItem::MuteRegion(id) => {
                self.remove_mute_region_by_id(id, ctx);
            }
            HoveredTimelineItem::TimedText(target) => match target {
                TimedTextTarget::TopBottom => {
                    self.caption.top_bottom_timed = false;
                }
                TimedTextTarget::FreePrimary => {
                    self.caption.free_primary_timed = false;
                }
                TimedTextTarget::ExtraFree(id) => {
                    self.caption.extra_free_texts.retain(|it| it.id != id);
                    if self.selected_free_text_id == id {
                        self.selected_free_text_id = 0;
                    }
                }
            },
            HoveredTimelineItem::Effect(id) => {
                self.effects.retain(|e| e.id != id);
                if self.selected_effect_id == Some(id) {
                    self.selected_effect_id = self.effects.first().map(|e| e.id);
                }
                if self.timeline_paint_target == Some(TimelinePaintTarget::Effect(id)) {
                    self.timeline_paint_target = None;
                }
            }
        }
    }

    fn remove_external_audio_by_id(&mut self, id: u64, ctx: &egui::Context) {
        self.external_audios.retain(|a| a.id != id);
        if self.selected_audio_id == Some(id) {
            self.selected_audio_id = self.external_audios.first().map(|a| a.id);
        }
        if self.timeline_paint_target == Some(TimelinePaintTarget::Audio(id)) {
            self.timeline_paint_target = None;
        }
        self.refresh_selected_audio_inputs(true);
        self.sync_external_audios_to_player(ctx);
    }

    fn capture_editor_snapshot(&self) -> EditorSnapshot {
        EditorSnapshot {
            trim_start_secs: self.trim_start_secs,
            trim_end_secs: self.trim_end_secs,
            segment_trims: self
                .segments
                .iter()
                .map(|s| (s.id, s.trim_start_secs, s.trim_end_secs, s.still_duration_secs))
                .collect(),
            source_audio: self.source_audio.clone(),
            external_audios: self.external_audios.clone(),
            mute_video_audio: self.mute_video_audio,
            images_enabled: self.images_enabled,
            overlays: self.overlays.clone(),
            caption: self.caption.clone(),
            effects: self.effects.clone(),
            timeline_groups: self.timeline_groups.clone(),
        }
    }

    fn editor_state_fingerprint(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.trim_start_secs.to_bits().hash(&mut h);
        self.trim_end_secs.to_bits().hash(&mut h);
        for s in &self.segments {
            s.id.hash(&mut h);
            s.trim_start_secs.to_bits().hash(&mut h);
            s.trim_end_secs.map(|v| v.to_bits()).hash(&mut h);
            s.still_duration_secs.to_bits().hash(&mut h);
        }
        self.source_audio.volume.to_bits().hash(&mut h);
        self.source_audio.pitch_semitones.to_bits().hash(&mut h);
        self.source_audio.mute_regions.len().hash(&mut h);
        for m in &self.source_audio.mute_regions {
            m.id.hash(&mut h);
            m.enabled.hash(&mut h);
            m.start_secs.to_bits().hash(&mut h);
            m.end_secs.to_bits().hash(&mut h);
        }
        self.mute_video_audio.hash(&mut h);
        self.external_audios.len().hash(&mut h);
        for a in &self.external_audios {
            a.id.hash(&mut h);
            a.enabled.hash(&mut h);
            a.volume.to_bits().hash(&mut h);
            a.offset_secs.to_bits().hash(&mut h);
            a.source_end_secs.map(|v| v.to_bits()).hash(&mut h);
            a.play_at_secs.map(|v| v.to_bits()).hash(&mut h);
            a.end_at_secs.map(|v| v.to_bits()).hash(&mut h);
            a.playback_speed.to_bits().hash(&mut h);
            a.pitch_semitones.to_bits().hash(&mut h);
        }
        self.images_enabled.hash(&mut h);
        self.overlays.len().hash(&mut h);
        for o in &self.overlays {
            o.id.hash(&mut h);
            o.enabled.hash(&mut h);
            o.pos_x.to_bits().hash(&mut h);
            o.pos_y.to_bits().hash(&mut h);
            o.scale.to_bits().hash(&mut h);
            o.rotation_deg.to_bits().hash(&mut h);
            o.opacity.to_bits().hash(&mut h);
            o.start_secs.map(|v| v.to_bits()).hash(&mut h);
            o.end_secs.map(|v| v.to_bits()).hash(&mut h);
            o.fade_in_secs.to_bits().hash(&mut h);
            o.fade_out_secs.to_bits().hash(&mut h);
            o.keyframes.len().hash(&mut h);
            for k in &o.keyframes {
                k.time_secs.to_bits().hash(&mut h);
                k.pos_x.to_bits().hash(&mut h);
                k.pos_y.to_bits().hash(&mut h);
                k.scale.to_bits().hash(&mut h);
                k.rotation_deg.to_bits().hash(&mut h);
                k.opacity.to_bits().hash(&mut h);
            }
            o.audio_enabled.hash(&mut h);
            o.audio_volume.to_bits().hash(&mut h);
            o.audio_pitch_semitones.to_bits().hash(&mut h);
            o.playback_speed.to_bits().hash(&mut h);
            o.loop_playback.hash(&mut h);
        }
        self.caption.render_key(1, 1).hash(&mut h);
        self.caption.top_bottom_timed.hash(&mut h);
        self.caption
            .top_bottom_start_secs
            .map(|v| v.to_bits())
            .hash(&mut h);
        self.caption
            .top_bottom_end_secs
            .map(|v| v.to_bits())
            .hash(&mut h);
        self.caption.free_primary_timed.hash(&mut h);
        self.caption
            .free_primary_start_secs
            .map(|v| v.to_bits())
            .hash(&mut h);
        self.caption
            .free_primary_end_secs
            .map(|v| v.to_bits())
            .hash(&mut h);
        for it in &self.caption.extra_free_texts {
            it.timed.hash(&mut h);
            it.start_secs.map(|v| v.to_bits()).hash(&mut h);
            it.end_secs.map(|v| v.to_bits()).hash(&mut h);
        }
        self.effects.len().hash(&mut h);
        for fx in &self.effects {
            fx.id.hash(&mut h);
            fx.kind.hash(&mut h);
            fx.enabled.hash(&mut h);
            fx.start_secs.to_bits().hash(&mut h);
            fx.end_secs.to_bits().hash(&mut h);
            fx.intensity.to_bits().hash(&mut h);
            fx.center_x.to_bits().hash(&mut h);
            fx.center_y.to_bits().hash(&mut h);
            fx.color.hash(&mut h);
        }
        self.timeline_groups.len().hash(&mut h);
        h.finish()
    }

    fn record_undo_checkpoint_if_needed(&mut self) {
        if !self.player.has_media() {
            return;
        }
        let cur_hash = self.editor_state_fingerprint();
        if self.last_committed_snapshot.is_none() {
            self.last_committed_snapshot = Some(self.capture_editor_snapshot());
            self.last_committed_hash = cur_hash;
            self.last_edit_observed_hash = cur_hash;
            self.last_edit_observed_at = Instant::now();
            return;
        }
        if cur_hash != self.last_edit_observed_hash {
            self.last_edit_observed_hash = cur_hash;
            self.last_edit_observed_at = Instant::now();
        }
        let busy_dragging = self.timeline_drag.is_some()
            || self.dragging_overlay_id.is_some()
            || self.dragging_free_text_id.is_some();
        if !busy_dragging
            && cur_hash != self.last_committed_hash
            && self.last_edit_observed_at.elapsed().as_millis() >= 250
        {
            if let Some(prev) = self.last_committed_snapshot.take() {
                self.undo_stack.push(prev);
                if self.undo_stack.len() > 80 {
                    self.undo_stack.remove(0);
                }
                self.redo_stack.clear();
            }
            self.last_committed_snapshot = Some(self.capture_editor_snapshot());
            self.last_committed_hash = cur_hash;
        }
    }

    fn push_undo_now(&mut self) {
        if !self.player.has_media() {
            return;
        }
        let snap = self.capture_editor_snapshot();
        let h = self.editor_state_fingerprint();
        self.undo_stack.push(snap.clone());
        if self.undo_stack.len() > 80 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.last_committed_snapshot = Some(snap);
        self.last_committed_hash = h;
        self.last_edit_observed_hash = h;
        self.last_edit_observed_at = Instant::now();
    }

    fn restore_editor_snapshot(&mut self, snap: EditorSnapshot, ctx: &egui::Context) {
        let mut segs_changed = false;
        for (sid, ts, te, sdur) in &snap.segment_trims {
            if let Some(seg) = self.segments.iter_mut().find(|s| s.id == *sid) {
                if (seg.trim_start_secs - *ts).abs() > 1e-6
                    || seg.trim_end_secs != *te
                    || (seg.still_duration_secs - *sdur).abs() > 1e-6
                {
                    seg.trim_start_secs = *ts;
                    seg.trim_end_secs = *te;
                    seg.still_duration_secs = *sdur;
                    segs_changed = true;
                }
            }
        }
        if segs_changed {
            self.player.set_segments(self.segments.clone(), ctx);
            self.refresh_selected_segment_trim_inputs(true);
        }
        self.trim_start_secs = snap.trim_start_secs;
        self.trim_end_secs = snap.trim_end_secs;
        self.trim_start_input = format_timestamp(self.trim_start_secs, true);
        self.trim_end_input = format_timestamp(self.trim_end_secs, true);
        self.trim_start_valid = true;
        self.trim_end_valid = true;
        self.player
            .set_clip_bounds(self.trim_start_secs, self.trim_end_secs);

        self.source_audio = snap.source_audio;
        self.external_audios = snap.external_audios;
        self.mute_video_audio = snap.mute_video_audio;
        self.images_enabled = snap.images_enabled;
        self.overlays = snap.overlays;
        self.caption = snap.caption;
        self.effects = snap.effects;
        self.timeline_groups = snap.timeline_groups;

        // Ensure every restored overlay has an active GPU texture uploaded
        let active_ids: HashSet<u64> = self.overlays.iter().map(|o| o.id).collect();
        self.overlay_textures.retain(|id, _| active_ids.contains(id));
        self.overlay_texture_frame
            .retain(|id, _| active_ids.contains(id));
        for ov in &self.overlays {
            if !self.overlay_textures.contains_key(&ov.id) {
                let cimg = ColorImage::from_rgba_unmultiplied(
                    [ov.image.width() as usize, ov.image.height() as usize],
                    ov.image.as_raw(),
                );
                let tex = ctx.load_texture(
                    format!("overlay_tex_{}", ov.id),
                    cimg,
                    TextureOptions::LINEAR,
                );
                self.overlay_textures.insert(ov.id, tex);
            }
        }

        if let Some(sel) = self.selected_overlay_id {
            if !active_ids.contains(&sel) {
                self.selected_overlay_id = self.overlays.last().map(|o| o.id);
            }
        }
        if let Some(sel) = self.selected_audio_id {
            if !self.external_audios.iter().any(|a| a.id == sel) {
                self.selected_audio_id = self.external_audios.last().map(|a| a.id);
            }
        }
        if let Some(sel) = self.selected_effect_id {
            if !self.effects.iter().any(|e| e.id == sel) {
                self.selected_effect_id = self.effects.last().map(|e| e.id);
            }
        }

        self.caption_preview_key = None;
        self.refresh_selected_audio_inputs(true);
        self.refresh_selected_overlay_time_inputs(true);
        self.sync_source_audio_to_player(ctx);
        self.sync_external_audios_to_player(ctx);

        let h = self.editor_state_fingerprint();
        self.last_committed_snapshot = Some(self.capture_editor_snapshot());
        self.last_committed_hash = h;
        self.last_edit_observed_hash = h;
        self.last_edit_observed_at = Instant::now();
    }

    fn perform_undo(&mut self, ctx: &egui::Context) {
        // First, if there are uncommitted changes since last_committed_snapshot, revert to last_committed_snapshot!
        let cur_hash = self.editor_state_fingerprint();
        if cur_hash != self.last_committed_hash {
            if let Some(committed) = self.last_committed_snapshot.clone() {
                let cur = self.capture_editor_snapshot();
                self.redo_stack.push(cur);
                self.restore_editor_snapshot(committed, ctx);
                return;
            }
        }
        if let Some(prev) = self.undo_stack.pop() {
            let cur = self.capture_editor_snapshot();
            self.redo_stack.push(cur);
            if self.redo_stack.len() > 80 {
                self.redo_stack.remove(0);
            }
            self.restore_editor_snapshot(prev, ctx);
        }
    }

    fn perform_redo(&mut self, ctx: &egui::Context) {
        if let Some(next) = self.redo_stack.pop() {
            let cur = self.capture_editor_snapshot();
            self.undo_stack.push(cur);
            if self.undo_stack.len() > 80 {
                self.undo_stack.remove(0);
            }
            self.restore_editor_snapshot(next, ctx);
        }
    }

    fn copy_selected_or_hovered_item(&mut self) {
        // 1) Hovered timeline item takes highest priority
        let picked = match self.hovered_timeline_item {
            Some(HoveredTimelineItem::Overlay(id)) => self
                .overlays
                .iter()
                .find(|o| o.id == id)
                .cloned()
                .map(ClipboardItem::Overlay),
            Some(HoveredTimelineItem::ExternalAudio(id)) => self
                .external_audios
                .iter()
                .find(|a| a.id == id)
                .cloned()
                .map(ClipboardItem::ExternalAudio),
            Some(HoveredTimelineItem::Effect(id)) => self
                .effects
                .iter()
                .find(|e| e.id == id)
                .cloned()
                .map(ClipboardItem::Effect),
            Some(HoveredTimelineItem::MuteRegion(id)) => self
                .source_audio
                .mute_regions
                .iter()
                .find(|m| m.id == id)
                .cloned()
                .map(ClipboardItem::MuteRegion),
            Some(HoveredTimelineItem::TimedText(TimedTextTarget::ExtraFree(id))) => self
                .caption
                .extra_free_texts
                .iter()
                .find(|t| t.id == id)
                .cloned()
                .map(ClipboardItem::FreeText),
            _ => None,
        };

        // 2) Otherwise copy active item based on current tab / selection
        let item = picked.or_else(|| match self.side_tab {
            SideTab::Images => self
                .selected_overlay_id
                .and_then(|id| self.overlays.iter().find(|o| o.id == id).cloned())
                .map(ClipboardItem::Overlay),
            SideTab::Effects => self
                .selected_effect_id
                .and_then(|id| self.effects.iter().find(|e| e.id == id).cloned())
                .map(ClipboardItem::Effect),
            SideTab::Text => {
                if self.selected_free_text_id > 0 {
                    self.caption
                        .extra_free_texts
                        .iter()
                        .find(|t| t.id == self.selected_free_text_id)
                        .cloned()
                        .map(ClipboardItem::FreeText)
                } else if !self.caption.free_text.trim().is_empty() {
                    Some(ClipboardItem::FreeText(FloatingTextItem {
                        id: 0,
                        text: self.caption.free_text.clone(),
                        pos_x: self.caption.pos_x,
                        pos_y: self.caption.pos_y,
                        size_scale: self.caption.size_scale,
                        rotation_deg: self.caption.free_rotation_deg,
                        opacity: self.caption.free_primary_opacity,
                        text_color: self.caption.free_text_color,
                        enabled: true,
                        style: self.caption.style,
                        timed: self.caption.free_primary_timed,
                        start_secs: self.caption.free_primary_start_secs,
                        end_secs: self.caption.free_primary_end_secs,
                        keyframes: self.caption.free_primary_keyframes.clone(),
                        fade_in_secs: self.caption.free_primary_fade_in_secs,
                        fade_out_secs: self.caption.free_primary_fade_out_secs,
                    }))
                } else {
                    None
                }
            }
            SideTab::Export => self
                .selected_audio_id
                .and_then(|id| self.external_audios.iter().find(|a| a.id == id).cloned())
                .map(ClipboardItem::ExternalAudio)
                .or_else(|| {
                    self.selected_overlay_id
                        .and_then(|id| self.overlays.iter().find(|o| o.id == id).cloned())
                        .map(ClipboardItem::Overlay)
                }),
        });

        if let Some(clip) = item {
            let desc = match &clip {
                ClipboardItem::Overlay(o) => format!("Copied overlay '{}'", o.name),
                ClipboardItem::ExternalAudio(a) => format!("Copied audio '{}'", a.name),
                ClipboardItem::Effect(e) => format!("Copied effect '{}'", e.kind.label()),
                ClipboardItem::FreeText(t) => {
                    format!("Copied text '{}'", truncate_middle(t.text.trim(), 16))
                }
                ClipboardItem::MuteRegion(_) => "Copied mute section".to_string(),
            };
            self.clipboard = Some(clip);
            self.banner = BannerState::Success(desc);
        }
    }

    fn paste_clipboard_item(&mut self, ctx: &egui::Context) {
        let Some(clip) = self.clipboard.clone() else {
            return;
        };
        if !self.player.has_media() {
            return;
        }
        self.push_undo_now();
        let dur = self.player.duration_secs().max(0.1);
        let play_pos = self.player.position_secs().clamp(0.0, dur);

        match clip {
            ClipboardItem::Overlay(mut ov) => {
                let id = self.next_overlay_id;
                self.next_overlay_id += 1;
                ov.id = id;
                ov.pos_x = (ov.pos_x + 0.04).clamp(0.05, 0.95);
                ov.pos_y = (ov.pos_y + 0.04).clamp(0.05, 0.95);
                let cimg = ColorImage::from_rgba_unmultiplied(
                    [ov.image.width() as usize, ov.image.height() as usize],
                    ov.image.as_raw(),
                );
                let tex = ctx.load_texture(format!("overlay_tex_{id}"), cimg, TextureOptions::LINEAR);
                self.overlay_textures.insert(id, tex);
                self.overlays.push(ov);
                self.images_enabled = true;
                self.selected_overlay_id = Some(id);
                self.side_tab = SideTab::Images;
                self.refresh_selected_overlay_time_inputs(true);
                self.sync_external_audios_to_player(ctx);
            }
            ClipboardItem::ExternalAudio(mut aud) => {
                let id = self.next_audio_id;
                self.next_audio_id += 1;
                let (s, e) =
                    aud.resolved_timeline_span(self.trim_start_secs, self.trim_end_secs, dur);
                let span = (e - s).max(0.1);
                aud.id = id;
                aud.play_at_secs = Some(play_pos.min((dur - 0.05).max(0.0)));
                aud.end_at_secs = Some((play_pos + span).min(dur));
                self.external_audios.push(aud);
                self.selected_audio_id = Some(id);
                self.refresh_selected_audio_inputs(true);
                self.sync_external_audios_to_player(ctx);
            }
            ClipboardItem::Effect(mut fx) => {
                let id = self.next_effect_id;
                self.next_effect_id += 1;
                let span = (fx.end_secs - fx.start_secs).max(0.1);
                fx.id = id;
                fx.start_secs = play_pos.min((dur - 0.05).max(0.0));
                fx.end_secs = (fx.start_secs + span).min(dur);
                self.effects.push(fx);
                self.selected_effect_id = Some(id);
                self.side_tab = SideTab::Effects;
            }
            ClipboardItem::FreeText(mut ft) => {
                let id = self.next_free_text_id;
                self.next_free_text_id += 1;
                ft.id = id;
                ft.pos_x = (ft.pos_x + 0.04).clamp(0.05, 0.95);
                ft.pos_y = (ft.pos_y + 0.04).clamp(0.05, 0.95);
                if self.caption.mode == CaptionMode::Off {
                    self.caption.switch_mode(CaptionMode::OnContent);
                }
                self.caption.free_enabled = true;
                self.caption.extra_free_texts.push(ft);
                self.selected_free_text_id = id;
                self.side_tab = SideTab::Text;
            }
            ClipboardItem::MuteRegion(mut mr) => {
                let id = self.next_mute_region_id;
                self.next_mute_region_id += 1;
                let span = (mr.end_secs - mr.start_secs).max(0.1);
                mr.id = id;
                mr.start_secs = play_pos.min((dur - 0.05).max(0.0));
                mr.end_secs = (mr.start_secs + span).min(dur);
                self.source_audio.mute_regions.push(mr);
                self.selected_mute_region_id = Some(id);
                self.sync_source_audio_to_player(ctx);
            }
        }
    }

    /// Shift all other timeline members belonging to the same group (or active group selection)
    /// by `delta_secs` so grouped items move together in lockstep!
    fn shift_grouped_peers(
        &mut self,
        primary: TimelineGroupMember,
        delta_secs: f64,
        duration: f64,
    ) -> (bool, bool) {
        if delta_secs.abs() < 1e-6 {
            return (false, false);
        }
        let peers: Vec<TimelineGroupMember> = if let Some(&gid) = self.timeline_groups.get(&primary)
        {
            self.timeline_groups
                .iter()
                .filter_map(|(&m, &g)| (g == gid && m != primary).then_some(m))
                .collect()
        } else if self.group_mode && self.group_selection.contains(&primary) {
            self.group_selection
                .iter()
                .copied()
                .filter(|&m| m != primary)
                .collect()
        } else {
            return (false, false);
        };

        let clip_e = if self.trim_end_secs > self.trim_start_secs {
            self.trim_end_secs
        } else {
            duration
        };
        let mut ext_dirty = false;
        let mut src_dirty = false;
        for member in peers {
            match member {
                TimelineGroupMember::Audio(id) => {
                    if let Some(a) = self.external_audios.iter_mut().find(|x| x.id == id) {
                        let (s, e) =
                            a.resolved_timeline_span(self.trim_start_secs, self.trim_end_secs, duration);
                        let span = (e - s).max(0.05);
                        let ns = (s + delta_secs).clamp(0.0, (duration - span).max(0.0));
                        a.play_at_secs = Some(ns);
                        a.end_at_secs = Some((ns + span).min(duration));
                        ext_dirty = true;
                    }
                }
                TimelineGroupMember::Overlay(id) => {
                    if let Some(ov) = self.overlays.iter_mut().find(|x| x.id == id) {
                        let s = ov.start_secs.unwrap_or(self.trim_start_secs);
                        let e = ov.end_secs.unwrap_or(clip_e);
                        let span = (e - s).max(0.05);
                        let ns = (s + delta_secs).clamp(0.0, (duration - span).max(0.0));
                        ov.start_secs = Some(ns);
                        ov.end_secs = Some((ns + span).min(duration));
                        ext_dirty = true;
                    }
                }
                TimelineGroupMember::Effect(id) => {
                    if let Some(fx) = self.effects.iter_mut().find(|x| x.id == id) {
                        let span = (fx.end_secs - fx.start_secs).max(0.05);
                        let ns = (fx.start_secs + delta_secs).clamp(0.0, (duration - span).max(0.0));
                        fx.start_secs = ns;
                        fx.end_secs = (ns + span).min(duration);
                    }
                }
                TimelineGroupMember::MuteRegion(id) => {
                    if let Some(m) = self.source_audio.mute_regions.iter_mut().find(|x| x.id == id) {
                        let span = (m.end_secs - m.start_secs).max(0.05);
                        let ns = (m.start_secs + delta_secs).clamp(0.0, (duration - span).max(0.0));
                        m.start_secs = ns;
                        m.end_secs = (ns + span).min(duration);
                        src_dirty = true;
                    }
                }
                TimelineGroupMember::TimedText(target) => match target {
                    TimedTextTarget::TopBottom => {
                        let s = self
                            .caption
                            .top_bottom_start_secs
                            .unwrap_or(self.trim_start_secs);
                        let e = self.caption.top_bottom_end_secs.unwrap_or(clip_e);
                        let span = (e - s).max(0.05);
                        let ns = (s + delta_secs).clamp(0.0, (duration - span).max(0.0));
                        self.caption.top_bottom_start_secs = Some(ns);
                        self.caption.top_bottom_end_secs = Some((ns + span).min(duration));
                    }
                    TimedTextTarget::FreePrimary => {
                        let s = self
                            .caption
                            .free_primary_start_secs
                            .unwrap_or(self.trim_start_secs);
                        let e = self.caption.free_primary_end_secs.unwrap_or(clip_e);
                        let span = (e - s).max(0.05);
                        let ns = (s + delta_secs).clamp(0.0, (duration - span).max(0.0));
                        self.caption.free_primary_start_secs = Some(ns);
                        self.caption.free_primary_end_secs = Some((ns + span).min(duration));
                    }
                    TimedTextTarget::ExtraFree(id) => {
                        if let Some(it) = self
                            .caption
                            .extra_free_texts
                            .iter_mut()
                            .find(|x| x.id == id)
                        {
                            let s = it.start_secs.unwrap_or(self.trim_start_secs);
                            let e = it.end_secs.unwrap_or(clip_e);
                            let span = (e - s).max(0.05);
                            let ns = (s + delta_secs).clamp(0.0, (duration - span).max(0.0));
                            it.start_secs = Some(ns);
                            it.end_secs = Some((ns + span).min(duration));
                        }
                    }
                },
            }
        }
        (ext_dirty, src_dirty)
    }

    fn handle_shortcuts_and_drops(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            let paths: Vec<PathBuf> = dropped.into_iter().filter_map(|f| f.path).collect();
            if !paths.is_empty() {
                if paths.len() == 1 && paths[0].is_dir() {
                    if self.player.is_playing() {
                        self.player.pause();
                    }
                    self.app_mode = AppMode::BatchCrawler;
                    self.batch_root_input = paths[0].display().to_string();
                    self.trigger_batch_scan();
                    return;
                }
                if self.app_mode == AppMode::BatchCrawler {
                    if let Some(parent) = paths[0].parent() {
                        self.batch_root_input = parent.display().to_string();
                        self.trigger_batch_scan();
                    }
                    return;
                }
                if self.app_mode == AppMode::Combine {
                    let files: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
                    if !files.is_empty() {
                        self.add_combine_paths(files);
                    }
                    return;
                }
                let has_loaded_source = self.player.has_media()
                    || !self.segments.is_empty()
                    || self.active_load.is_some();
                let file_paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
                match classify_single_clip_drop(has_loaded_source, &file_paths) {
                    SingleClipDropAction::AddMedia { overlays, audios } => {
                        if !overlays.is_empty() {
                            self.add_image_overlay_paths(overlays, ctx);
                        }
                        if !audios.is_empty() {
                            self.add_external_audio_paths(audios, ctx);
                        }
                    }
                    SingleClipDropAction::LoadInitialSource(first) => {
                        let path_str = first.display().to_string();
                        self.source_input = path_str.clone();
                        self.trigger_load(path_str, ctx);
                    }
                    SingleClipDropAction::Unsupported => {
                        if has_loaded_source && !file_paths.is_empty() {
                            self.banner = BannerState::Error(
                                "Unsupported dropped file type. Use Browse in the Source bar to replace the source clip.".to_string(),
                            );
                        }
                    }
                }
            }
        }

        let open_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O));
        if open_pressed {
            match self.app_mode {
                AppMode::SingleClip => self.open_file_picker(ctx),
                AppMode::BatchCrawler => self.open_batch_root_picker(ctx),
                AppMode::Combine => self.open_combine_file_picker(ctx),
            }
        }

        let focus_bar = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::L));
        if focus_bar {
            self.focus_source_next_frame = true;
        }

        if self.app_mode != AppMode::SingleClip {
            return;
        }

        // Undo / Redo (Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z) and Copy / Paste (Ctrl+C / Ctrl+V)
        if !ctx.wants_keyboard_input() && !self.is_exporting() {
            let redo_pressed = ctx.input_mut(|i| {
                i.consume_key(Modifiers::COMMAND, Key::Y)
                    || i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
            });
            let undo_pressed =
                !redo_pressed && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
            if undo_pressed {
                self.perform_undo(ctx);
            } else if redo_pressed {
                self.perform_redo(ctx);
            }

            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::C)) {
                self.copy_selected_or_hovered_item();
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::V)) {
                self.paste_clipboard_item(ctx);
            }
        }

        // Remove hovered timeline item or selected image overlay with Backspace or Delete (when not typing)
        if !ctx.wants_keyboard_input() && !self.is_exporting() {
            let can_del_hover = self.hovered_timeline_item.is_some();
            let can_del_overlay =
                self.side_tab == SideTab::Images && self.selected_overlay_id.is_some();
            if can_del_hover || can_del_overlay {
                let del_pressed = ctx.input_mut(|i| {
                    i.consume_key(Modifiers::NONE, Key::Backspace)
                        || i.consume_key(Modifiers::NONE, Key::Delete)
                });
                if del_pressed {
                    if let Some(hovered) = self.hovered_timeline_item {
                        self.delete_hovered_timeline_item(hovered, ctx);
                    } else if can_del_overlay {
                        self.remove_selected_overlay(ctx);
                    }
                }
            }
        }

        // Playback & trim shortcuts (disabled while typing inside any text input)
        if !ctx.wants_keyboard_input() && self.player.has_media() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) {
                self.toggle_play_pause_in_clip(ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Comma)) {
                self.player.step_frames(-1, ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Period)) {
                self.player.step_frames(1, ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowLeft)) {
                self.player.seek_relative(-5.0, ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowRight)) {
                self.player.seek_relative(5.0, ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::M)) {
                self.player.toggle_mute();
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::I)) {
                let pos = self.player.position_secs();
                self.set_trim_start(pos);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::O)) {
                let pos = self.player.position_secs();
                self.set_trim_end(pos);
            }
        }
    }

    fn render_top_panel(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("source_panel")
            .frame(
                Frame::new()
                    .fill(theme::BG_VOID)
                    .inner_margin(Margin::symmetric(14, 10)),
            )
            .show(ctx, |ui| {
                let card_resp = theme::deck_frame()
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        // Branded CLIPATRON9000 header strip + top mode menu
                        ui.horizontal(|ui| {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                            theme::paint_wireframe_scissors_icon(ui.painter(), icon_rect);
                            ui.add_space(2.0);
                            ui.label(
                                RichText::new("CLIPATRON")
                                    .monospace()
                                    .strong()
                                    .size(14.5)
                                    .color(theme::TEXT_PRIMARY),
                            );
                            Frame::new()
                                .fill(theme::VIOLET_DIM_BG)
                                .stroke(Stroke::new(1.0_f32, theme::VIOLET))
                                .corner_radius(CornerRadius::same(3))
                                .inner_margin(Margin::symmetric(5, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("9000")
                                            .monospace()
                                            .strong()
                                            .size(12.0)
                                            .color(theme::CYAN_BRIGHT),
                                    );
                                });

                            ui.add_space(10.0);
                            ui.separator();
                            ui.add_space(6.0);

                            // Mode switcher: Clip Editor (default) | Batch Crawler | Combine
                            let switching_disabled = self.is_exporting();
                            ui.add_enabled_ui(!switching_disabled, |ui| {
                                let single_active = self.app_mode == AppMode::SingleClip;
                                let batch_active = self.app_mode == AppMode::BatchCrawler;
                                let combine_active = self.app_mode == AppMode::Combine;

                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Clip Editor").strong().size(12.0).color(
                                                if single_active {
                                                    Color32::WHITE
                                                } else {
                                                    theme::TEXT_SECONDARY
                                                },
                                            ),
                                        )
                                        .fill(if single_active {
                                            theme::CYAN_FILL
                                        } else {
                                            theme::BG_BTN_IDLE
                                        })
                                        .stroke(if single_active {
                                            Stroke::new(1.2_f32, theme::CYAN)
                                        } else {
                                            Stroke::new(1.0_f32, theme::BORDER_WELL)
                                        })
                                        .min_size(Vec2::new(98.0, 24.0)),
                                    )
                                    .on_hover_text("Single video / GIF trimmer & editor (default)")
                                    .clicked()
                                {
                                    self.app_mode = AppMode::SingleClip;
                                }

                                let batch_label = if !self.batch_items.is_empty() {
                                    format!("Batch Crawler ({})", self.batch_items.len())
                                } else {
                                    "Batch Crawler".to_string()
                                };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(batch_label).strong().size(12.0).color(
                                                if batch_active {
                                                    Color32::WHITE
                                                } else {
                                                    theme::TEXT_SECONDARY
                                                },
                                            ),
                                        )
                                        .fill(if batch_active {
                                            theme::CYAN_FILL
                                        } else {
                                            theme::BG_BTN_IDLE
                                        })
                                        .stroke(if batch_active {
                                            Stroke::new(1.2_f32, theme::CYAN)
                                        } else {
                                            Stroke::new(1.0_f32, theme::BORDER_WELL)
                                        })
                                        .min_size(Vec2::new(118.0, 24.0)),
                                    )
                                    .on_hover_text("Crawl subdirectories for videos, animated images, and image sequences to batch-convert")
                                    .clicked()
                                {
                                    if self.player.is_playing() {
                                        self.player.pause();
                                    }
                                    self.app_mode = AppMode::BatchCrawler;
                                }

                                let combine_label = if !self.combine_items.is_empty() {
                                    format!("Combine ({})", self.combine_items.len())
                                } else {
                                    "Combine".to_string()
                                };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(combine_label).strong().size(12.0).color(
                                                if combine_active {
                                                    Color32::WHITE
                                                } else {
                                                    theme::TEXT_SECONDARY
                                                },
                                            ),
                                        )
                                        .fill(if combine_active {
                                            theme::CYAN_FILL
                                        } else {
                                            theme::BG_BTN_IDLE
                                        })
                                        .stroke(if combine_active {
                                            Stroke::new(1.2_f32, theme::CYAN)
                                        } else {
                                            Stroke::new(1.0_f32, theme::BORDER_WELL)
                                        })
                                        .min_size(Vec2::new(96.0, 24.0)),
                                    )
                                    .on_hover_text("Combine images & GIFs side-by-side, stacked, or on top of each other with flip/mirror & loop sync")
                                    .clicked()
                                {
                                    if self.player.is_playing() {
                                        self.player.pause();
                                    }
                                    self.combine_last_tick = Some(Instant::now());
                                    self.app_mode = AppMode::Combine;
                                }
                            });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                // Global Output Directory selector button
                                let has_out_dir = self.global_output_dir.is_some();
                                let out_dir_label = match &self.global_output_dir {
                                    Some(p) => {
                                        let short = p
                                            .file_name()
                                            .map(|n| n.to_string_lossy().into_owned())
                                            .filter(|s| !s.is_empty())
                                            .unwrap_or_else(|| p.display().to_string());
                                        format!("Output Dir: {}", truncate_middle(&short, 18))
                                    }
                                    None => "Output Dir...".to_string(),
                                };
                                let out_btn = ui.add(
                                    egui::Button::new(
                                        RichText::new(out_dir_label)
                                            .monospace()
                                            .size(11.0)
                                            .color(if has_out_dir {
                                                theme::EMERALD_BRIGHT
                                            } else {
                                                theme::TEXT_SECONDARY
                                            }),
                                    )
                                    .fill(if has_out_dir {
                                        theme::EMERALD_FILL
                                    } else {
                                        theme::BG_BTN_IDLE
                                    })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if has_out_dir {
                                            theme::EMERALD
                                        } else {
                                            theme::BORDER_WELL
                                        },
                                    ))
                                    .min_size(Vec2::new(104.0, 24.0)),
                                );
                                let out_hover = match &self.global_output_dir {
                                    Some(p) => format!(
                                        "Global Output Directory: {}\nClick to change, clear, or toggle auto-save",
                                        p.display()
                                    ),
                                    None => "Set a global default output directory for all modes".to_string(),
                                };
                                if out_btn.on_hover_text(out_hover).clicked() {
                                    self.show_output_dir_window = !self.show_output_dir_window;
                                }

                                ui.add_space(6.0);

                                if self.is_exporting() {
                                    ui.label(
                                        RichText::new("Exporting...")
                                            .size(11.0)
                                            .color(theme::AMBER),
                                    );
                                } else if self.is_loading() {
                                    ui.label(
                                        RichText::new("Loading...")
                                            .size(11.0)
                                            .color(theme::CYAN),
                                    );
                                }
                            });
                        });

                        ui.add_space(6.0);

                        // Mode-specific top input bar
                        match self.app_mode {
                            AppMode::SingleClip => {
                                // Source input row
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Source")
                                            .strong()
                                            .color(theme::CYAN),
                                    );

                                    let busy = self.is_loading() || self.is_exporting();
                                    let has_clips = !self.segments.is_empty();
                                    let browse_width = 86.0;
                                    let add_clip_width = 92.0;
                                    let append_width = if has_clips { 74.0 } else { 0.0 };
                                    let action_width = 78.0;
                                    let extra_gap = if has_clips { 34.0 } else { 26.0 };
                                    let input_width = (ui.available_width()
                                        - browse_width
                                        - add_clip_width
                                        - append_width
                                        - action_width
                                        - extra_gap)
                                        .max(150.0);

                                    let input_id = Id::new("source_url_or_path_input");
                                    let response = ui.add_enabled(
                                        !busy,
                                        egui::TextEdit::singleline(&mut self.source_input)
                                            .id(input_id)
                                            .desired_width(input_width)
                                            .hint_text("Paste a video, GIF, or image URL/path..."),
                                    );

                                    if self.focus_source_next_frame {
                                        response.request_focus();
                                        self.focus_source_next_frame = false;
                                    }

                                    if response.lost_focus()
                                        && ui.input(|i| i.key_pressed(Key::Enter))
                                    {
                                        let src = self.source_input.clone();
                                        self.trigger_load(src, ctx);
                                    }

                                    let browse_btn = ui.add_enabled(
                                        !busy && self.file_dialog_rx.is_none(),
                                        egui::Button::new("Browse...")
                                            .min_size(Vec2::new(browse_width, 28.0)),
                                    );
                                    if browse_btn
                                        .on_hover_text("Load a video, GIF, or image (Ctrl+O)")
                                        .clicked()
                                    {
                                        self.open_file_picker(ctx);
                                    }

                                    let add_clip_btn = ui.add_enabled(
                                        !busy && self.add_clips_dialog_rx.is_none(),
                                        egui::Button::new(
                                            RichText::new("+ Add Clip...")
                                                .color(theme::CYAN_BRIGHT),
                                        )
                                        .fill(theme::CYAN_DIM_BG)
                                        .stroke(Stroke::new(1.0_f32, theme::CYAN))
                                        .min_size(Vec2::new(add_clip_width, 28.0)),
                                    );
                                    if add_clip_btn
                                        .on_hover_text(
                                            "Append one or more videos, GIFs, or images to play right after the current clip(s)",
                                        )
                                        .clicked()
                                    {
                                        self.open_add_clips_picker(ctx);
                                    }

                                    if self.is_loading() {
                                        let cancel_btn = ui.add(
                                            egui::Button::new(
                                                RichText::new("Cancel")
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(theme::CRIMSON_FILL)
                                            .stroke(Stroke::new(1.0_f32, theme::CRIMSON))
                                            .min_size(Vec2::new(action_width, 28.0)),
                                        );
                                        if cancel_btn.clicked() {
                                            self.cancel_load();
                                        }
                                    } else {
                                        if has_clips {
                                            let append_btn = ui.add_enabled(
                                                !self.is_exporting(),
                                                egui::Button::new(
                                                    RichText::new("+ Add")
                                                        .strong()
                                                        .color(Color32::WHITE),
                                                )
                                                .fill(theme::VIOLET_DIM_BG)
                                                .stroke(Stroke::new(1.0_f32, theme::VIOLET))
                                                .min_size(Vec2::new(append_width, 28.0)),
                                            );
                                            if append_btn
                                                .on_hover_text(
                                                    "Append the URL or file path in Source to the end of the sequence",
                                                )
                                                .clicked()
                                            {
                                                let src = self.source_input.clone();
                                                self.trigger_append_load(src, ctx);
                                            }
                                        }
                                        let load_btn = ui.add_enabled(
                                            !self.is_exporting(),
                                            egui::Button::new(
                                                RichText::new("Load")
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(theme::CYAN_FILL)
                                            .stroke(Stroke::new(1.0_f32, theme::CYAN))
                                            .min_size(Vec2::new(action_width, 28.0)),
                                        );
                                        if load_btn
                                            .on_hover_text("Load source (replaces current clip sequence)")
                                            .clicked()
                                        {
                                            let src = self.source_input.clone();
                                            self.trigger_load(src, ctx);
                                        }
                                    }
                                });
                            }
                            AppMode::BatchCrawler => {
                                // Root folder crawler input row
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Folder")
                                            .strong()
                                            .color(theme::CYAN),
                                    );

                                    let busy = self.is_batch_running();
                                    let browse_width = 122.0;
                                    let action_width = 88.0;
                                    let input_width =
                                        (ui.available_width() - browse_width - action_width - 20.0)
                                            .max(180.0);

                                    let input_id = Id::new("batch_root_folder_input");
                                    let response = ui.add_enabled(
                                        !busy,
                                        egui::TextEdit::singleline(&mut self.batch_root_input)
                                            .id(input_id)
                                            .desired_width(input_width)
                                            .hint_text("Choose or paste a root folder to crawl all subdirectories (or drop a folder here)..."),
                                    );

                                    if self.focus_source_next_frame {
                                        response.request_focus();
                                        self.focus_source_next_frame = false;
                                    }

                                    if response.lost_focus()
                                        && ui.input(|i| i.key_pressed(Key::Enter))
                                    {
                                        self.trigger_batch_scan();
                                    }

                                    let browse_btn = ui.add_enabled(
                                        !busy && self.batch_root_dialog_rx.is_none(),
                                        egui::Button::new("Browse Folder...")
                                            .min_size(Vec2::new(browse_width, 28.0)),
                                    );
                                    if browse_btn
                                        .on_hover_text("Pick a root folder to recursively crawl (Ctrl+O)")
                                        .clicked()
                                    {
                                        self.open_batch_root_picker(ctx);
                                    }

                                    let scan_btn = ui.add_enabled(
                                        !busy,
                                        egui::Button::new(
                                            RichText::new("Scan").strong().color(Color32::WHITE),
                                        )
                                        .fill(theme::CYAN_FILL)
                                        .stroke(Stroke::new(1.0_f32, theme::CYAN))
                                        .min_size(Vec2::new(action_width, 28.0)),
                                    );
                                    if scan_btn.clicked() {
                                        self.trigger_batch_scan();
                                    }
                                });
                            }
                            AppMode::Combine => {
                                ui.horizontal(|ui| {
                                    let busy = self.is_exporting();
                                    if ui
                                        .add_enabled(
                                            !busy && self.combine_dialog_rx.is_none(),
                                            egui::Button::new(
                                                RichText::new("+ Add Images / GIFs...")
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(theme::CYAN_FILL)
                                            .stroke(Stroke::new(1.0_f32, theme::CYAN))
                                            .min_size(Vec2::new(160.0, 28.0)),
                                        )
                                        .on_hover_text(
                                            "Pick images, GIFs, WebPs, or clips to combine (Ctrl+O or drag & drop)",
                                        )
                                        .clicked()
                                    {
                                        self.open_combine_file_picker(ctx);
                                    }

                                    ui.separator();
                                    ui.label(
                                        RichText::new("Layout")
                                            .size(11.5)
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                    ui.add_enabled_ui(!busy, |ui| {
                                        for lay in CombineLayout::ALL {
                                            if ui
                                                .selectable_value(
                                                    &mut self.combine_layout,
                                                    lay,
                                                    lay.label(),
                                                )
                                                .changed()
                                            {
                                                self.combine_last_render_key = 0;
                                            }
                                        }
                                    });

                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if !self.combine_items.is_empty()
                                            && ui
                                                .add_enabled(
                                                    !busy,
                                                    egui::Button::new("Clear All")
                                                        .min_size(Vec2::new(76.0, 26.0)),
                                                )
                                                .clicked()
                                        {
                                            self.combine_items.clear();
                                            self.combine_selected_id = None;
                                            self.combine_preview_tex = None;
                                            self.combine_last_render_key = 0;
                                        }
                                    });
                                });
                            }
                        }
                    });

                theme::paint_top_glow_line(
                    ui.painter(),
                    card_resp.response.rect,
                    theme::CYAN,
                    theme::VIOLET,
                );

                // Inline banner (loading / success / error)
                match &self.banner {
                    BannerState::Hidden => {}
                    BannerState::Loading { message, progress } => {
                        ui.add_space(7.0);
                        Frame::new()
                            .fill(theme::CYAN_DIM_BG)
                            .stroke(Stroke::new(1.0_f32, theme::CYAN))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(Margin::symmetric(12, 7))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(
                                        RichText::new(message)
                                            .color(theme::CYAN_BRIGHT),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if let Some(p) = progress {
                                            ui.add(
                                                ProgressBar::new(*p)
                                                    .fill(theme::CYAN)
                                                    .desired_width(200.0)
                                                    .desired_height(12.0),
                                            );
                                        }
                                    });
                                });
                            });
                    }
                    BannerState::Success(msg) => {
                        let text = msg.clone();
                        let mut dismiss = false;
                        ui.add_space(7.0);
                        Frame::new()
                            .fill(theme::EMERALD_FILL)
                            .stroke(Stroke::new(1.0_f32, theme::EMERALD))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(Margin::symmetric(12, 7))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(text)
                                            .color(theme::EMERALD_BRIGHT),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("Dismiss").clicked() {
                                            dismiss = true;
                                        }
                                    });
                                });
                            });
                        if dismiss {
                            self.banner = BannerState::Hidden;
                        }
                    }
                    BannerState::Error(err) => {
                        let err_text = err.clone();
                        let mut dismiss = false;
                        ui.add_space(7.0);
                        Frame::new()
                            .fill(theme::CRIMSON_BG)
                            .stroke(Stroke::new(1.0_f32, theme::CRIMSON))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(Margin::symmetric(12, 7))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(err_text)
                                            .color(theme::CRIMSON_TEXT),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("Dismiss").clicked() {
                                            dismiss = true;
                                        }
                                    });
                                });
                            });
                        if dismiss {
                            self.banner = BannerState::Hidden;
                        }
                    }
                }
            });
    }

    fn render_export_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("export_panel")
            .resizable(true)
            .default_width(316.0)
            .min_width(280.0)
            .max_width(430.0)
            .frame(
                Frame::new()
                    .fill(theme::BG_VOID)
                    .inner_margin(Margin {
                        left: 0,
                        right: 14,
                        top: 0,
                        bottom: 0,
                    }),
            )
            .show(ctx, |ui| {
                let panel_resp = theme::deck_frame()
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            let has_media = self.player.has_media();
                            let exporting = self.is_exporting();

                            // ---- TRIM RANGE ----
                            ui.label(theme::section_heading("CLIP RANGE"));
                            ui.add_space(6.0);

                            // Start row
                            ui.horizontal(|ui| {
                                ui.add_sized([46.0, 22.0], egui::Label::new("Start"));
                                let mut edit = egui::TextEdit::singleline(&mut self.trim_start_input)
                                    .desired_width(108.0)
                                    .font(egui::TextStyle::Monospace)
                                    .hint_text("00:00.000");
                                if !self.trim_start_valid {
                                    edit = edit.text_color(Color32::from_rgb(248, 130, 138));
                                }
                                let resp = ui.add_enabled(has_media && !exporting, edit);
                                if resp.changed() {
                                    self.sync_trim_start_from_text(false);
                                }
                                if resp.lost_focus() {
                                    self.sync_trim_start_from_text(true);
                                }

                                if ui
                                    .add_enabled(has_media && !exporting, egui::Button::new("Set"))
                                    .on_hover_text("Set Start to current playback time (I)")
                                    .clicked()
                                {
                                    let pos = self.player.position_secs();
                                    self.set_trim_start(pos);
                                }
                                if ui
                                    .add_enabled(has_media && self.trim_start_valid, egui::Button::new("Go"))
                                    .on_hover_text("Jump player to Start timestamp")
                                    .clicked()
                                {
                                    self.player.seek_to(self.trim_start_secs, ctx);
                                }
                            });

                            ui.add_space(4.0);

                            // Finish row
                            ui.horizontal(|ui| {
                                ui.add_sized([46.0, 22.0], egui::Label::new("Finish"));
                                let mut edit = egui::TextEdit::singleline(&mut self.trim_end_input)
                                    .desired_width(108.0)
                                    .font(egui::TextStyle::Monospace)
                                    .hint_text("00:00.000");
                                if !self.trim_end_valid {
                                    edit = edit.text_color(Color32::from_rgb(248, 130, 138));
                                }
                                let resp = ui.add_enabled(has_media && !exporting, edit);
                                if resp.changed() {
                                    self.sync_trim_end_from_text(false);
                                }
                                if resp.lost_focus() {
                                    self.sync_trim_end_from_text(true);
                                }

                                if ui
                                    .add_enabled(has_media && !exporting, egui::Button::new("Set"))
                                    .on_hover_text("Set Finish to current playback time (O)")
                                    .clicked()
                                {
                                    let pos = self.player.position_secs();
                                    self.set_trim_end(pos);
                                }
                                if ui
                                    .add_enabled(has_media && self.trim_end_valid, egui::Button::new("Go"))
                                    .on_hover_text("Jump player to Finish timestamp")
                                    .clicked()
                                {
                                    self.player.seek_to(self.trim_end_secs, ctx);
                                }
                            });

                            ui.add_space(6.0);

                            let clip_len = (self.trim_end_secs - self.trim_start_secs).max(0.0);
                            let speed_val = self.parsed_speed().unwrap_or(1.0);
                            let out_len = clip_len / speed_val;

                            ui.horizontal(|ui| {
                                let len_text = if (speed_val - 1.0).abs() > 0.001 && clip_len > 0.0 {
                                    format!(
                                        "Clip: {} → {}",
                                        format_timestamp(clip_len, true),
                                        format_timestamp(out_len, true)
                                    )
                                } else {
                                    format!("Clip: {}", format_timestamp(clip_len, true))
                                };
                                ui.label(
                                    RichText::new(len_text)
                                        .monospace()
                                        .size(11.5)
                                        .color(Color32::from_rgb(154, 163, 178)),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add_enabled(
                                            has_media && !exporting,
                                            egui::Button::new("Reset").small(),
                                        )
                                        .on_hover_text("Reset range to full video")
                                        .clicked()
                                    {
                                        self.reset_trim();
                                    }
                                });
                            });

                            if has_media && (!self.trim_start_valid || !self.trim_end_valid) {
                                ui.label(
                                    RichText::new("Use MM:SS.mmm, HH:MM:SS.mmm, or seconds")
                                        .size(11.0)
                                        .color(Color32::from_rgb(248, 150, 156)),
                                );
                            } else if has_media && self.trim_end_secs <= self.trim_start_secs {
                                ui.label(
                                    RichText::new("Finish must be after Start")
                                        .size(11.0)
                                        .color(Color32::from_rgb(248, 150, 156)),
                                );
                            }

                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);

                            // ---- MODE TABS: EXPORT | TEXT | IMAGES | EFFECTS ----
                            ui.horizontal(|ui| {
                                let tab_w = ((ui.available_width() - 22.0) / 4.0).max(56.0);
                                let export_selected = self.side_tab == SideTab::Export;
                                let text_selected = self.side_tab == SideTab::Text;
                                let images_selected = self.side_tab == SideTab::Images;
                                let effects_selected = self.side_tab == SideTab::Effects;
                                let text_on = self.caption.is_enabled();
                                let active_img_count = if self.images_enabled {
                                    self.overlays.iter().filter(|o| o.enabled).count()
                                } else {
                                    0
                                };
                                let images_on = active_img_count > 0;
                                let images_label = if active_img_count > 0 {
                                    format!("Img({active_img_count})")
                                } else {
                                    "Images".to_string()
                                };
                                let active_fx_count =
                                    self.effects.iter().filter(|e| e.enabled).count();
                                let fx_on = active_fx_count > 0;
                                let fx_label = if active_fx_count > 0 {
                                    format!("FX({active_fx_count})")
                                } else {
                                    "Effects".to_string()
                                };

                                // Export tab
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Export").strong().color(if export_selected {
                                                Color32::WHITE
                                            } else {
                                                theme::TEXT_SECONDARY
                                            }),
                                        )
                                        .fill(if export_selected {
                                            theme::CYAN_FILL
                                        } else {
                                            theme::BG_BTN_IDLE
                                        })
                                        .stroke(if export_selected {
                                            Stroke::new(1.3_f32, theme::CYAN)
                                        } else {
                                            Stroke::new(1.0_f32, theme::BORDER_WELL)
                                        })
                                        .min_size(Vec2::new(tab_w, 28.0)),
                                    )
                                    .clicked()
                                {
                                    self.side_tab = SideTab::Export;
                                }

                                // Text tab (highlighted emerald when turned ON)
                                let (text_fill, text_stroke, text_fg) = if text_selected {
                                    (
                                        theme::CYAN_FILL,
                                        Stroke::new(
                                            1.6_f32,
                                            if text_on { theme::EMERALD } else { theme::CYAN },
                                        ),
                                        Color32::WHITE,
                                    )
                                } else if text_on {
                                    (
                                        theme::EMERALD_FILL,
                                        Stroke::new(1.2_f32, theme::EMERALD),
                                        theme::EMERALD_BRIGHT,
                                    )
                                } else {
                                    (
                                        theme::BG_BTN_IDLE,
                                        Stroke::new(1.0_f32, theme::BORDER_WELL),
                                        theme::TEXT_SECONDARY,
                                    )
                                };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Text").strong().color(text_fg),
                                        )
                                        .fill(text_fill)
                                        .stroke(text_stroke)
                                        .min_size(Vec2::new(tab_w, 28.0)),
                                    )
                                    .on_hover_text(if text_on {
                                        "Text overlay is ON"
                                    } else {
                                        "Text overlay is OFF"
                                    })
                                    .clicked()
                                {
                                    self.side_tab = SideTab::Text;
                                }

                                // Images tab (highlighted emerald when turned ON with active image(s))
                                let (img_fill, img_stroke, img_fg) = if images_selected {
                                    (
                                        theme::CYAN_FILL,
                                        Stroke::new(
                                            1.6_f32,
                                            if images_on { theme::EMERALD } else { theme::CYAN },
                                        ),
                                        Color32::WHITE,
                                    )
                                } else if images_on {
                                    (
                                        theme::EMERALD_FILL,
                                        Stroke::new(1.2_f32, theme::EMERALD),
                                        theme::EMERALD_BRIGHT,
                                    )
                                } else {
                                    (
                                        theme::BG_BTN_IDLE,
                                        Stroke::new(1.0_f32, theme::BORDER_WELL),
                                        theme::TEXT_SECONDARY,
                                    )
                                };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(images_label).strong().color(img_fg),
                                        )
                                        .fill(img_fill)
                                        .stroke(img_stroke)
                                        .min_size(Vec2::new(tab_w, 28.0)),
                                    )
                                    .on_hover_text(if images_on {
                                        "Image overlays are ON"
                                    } else {
                                        "Image overlays are OFF"
                                    })
                                    .clicked()
                                {
                                    self.side_tab = SideTab::Images;
                                }

                                // Effects tab (highlighted violet when any effect is active)
                                let (fx_fill, fx_stroke, fx_fg) = if effects_selected {
                                    (
                                        theme::CYAN_FILL,
                                        Stroke::new(
                                            1.6_f32,
                                            if fx_on { theme::VIOLET } else { theme::CYAN },
                                        ),
                                        Color32::WHITE,
                                    )
                                } else if fx_on {
                                    (
                                        theme::VIOLET_DIM_BG,
                                        Stroke::new(1.2_f32, theme::VIOLET),
                                        Color32::from_rgb(218, 186, 255),
                                    )
                                } else {
                                    (
                                        theme::BG_BTN_IDLE,
                                        Stroke::new(1.0_f32, theme::BORDER_WELL),
                                        theme::TEXT_SECONDARY,
                                    )
                                };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(fx_label).strong().color(fx_fg),
                                        )
                                        .fill(fx_fill)
                                        .stroke(fx_stroke)
                                        .min_size(Vec2::new(tab_w, 28.0)),
                                    )
                                    .on_hover_text("Timed video effects (Zoom, Flash, Shake, Fade, Blur, RGB Split, etc.)")
                                    .clicked()
                                {
                                    self.side_tab = SideTab::Effects;
                                }
                            });

                            ui.add_space(8.0);

                            if self.side_tab == SideTab::Text {
                                self.render_text_editor_controls(ui, ctx, exporting);
                                ui.add_space(10.0);
                                ui.separator();
                                ui.add_space(8.0);
                            } else if self.side_tab == SideTab::Images {
                                self.render_images_controls(ui, ctx, exporting);
                                ui.add_space(10.0);
                                ui.separator();
                                ui.add_space(8.0);
                            } else if self.side_tab == SideTab::Effects {
                                self.render_effects_controls(ui, ctx, exporting);
                                ui.add_space(10.0);
                                ui.separator();
                                ui.add_space(8.0);
                            }

                            if self.side_tab == SideTab::Export {
                            // ---- EXPORT SETTINGS ----
                            ui.label(theme::section_heading("EXPORT SETTINGS"));
                            ui.add_space(6.0);

                            // Output kind switcher: Video | Animated Image (GIF / WebP / AVIF / APNG)
                            ui.add_enabled_ui(!exporting, |ui| {
                                ui.horizontal(|ui| {
                                    let is_vid = self.export_kind == ExportKind::Video;
                                    let is_anim = self.export_kind == ExportKind::AnimatedImage;
                                    if ui
                                        .selectable_label(is_vid, RichText::new("Video").strong())
                                        .clicked()
                                    {
                                        self.export_kind = ExportKind::Video;
                                    }
                                    if ui
                                        .selectable_label(
                                            is_anim,
                                            RichText::new("GIF / WebP / AVIF / APNG").strong(),
                                        )
                                        .clicked()
                                    {
                                        self.export_kind = ExportKind::AnimatedImage;
                                    }
                                });
                                ui.add_space(6.0);

                                if self.export_kind == ExportKind::AnimatedImage {
                                    self.render_anim_export_controls(ui);
                                }

                                if self.export_kind == ExportKind::Video {
                                let prev_codec = self.export_codec;
                                let prev_quality = self.export_quality;

                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Codec"));
                                    egui::ComboBox::from_id_salt("export_codec_combo")
                                        .width(ui.available_width())
                                        .selected_text(self.export_codec.label())
                                        .show_ui(ui, |ui| {
                                            for codec in CodecPreset::ALL {
                                                let avail = codec.is_available(&self.available_encoders);
                                                let text = if avail {
                                                    codec.label().to_string()
                                                } else {
                                                    format!("{} (unavailable)", codec.label())
                                                };
                                                ui.add_enabled_ui(avail, |ui| {
                                                    ui.selectable_value(&mut self.export_codec, codec, text);
                                                });
                                            }
                                        });
                                });

                                ui.add_space(6.0);

                                // Quality presets
                                let target_controls_quality =
                                    self.export_web_optimize && self.export_codec != CodecPreset::Ffv1;
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Quality"));
                                    ui.add_enabled_ui(!target_controls_quality, |ui| {
                                        egui::ComboBox::from_id_salt("export_quality_combo")
                                            .width(ui.available_width())
                                            .selected_text(if target_controls_quality {
                                                "Auto (Target Size)".to_string()
                                            } else {
                                                self.export_quality.label().to_string()
                                            })
                                            .show_ui(ui, |ui| {
                                                for q in QualityPreset::ALL {
                                                    ui.selectable_value(
                                                        &mut self.export_quality,
                                                        q,
                                                        q.label(),
                                                    );
                                                }
                                            });
                                    });
                                });

                                if self.export_codec != prev_codec || self.export_quality != prev_quality {
                                    self.export_advanced = AdvancedExportSettings::from_preset(
                                        self.export_codec,
                                        self.export_quality,
                                        &self.available_encoders,
                                    );
                                }

                                // Live readout of active encoder settings for this mode
                                let live_budget = if target_controls_quality && out_len > 0.05 {
                                    self.parsed_target_mb().map(|mb| {
                                        compute_bitrate_budget(
                                            mb,
                                            out_len,
                                            self.has_export_audio(),
                                        )
                                    })
                                } else {
                                    None
                                };
                                let preset_defaults = AdvancedExportSettings::from_preset(
                                    self.export_codec,
                                    self.export_quality,
                                    &self.available_encoders,
                                );
                                let is_modified = self.export_advanced != preset_defaults;
                                let summary_text = self.export_advanced.summary(
                                    self.export_codec,
                                    &self.available_encoders,
                                    self.export_web_optimize,
                                    live_budget,
                                );

                                ui.add_space(4.0);
                                theme::telemetry_badge_frame().show(ui, |ui| {
                                    let label = if is_modified {
                                        format!("{summary_text}  (custom)")
                                    } else {
                                        summary_text
                                    };
                                    ui.label(
                                        RichText::new(label)
                                            .monospace()
                                            .size(11.0)
                                            .color(theme::CYAN_BRIGHT),
                                    );
                                });

                                if self.export_codec == CodecPreset::H264
                                    && self.export_quality == QualityPreset::Lossless
                                    && !target_controls_quality
                                    && !self.available_encoders.has("libx264")
                                {
                                    ui.label(
                                        RichText::new("Note: OpenH264 uses high-bitrate mode; pick AV1, VP9, or FFV1 for bit-exact lossless.")
                                            .size(11.0)
                                            .color(Color32::from_rgb(176, 184, 198)),
                                    );
                                }

                                // Advanced editable quality settings dropdown
                                ui.add_space(4.0);
                                egui::CollapsingHeader::new(
                                    RichText::new(if is_modified {
                                        "Advanced Settings (modified)"
                                    } else {
                                        "Advanced Settings"
                                    })
                                    .size(12.0),
                                )
                                .default_open(false)
                                .show(ui, |ui| {
                                    let encoder = self
                                        .export_codec
                                        .resolve_video_encoder(&self.available_encoders)
                                        .unwrap_or("");

                                    theme::well_frame().show(ui, |ui| {
                                            // Lossless toggle
                                            if encoder_supports_lossless(encoder) && encoder != "ffv1" {
                                                ui.add_enabled_ui(!target_controls_quality, |ui| {
                                                    ui.checkbox(
                                                        &mut self.export_advanced.lossless,
                                                        "Lossless encoding",
                                                    );
                                                });
                                            }

                                            // CRF or Video Bitrate
                                            if encoder_supports_crf(encoder) {
                                                ui.add_enabled_ui(
                                                    !target_controls_quality
                                                        && !self.export_advanced.lossless,
                                                    |ui| {
                                                        ui.horizontal(|ui| {
                                                            ui.add_sized([72.0, 20.0], egui::Label::new("CRF"));
                                                            let mut crf_val = self
                                                                .export_advanced
                                                                .crf
                                                                .unwrap_or(24);
                                                            let max_crf = encoder_crf_max(encoder);
                                                            if ui
                                                                .add(
                                                                    egui::DragValue::new(&mut crf_val)
                                                                        .range(0..=max_crf),
                                                                )
                                                                .on_hover_text(
                                                                    "Lower = higher quality & larger file",
                                                                )
                                                                .changed()
                                                            {
                                                                self.export_advanced.crf =
                                                                    Some(crf_val);
                                                            }
                                                            ui.label(
                                                                RichText::new(format!("(0–{max_crf})"))
                                                                    .size(11.0)
                                                                    .color(Color32::from_rgb(
                                                                        130, 138, 154,
                                                                    )),
                                                            );
                                                        });
                                                    },
                                                );
                                            } else if encoder == "libopenh264" {
                                                ui.add_enabled_ui(!target_controls_quality, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.add_sized(
                                                            [72.0, 20.0],
                                                            egui::Label::new("Bitrate"),
                                                        );
                                                        let mut kbps = self
                                                            .export_advanced
                                                            .video_bitrate_kbps
                                                            .unwrap_or(4000);
                                                        if ui
                                                            .add(
                                                                egui::DragValue::new(&mut kbps)
                                                                    .range(200..=100_000)
                                                                    .speed(100.0)
                                                                    .suffix(" kbps"),
                                                            )
                                                            .changed()
                                                        {
                                                            self.export_advanced
                                                                .video_bitrate_kbps = Some(kbps);
                                                        }
                                                    });
                                                });
                                            }

                                            // Encoder preset / cpu-used / profile
                                            let choices = preset_choices_for_encoder(encoder);
                                            if !choices.is_empty() {
                                                ui.horizontal(|ui| {
                                                    let label_title = match preset_short_label(encoder) {
                                                        "cpu-used" => "CPU Used",
                                                        "profile" => "Profile",
                                                        _ => "Preset",
                                                    };
                                                    ui.add_sized(
                                                        [72.0, 20.0],
                                                        egui::Label::new(label_title),
                                                    );
                                                    egui::ComboBox::from_id_salt("adv_preset_combo")
                                                        .width(ui.available_width())
                                                        .selected_text(&self.export_advanced.encoder_preset)
                                                        .show_ui(ui, |ui| {
                                                            for &choice in choices {
                                                                ui.selectable_value(
                                                                    &mut self.export_advanced.encoder_preset,
                                                                    choice.to_string(),
                                                                    choice,
                                                                );
                                                            }
                                                        });
                                                });
                                            }

                                            // Pixel format
                                            if encoder != "ffv1" {
                                                let pix_locked =
                                                    self.export_web_optimize || encoder == "libopenh264";
                                                ui.horizontal(|ui| {
                                                    ui.add_sized([72.0, 20.0], egui::Label::new("Pix Fmt"));
                                                    ui.add_enabled_ui(!pix_locked, |ui| {
                                                        let shown = if pix_locked {
                                                            "yuv420p"
                                                        } else {
                                                            self.export_advanced.pix_fmt.as_str()
                                                        };
                                                        egui::ComboBox::from_id_salt("adv_pixfmt_combo")
                                                            .width(ui.available_width())
                                                            .selected_text(shown)
                                                            .show_ui(ui, |ui| {
                                                                for fmt in [
                                                                    "yuv420p",
                                                                    "yuv420p10le",
                                                                    "yuv444p",
                                                                ] {
                                                                    ui.selectable_value(
                                                                        &mut self.export_advanced.pix_fmt,
                                                                        fmt.to_string(),
                                                                        fmt,
                                                                    );
                                                                }
                                                            });
                                                    });
                                                });
                                            }

                                            // Audio bitrate
                                            if self.export_codec != CodecPreset::Ffv1 {
                                                ui.add_enabled_ui(!target_controls_quality, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.add_sized(
                                                            [72.0, 20.0],
                                                            egui::Label::new("Audio"),
                                                        );
                                                        ui.add(
                                                            egui::DragValue::new(
                                                                &mut self
                                                                    .export_advanced
                                                                    .audio_bitrate_kbps,
                                                            )
                                                            .range(32..=512)
                                                            .speed(8.0)
                                                            .suffix(" kbps"),
                                                        );
                                                    });
                                                });
                                            }

                                            // Extra FFmpeg args
                                            ui.add_space(3.0);
                                            ui.label(
                                                RichText::new("Extra FFmpeg args")
                                                    .size(11.0)
                                                    .color(Color32::from_rgb(154, 163, 178)),
                                            );
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.export_advanced.extra_args,
                                                )
                                                .desired_width(ui.available_width())
                                                .font(egui::TextStyle::Monospace)
                                                .hint_text("e.g. -g 60 -svtav1-params tune=0"),
                                            );

                                            if is_modified {
                                                ui.add_space(4.0);
                                                if ui
                                                    .small_button("Reset to Preset Defaults")
                                                    .clicked()
                                                {
                                                    self.export_advanced = preset_defaults;
                                                }
                                            }
                                        });
                                });
                                } // end Video codec/quality block

                                ui.add_space(6.0);

                                // Speed multiplier (shared by Video and Animated Image)
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Speed"));
                                    let speed_ok = self.parsed_speed().is_some();
                                    let mut edit =
                                        egui::TextEdit::singleline(&mut self.export_speed_input)
                                            .desired_width(58.0)
                                            .font(egui::TextStyle::Monospace)
                                            .hint_text("1.0");
                                    if !speed_ok {
                                        edit = edit.text_color(Color32::from_rgb(248, 130, 138));
                                    }
                                    ui.add(edit);
                                    ui.label("x");

                                    for preset in ["0.5", "1.0", "1.5", "2.0"] {
                                        if ui.small_button(format!("{preset}x")).clicked() {
                                            self.export_speed_input = preset.to_string();
                                        }
                                    }
                                });

                                ui.add_space(6.0);

                                // Resolution selector (up to 4K)
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Resolution"));
                                    egui::ComboBox::from_id_salt("export_res_combo")
                                        .width(ui.available_width())
                                        .selected_text(self.export_resolution.label())
                                        .show_ui(ui, |ui| {
                                            for res in ResolutionPreset::ALL {
                                                ui.selectable_value(
                                                    &mut self.export_resolution,
                                                    res,
                                                    res.label(),
                                                );
                                            }
                                        });
                                });

                                if self.export_resolution == ResolutionPreset::Custom {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 22.0], egui::Label::new(""));
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.export_custom_w_input,
                                            )
                                            .desired_width(64.0)
                                            .hint_text("W (auto)"),
                                        );
                                        ui.label("×");
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.export_custom_h_input,
                                            )
                                            .desired_width(64.0)
                                            .hint_text("H (auto)"),
                                        );
                                    });
                                }

                                ui.add_space(4.0);

                                // Aspect ratio selector (Original / 16:9 / 4:3 / Custom)
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 20.0], egui::Label::new("Aspect"));
                                    for ar in AspectRatioMode::ALL {
                                        ui.selectable_value(
                                            &mut self.export_aspect_ratio,
                                            ar,
                                            ar.label(),
                                        );
                                    }
                                });

                                if self.export_aspect_ratio == AspectRatioMode::Custom {
                                    ui.add_space(3.0);
                                    let custom_ar_res = self.parsed_custom_aspect();
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 20.0], egui::Label::new("Ratio"));
                                        let mut edit = egui::TextEdit::singleline(
                                            &mut self.export_custom_aspect_input,
                                        )
                                        .desired_width(72.0)
                                        .font(egui::TextStyle::Monospace)
                                        .hint_text("9:16");
                                        if custom_ar_res.is_err() {
                                            edit = edit.text_color(Color32::from_rgb(248, 130, 138));
                                        }
                                        ui.add(edit)
                                            .on_hover_text("Type any aspect ratio like 9:16, 21:9, 1:1, or 2.35");
                                        for quick in ["9:16", "1:1", "21:9"] {
                                            if ui.small_button(quick).clicked() {
                                                self.export_custom_aspect_input = quick.to_string();
                                            }
                                        }
                                    });
                                    if let Err(err) = custom_ar_res {
                                        ui.label(
                                            RichText::new(err)
                                                .size(11.0)
                                                .color(Color32::from_rgb(248, 150, 156)),
                                        );
                                    }
                                }

                                if self.export_aspect_ratio != AspectRatioMode::Original {
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 20.0], egui::Label::new("Fit"));
                                        ui.selectable_value(
                                            &mut self.export_aspect_fit,
                                            AspectFitMode::Crop,
                                            AspectFitMode::Crop.label(),
                                        );
                                        ui.selectable_value(
                                            &mut self.export_aspect_fit,
                                            AspectFitMode::Pad,
                                            AspectFitMode::Pad.label(),
                                        );
                                    });
                                }

                                // Live computed output dimensions readout
                                if let Some(info) = self.player.media_info() {
                                    let cw = self.export_custom_w_input.trim().parse::<u32>().ok();
                                    let ch = self.export_custom_h_input.trim().parse::<u32>().ok();
                                    let custom_aspect = self.resolved_custom_aspect();
                                    let (ow, oh) = compute_target_video_size(
                                        info.width,
                                        info.height,
                                        self.export_resolution,
                                        self.export_aspect_ratio,
                                        custom_aspect,
                                        cw,
                                        ch,
                                    );
                                    ui.label(
                                        RichText::new(format!("Output frame: {ow} × {oh}"))
                                            .monospace()
                                            .size(11.0)
                                            .color(Color32::from_rgb(132, 142, 160)),
                                    );
                                }

                                if self.export_kind == ExportKind::Video {
                                ui.add_space(10.0);

                                // Source Clip Audio boost, pitch, and mute sections
                                self.render_source_audio_card(ui, ctx);

                                ui.add_space(10.0);

                                // External Audio loader & mix controls
                                self.render_external_audio_card(ui, ctx);

                                ui.add_space(10.0);

                                // Target filesize (with web faststart optimization)
                                let web_resp = ui.checkbox(
                                    &mut self.export_web_optimize,
                                    RichText::new("Target filesize").strong(),
                                );
                                if web_resp.changed()
                                    && self.export_web_optimize
                                    && self.export_codec == CodecPreset::Ffv1
                                {
                                    self.export_codec = CodecPreset::H264;
                                    self.export_advanced = AdvancedExportSettings::from_preset(
                                        self.export_codec,
                                        self.export_quality,
                                        &self.available_encoders,
                                    );
                                }

                                if self.export_web_optimize {
                                    ui.add_space(4.0);
                                    theme::well_frame().show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label("Target size");
                                                let mb_ok = self.parsed_target_mb().is_some();
                                                let mut edit = egui::TextEdit::singleline(
                                                    &mut self.export_target_mb_input,
                                                )
                                                .desired_width(58.0)
                                                .font(egui::TextStyle::Monospace)
                                                .hint_text("8.0");
                                                if !mb_ok {
                                                    edit = edit.text_color(Color32::from_rgb(
                                                        248, 130, 138,
                                                    ));
                                                }
                                                ui.add(edit);
                                                ui.label("MB");
                                            });
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                for preset in ["8", "10", "25", "50"] {
                                                    if ui.small_button(format!("{preset} MB")).clicked() {
                                                        self.export_target_mb_input =
                                                            format!("{preset}.0");
                                                    }
                                                }
                                            });
                                            if let Some(mb) = self.parsed_target_mb() {
                                                if out_len > 0.05 {
                                                    let has_aud = self.has_export_audio();
                                                    let b = compute_bitrate_budget(
                                                        mb, out_len, has_aud,
                                                    );
                                                    let detail = if b.audio_kbps > 0 {
                                                        format!(
                                                            "~{} kbps video + {} kbps audio • faststart",
                                                            b.video_kbps, b.audio_kbps
                                                        )
                                                    } else {
                                                        format!(
                                                            "~{} kbps video (no audio) • faststart",
                                                            b.video_kbps
                                                        )
                                                    };
                                                    ui.add_space(3.0);
                                                    ui.label(
                                                        RichText::new(detail)
                                                            .size(11.0)
                                                            .color(Color32::from_rgb(138, 174, 232)),
                                                    );
                                                }
                                            }
                                        });
                                }
                                } // end Video web_optimize block
                                else {
                                    ui.add_space(10.0);
                                    self.render_anim_target_filesize_control(ui);
                                }
                            });

                            ui.add_space(10.0);
                            ui.separator();
                            ui.add_space(8.0);

                            // ---- INCLUDED TRACKS SUMMARY ----
                            ui.label(theme::section_heading("INCLUDED"));
                            ui.add_space(4.0);

                            let active_ext_count =
                                self.external_audios.iter().filter(|e| e.enabled).count();
                            let audio_desc = if self.export_kind == ExportKind::AnimatedImage {
                                "None (animated image)".to_string()
                            } else if active_ext_count > 0 {
                                if self.mute_video_audio {
                                    format!("{active_ext_count} external track(s) (original muted)")
                                } else {
                                    format!("Video + {active_ext_count} external track(s)")
                                }
                            } else if self.mute_video_audio {
                                "Muted".to_string()
                            } else {
                                self.player
                                    .media_info()
                                    .and_then(|m| {
                                        self.player
                                            .selected_audio_track()
                                            .and_then(|i| m.audio_tracks.get(i))
                                            .map(|t| t.label())
                                    })
                                    .unwrap_or_else(|| "None".to_string())
                            };
                            let sub_desc = self
                                .player
                                .media_info()
                                .and_then(|m| {
                                    self.player
                                        .selected_subtitle_track()
                                        .and_then(|i| m.subtitle_tracks.get(i))
                                        .map(|t| t.label())
                                })
                                .unwrap_or_else(|| "Off".to_string());

                            ui.label(
                                RichText::new(format!("Audio:  {audio_desc}"))
                                    .size(12.0)
                                    .color(if active_ext_count > 0
                                        && self.export_kind == ExportKind::Video
                                    {
                                        Color32::from_rgb(148, 194, 255)
                                    } else {
                                        Color32::from_rgb(186, 194, 208)
                                    }),
                            );
                            ui.label(
                                RichText::new(format!("Subs:   {sub_desc}"))
                                    .size(12.0)
                                    .color(Color32::from_rgb(186, 194, 208)),
                            );
                            let cap_desc = if self.caption.is_active() {
                                format!(
                                    "{} ({})",
                                    self.caption.mode.label(),
                                    if self.caption.outline_enabled {
                                        "outlined"
                                    } else {
                                        "no outline"
                                    }
                                )
                            } else {
                                "Off".to_string()
                            };
                            ui.label(
                                RichText::new(format!("Text:   {cap_desc}"))
                                    .size(12.0)
                                    .color(if self.caption.is_active() {
                                        Color32::from_rgb(148, 194, 255)
                                    } else {
                                        Color32::from_rgb(186, 194, 208)
                                    }),
                            );
                            let active_imgs = if self.images_enabled {
                                self.overlays.iter().filter(|o| o.enabled).count()
                            } else {
                                0
                            };
                            let imgs_desc = if !self.images_enabled && !self.overlays.is_empty() {
                                "Off".to_string()
                            } else if active_imgs == 0 {
                                "None".to_string()
                            } else if active_imgs == 1 {
                                "1 image overlay".to_string()
                            } else {
                                format!("{active_imgs} image overlays")
                            };
                            ui.label(
                                RichText::new(format!("Images: {imgs_desc}"))
                                    .size(12.0)
                                    .color(if active_imgs > 0 {
                                        Color32::from_rgb(148, 194, 255)
                                    } else {
                                        Color32::from_rgb(186, 194, 208)
                                    }),
                            );
                            } // end SideTab::Export

                            ui.add_space(12.0);

                            // ---- EXPORT PROGRESS / BUTTON ----
                            if let Some(st) = &self.export_status {
                                ui.label(RichText::new(&st.message).size(12.0));
                                ui.add_space(4.0);
                                ui.add(
                                    ProgressBar::new(st.progress)
                                        .fill(theme::CYAN)
                                        .desired_width(ui.available_width())
                                        .desired_height(12.0),
                                );
                                ui.add_space(8.0);
                                let cancel_btn = ui.add(
                                    egui::Button::new(
                                        RichText::new("Cancel Export")
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(theme::CRIMSON_FILL)
                                    .stroke(Stroke::new(1.0_f32, theme::CRIMSON))
                                    .min_size(Vec2::new(ui.available_width(), 34.0)),
                                );
                                if cancel_btn.clicked() {
                                    self.cancel_export();
                                }
                            } else {
                                let format_available = match self.export_kind {
                                    ExportKind::Video => {
                                        self.export_codec.is_available(&self.available_encoders)
                                    }
                                    ExportKind::AnimatedImage => {
                                        self.anim_format.is_available(&self.available_encoders)
                                    }
                                };
                                let can_export = has_media
                                    && !self.is_loading()
                                    && self.save_dialog_rx.is_none()
                                    && self.trim_start_valid
                                    && self.trim_end_valid
                                    && self.trim_end_secs > self.trim_start_secs + 0.05
                                    && self.parsed_speed().is_some()
                                    && self.custom_aspect_is_valid()
                                    && format_available;

                                let btn_label = match self.export_kind {
                                    ExportKind::Video => "Export Video...".to_string(),
                                    ExportKind::AnimatedImage => {
                                        format!("Export {}...", self.anim_format.short_name())
                                    }
                                };

                                let export_btn = ui.add_enabled(
                                    can_export,
                                    egui::Button::new(
                                        RichText::new(btn_label)
                                            .strong()
                                            .size(14.0)
                                            .color(Color32::WHITE),
                                    )
                                    .fill(theme::CYAN_FILL)
                                    .stroke(Stroke::new(1.2_f32, theme::CYAN))
                                    .min_size(Vec2::new(ui.available_width(), 36.0)),
                                );
                                if export_btn.clicked() {
                                    self.open_export_save_dialog(ctx);
                                }
                            }
                        });
                    });
                theme::paint_top_glow_line(
                    ui.painter(),
                    panel_resp.response.rect,
                    theme::CYAN,
                    theme::VIOLET,
                );
            });
    }

    fn render_source_audio_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut src_dirty = false;
        let mut add_mute = false;
        let mut remove_mute_id: Option<u64> = None;
        let mut jump_to_secs: Option<f64> = None;
        let duration = self.player.duration_secs().max(0.0);

        theme::well_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("SOURCE CLIP AUDIO")
                        .monospace()
                        .strong()
                        .size(11.5)
                        .color(theme::CYAN),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.source_audio.has_modifications()
                        && ui
                            .small_button("Reset")
                            .on_hover_text("Reset source clip volume, pitch, and mute regions")
                            .clicked()
                    {
                        self.source_audio = SourceAudioSettings::default();
                        self.selected_mute_region_id = None;
                        if matches!(
                            self.timeline_paint_target,
                            Some(TimelinePaintTarget::MuteRegion(_))
                        ) {
                            self.timeline_paint_target = None;
                        }
                        src_dirty = true;
                    }
                });
            });

            ui.add_space(4.0);

            // Source clip volume boost (0%..500% slider, editable up to 1000%)
            ui.horizontal(|ui| {
                ui.add_sized([50.0, 18.0], egui::Label::new("Volume"));
                let mut vol_pct = self.source_audio.volume * 100.0;
                ui.spacing_mut().slider_width = (ui.available_width() - 68.0).max(60.0);
                let sl = ui.add(egui::Slider::new(&mut vol_pct, 0.0..=500.0).show_value(false));
                let dv = ui.add(
                    egui::DragValue::new(&mut vol_pct)
                        .range(0.0..=1000.0)
                        .speed(2.0)
                        .suffix("%")
                        .max_decimals(0),
                );
                if sl.changed() || dv.changed() {
                    self.source_audio.volume = (vol_pct / 100.0).clamp(0.0, 10.0);
                }
                if sl.drag_stopped()
                    || dv.drag_stopped()
                    || dv.lost_focus()
                    || (sl.changed() && !sl.dragged())
                {
                    src_dirty = true;
                }
            });

            ui.add_space(3.0);

            // Source clip pitch shift (-12..+12 semitones)
            ui.horizontal(|ui| {
                ui.add_sized([50.0, 18.0], egui::Label::new("Pitch"));
                let mut pitch = self.source_audio.pitch_semitones;
                ui.spacing_mut().slider_width = (ui.available_width() - 68.0).max(60.0);
                let sl = ui.add(
                    egui::Slider::new(&mut pitch, -12.0..=12.0)
                        .step_by(0.5)
                        .show_value(false),
                );
                let dv = ui.add(
                    egui::DragValue::new(&mut pitch)
                        .range(-12.0..=12.0)
                        .speed(0.1)
                        .suffix(" st")
                        .max_decimals(1),
                );
                if sl.changed() || dv.changed() {
                    self.source_audio.pitch_semitones = pitch.clamp(-12.0, 12.0);
                }
                if sl.drag_stopped()
                    || dv.drag_stopped()
                    || dv.lost_focus()
                    || (sl.changed() && !sl.dragged())
                {
                    src_dirty = true;
                }
            });

            ui.add_space(5.0);
            ui.horizontal(|ui| {
                let m_count = self.source_audio.mute_regions.len();
                ui.label(
                    RichText::new(if m_count == 0 {
                        "Mute Sections".to_string()
                    } else {
                        format!("Mute Sections ({m_count})")
                    })
                    .size(11.0)
                    .color(theme::TEXT_SECONDARY),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .small_button("+ Mute Section")
                        .on_hover_text(
                            "Add a muted section on the source clip audio at the current playhead (drag or resize on timeline)",
                        )
                        .clicked()
                    {
                        add_mute = true;
                    }
                });
            });

            if !self.source_audio.mute_regions.is_empty() {
                ui.add_space(3.0);
                let max_t = duration.max(0.1);
                for idx in 0..self.source_audio.mute_regions.len() {
                    let id = self.source_audio.mute_regions[idx].id;
                    let is_sel = self.selected_mute_region_id == Some(id);
                    let is_painting =
                        self.timeline_paint_target == Some(TimelinePaintTarget::MuteRegion(id));
                    Frame::new()
                        .fill(if is_painting || is_sel {
                            Color32::from_rgba_unmultiplied(220, 38, 68, 36)
                        } else {
                            theme::BG_MONITOR
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if is_painting || is_sel {
                                theme::CRIMSON
                            } else {
                                theme::BORDER_WELL
                            },
                        ))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(5, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if ui
                                    .checkbox(&mut self.source_audio.mute_regions[idx].enabled, "")
                                    .changed()
                                {
                                    src_dirty = true;
                                }
                                let mut s = self.source_audio.mute_regions[idx].start_secs;
                                let mut e = self.source_audio.mute_regions[idx].end_secs;
                                let s_dv = ui.add(
                                    egui::DragValue::new(&mut s)
                                        .range(0.0..=(e - 0.05).max(0.0))
                                        .speed(0.05)
                                        .suffix("s")
                                        .max_decimals(2),
                                );
                                ui.label("-");
                                let e_dv = ui.add(
                                    egui::DragValue::new(&mut e)
                                        .range((s + 0.05).min(max_t)..=max_t)
                                        .speed(0.05)
                                        .suffix("s")
                                        .max_decimals(2),
                                );
                                if s_dv.changed() || e_dv.changed() {
                                    self.source_audio.mute_regions[idx].start_secs = s;
                                    self.source_audio.mute_regions[idx].end_secs = e.max(s + 0.05);
                                    self.selected_mute_region_id = Some(id);
                                }
                                if s_dv.drag_stopped()
                                    || e_dv.drag_stopped()
                                    || s_dv.lost_focus()
                                    || e_dv.lost_focus()
                                {
                                    src_dirty = true;
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("x").on_hover_text("Delete mute section").clicked() {
                                        remove_mute_id = Some(id);
                                    }
                                    if ui
                                        .small_button(if is_painting { "Cancel" } else { "Paint" })
                                        .on_hover_text("Drag on the timeline to set this mute range")
                                        .clicked()
                                    {
                                        self.selected_mute_region_id = Some(id);
                                        self.timeline_paint_target = if is_painting {
                                            None
                                        } else {
                                            Some(TimelinePaintTarget::MuteRegion(id))
                                        };
                                    }
                                    if ui
                                        .small_button("Go")
                                        .on_hover_text("Jump playhead to start of mute section")
                                        .clicked()
                                    {
                                        jump_to_secs = Some(s);
                                    }
                                });
                            });
                        });
                    ui.add_space(2.0);
                }
            }
        });

        if add_mute {
            self.add_mute_region_at_playhead(ctx);
        }
        if let Some(id) = remove_mute_id {
            self.remove_mute_region_by_id(id, ctx);
        }
        if let Some(t) = jump_to_secs {
            self.player.seek_to(t, ctx);
        }
        if src_dirty {
            self.sync_source_audio_to_player(ctx);
        }
    }

    fn render_external_audio_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.refresh_selected_audio_inputs(false);

        let mut clear_all = false;
        let mut remove_idx: Option<usize> = None;
        let mut audio_changed = false;
        let mut play_start_set_now = false;
        let mut play_start_sync_live = false;
        let mut play_start_sync_reformat = false;
        let mut play_end_set_now = false;
        let mut play_end_clear = false;
        let mut play_end_sync_live = false;
        let mut play_end_sync_reformat = false;
        let mut offset_sync_live = false;
        let mut offset_sync_reformat = false;
        let mut source_end_sync_live = false;
        let mut source_end_sync_reformat = false;
        let mut jump_to_secs: Option<f64> = None;
        let duration = self.player.duration_secs().max(0.0);

        theme::well_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                let heading = if self.external_audios.is_empty() {
                    "AUDIO TRACKS".to_string()
                } else {
                    format!("AUDIO TRACKS ({})", self.external_audios.len())
                };
                ui.label(
                    RichText::new(heading)
                        .monospace()
                        .strong()
                        .size(11.5)
                        .color(theme::CYAN),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !self.external_audios.is_empty() && ui.small_button("Clear").clicked() {
                        clear_all = true;
                    }
                    if ui
                        .add_enabled(
                            self.audio_dialog_rx.is_none(),
                            egui::Button::new("+ Add Audio...").small(),
                        )
                        .on_hover_text(
                            "Add one or more audio tracks (MP3, WAV, FLAC, OGG, M4A, etc.)",
                        )
                        .clicked()
                    {
                        self.open_external_audio_picker(ctx);
                    }
                });
            });

            if self.external_audios.is_empty() {
                ui.add_space(3.0);
                ui.label(
                    RichText::new(
                        "Add one or more music/SFX tracks and drag them on the timeline to choose exactly where they play.",
                    )
                    .size(11.0)
                    .color(theme::TEXT_MUTED),
                );
                return;
            }

            ui.add_space(4.0);
            if ui
                .checkbox(&mut self.mute_video_audio, "Mute original video audio")
                .on_hover_text(
                    "When checked, only your added audio tracks will play. Uncheck to mix with the original video audio.",
                )
                .changed()
            {
                audio_changed = true;
            }

            ui.add_space(4.0);

            // Track list
            for idx in 0..self.external_audios.len() {
                let id = self.external_audios[idx].id;
                let is_selected = self.selected_audio_id == Some(id);
                let is_painting =
                    self.timeline_paint_target == Some(TimelinePaintTarget::Audio(id));
                let (s, e) = self.external_audios[idx].resolved_timeline_span(
                    self.trim_start_secs,
                    self.trim_end_secs,
                    duration,
                );
                let range_text = format!(
                    "{}–{}",
                    format_timestamp(s, false),
                    format_timestamp(e, false)
                );

                let fill = if is_painting {
                    theme::VIOLET_DIM_BG
                } else if is_selected {
                    theme::CYAN_DIM_BG
                } else {
                    theme::BG_MONITOR
                };
                let stroke = if is_painting {
                    theme::VIOLET
                } else if is_selected {
                    theme::CYAN
                } else {
                    theme::BORDER_WELL
                };

                Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0_f32, stroke))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(5, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .checkbox(&mut self.external_audios[idx].enabled, "")
                                .changed()
                            {
                                audio_changed = true;
                            }
                            let short_name = truncate_middle(&self.external_audios[idx].name, 16);
                            let resp = ui.selectable_label(
                                is_selected,
                                RichText::new(short_name).size(11.5),
                            );
                            if resp
                                .on_hover_text(self.external_audios[idx].path.display().to_string())
                                .clicked()
                            {
                                self.selected_audio_id = Some(id);
                                self.refresh_selected_audio_inputs(true);
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("×").on_hover_text("Remove track").clicked() {
                                    remove_idx = Some(idx);
                                }
                                ui.label(
                                    RichText::new(range_text)
                                        .monospace()
                                        .size(10.0)
                                        .color(theme::TEXT_SECONDARY),
                                );
                            });
                        });
                    });
                ui.add_space(2.0);
            }

            // Selected track details
            if let Some(sel_id) = self.selected_audio_id {
                if let Some(ext) = self.external_audios.iter_mut().find(|e| e.id == sel_id) {
                    ui.add_space(4.0);
                    ui.separator();
                    ui.add_space(4.0);

                    // Volume (0%..500% slider, editable up to 1000%)
                    ui.horizontal(|ui| {
                        ui.add_sized([50.0, 18.0], egui::Label::new("Volume"));
                        let mut vol_pct = ext.volume * 100.0;
                        ui.spacing_mut().slider_width = (ui.available_width() - 68.0).max(60.0);
                        let resp = ui.add(
                            egui::Slider::new(&mut vol_pct, 0.0..=500.0).show_value(false),
                        );
                        let dv = ui.add(
                            egui::DragValue::new(&mut vol_pct)
                                .range(0.0..=1000.0)
                                .speed(2.0)
                                .suffix("%")
                                .max_decimals(0),
                        );
                        if resp.changed() || dv.changed() {
                            ext.volume = (vol_pct / 100.0).clamp(0.0, 10.0);
                        }
                        if resp.drag_stopped()
                            || dv.drag_stopped()
                            || dv.lost_focus()
                            || (resp.changed() && !resp.dragged())
                        {
                            audio_changed = true;
                        }
                    });

                    ui.add_space(3.0);

                    // Speed & Pitch controls for the audio track
                    ui.horizontal(|ui| {
                        ui.add_sized([50.0, 18.0], egui::Label::new("Speed"));
                        let mut spd = ext.playback_speed as f32;
                        ui.spacing_mut().slider_width = (ui.available_width() - 68.0).max(60.0);
                        let sl = ui.add(
                            egui::Slider::new(&mut spd, 0.25..=4.0)
                                .logarithmic(true)
                                .show_value(false),
                        );
                        let dv = ui.add(
                            egui::DragValue::new(&mut spd)
                                .range(0.25..=8.0)
                                .speed(0.02)
                                .suffix("x")
                                .max_decimals(2),
                        );
                        if sl.changed() || dv.changed() {
                            ext.playback_speed = (spd as f64).clamp(0.25, 8.0);
                        }
                        if sl.drag_stopped()
                            || dv.drag_stopped()
                            || dv.lost_focus()
                            || (sl.changed() && !sl.dragged())
                        {
                            audio_changed = true;
                        }
                    });

                    ui.add_space(3.0);

                    ui.horizontal(|ui| {
                        ui.add_sized([50.0, 18.0], egui::Label::new("Pitch"));
                        let mut pitch = ext.pitch_semitones;
                        ui.spacing_mut().slider_width = (ui.available_width() - 68.0).max(60.0);
                        let sl = ui.add(
                            egui::Slider::new(&mut pitch, -12.0..=12.0)
                                .step_by(0.5)
                                .show_value(false),
                        );
                        let dv = ui.add(
                            egui::DragValue::new(&mut pitch)
                                .range(-12.0..=12.0)
                                .speed(0.1)
                                .suffix(" st")
                                .max_decimals(1),
                        );
                        if sl.changed() || dv.changed() {
                            ext.pitch_semitones = pitch.clamp(-12.0, 12.0);
                        }
                        if sl.drag_stopped()
                            || dv.drag_stopped()
                            || dv.lost_focus()
                            || (sl.changed() && !sl.dragged())
                        {
                            audio_changed = true;
                        }
                    });

                    ui.add_space(3.0);

                    // Start on video timeline
                    ui.horizontal(|ui| {
                        ui.add_sized([50.0, 18.0], egui::Label::new("Start"));
                        let mut edit =
                            egui::TextEdit::singleline(&mut self.ext_audio_start_input)
                                .desired_width(82.0)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("00:00.000");
                        if !self.ext_audio_start_valid {
                            edit = edit.text_color(theme::CRIMSON);
                        }
                        let resp = ui.add(edit).on_hover_text(
                            "Video timestamp where this audio starts playing",
                        );
                        if resp.changed() {
                            play_start_sync_live = true;
                        }
                        if resp.lost_focus() {
                            play_start_sync_reformat = true;
                        }
                        if ui
                            .small_button("Now")
                            .on_hover_text("Start audio at current playhead position")
                            .clicked()
                        {
                            play_start_set_now = true;
                        }
                        if ui
                            .small_button("Go")
                            .on_hover_text("Jump playhead to where this audio starts")
                            .clicked()
                        {
                            jump_to_secs = Some(ext.play_at_secs.unwrap_or(0.0));
                        }
                    });

                    ui.add_space(3.0);

                    // End on video timeline
                    ui.horizontal(|ui| {
                        ui.add_sized([50.0, 18.0], egui::Label::new("End"));
                        let mut edit =
                            egui::TextEdit::singleline(&mut self.ext_audio_end_input)
                                .desired_width(82.0)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("Clip finish");
                        if !self.ext_audio_end_valid {
                            edit = edit.text_color(theme::CRIMSON);
                        }
                        let resp = ui.add(edit).on_hover_text(
                            "Video timestamp where this audio stops playing (leave blank to automatically follow Clip Finish)",
                        );
                        if resp.changed() {
                            play_end_sync_live = true;
                        }
                        if resp.lost_focus() {
                            play_end_sync_reformat = true;
                        }
                        if ui
                            .small_button("Now")
                            .on_hover_text("Stop audio at current playhead position")
                            .clicked()
                        {
                            play_end_set_now = true;
                        }
                        if !self.ext_audio_end_input.trim().is_empty()
                            && ui
                                .small_button("Clip End")
                                .on_hover_text("Automatically match Clip Finish (grows with selection)")
                                .clicked()
                        {
                            play_end_clear = true;
                        }
                    });

                    ui.add_space(3.0);

                    // Audio file sub-range (play a specific portion of the audio file itself)
                    ui.horizontal(|ui| {
                        ui.add_sized([50.0, 18.0], egui::Label::new("File In"));
                        let mut edit =
                            egui::TextEdit::singleline(&mut self.ext_audio_offset_input)
                                .desired_width(78.0)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("00:00.000");
                        if !self.ext_audio_offset_valid {
                            edit = edit.text_color(theme::CRIMSON);
                        }
                        let resp = ui.add(edit).on_hover_text(
                            "Start timestamp inside the audio file itself (e.g. jump straight to the chorus)",
                        );
                        if resp.changed() {
                            offset_sync_live = true;
                        }
                        if resp.lost_focus() {
                            offset_sync_reformat = true;
                        }
                        if let Some(ad) = ext.audio_duration_secs {
                            ui.label(
                                RichText::new(format!("/ {}", format_timestamp(ad, false)))
                                    .monospace()
                                    .size(10.0)
                                    .color(theme::TEXT_MUTED),
                            );
                        }
                    });

                    ui.add_space(3.0);

                    ui.horizontal(|ui| {
                        ui.add_sized([50.0, 18.0], egui::Label::new("File Out"));
                        let mut edit =
                            egui::TextEdit::singleline(&mut self.ext_audio_source_end_input)
                                .desired_width(78.0)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("End of file");
                        if !self.ext_audio_source_end_valid {
                            edit = edit.text_color(theme::CRIMSON);
                        }
                        let resp = ui.add(edit).on_hover_text(
                            "Optional stop timestamp inside the audio file itself (leave blank to play to end of audio)",
                        );
                        if resp.changed() {
                            source_end_sync_live = true;
                        }
                        if resp.lost_focus() {
                            source_end_sync_reformat = true;
                        }
                        if !self.ext_audio_source_end_input.trim().is_empty()
                            && ui.small_button("Full").clicked()
                        {
                            self.ext_audio_source_end_input.clear();
                            source_end_sync_reformat = true;
                        }
                    });

                    ui.add_space(4.0);

                    // Interactive Select Area on Timeline button
                    let is_painting =
                        self.timeline_paint_target == Some(TimelinePaintTarget::Audio(sel_id));
                    ui.horizontal(|ui| {
                        let btn_text = if is_painting {
                            "Drag on timeline... (Cancel)"
                        } else {
                            "Select Area on Timeline"
                        };
                        let btn = ui.add(
                            egui::Button::new(
                                RichText::new(btn_text)
                                    .size(11.0)
                                    .strong()
                                    .color(if is_painting {
                                        Color32::WHITE
                                    } else {
                                        theme::CYAN_BRIGHT
                                    }),
                            )
                            .fill(if is_painting {
                                theme::VIOLET_DIM_BG
                            } else {
                                theme::BG_BTN_IDLE
                            })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if is_painting {
                                    theme::VIOLET
                                } else {
                                    theme::CYAN
                                },
                            )),
                        );
                        if btn
                            .on_hover_text(
                                "Click then drag across this track's lane on the bottom timeline to select exactly where the audio plays",
                            )
                            .clicked()
                        {
                            self.timeline_paint_target = if is_painting {
                                None
                            } else {
                                Some(TimelinePaintTarget::Audio(sel_id))
                            };
                        }
                    });

                    let (rs, re) = ext.resolved_timeline_span(
                        self.trim_start_secs,
                        self.trim_end_secs,
                        duration,
                    );
                    let end_note = if ext.end_at_secs.is_none() {
                        " (follows Clip Finish)"
                    } else {
                        ""
                    };
                    ui.label(
                        RichText::new(format!(
                            "Plays {} → {} ({:.2}s){end_note}",
                            format_timestamp(rs, true),
                            format_timestamp(re, true),
                            (re - rs).max(0.0)
                        ))
                        .monospace()
                        .size(10.5)
                        .color(theme::CYAN_BRIGHT),
                    );
                }
            }
        });

        if clear_all {
            self.external_audios.clear();
            self.selected_audio_id = None;
            self.audio_edit_synced_id = None;
            if matches!(
                self.timeline_paint_target,
                Some(TimelinePaintTarget::Audio(_))
            ) {
                self.timeline_paint_target = None;
            }
            self.refresh_selected_audio_inputs(true);
            self.sync_external_audios_to_player(ctx);
            return;
        }

        if let Some(i) = remove_idx {
            let removed = self.external_audios.remove(i);
            if self.timeline_paint_target == Some(TimelinePaintTarget::Audio(removed.id)) {
                self.timeline_paint_target = None;
            }
            if self.selected_audio_id == Some(removed.id) {
                self.selected_audio_id = self.external_audios.last().map(|e| e.id);
                self.refresh_selected_audio_inputs(true);
            }
            self.sync_external_audios_to_player(ctx);
            return;
        }

        if let Some(t) = jump_to_secs {
            self.player.seek_to(t, ctx);
        }
        if play_start_set_now {
            let pos = self.player.position_secs();
            self.set_selected_audio_start(pos, ctx);
        } else if play_start_sync_reformat {
            self.sync_ext_audio_start_from_text(true, ctx);
        } else if play_start_sync_live {
            self.sync_ext_audio_start_from_text(false, ctx);
        }
        if play_end_set_now {
            let pos = self.player.position_secs();
            self.set_selected_audio_end(Some(pos), ctx);
        } else if play_end_clear {
            self.set_selected_audio_end(None, ctx);
        } else if play_end_sync_reformat {
            self.sync_ext_audio_end_from_text(true, ctx);
        } else if play_end_sync_live {
            self.sync_ext_audio_end_from_text(false, ctx);
        }
        if offset_sync_reformat {
            self.sync_ext_audio_offset_from_text(true, ctx);
        } else if offset_sync_live {
            self.sync_ext_audio_offset_from_text(false, ctx);
        }
        if source_end_sync_reformat {
            self.sync_ext_audio_source_end_from_text(true, ctx);
        } else if source_end_sync_live {
            self.sync_ext_audio_source_end_from_text(false, ctx);
        }
        if audio_changed {
            self.sync_external_audios_to_player(ctx);
        }
    }

    fn render_effects_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        exporting: bool,
    ) {
        let dur_max = self.player.duration_secs().max(0.1);
        let cur_pos = self.player.position_secs().clamp(0.0, dur_max);
        let mut jump_to: Option<f64> = None;
        let mut remove_id: Option<u64> = None;

        ui.add_enabled_ui(!exporting, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::section_heading("VIDEO EFFECTS"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !self.effects.is_empty() && ui.small_button("Clear All").clicked() {
                        self.effects.clear();
                        self.selected_effect_id = None;
                        if matches!(
                            self.timeline_paint_target,
                            Some(TimelinePaintTarget::Effect(_))
                        ) {
                            self.timeline_paint_target = None;
                        }
                    }
                });
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new("Add timed effects at the current playhead and drag them on the timeline:")
                    .size(11.0)
                    .color(theme::TEXT_SECONDARY),
            );
            ui.add_space(5.0);

            // Quick-add effect palette
            ui.horizontal_wrapped(|ui| {
                for kind in EffectKind::ALL {
                    if ui
                        .small_button(format!("+ {}", kind.label()))
                        .clicked()
                    {
                        let id = self.next_effect_id;
                        self.next_effect_id += 1;
                        let fx = VideoEffect::new(id, kind, cur_pos, dur_max);
                        self.effects.push(fx);
                        self.selected_effect_id = Some(id);
                    }
                }
            });

            if self.effects.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("No effects added yet. Click any effect above to drop it at the playhead.")
                        .size(11.0)
                        .color(theme::TEXT_MUTED),
                );
                return;
            }

            ui.add_space(8.0);
            theme::well_frame().show(ui, |ui| {
                for idx in 0..self.effects.len() {
                    let id = self.effects[idx].id;
                    let is_sel = self.selected_effect_id == Some(id);
                    let is_paint = self.timeline_paint_target
                        == Some(TimelinePaintTarget::Effect(id));
                    Frame::new()
                        .fill(if is_paint || is_sel {
                            theme::VIOLET_DIM_BG
                        } else {
                            theme::BG_MONITOR
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if is_paint || is_sel {
                                theme::VIOLET
                            } else {
                                theme::BORDER_WELL
                            },
                        ))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(5, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.effects[idx].enabled, "");
                                let lbl = format!(
                                    "{}  ({:.1}s–{:.1}s)",
                                    self.effects[idx].kind.label(),
                                    self.effects[idx].start_secs,
                                    self.effects[idx].end_secs
                                );
                                if ui.selectable_label(is_sel, RichText::new(lbl).size(11.0)).clicked() {
                                    self.selected_effect_id = Some(id);
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("×").on_hover_text("Remove effect").clicked() {
                                        remove_id = Some(id);
                                    }
                                    if ui.small_button("Go").on_hover_text("Jump playhead to start").clicked() {
                                        jump_to = Some(self.effects[idx].start_secs);
                                    }
                                });
                            });
                        });
                    ui.add_space(2.0);
                }

                if let Some(sel_id) = self.selected_effect_id {
                    if let Some(fx) = self.effects.iter_mut().find(|e| e.id == sel_id) {
                        ui.add_space(4.0);
                        ui.separator();
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("{} SETTINGS", fx.kind.label().to_uppercase()))
                                .monospace()
                                .strong()
                                .size(10.5)
                                .color(theme::VIOLET),
                        );
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.add_sized([58.0, 18.0], egui::Label::new("Strength"));
                            ui.spacing_mut().slider_width = (ui.available_width() - 56.0).max(60.0);
                            ui.add(egui::Slider::new(&mut fx.intensity, 0.1..=2.5).show_value(false));
                            ui.monospace(format!("{:.0}%", fx.intensity * 100.0));
                        });
                        if fx.kind.uses_focus_point() {
                            ui.horizontal(|ui| {
                                ui.add_sized([58.0, 18.0], egui::Label::new("Focus X/Y"));
                                let mut cx = fx.center_x * 100.0;
                                let mut cy = fx.center_y * 100.0;
                                if ui
                                    .add(egui::DragValue::new(&mut cx).range(0.0..=100.0).suffix("%").max_decimals(0))
                                    .changed()
                                {
                                    fx.center_x = (cx / 100.0).clamp(0.0, 1.0);
                                }
                                if ui
                                    .add(egui::DragValue::new(&mut cy).range(0.0..=100.0).suffix("%").max_decimals(0))
                                    .changed()
                                {
                                    fx.center_y = (cy / 100.0).clamp(0.0, 1.0);
                                }
                            });
                        }
                        if fx.kind.uses_color() {
                            ui.horizontal(|ui| {
                                ui.add_sized([58.0, 18.0], egui::Label::new("Color"));
                                ui.color_edit_button_srgb(&mut fx.color);
                            });
                        }
                        ui.horizontal(|ui| {
                            ui.add_sized([58.0, 18.0], egui::Label::new("Timing"));
                            ui.add(
                                egui::DragValue::new(&mut fx.start_secs)
                                    .range(0.0..=(fx.end_secs - 0.05).max(0.0))
                                    .speed(0.05)
                                    .suffix("s")
                                    .max_decimals(2),
                            );
                            ui.label("→");
                            ui.add(
                                egui::DragValue::new(&mut fx.end_secs)
                                    .range((fx.start_secs + 0.05).min(dur_max)..=dur_max)
                                    .speed(0.05)
                                    .suffix("s")
                                    .max_decimals(2),
                            );
                        });
                        ui.add_space(3.0);
                        let is_painting = self.timeline_paint_target
                            == Some(TimelinePaintTarget::Effect(sel_id));
                        if ui
                            .small_button(if is_painting {
                                "Drag on timeline... (Cancel)"
                            } else {
                                "Paint Range on Timeline"
                            })
                            .clicked()
                        {
                            self.timeline_paint_target = if is_painting {
                                None
                            } else {
                                Some(TimelinePaintTarget::Effect(sel_id))
                            };
                        }
                    }
                }
            });
        });

        if let Some(id) = remove_id {
            self.effects.retain(|e| e.id != id);
            if self.selected_effect_id == Some(id) {
                self.selected_effect_id = self.effects.first().map(|e| e.id);
            }
            if self.timeline_paint_target == Some(TimelinePaintTarget::Effect(id)) {
                self.timeline_paint_target = None;
            }
        }
        if let Some(t) = jump_to {
            self.player.seek_to(t, ctx);
        }
    }

    fn render_images_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        exporting: bool,
    ) {
        ui.add_enabled_ui(!exporting, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::section_heading("IMAGE OVERLAYS"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let on = self.images_enabled;
                    let toggle_btn = ui.add(
                        egui::Button::new(
                            RichText::new(if on { "ON" } else { "OFF" })
                                .monospace()
                                .strong()
                                .size(11.0)
                                .color(if on {
                                    Color32::WHITE
                                } else {
                                    theme::TEXT_MUTED
                                }),
                        )
                        .fill(if on {
                            theme::EMERALD_BTN
                        } else {
                            theme::BG_BTN_IDLE
                        })
                        .stroke(if on {
                            Stroke::new(1.0_f32, theme::EMERALD)
                        } else {
                            Stroke::new(1.0_f32, theme::BORDER_WELL)
                        })
                        .min_size(Vec2::new(48.0, 22.0)),
                    );
                    if toggle_btn
                        .on_hover_text("Toggle image/video overlays ON / OFF")
                        .clicked()
                    {
                        self.images_enabled = !self.images_enabled;
                        if !self.images_enabled {
                            self.dragging_overlay_id = None;
                        }
                        self.sync_external_audios_to_player(ctx);
                    }
                });
            });
            ui.add_space(6.0);

            if !self.images_enabled && !self.overlays.is_empty() {
                ui.label(
                    RichText::new("Image overlays are OFF (hidden in preview and export). Click ON above to enable.")
                        .size(11.0)
                        .color(theme::AMBER),
                );
                ui.add_space(4.0);
            }

            ui.horizontal(|ui| {
                let add_btn = ui.add_enabled(
                    self.image_dialog_rx.is_none(),
                    egui::Button::new(
                        RichText::new("+ Load Image / Video...")
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(theme::CYAN_FILL)
                    .stroke(Stroke::new(1.0_f32, theme::CYAN))
                    .min_size(Vec2::new(166.0, 28.0)),
                );
                if add_btn
                    .on_hover_text(
                        "Pick one or more images, animated GIFs/WebPs/APNGs, or videos to overlay on the video",
                    )
                    .clicked()
                {
                    self.open_image_overlay_picker(ctx);
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !self.overlays.is_empty() && ui.small_button("Clear All").clicked() {
                        self.overlays.clear();
                        self.overlay_textures.clear();
                        self.overlay_texture_frame.clear();
                        self.selected_overlay_id = None;
                        self.dragging_overlay_id = None;
                        self.sync_external_audios_to_player(ctx);
                    }
                });
            });

            ui.add_space(6.0);

            if self.overlays.is_empty() {
                ui.label(
                    RichText::new(
                        "Load images, animated GIFs, or videos to overlay on top of your clip. Drag directly on the preview to move, resize corners, or rotate.",
                    )
                    .size(11.5)
                    .color(Color32::from_rgb(138, 146, 162)),
                );
                return;
            }

            ui.label(
                RichText::new("Drag to move/resize/rotate  •  Backspace to remove")
                    .size(11.0)
                    .color(theme::CYAN_BRIGHT),
            );
            ui.add_space(6.0);

            // Layer list (top of list = frontmost z-order)
            let mut move_up_idx: Option<usize> = None;
            let mut move_down_idx: Option<usize> = None;
            let mut remove_idx: Option<usize> = None;
            let mut overlay_audio_dirty = false;
            let len = self.overlays.len();

            for rev_i in (0..len).rev() {
                let ov_id = self.overlays[rev_i].id;
                let is_selected = self.selected_overlay_id == Some(ov_id);
                let fill = if is_selected {
                    theme::CYAN_DIM_BG
                } else {
                    theme::BG_WELL
                };
                let stroke_col = if is_selected {
                    theme::CYAN
                } else {
                    theme::BORDER_WELL
                };

                Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0_f32, stroke_col))
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut self.overlays[rev_i].enabled, "").changed() {
                                overlay_audio_dirty = true;
                            }

                            let short_name = if self.overlays[rev_i].name.len() > 16 {
                                format!("{}…", &self.overlays[rev_i].name[..15])
                            } else {
                                self.overlays[rev_i].name.clone()
                            };
                            let label_resp = ui.selectable_label(
                                is_selected,
                                RichText::new(short_name).size(12.0),
                            );
                            let hover_tip = if self.overlays[rev_i].is_video {
                                let aud = if !self.overlays[rev_i].has_audio {
                                    "no audio"
                                } else if self.overlays[rev_i].audio_enabled {
                                    "audio on"
                                } else {
                                    "audio muted"
                                };
                                format!(
                                    "{}\nVideo overlay ({}×{} • {:.2}s • {:.2}x • {aud})",
                                    self.overlays[rev_i].path.display(),
                                    self.overlays[rev_i].src_width,
                                    self.overlays[rev_i].src_height,
                                    self.overlays[rev_i].anim_duration_secs,
                                    self.overlays[rev_i].playback_speed,
                                )
                            } else if self.overlays[rev_i].is_animated_image() {
                                format!(
                                    "{}\nAnimated ({} frames • {:.2}s loop • {:.2}x)",
                                    self.overlays[rev_i].path.display(),
                                    self.overlays[rev_i].anim_frames.len(),
                                    self.overlays[rev_i].anim_duration_secs,
                                    self.overlays[rev_i].playback_speed,
                                )
                            } else {
                                self.overlays[rev_i].path.display().to_string()
                            };
                            if label_resp.on_hover_text(hover_tip).clicked() {
                                self.selected_overlay_id = Some(ov_id);
                            }
                            if self.overlays[rev_i].is_video {
                                let badge = if self.overlays[rev_i].has_audio {
                                    if self.overlays[rev_i].audio_enabled {
                                        "VID+AUD"
                                    } else {
                                        "VID MUTE"
                                    }
                                } else {
                                    "VID"
                                };
                                let col = if self.overlays[rev_i].has_audio
                                    && self.overlays[rev_i].audio_enabled
                                {
                                    theme::VIOLET
                                } else {
                                    theme::TEXT_SECONDARY
                                };
                                ui.label(RichText::new(badge).monospace().size(9.5).color(col));
                            } else if self.overlays[rev_i].is_animated_image() {
                                ui.label(
                                    RichText::new(format!(
                                        "ANIM {}f",
                                        self.overlays[rev_i].anim_frames.len()
                                    ))
                                    .monospace()
                                    .size(9.5)
                                    .color(theme::EMERALD_BRIGHT),
                                );
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .small_button("×")
                                    .on_hover_text("Remove image")
                                    .clicked()
                                {
                                    remove_idx = Some(rev_i);
                                }
                                if ui
                                    .add_enabled(rev_i > 0, egui::Button::new("▼").small())
                                    .on_hover_text("Send backward")
                                    .clicked()
                                {
                                    move_down_idx = Some(rev_i);
                                }
                                if ui
                                    .add_enabled(rev_i + 1 < len, egui::Button::new("▲").small())
                                    .on_hover_text("Bring forward")
                                    .clicked()
                                {
                                    move_up_idx = Some(rev_i);
                                }
                            });
                        });
                    });
                ui.add_space(3.0);
            }

            if let Some(i) = move_up_idx {
                if i + 1 < self.overlays.len() {
                    self.overlays.swap(i, i + 1);
                }
            }
            if let Some(i) = move_down_idx {
                if i > 0 {
                    self.overlays.swap(i, i - 1);
                }
            }
            if let Some(i) = remove_idx {
                let removed = self.overlays.remove(i);
                self.overlay_textures.remove(&removed.id);
                self.overlay_texture_frame.remove(&removed.id);
                if self.selected_overlay_id == Some(removed.id) {
                    self.selected_overlay_id = self.overlays.last().map(|o| o.id);
                }
                if self.dragging_overlay_id == Some(removed.id) {
                    self.dragging_overlay_id = None;
                }
                overlay_audio_dirty = true;
            }

            // Selected image inspector
            self.refresh_selected_overlay_time_inputs(false);
            let mut jump_to_overlay_secs: Option<f64> = None;
            let mut resync_overlay_inputs = false;
            let video_dur = self.player.duration_secs().max(0.0);
            let cur_playhead = if self.scrubbing {
                self.scrub_value
            } else {
                self.player.position_secs()
            };

            if let Some(sel_id) = self.selected_overlay_id {
                let mut duplicate_source: Option<ImageOverlay> = None;
                if let Some(ov) = self.overlays.iter_mut().find(|o| o.id == sel_id) {
                    ui.add_space(6.0);
                    theme::well_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&ov.name)
                                        .strong()
                                        .size(12.0)
                                        .color(Color32::from_rgb(210, 222, 244)),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{}×{}",
                                            ov.image.width(),
                                            ov.image.height()
                                        ))
                                        .monospace()
                                        .size(10.5)
                                        .color(Color32::from_rgb(130, 138, 154)),
                                    );
                                });
                            });

                            ui.add_space(6.0);

                            // Size (% of video width)
                            ui.horizontal(|ui| {
                                ui.add_sized([50.0, 18.0], egui::Label::new("Size"));
                                let mut size_pct = ov.scale * 100.0;
                                ui.spacing_mut().slider_width =
                                    (ui.available_width() - 68.0).max(70.0);
                                if ui
                                    .add(
                                        egui::Slider::new(&mut size_pct, 5.0..=150.0)
                                            .clamping(egui::SliderClamping::Never)
                                            .show_value(false),
                                    )
                                    .changed()
                                {
                                    ov.scale = (size_pct / 100.0).clamp(0.05, 2.5);
                                }
                                let mut dv_pct = ov.scale * 100.0;
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut dv_pct)
                                            .range(5.0..=250.0)
                                            .speed(1.0)
                                            .fixed_decimals(0)
                                            .suffix("%"),
                                    )
                                    .changed()
                                {
                                    ov.scale = (dv_pct / 100.0).clamp(0.05, 2.5);
                                }
                            });

                            // Rotation
                            ui.horizontal(|ui| {
                                ui.add_sized([50.0, 18.0], egui::Label::new("Rotate"));
                                ui.spacing_mut().slider_width =
                                    (ui.available_width() - 68.0).max(70.0);
                                ui.add(
                                    egui::Slider::new(&mut ov.rotation_deg, -180.0..=180.0)
                                        .show_value(false),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut ov.rotation_deg)
                                        .range(-360.0..=360.0)
                                        .speed(1.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([50.0, 18.0], egui::Label::new(""));
                                if ui.small_button("-90°").clicked() {
                                    ov.rotation_deg =
                                        ((ov.rotation_deg - 90.0 + 180.0).rem_euclid(360.0)) - 180.0;
                                }
                                if ui.small_button("+90°").clicked() {
                                    ov.rotation_deg =
                                        ((ov.rotation_deg + 90.0 + 180.0).rem_euclid(360.0)) - 180.0;
                                }
                                if ov.rotation_deg.abs() > 0.1 && ui.small_button("0°").clicked() {
                                    ov.rotation_deg = 0.0;
                                }
                            });

                            // Opacity
                            ui.horizontal(|ui| {
                                ui.add_sized([50.0, 18.0], egui::Label::new("Opacity"));
                                let mut op_pct = ov.opacity * 100.0;
                                ui.spacing_mut().slider_width =
                                    (ui.available_width() - 56.0).max(70.0);
                                if ui
                                    .add(
                                        egui::Slider::new(&mut op_pct, 0.0..=100.0)
                                            .show_value(false),
                                    )
                                    .changed()
                                {
                                    ov.opacity = (op_pct / 100.0).clamp(0.0, 1.0);
                                }
                                ui.monospace(format!("{:.0}%", op_pct));
                            });

                            // X position
                            ui.horizontal(|ui| {
                                ui.add_sized([50.0, 18.0], egui::Label::new("Pos X"));
                                let mut x_pct = ov.pos_x * 100.0;
                                ui.spacing_mut().slider_width =
                                    (ui.available_width() - 56.0).max(70.0);
                                if ui
                                    .add(
                                        egui::Slider::new(&mut x_pct, 0.0..=100.0)
                                            .clamping(egui::SliderClamping::Never)
                                            .show_value(false),
                                    )
                                    .changed()
                                {
                                    ov.pos_x = (x_pct / 100.0).clamp(-0.25, 1.25);
                                }
                                ui.monospace(format!("{:.0}%", x_pct));
                            });

                            // Y position
                            ui.horizontal(|ui| {
                                ui.add_sized([50.0, 18.0], egui::Label::new("Pos Y"));
                                let mut y_pct = ov.pos_y * 100.0;
                                ui.spacing_mut().slider_width =
                                    (ui.available_width() - 56.0).max(70.0);
                                if ui
                                    .add(
                                        egui::Slider::new(&mut y_pct, 0.0..=100.0)
                                            .clamping(egui::SliderClamping::Never)
                                            .show_value(false),
                                    )
                                    .changed()
                                {
                                    ov.pos_y = (y_pct / 100.0).clamp(-0.25, 1.25);
                                }
                                ui.monospace(format!("{:.0}%", y_pct));
                            });

                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if ui.small_button("Center").clicked() {
                                    ov.pos_x = 0.5;
                                    ov.pos_y = 0.5;
                                }
                                if ui.small_button("Reset Size").clicked() {
                                    ov.scale = 0.30;
                                }
                                if ui.small_button("Duplicate").clicked() {
                                    duplicate_source = Some(ov.clone());
                                }
                            });

                            if ov.is_animated() {
                                ui.add_space(6.0);
                                ui.separator();
                                ui.add_space(4.0);

                                ui.label(
                                    RichText::new("PLAYBACK & AUDIO")
                                        .monospace()
                                        .strong()
                                        .size(10.5)
                                        .color(theme::VIOLET),
                                );
                                ui.add_space(3.0);

                                // Overlay playback speed (for animated images and video overlays)
                                ui.horizontal(|ui| {
                                    ui.add_sized([50.0, 18.0], egui::Label::new("Speed"));
                                    let mut spd = ov.playback_speed as f32;
                                    ui.spacing_mut().slider_width =
                                        (ui.available_width() - 62.0).max(60.0);
                                    let sl = ui.add(
                                        egui::Slider::new(&mut spd, 0.25..=4.0)
                                            .logarithmic(true)
                                            .show_value(false),
                                    );
                                    if sl.changed() {
                                        ov.playback_speed = (spd as f64).clamp(0.25, 8.0);
                                    }
                                    if sl.drag_stopped() {
                                        overlay_audio_dirty = true;
                                    }
                                    let mut spd_dv = ov.playback_speed;
                                    let dv = ui.add(
                                        egui::DragValue::new(&mut spd_dv)
                                            .range(0.25..=8.0)
                                            .speed(0.05)
                                            .fixed_decimals(2)
                                            .suffix("x"),
                                    );
                                    if dv.changed() {
                                        ov.playback_speed = spd_dv.clamp(0.25, 8.0);
                                        overlay_audio_dirty = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.add_sized([50.0, 18.0], egui::Label::new(""));
                                    for (lbl, val) in [("0.5×", 0.5), ("1×", 1.0), ("2×", 2.0)] {
                                        let active = (ov.playback_speed - val).abs() < 0.01;
                                        if ui.selectable_label(active, lbl).clicked() {
                                            ov.playback_speed = val;
                                            overlay_audio_dirty = true;
                                        }
                                    }
                                    ui.add_space(6.0);
                                    if ui
                                        .checkbox(&mut ov.loop_playback, "Loop")
                                        .on_hover_text(
                                            "Repeat when shorter than its visible timeline window",
                                        )
                                        .changed()
                                    {
                                        overlay_audio_dirty = true;
                                    }
                                });

                                if ov.is_video {
                                    ui.add_space(3.0);
                                    if ov.has_audio {
                                        ui.horizontal(|ui| {
                                            if ui
                                                .checkbox(
                                                    &mut ov.audio_enabled,
                                                    "Include overlay audio",
                                                )
                                                .on_hover_text(
                                                    "Mix this overlaid video's audio into live preview and exported video",
                                                )
                                                .changed()
                                            {
                                                overlay_audio_dirty = true;
                                            }
                                        });
                                        if ov.audio_enabled {
                                            ui.horizontal(|ui| {
                                                ui.add_sized([50.0, 18.0], egui::Label::new("Volume"));
                                                let mut vol_pct = ov.audio_volume * 100.0;
                                                ui.spacing_mut().slider_width =
                                                    (ui.available_width() - 68.0).max(60.0);
                                                let vsl = ui.add(
                                                    egui::Slider::new(&mut vol_pct, 0.0..=500.0)
                                                        .show_value(false),
                                                );
                                                let vdv = ui.add(
                                                    egui::DragValue::new(&mut vol_pct)
                                                        .range(0.0..=1000.0)
                                                        .speed(2.0)
                                                        .suffix("%")
                                                        .max_decimals(0),
                                                );
                                                if vsl.changed() || vdv.changed() {
                                                    ov.audio_volume =
                                                        (vol_pct / 100.0).clamp(0.0, 10.0);
                                                }
                                                if vsl.drag_stopped()
                                                    || vdv.drag_stopped()
                                                    || vdv.lost_focus()
                                                {
                                                    overlay_audio_dirty = true;
                                                }
                                            });
                                            ui.horizontal(|ui| {
                                                ui.add_sized([50.0, 18.0], egui::Label::new("Pitch"));
                                                ui.spacing_mut().slider_width =
                                                    (ui.available_width() - 90.0).max(52.0);
                                                let psl = ui.add(
                                                    egui::Slider::new(
                                                        &mut ov.audio_pitch_semitones,
                                                        -12.0..=12.0,
                                                    )
                                                    .show_value(false),
                                                );
                                                let pdv = ui.add(
                                                    egui::DragValue::new(
                                                        &mut ov.audio_pitch_semitones,
                                                    )
                                                    .range(-12.0..=12.0)
                                                    .speed(0.1)
                                                    .suffix(" st")
                                                    .max_decimals(1),
                                                );
                                                if psl.drag_stopped()
                                                    || pdv.drag_stopped()
                                                    || pdv.lost_focus()
                                                {
                                                    overlay_audio_dirty = true;
                                                }
                                                if ov.audio_pitch_semitones.abs() > 0.05
                                                    && ui
                                                        .small_button("0")
                                                        .on_hover_text("Reset pitch to 0 semitones")
                                                        .clicked()
                                                {
                                                    ov.audio_pitch_semitones = 0.0;
                                                    overlay_audio_dirty = true;
                                                }
                                            });
                                        }
                                    } else {
                                        ui.label(
                                            RichText::new("Video has no audio track")
                                                .size(10.5)
                                                .color(theme::TEXT_MUTED),
                                        );
                                    }
                                }
                            }

                            if self.app_mode == AppMode::SingleClip {
                                ui.add_space(6.0);
                                ui.separator();
                                ui.add_space(4.0);

                                // ANIMATION: Timed Transforms ("Rotate / Move / Scale / Fade from X to Y") + Editable Keyframes
                                ui.label(
                                    RichText::new("TIMED TRANSFORMS & ANIMATION")
                                        .monospace()
                                        .strong()
                                        .size(10.5)
                                        .color(theme::VIOLET),
                                );
                                ui.add_space(3.0);
                                ui.horizontal(|ui| {
                                    ui.label("Fade In");
                                    ui.add(
                                        egui::DragValue::new(&mut ov.fade_in_secs)
                                            .range(0.0..=30.0)
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    )
                                    .on_hover_text("Smoothly fade overlay in from transparent");
                                    ui.label("Fade Out");
                                    ui.add(
                                        egui::DragValue::new(&mut ov.fade_out_secs)
                                            .range(0.0..=30.0)
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    )
                                    .on_hover_text("Smoothly fade overlay out to transparent");
                                });
                                ui.add_space(4.0);

                                let dur_max = self.player.duration_secs().max(0.5);
                                let play_t = self.player.position_secs().clamp(0.0, dur_max);
                                let clip_s = self.trim_start_secs;
                                let clip_e = self.trim_end_secs.max(clip_s + 0.1);

                                // Quick "Transform from X time to Y time" builder (works on images AND overlayed videos!)
                                theme::well_frame().show(ui, |ui| {
                                    ui.label(
                                        RichText::new("APPLY TRANSFORM (FROM X → Y)")
                                            .monospace()
                                            .strong()
                                            .size(9.5)
                                            .color(theme::CYAN),
                                    );
                                    ui.add_space(2.0);
                                    ui.horizontal_wrapped(|ui| {
                                        for k in OverlayTransformKind::ALL {
                                            ui.selectable_value(&mut self.ov_xf_kind, k, k.label());
                                        }
                                    });
                                    ui.add_space(3.0);
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new("From").size(11.0));
                                        ui.add(
                                            egui::DragValue::new(&mut self.ov_xf_from_secs)
                                                .range(0.0..=dur_max)
                                                .speed(0.05)
                                                .suffix("s")
                                                .max_decimals(2),
                                        );
                                        if ui
                                            .small_button("Now")
                                            .on_hover_text("Set From time to current playhead")
                                            .clicked()
                                        {
                                            self.ov_xf_from_secs = play_t;
                                            if self.ov_xf_to_secs <= self.ov_xf_from_secs + 0.05 {
                                                self.ov_xf_to_secs =
                                                    (play_t + 2.0).min(dur_max);
                                            }
                                        }
                                        ui.label(RichText::new("To").size(11.0));
                                        ui.add(
                                            egui::DragValue::new(&mut self.ov_xf_to_secs)
                                                .range(0.0..=dur_max)
                                                .speed(0.05)
                                                .suffix("s")
                                                .max_decimals(2),
                                        );
                                        if ui
                                            .small_button("Now")
                                            .on_hover_text("Set To time to current playhead")
                                            .clicked()
                                        {
                                            self.ov_xf_to_secs = play_t.max(self.ov_xf_from_secs + 0.05);
                                        }
                                    });
                                    ui.add_space(2.0);

                                    match self.ov_xf_kind {
                                        OverlayTransformKind::Rotate => {
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new("Angle").size(11.0));
                                                ui.add(
                                                    egui::DragValue::new(&mut self.ov_xf_start_rot)
                                                        .range(-1440.0..=1440.0)
                                                        .speed(2.0)
                                                        .suffix("°")
                                                        .max_decimals(0),
                                                );
                                                ui.label("→");
                                                ui.add(
                                                    egui::DragValue::new(&mut self.ov_xf_end_rot)
                                                        .range(-1440.0..=1440.0)
                                                        .speed(2.0)
                                                        .suffix("°")
                                                        .max_decimals(0),
                                                );
                                            });
                                            ui.horizontal_wrapped(|ui| {
                                                for (lbl, delta) in [
                                                    ("+90°", 90.0_f32),
                                                    ("+180°", 180.0),
                                                    ("+360°", 360.0),
                                                    ("-360°", -360.0),
                                                ] {
                                                    if ui.small_button(lbl).clicked() {
                                                        self.ov_xf_start_rot = ov.rotation_deg;
                                                        self.ov_xf_end_rot =
                                                            (ov.rotation_deg + delta)
                                                                .clamp(-1440.0, 1440.0);
                                                    }
                                                }
                                            });
                                        }
                                        OverlayTransformKind::Move => {
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new("Start").size(11.0));
                                                let mut sx = self.ov_xf_start_x * 100.0;
                                                let mut sy = self.ov_xf_start_y * 100.0;
                                                if ui
                                                    .add(
                                                        egui::DragValue::new(&mut sx)
                                                            .range(-25.0..=125.0)
                                                            .speed(1.0)
                                                            .prefix("X:")
                                                            .suffix("%")
                                                            .max_decimals(0),
                                                    )
                                                    .changed()
                                                {
                                                    self.ov_xf_start_x = sx / 100.0;
                                                }
                                                if ui
                                                    .add(
                                                        egui::DragValue::new(&mut sy)
                                                            .range(-25.0..=125.0)
                                                            .speed(1.0)
                                                            .prefix("Y:")
                                                            .suffix("%")
                                                            .max_decimals(0),
                                                    )
                                                    .changed()
                                                {
                                                    self.ov_xf_start_y = sy / 100.0;
                                                }
                                                if ui
                                                    .small_button("Cur")
                                                    .on_hover_text("Copy overlay's current position")
                                                    .clicked()
                                                {
                                                    self.ov_xf_start_x = ov.pos_x;
                                                    self.ov_xf_start_y = ov.pos_y;
                                                }
                                            });
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new("End  ").size(11.0));
                                                let mut ex = self.ov_xf_end_x * 100.0;
                                                let mut ey = self.ov_xf_end_y * 100.0;
                                                if ui
                                                    .add(
                                                        egui::DragValue::new(&mut ex)
                                                            .range(-25.0..=125.0)
                                                            .speed(1.0)
                                                            .prefix("X:")
                                                            .suffix("%")
                                                            .max_decimals(0),
                                                    )
                                                    .changed()
                                                {
                                                    self.ov_xf_end_x = ex / 100.0;
                                                }
                                                if ui
                                                    .add(
                                                        egui::DragValue::new(&mut ey)
                                                            .range(-25.0..=125.0)
                                                            .speed(1.0)
                                                            .prefix("Y:")
                                                            .suffix("%")
                                                            .max_decimals(0),
                                                    )
                                                    .changed()
                                                {
                                                    self.ov_xf_end_y = ey / 100.0;
                                                }
                                                if ui
                                                    .small_button("Cur")
                                                    .on_hover_text("Copy overlay's current position")
                                                    .clicked()
                                                {
                                                    self.ov_xf_end_x = ov.pos_x;
                                                    self.ov_xf_end_y = ov.pos_y;
                                                }
                                            });
                                        }
                                        OverlayTransformKind::Scale => {
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new("Size").size(11.0));
                                                let mut s0 = self.ov_xf_start_scale * 100.0;
                                                let mut s1 = self.ov_xf_end_scale * 100.0;
                                                if ui
                                                    .add(
                                                        egui::DragValue::new(&mut s0)
                                                            .range(5.0..=400.0)
                                                            .speed(1.0)
                                                            .suffix("%")
                                                            .max_decimals(0),
                                                    )
                                                    .changed()
                                                {
                                                    self.ov_xf_start_scale = s0 / 100.0;
                                                }
                                                ui.label("→");
                                                if ui
                                                    .add(
                                                        egui::DragValue::new(&mut s1)
                                                            .range(5.0..=400.0)
                                                            .speed(1.0)
                                                            .suffix("%")
                                                            .max_decimals(0),
                                                    )
                                                    .changed()
                                                {
                                                    self.ov_xf_end_scale = s1 / 100.0;
                                                }
                                            });
                                        }
                                        OverlayTransformKind::Fade => {
                                            ui.horizontal(|ui| {
                                                ui.label(RichText::new("Opacity").size(11.0));
                                                let mut o0 = self.ov_xf_start_opacity * 100.0;
                                                let mut o1 = self.ov_xf_end_opacity * 100.0;
                                                if ui
                                                    .add(
                                                        egui::DragValue::new(&mut o0)
                                                            .range(0.0..=100.0)
                                                            .speed(1.0)
                                                            .suffix("%")
                                                            .max_decimals(0),
                                                    )
                                                    .changed()
                                                {
                                                    self.ov_xf_start_opacity = o0 / 100.0;
                                                }
                                                ui.label("→");
                                                if ui
                                                    .add(
                                                        egui::DragValue::new(&mut o1)
                                                            .range(0.0..=100.0)
                                                            .speed(1.0)
                                                            .suffix("%")
                                                            .max_decimals(0),
                                                    )
                                                    .changed()
                                                {
                                                    self.ov_xf_end_opacity = o1 / 100.0;
                                                }
                                                if ui.small_button("In").clicked() {
                                                    self.ov_xf_start_opacity = 0.0;
                                                    self.ov_xf_end_opacity = 1.0;
                                                }
                                                if ui.small_button("Out").clicked() {
                                                    self.ov_xf_start_opacity = 1.0;
                                                    self.ov_xf_end_opacity = 0.0;
                                                }
                                            });
                                        }
                                    }

                                    ui.add_space(3.0);
                                    let (sa, sb, ea, eb) = match self.ov_xf_kind {
                                        OverlayTransformKind::Rotate => (
                                            self.ov_xf_start_rot,
                                            0.0,
                                            self.ov_xf_end_rot,
                                            0.0,
                                        ),
                                        OverlayTransformKind::Move => (
                                            self.ov_xf_start_x,
                                            self.ov_xf_start_y,
                                            self.ov_xf_end_x,
                                            self.ov_xf_end_y,
                                        ),
                                        OverlayTransformKind::Scale => (
                                            self.ov_xf_start_scale,
                                            0.0,
                                            self.ov_xf_end_scale,
                                            0.0,
                                        ),
                                        OverlayTransformKind::Fade => (
                                            self.ov_xf_start_opacity,
                                            0.0,
                                            self.ov_xf_end_opacity,
                                            0.0,
                                        ),
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(format!(
                                                    "Apply {} ({:.2}s → {:.2}s)",
                                                    self.ov_xf_kind.label(),
                                                    self.ov_xf_from_secs,
                                                    self.ov_xf_to_secs.max(self.ov_xf_from_secs + 0.05)
                                                ))
                                                .size(11.0)
                                                .strong(),
                                            )
                                            .fill(theme::VIOLET_DIM_BG),
                                        )
                                        .on_hover_text(
                                            "Animate this image or video overlay between From and To timestamps (stacks cleanly with other transforms!)",
                                        )
                                        .clicked()
                                    {
                                        ov.apply_timed_transform(
                                            self.ov_xf_kind,
                                            self.ov_xf_from_secs,
                                            self.ov_xf_to_secs,
                                            sa,
                                            sb,
                                            ea,
                                            eb,
                                            clip_s,
                                            clip_e,
                                        );
                                    }
                                });

                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .small_button("+ Keyframe at Playhead")
                                        .on_hover_text(
                                            "Record the overlay's current Position, Size, Rotation, and Opacity at the current playhead timestamp. Add 2+ keyframes to animate motion, spin, and fading!",
                                        )
                                        .clicked()
                                    {
                                        let pose = ov.evaluate_pose_at(play_t, clip_s, clip_e);
                                        let use_pose = !ov.keyframes.is_empty();
                                        ov.upsert_keyframe(OverlayKeyframe {
                                            time_secs: play_t,
                                            pos_x: if use_pose { pose.pos_x } else { ov.pos_x },
                                            pos_y: if use_pose { pose.pos_y } else { ov.pos_y },
                                            scale: if use_pose { pose.scale } else { ov.scale },
                                            rotation_deg: if use_pose {
                                                pose.rotation_deg
                                            } else {
                                                ov.rotation_deg
                                            },
                                            opacity: if use_pose { pose.opacity } else { ov.opacity },
                                        });
                                    }
                                    if !ov.keyframes.is_empty()
                                        && ui
                                            .small_button("Clear KFs")
                                            .on_hover_text("Remove all keyframes on this overlay")
                                            .clicked()
                                    {
                                        ov.keyframes.clear();
                                    }
                                });
                                if !ov.keyframes.is_empty() {
                                    ui.add_space(3.0);
                                    let mut del_kf: Option<usize> = None;
                                    let mut resort_kfs = false;
                                    for (ki, kf) in ov.keyframes.iter_mut().enumerate() {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(format!("#{}", ki + 1))
                                                    .monospace()
                                                    .size(9.5)
                                                    .color(theme::CYAN),
                                            );
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut kf.time_secs)
                                                        .range(0.0..=dur_max)
                                                        .speed(0.05)
                                                        .suffix("s")
                                                        .max_decimals(2),
                                                )
                                                .on_hover_text("Keyframe timestamp")
                                                .changed()
                                            {
                                                resort_kfs = true;
                                            }
                                            ui.add(
                                                egui::DragValue::new(&mut kf.rotation_deg)
                                                    .range(-1440.0..=1440.0)
                                                    .speed(2.0)
                                                    .suffix("°")
                                                    .max_decimals(0),
                                            )
                                            .on_hover_text("Rotation at this keyframe");
                                            let mut op_pct = kf.opacity * 100.0;
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut op_pct)
                                                        .range(0.0..=100.0)
                                                        .speed(1.0)
                                                        .suffix("%")
                                                        .max_decimals(0),
                                                )
                                                .on_hover_text("Opacity at this keyframe")
                                                .changed()
                                            {
                                                kf.opacity = (op_pct / 100.0).clamp(0.0, 1.0);
                                            }
                                            if ui.small_button("Go").clicked() {
                                                jump_to_overlay_secs = Some(kf.time_secs);
                                            }
                                            if ui.small_button("×").clicked() {
                                                del_kf = Some(ki);
                                            }
                                        });
                                    }
                                    if let Some(ki) = del_kf {
                                        ov.keyframes.remove(ki);
                                    }
                                    if resort_kfs {
                                        ov.keyframes.sort_by(|a, b| {
                                            a.time_secs
                                                .partial_cmp(&b.time_secs)
                                                .unwrap_or(std::cmp::Ordering::Equal)
                                        });
                                    }
                                }

                                ui.add_space(6.0);
                                ui.separator();
                                ui.add_space(4.0);

                                ui.label(
                                    RichText::new("ON-SCREEN TIMING")
                                        .monospace()
                                        .strong()
                                        .size(10.5)
                                        .color(theme::CYAN),
                                );
                                ui.add_space(3.0);

                                // Appear at (Start)
                                ui.horizontal(|ui| {
                                    ui.add_sized([50.0, 18.0], egui::Label::new("Show at"));
                                    let mut edit =
                                        egui::TextEdit::singleline(&mut self.overlay_start_input)
                                            .desired_width(78.0)
                                            .font(egui::TextStyle::Monospace)
                                            .hint_text("Start");
                                    if !self.overlay_start_valid {
                                        edit = edit.text_color(theme::CRIMSON);
                                    }
                                    let resp = ui.add(edit).on_hover_text(
                                        "Timestamp when this image appears on screen (leave blank for start of video)",
                                    );
                                    if resp.changed() || resp.lost_focus() {
                                        let trimmed = self.overlay_start_input.trim();
                                        if trimmed.is_empty() {
                                            ov.start_secs = None;
                                            self.overlay_start_valid = true;
                                        } else if let Ok(v) = parse_timestamp(trimmed) {
                                            let clamped = if video_dur > 0.0 {
                                                v.clamp(0.0, video_dur)
                                            } else {
                                                v.max(0.0)
                                            };
                                            ov.start_secs = Some(clamped);
                                            if let Some(e) = ov.end_secs {
                                                if e <= clamped + 0.05 {
                                                    let ne = if video_dur > 0.0 {
                                                        (clamped + 1.0).min(video_dur)
                                                    } else {
                                                        clamped + 1.0
                                                    };
                                                    ov.end_secs = Some(ne);
                                                    self.overlay_end_input =
                                                        format_timestamp(ne, true);
                                                }
                                            }
                                            self.overlay_start_valid = true;
                                            if resp.lost_focus() {
                                                self.overlay_start_input =
                                                    format_timestamp(clamped, true);
                                            }
                                        } else {
                                            self.overlay_start_valid = false;
                                        }
                                    }
                                    if ui
                                        .small_button("Now")
                                        .on_hover_text("Appear at current playhead position")
                                        .clicked()
                                    {
                                        ov.start_secs = Some(cur_playhead);
                                        if let Some(e) = ov.end_secs {
                                            if e <= cur_playhead + 0.05 {
                                                ov.end_secs = Some(if video_dur > 0.0 {
                                                    (cur_playhead + 2.0).min(video_dur)
                                                } else {
                                                    cur_playhead + 2.0
                                                });
                                            }
                                        }
                                        resync_overlay_inputs = true;
                                    }
                                });

                                ui.add_space(2.0);

                                // Hide at (End)
                                ui.horizontal(|ui| {
                                    ui.add_sized([50.0, 18.0], egui::Label::new("Hide at"));
                                    let mut edit =
                                        egui::TextEdit::singleline(&mut self.overlay_end_input)
                                            .desired_width(78.0)
                                            .font(egui::TextStyle::Monospace)
                                            .hint_text("Clip finish");
                                    if !self.overlay_end_valid {
                                        edit = edit.text_color(theme::CRIMSON);
                                    }
                                    let resp = ui.add(edit).on_hover_text(
                                        "Timestamp when this image disappears (leave blank to automatically follow Clip Finish)",
                                    );
                                    if resp.changed() || resp.lost_focus() {
                                        let trimmed = self.overlay_end_input.trim();
                                        if trimmed.is_empty() {
                                            ov.end_secs = None;
                                            self.overlay_end_valid = true;
                                        } else if let Ok(v) = parse_timestamp(trimmed) {
                                            let s = ov.start_secs.unwrap_or(self.trim_start_secs);
                                            let clamped = if video_dur > 0.0 {
                                                v.clamp((s + 0.05).min(video_dur), video_dur)
                                            } else {
                                                v.max(s + 0.05)
                                            };
                                            ov.end_secs = Some(clamped);
                                            self.overlay_end_valid = true;
                                            if resp.lost_focus() {
                                                self.overlay_end_input =
                                                    format_timestamp(clamped, true);
                                            }
                                        } else {
                                            self.overlay_end_valid = false;
                                        }
                                    }
                                    if ui
                                        .small_button("Now")
                                        .on_hover_text("Hide at current playhead position")
                                        .clicked()
                                    {
                                        let s = ov.start_secs.unwrap_or(self.trim_start_secs);
                                        let e = if video_dur > 0.0 {
                                            cur_playhead.clamp((s + 0.05).min(video_dur), video_dur)
                                        } else {
                                            cur_playhead.max(s + 0.05)
                                        };
                                        ov.end_secs = Some(e);
                                        resync_overlay_inputs = true;
                                    }
                                });

                                ui.add_space(2.0);

                                // Duration control
                                let clip_end = if self.trim_end_secs > self.trim_start_secs {
                                    self.trim_end_secs
                                } else if video_dur > 0.0 {
                                    video_dur
                                } else {
                                    5.0
                                };
                                let eff_start = ov.start_secs.unwrap_or(self.trim_start_secs);
                                let eff_end = ov.end_secs.unwrap_or(clip_end);
                                let mut dur_secs = (eff_end - eff_start).max(0.1);
                                ui.horizontal(|ui| {
                                    ui.add_sized([50.0, 18.0], egui::Label::new("Length"));
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut dur_secs)
                                                .range(0.05..=3600.0)
                                                .speed(0.1)
                                                .fixed_decimals(2)
                                                .suffix("s"),
                                        )
                                        .on_hover_text(
                                            "How long this image stays visible on screen",
                                        )
                                        .changed()
                                    {
                                        let s = ov.start_secs.unwrap_or(self.trim_start_secs);
                                        ov.start_secs = Some(s);
                                        let ne = if video_dur > 0.0 {
                                            (s + dur_secs).min(video_dur)
                                        } else {
                                            s + dur_secs
                                        };
                                        ov.end_secs = Some(ne);
                                        resync_overlay_inputs = true;
                                    }
                                    if ui
                                        .small_button("At Now (2s)")
                                        .on_hover_text("Show this image for 2 seconds starting at the playhead")
                                        .clicked()
                                    {
                                        ov.start_secs = Some(cur_playhead);
                                        let ne = (cur_playhead + 2.0).min(clip_end);
                                        ov.end_secs = Some(ne.max(cur_playhead + 0.05));
                                        resync_overlay_inputs = true;
                                    }
                                    if ov.has_custom_timing()
                                        && ui
                                            .small_button("Full Clip")
                                            .on_hover_text("Automatically match Clip Start → Clip Finish")
                                            .clicked()
                                    {
                                        ov.start_secs = None;
                                        ov.end_secs = None;
                                        resync_overlay_inputs = true;
                                    }
                                });

                                ui.add_space(3.0);
                                let is_painting = self.timeline_paint_target
                                    == Some(TimelinePaintTarget::Overlay(sel_id));
                                ui.horizontal(|ui| {
                                    let btn_text = if is_painting {
                                        "Drag on timeline... (Cancel)"
                                    } else {
                                        "Select on Timeline"
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(btn_text)
                                                    .size(10.5)
                                                    .strong()
                                                    .color(if is_painting {
                                                        Color32::WHITE
                                                    } else {
                                                        theme::CYAN_BRIGHT
                                                    }),
                                            )
                                            .fill(if is_painting {
                                                theme::CYAN_FILL
                                            } else {
                                                theme::BG_BTN_IDLE
                                            })
                                            .stroke(Stroke::new(1.0_f32, theme::CYAN)),
                                        )
                                        .on_hover_text(
                                            "Drag on this image's timeline lane to pick when it appears and disappears",
                                        )
                                        .clicked()
                                    {
                                        self.timeline_paint_target = if is_painting {
                                            None
                                        } else {
                                            Some(TimelinePaintTarget::Overlay(sel_id))
                                        };
                                    }
                                    if !ov.is_visible_at_in_clip(cur_playhead, clip_end) && ov.enabled {
                                        if ui
                                            .small_button("Jump to Image")
                                            .on_hover_text(
                                                "Seek playhead to when this image appears",
                                            )
                                            .clicked()
                                        {
                                            jump_to_overlay_secs = Some(ov.start_secs.unwrap_or(self.trim_start_secs));
                                        }
                                    }
                                });
                            }
                        });
                }

                if resync_overlay_inputs {
                    self.refresh_selected_overlay_time_inputs(true);
                    overlay_audio_dirty = true;
                }
                if let Some(t) = jump_to_overlay_secs {
                    self.player.seek_to(t, ctx);
                }

                if let Some(mut dup) = duplicate_source {
                    let new_id = self.next_overlay_id;
                    self.next_overlay_id += 1;
                    dup.id = new_id;
                    dup.pos_x = (dup.pos_x + 0.05).clamp(0.05, 0.95);
                    dup.pos_y = (dup.pos_y + 0.05).clamp(0.05, 0.95);
                    let w = dup.image.width() as usize;
                    let h = dup.image.height() as usize;
                    let color_img = ColorImage::from_rgba_unmultiplied([w, h], dup.image.as_raw());
                    let tex = ctx.load_texture(
                        format!("image_overlay_{new_id}"),
                        color_img,
                        TextureOptions::LINEAR,
                    );
                    self.overlay_textures.insert(new_id, tex);
                    self.selected_overlay_id = Some(new_id);
                    self.overlays.push(dup);
                    self.refresh_selected_overlay_time_inputs(true);
                    overlay_audio_dirty = true;
                }

                if overlay_audio_dirty {
                    self.sync_external_audios_to_player(ctx);
                }
            }
        });
    }

    fn render_anim_export_controls(&mut self, ui: &mut egui::Ui) {
        let prev_fmt = self.anim_format;
        let prev_q = self.anim_quality;

        // Format selector: GIF (gifski) | Animated WebP | Animated AVIF | APNG
        ui.horizontal(|ui| {
            ui.add_sized([74.0, 22.0], egui::Label::new("Format"));
            egui::ComboBox::from_id_salt("anim_format_combo")
                .width(ui.available_width())
                .selected_text(self.anim_format.label())
                .show_ui(ui, |ui| {
                    for fmt in AnimFormat::ALL {
                        let avail = fmt.is_available(&self.available_encoders);
                        let label = if avail {
                            fmt.label().to_string()
                        } else {
                            format!("{} (unavailable)", fmt.label())
                        };
                        ui.add_enabled_ui(avail, |ui| {
                            ui.selectable_value(&mut self.anim_format, fmt, label);
                        });
                    }
                });
        });

        ui.add_space(6.0);

        // Quality preset selector
        ui.horizontal(|ui| {
            ui.add_sized([74.0, 22.0], egui::Label::new("Quality"));
            egui::ComboBox::from_id_salt("anim_quality_combo")
                .width(ui.available_width())
                .selected_text(self.anim_quality.label())
                .show_ui(ui, |ui| {
                    for q in QualityPreset::ALL {
                        ui.selectable_value(&mut self.anim_quality, q, q.label());
                    }
                });
        });

        if self.anim_format != prev_fmt || self.anim_quality != prev_q {
            let keep_fps = self.anim_advanced.fps.clamp(1.0, self.anim_format.max_fps());
            let keep_loop = self.anim_advanced.loop_mode;
            let keep_pp = self.anim_advanced.ping_pong;
            let keep_trim = self.anim_advanced.trim_transparency;
            self.anim_advanced =
                AnimAdvancedSettings::from_preset(self.anim_format, self.anim_quality, keep_fps);
            self.anim_advanced.loop_mode = keep_loop;
            self.anim_advanced.ping_pong = keep_pp;
            self.anim_advanced.trim_transparency = keep_trim;
        }

        let preset_defaults = AnimAdvancedSettings::from_preset(
            self.anim_format,
            self.anim_quality,
            self.anim_advanced.fps,
        );
        let is_modified = self.anim_advanced != preset_defaults;

        // Live summary badge
        ui.add_space(4.0);
        theme::telemetry_badge_frame().show(ui, |ui| {
            let mut text = self
                .anim_advanced
                .summary(self.anim_format, &self.available_encoders);
            if is_modified {
                text.push_str("  (custom)");
            }
            ui.label(
                RichText::new(text)
                    .monospace()
                    .size(11.0)
                    .color(theme::CYAN_BRIGHT),
            );
        });

        ui.add_space(6.0);

        // FPS control
        let max_fps = self.anim_format.max_fps();
        ui.horizontal(|ui| {
            ui.add_sized([74.0, 20.0], egui::Label::new("FPS"));
            ui.add(
                egui::DragValue::new(&mut self.anim_advanced.fps)
                    .range(1.0..=max_fps)
                    .speed(0.5)
                    .fixed_decimals(0),
            );
            for preset in [12.0, 15.0, 24.0, 30.0] {
                if ui.small_button(format!("{preset:.0}")).clicked() {
                    self.anim_advanced.fps = preset;
                }
            }
            if ui
                .small_button("Src")
                .on_hover_text("Match source video FPS (capped to format max)")
                .clicked()
            {
                self.anim_advanced.fps = self.player.fps().clamp(1.0, max_fps).round();
            }
        });

        ui.add_space(4.0);

        // Loop mode + Ping-Pong bounce
        ui.horizontal(|ui| {
            ui.add_sized([74.0, 20.0], egui::Label::new("Loop"));
            let mut loop_choice = match self.anim_advanced.loop_mode {
                LoopMode::Infinite => 0,
                LoopMode::Once => 1,
                LoopMode::Count(_) => 2,
            };
            egui::ComboBox::from_id_salt("anim_loop_combo")
                .width(96.0)
                .selected_text(self.anim_advanced.loop_mode.label())
                .show_ui(ui, |ui| {
                    if ui.selectable_value(&mut loop_choice, 0, "Infinite").clicked() {
                        self.anim_advanced.loop_mode = LoopMode::Infinite;
                    }
                    if ui.selectable_value(&mut loop_choice, 1, "Play Once").clicked() {
                        self.anim_advanced.loop_mode = LoopMode::Once;
                    }
                    if ui.selectable_value(&mut loop_choice, 2, "Custom...").clicked() {
                        if !matches!(self.anim_advanced.loop_mode, LoopMode::Count(_)) {
                            self.anim_advanced.loop_mode = LoopMode::Count(3);
                        }
                    }
                });
            if let LoopMode::Count(ref mut n) = self.anim_advanced.loop_mode {
                ui.add(egui::DragValue::new(n).range(2..=100).suffix("×"));
            }
        });

        ui.checkbox(
            &mut self.anim_advanced.ping_pong,
            "Ping-Pong (bounce forward & reverse)",
        );

        ui.checkbox(
            &mut self.anim_advanced.trim_transparency,
            "Trim transparency (auto-crop empty borders)",
        )
        .on_hover_text(
            "Detects transparent margins across all frames (e.g. a 1000×1000 GIF that is half transparent) and resizes output to the tight non-transparent bounding box.",
        );

        ui.add_space(4.0);

        // Format-specific Advanced Options dropdown
        egui::CollapsingHeader::new(
            RichText::new(if is_modified {
                "Advanced Format Options (modified)"
            } else {
                "Advanced Format Options"
            })
            .size(12.0),
        )
        .default_open(false)
        .show(ui, |ui| {
            theme::well_frame().show(ui, |ui| {
                    match self.anim_format {
                        AnimFormat::Gif => {
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Quality"));
                                ui.add(
                                    egui::DragValue::new(&mut self.anim_advanced.gif_quality)
                                        .range(1..=100),
                                );
                                ui.label(
                                    RichText::new("(1–100)")
                                        .size(11.0)
                                        .color(Color32::from_rgb(130, 138, 154)),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Motion Q"));
                                ui.add(
                                    egui::DragValue::new(
                                        &mut self.anim_advanced.gif_motion_quality,
                                    )
                                    .range(1..=100),
                                )
                                .on_hover_text("Lower values compress motion smear more aggressively");
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Lossy Q"));
                                ui.add(
                                    egui::DragValue::new(
                                        &mut self.anim_advanced.gif_lossy_quality,
                                    )
                                    .range(1..=100),
                                );
                            });
                            ui.checkbox(
                                &mut self.anim_advanced.gif_fast,
                                "Fast mode (~3× faster, lower palette quality)",
                            );
                            ui.checkbox(
                                &mut self.anim_advanced.gif_extra_effort,
                                "Extra effort (slower, maximum quality)",
                            );
                        }
                        AnimFormat::WebP => {
                            ui.checkbox(&mut self.anim_advanced.webp_lossless, "Lossless WebP");
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Quality"));
                                ui.add(
                                    egui::DragValue::new(&mut self.anim_advanced.webp_quality)
                                        .range(0..=100),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Compression"));
                                ui.add(
                                    egui::DragValue::new(
                                        &mut self.anim_advanced.webp_compression_level,
                                    )
                                    .range(0..=6),
                                )
                                .on_hover_text("0 = fastest, 6 = smallest file");
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Preset"));
                                egui::ComboBox::from_id_salt("webp_preset_combo")
                                    .width(ui.available_width())
                                    .selected_text(&self.anim_advanced.webp_preset)
                                    .show_ui(ui, |ui| {
                                        for p in [
                                            "default", "picture", "photo", "drawing", "icon",
                                            "text",
                                        ] {
                                            ui.selectable_value(
                                                &mut self.anim_advanced.webp_preset,
                                                p.to_string(),
                                                p,
                                            );
                                        }
                                    });
                            });
                        }
                        AnimFormat::Avif => {
                            ui.checkbox(&mut self.anim_advanced.avif_lossless, "Lossless AVIF");
                            ui.add_enabled_ui(!self.anim_advanced.avif_lossless, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_sized([82.0, 18.0], egui::Label::new("CRF"));
                                    ui.add(
                                        egui::DragValue::new(&mut self.anim_advanced.avif_crf)
                                            .range(0..=63),
                                    )
                                    .on_hover_text("Lower = higher quality, larger file");
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Preset"));
                                egui::ComboBox::from_id_salt("avif_preset_combo")
                                    .width(ui.available_width())
                                    .selected_text(&self.anim_advanced.avif_preset)
                                    .show_ui(ui, |ui| {
                                        for p in [
                                            "2", "3", "4", "5", "6", "7", "8", "9", "10", "11",
                                            "12",
                                        ] {
                                            ui.selectable_value(
                                                &mut self.anim_advanced.avif_preset,
                                                p.to_string(),
                                                p,
                                            );
                                        }
                                    });
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Pix Fmt"));
                                egui::ComboBox::from_id_salt("avif_pixfmt_combo")
                                    .width(ui.available_width())
                                    .selected_text(&self.anim_advanced.avif_pix_fmt)
                                    .show_ui(ui, |ui| {
                                        for fmt in ["yuv420p", "yuv420p10le"] {
                                            ui.selectable_value(
                                                &mut self.anim_advanced.avif_pix_fmt,
                                                fmt.to_string(),
                                                fmt,
                                            );
                                        }
                                    });
                            });
                        }
                        AnimFormat::Apng => {
                            ui.checkbox(
                                &mut self.anim_advanced.apng_lossless_rgb24,
                                "Full 24-bit Lossless RGB",
                            );
                            ui.add_enabled_ui(!self.anim_advanced.apng_lossless_rgb24, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_sized([82.0, 18.0], egui::Label::new("Max Colors"));
                                    ui.add(
                                        egui::DragValue::new(
                                            &mut self.anim_advanced.apng_palette_colors,
                                        )
                                        .range(16..=256),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.add_sized([82.0, 18.0], egui::Label::new("Dither"));
                                    egui::ComboBox::from_id_salt("apng_dither_combo")
                                        .width(ui.available_width())
                                        .selected_text(&self.anim_advanced.apng_dither)
                                        .show_ui(ui, |ui| {
                                            for d in [
                                                "sierra2_4a",
                                                "floyd_steinberg",
                                                "bayer",
                                                "none",
                                            ] {
                                                ui.selectable_value(
                                                    &mut self.anim_advanced.apng_dither,
                                                    d.to_string(),
                                                    d,
                                                );
                                            }
                                        });
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Predictor"));
                                egui::ComboBox::from_id_salt("apng_pred_combo")
                                    .width(ui.available_width())
                                    .selected_text(&self.anim_advanced.apng_pred)
                                    .show_ui(ui, |ui| {
                                        for p in ["mixed", "paeth", "avg", "up", "sub", "none"] {
                                            ui.selectable_value(
                                                &mut self.anim_advanced.apng_pred,
                                                p.to_string(),
                                                p,
                                            );
                                        }
                                    });
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Compression"));
                                ui.add(
                                    egui::DragValue::new(
                                        &mut self.anim_advanced.apng_compression_level,
                                    )
                                    .range(0..=9),
                                );
                            });
                        }
                    }

                    if self.anim_format != AnimFormat::Gif {
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new("Extra FFmpeg args")
                                .size(11.0)
                                .color(Color32::from_rgb(154, 163, 178)),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.anim_advanced.extra_args)
                                .desired_width(ui.available_width())
                                .font(egui::TextStyle::Monospace)
                                .hint_text("Optional extra FFmpeg flags"),
                        );
                    }

                    if is_modified {
                        ui.add_space(4.0);
                        if ui.small_button("Reset to Preset Defaults").clicked() {
                            self.anim_advanced = preset_defaults;
                        }
                    }
                });
        });
    }

    fn render_text_editor_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        exporting: bool,
    ) {
        ui.add_enabled_ui(!exporting, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::section_heading("TEXT OVERLAY"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let on = self.caption.is_enabled();
                    let toggle_btn = ui.add(
                        egui::Button::new(
                            RichText::new(if on { "ON" } else { "OFF" })
                                .monospace()
                                .strong()
                                .size(11.0)
                                .color(if on {
                                    Color32::WHITE
                                } else {
                                    theme::TEXT_MUTED
                                }),
                        )
                        .fill(if on {
                            theme::EMERALD_BTN
                        } else {
                            theme::BG_BTN_IDLE
                        })
                        .stroke(if on {
                            Stroke::new(1.0_f32, theme::EMERALD)
                        } else {
                            Stroke::new(1.0_f32, theme::BORDER_WELL)
                        })
                        .min_size(Vec2::new(48.0, 22.0)),
                    );
                    if toggle_btn
                        .on_hover_text("Toggle text overlay ON / OFF")
                        .clicked()
                    {
                        self.caption.toggle_enabled();
                    }
                });
            });
            ui.add_space(6.0);

            // Simultaneous text type toggles: Above Video | Top / Bottom | Free Floating (enable any combination!)
            let mut above_on = self.caption.is_above_enabled();
            let mut top_bot_on = self.caption.is_top_bottom_enabled();
            let mut free_on = self.caption.is_free_enabled();

            ui.horizontal_wrapped(|ui| {
                if ui
                    .toggle_value(&mut above_on, RichText::new("Above Video").size(11.0))
                    .on_hover_text("Add a caption banner above the video (can be combined with On-Video text)")
                    .changed()
                {
                    if self.caption.mode == CaptionMode::Off && above_on {
                        self.caption.switch_mode(CaptionMode::AboveContent);
                    }
                    self.caption.above_enabled = above_on;
                    if !above_on && self.caption.mode == CaptionMode::AboveContent {
                        if top_bot_on || free_on {
                            self.caption.mode = CaptionMode::OnContent;
                        } else {
                            self.caption.mode = CaptionMode::Off;
                        }
                    }
                }
                if ui
                    .toggle_value(&mut top_bot_on, RichText::new("Top / Bottom").size(11.0))
                    .on_hover_text("Classic top & bottom caption text on the video (can combine with Above Video & Free Floating)")
                    .changed()
                {
                    if self.caption.mode == CaptionMode::Off && top_bot_on {
                        self.caption.switch_mode(CaptionMode::OnContent);
                        self.caption.free_position = false;
                    }
                    self.caption.top_bottom_enabled = top_bot_on;
                    if !top_bot_on && self.caption.mode == CaptionMode::OnContent && !self.caption.free_position {
                        if free_on {
                            self.caption.free_position = true;
                        } else if above_on {
                            self.caption.mode = CaptionMode::AboveContent;
                        } else {
                            self.caption.mode = CaptionMode::Off;
                        }
                    }
                }
                if ui
                    .toggle_value(&mut free_on, RichText::new("Free Floating").size(11.0))
                    .on_hover_text(
                        "Place one or more text labels anywhere on the frame — drag to move, resize corners, or rotate (can combine with Above Video & Top/Bottom)",
                    )
                    .changed()
                {
                    if self.caption.mode == CaptionMode::Off && free_on {
                        self.caption.switch_mode(CaptionMode::OnContent);
                        self.caption.free_position = true;
                    }
                    self.caption.free_enabled = free_on;
                    if !free_on && self.caption.mode == CaptionMode::OnContent && self.caption.free_position {
                        if top_bot_on {
                            self.caption.free_position = false;
                        } else if above_on {
                            self.caption.mode = CaptionMode::AboveContent;
                        } else {
                            self.caption.mode = CaptionMode::Off;
                        }
                    }
                }
            });

            if self.caption.mode == CaptionMode::Off {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Text overlay is OFF. Click ON above or toggle any combination of 'Above Video', 'Top / Bottom', and 'Free Floating'.",
                    )
                    .size(11.5)
                    .color(Color32::from_rgb(138, 146, 162)),
                );
                return;
            }

            ui.add_space(6.0);
            let dur_max = self.player.duration_secs().max(0.1);
            let cur_pos = self.player.position_secs().clamp(0.0, dur_max);
            let clip_s = self.trim_start_secs;
            let clip_e = self.trim_end_secs.max(clip_s + 0.1);
            let mut jump_to_text_kf: Option<f64> = None;

            // 1) Above Video Banner section
            if self.caption.is_above_enabled() {
                theme::well_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("ABOVE VIDEO BANNER")
                            .monospace()
                            .strong()
                            .size(10.5)
                            .color(theme::CYAN),
                    );
                    ui.add(
                        egui::TextEdit::multiline(&mut self.caption.caption_text)
                            .desired_rows(2)
                            .desired_width(ui.available_width())
                            .hint_text("Type text to display above the video (emojis supported)..."),
                    );
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        ui.add_sized([48.0, 18.0], egui::Label::new(RichText::new("Color").size(11.0)));
                        egui::color_picker::color_edit_button_srgb(
                            ui,
                            &mut self.caption.above_text_color,
                        );
                        for (name, rgb) in [
                            ("Black", [16u8, 16, 16]),
                            ("White", [255u8, 255, 255]),
                            ("Yellow", [255u8, 232, 48]),
                            ("Red", [235u8, 52, 52]),
                        ] {
                            let swatch = ui.add(
                                egui::Button::new("")
                                    .fill(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                    .min_size(Vec2::new(16.0, 16.0)),
                            );
                            if swatch.on_hover_text(name).clicked() {
                                self.caption.above_text_color = rgb;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.add_sized([48.0, 18.0], egui::Label::new(RichText::new("BG").size(11.0)));
                        egui::color_picker::color_edit_button_srgb(
                            ui,
                            &mut self.caption.banner_bg_color,
                        );
                        for (name, rgb) in [
                            ("White", [255u8, 255, 255]),
                            ("Black", [12u8, 12, 12]),
                            ("Dark Slate", [28u8, 31, 38]),
                        ] {
                            let swatch = ui.add(
                                egui::Button::new("")
                                    .fill(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                    .min_size(Vec2::new(16.0, 16.0)),
                            );
                            if swatch.on_hover_text(name).clicked() {
                                self.caption.banner_bg_color = rgb;
                            }
                        }
                    });
                    ui.add_space(2.0);
                    ui.checkbox(
                        &mut self.caption.banner_grow_height,
                        "Grow banner height (keep full font size)",
                    )
                    .on_hover_text(
                        "ON: top caption banner expands taller freely at full font size.\nOFF: auto-shrinks font size to keep the top banner compact.",
                    );
                });
                ui.add_space(5.0);
            }

            // 2) Top / Bottom section
            if self.caption.is_top_bottom_enabled() {
                theme::well_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("TOP / BOTTOM TEXT")
                                .monospace()
                                .strong()
                                .size(10.5)
                                .color(theme::CYAN),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .checkbox(&mut self.caption.top_bottom_timed, "On Timeline")
                                .on_hover_text("Toggle ON to control when Top/Bottom text appears on the timeline (OFF = always visible)")
                                .changed()
                                && self.caption.top_bottom_timed
                                && self.caption.top_bottom_start_secs.is_none()
                            {
                                self.caption.top_bottom_start_secs = Some(cur_pos);
                                self.caption.top_bottom_end_secs = Some((cur_pos + 3.0).min(dur_max));
                            }
                        });
                    });
                    ui.add(
                        egui::TextEdit::multiline(&mut self.caption.top_text)
                            .desired_rows(2)
                            .desired_width(ui.available_width())
                            .hint_text("Top text (emojis supported)"),
                    );
                    ui.add_space(3.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.caption.bottom_text)
                            .desired_rows(2)
                            .desired_width(ui.available_width())
                            .hint_text("Bottom text (optional)"),
                    );
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        ui.add_sized([48.0, 18.0], egui::Label::new(RichText::new("Color").size(11.0)));
                        egui::color_picker::color_edit_button_srgb(
                            ui,
                            &mut self.caption.top_bottom_text_color,
                        );
                        for (name, rgb) in [
                            ("White", [255u8, 255, 255]),
                            ("Black", [16u8, 16, 16]),
                            ("Yellow", [255u8, 232, 48]),
                            ("Red", [235u8, 52, 52]),
                        ] {
                            let swatch = ui.add(
                                egui::Button::new("")
                                    .fill(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                    .min_size(Vec2::new(16.0, 16.0)),
                            );
                            if swatch.on_hover_text(name).clicked() {
                                self.caption.top_bottom_text_color = rgb;
                            }
                        }
                    });
                    if self.caption.top_bottom_timed {
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            let mut s = self.caption.top_bottom_start_secs.unwrap_or(0.0);
                            let mut e = self
                                .caption
                                .top_bottom_end_secs
                                .unwrap_or(self.trim_end_secs.max(s + 0.1));
                            ui.label("Show");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut s)
                                        .range(0.0..=(e - 0.05).max(0.0))
                                        .speed(0.05)
                                        .suffix("s")
                                        .max_decimals(2),
                                )
                                .changed()
                            {
                                self.caption.top_bottom_start_secs = Some(s);
                            }
                            ui.label("to");
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut e)
                                            .range((s + 0.05).min(dur_max)..=dur_max)
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    )
                                    .changed()
                                {
                                    self.caption.top_bottom_end_secs = Some(e);
                                }
                            });
                            if let Some(jt) = render_timed_text_transform_controls(
                                ui,
                                "tb_text_xf",
                                &mut self.txt_xf,
                                &mut self.caption.top_bottom_fade_in_secs,
                                &mut self.caption.top_bottom_fade_out_secs,
                                &mut self.caption.top_bottom_keyframes,
                                EvaluatedOverlayPose {
                                    pos_x: 0.5,
                                    pos_y: 0.5,
                                    scale: 1.0,
                                    rotation_deg: 0.0,
                                    opacity: 1.0,
                                },
                                self.caption.top_bottom_start_secs,
                                self.caption.top_bottom_end_secs,
                                0.1,
                                4.0,
                                cur_pos,
                                dur_max,
                                clip_s,
                                clip_e,
                            ) {
                                jump_to_text_kf = Some(jt);
                            }
                        }
                });
                ui.add_space(5.0);
            }

            // 3) Free Floating section
            if self.caption.is_free_enabled() {
                theme::well_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("FREE-FLOATING TEXT")
                                .monospace()
                                .strong()
                                .size(10.5)
                                .color(theme::VIOLET),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .small_button("+ Add Text")
                                .on_hover_text("Add another independent floating text label")
                                .clicked()
                            {
                                let new_id = self.next_free_text_id;
                                self.next_free_text_id += 1;
                                let n = self.caption.extra_free_texts.len();
                                let y_off = (0.25 + (n as f32 * 0.18)) % 0.65;
                                self.caption.extra_free_texts.push(FloatingTextItem {
                                    id: new_id,
                                    text: format!("Text {}", n + 2),
                                    pos_x: 0.5,
                                    pos_y: (0.20 + y_off).clamp(0.15, 0.85),
                                    size_scale: self.caption.size_scale,
                                    rotation_deg: 0.0,
                                    opacity: 1.0,
                                    text_color: self.caption.free_text_color,
                                    enabled: true,
                                    style: self.caption.style,
                                    timed: false,
                                    start_secs: None,
                                    end_secs: None,
                                    keyframes: Vec::new(),
                                    fade_in_secs: 0.0,
                                    fade_out_secs: 0.0,
                                });
                                self.selected_free_text_id = new_id;
                            }
                        });
                    });

                    // Ensure selected_free_text_id points to a valid block
                    if self.selected_free_text_id != 0
                        && !self
                            .caption
                            .extra_free_texts
                            .iter()
                            .any(|it| it.id == self.selected_free_text_id)
                    {
                        self.selected_free_text_id = 0;
                    }

                    // Compact selector chips when there are multiple floating text blocks
                    if !self.caption.extra_free_texts.is_empty() {
                        ui.add_space(3.0);
                        let mut remove_extra: Option<u64> = None;
                        ui.horizontal_wrapped(|ui| {
                            let p_preview = if self.caption.free_text.trim().is_empty() {
                                "#1 (empty)".to_string()
                            } else {
                                format!(
                                    "#1 {}",
                                    truncate_middle(self.caption.free_text.trim(), 12)
                                )
                            };
                            if ui
                                .selectable_label(self.selected_free_text_id == 0, p_preview)
                                .clicked()
                            {
                                self.selected_free_text_id = 0;
                            }
                            for (idx, it) in self.caption.extra_free_texts.iter_mut().enumerate() {
                                let lbl = if it.text.trim().is_empty() {
                                    format!("#{} (empty)", idx + 2)
                                } else {
                                    format!(
                                        "#{} {}",
                                        idx + 2,
                                        truncate_middle(it.text.trim(), 12)
                                    )
                                };
                                ui.checkbox(&mut it.enabled, "");
                                if ui
                                    .selectable_label(self.selected_free_text_id == it.id, lbl)
                                    .clicked()
                                {
                                    self.selected_free_text_id = it.id;
                                }
                                if ui
                                    .small_button("×")
                                    .on_hover_text("Remove this floating text")
                                    .clicked()
                                {
                                    remove_extra = Some(it.id);
                                }
                            }
                        });
                        if let Some(rid) = remove_extra {
                            self.caption.extra_free_texts.retain(|it| it.id != rid);
                            if self.selected_free_text_id == rid {
                                self.selected_free_text_id = 0;
                            }
                        }
                        ui.add_space(4.0);
                    }

                    // Active floating text editor (primary id == 0 or selected extra block)
                    let sel_id = self.selected_free_text_id;
                    if sel_id == 0 {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.caption.free_text)
                                .desired_rows(2)
                                .desired_width(ui.available_width())
                                .hint_text("Type text and drag it anywhere on the video..."),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Pos X"));
                            let mut x_pct = self.caption.pos_x * 100.0;
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 56.0).max(70.0);
                            if ui
                                .add(
                                    egui::Slider::new(&mut x_pct, 0.0..=100.0)
                                        .clamping(egui::SliderClamping::Never)
                                        .show_value(false),
                                )
                                .changed()
                            {
                                self.caption.pos_x = (x_pct / 100.0).clamp(-0.25, 1.25);
                            }
                            ui.monospace(format!("{:.0}%", x_pct));
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Pos Y"));
                            let mut y_pct = self.caption.pos_y * 100.0;
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 56.0).max(70.0);
                            if ui
                                .add(
                                    egui::Slider::new(&mut y_pct, 0.0..=100.0)
                                        .clamping(egui::SliderClamping::Never)
                                        .show_value(false),
                                )
                                .changed()
                            {
                                self.caption.pos_y = (y_pct / 100.0).clamp(-0.25, 1.25);
                            }
                            ui.monospace(format!("{:.0}%", y_pct));
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Rotate"));
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 62.0).max(60.0);
                            ui.add(
                                egui::Slider::new(
                                    &mut self.caption.free_rotation_deg,
                                    -180.0..=180.0,
                                )
                                .show_value(false),
                            );
                            ui.add(
                                egui::DragValue::new(&mut self.caption.free_rotation_deg)
                                    .range(-360.0..=360.0)
                                    .speed(1.0)
                                    .fixed_decimals(0)
                                    .suffix("°"),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new(RichText::new("Color").size(11.0)));
                            egui::color_picker::color_edit_button_srgb(
                                ui,
                                &mut self.caption.free_text_color,
                            );
                            for (name, rgb) in [
                                ("White", [255u8, 255, 255]),
                                ("Black", [16u8, 16, 16]),
                                ("Yellow", [255u8, 232, 48]),
                                ("Red", [235u8, 52, 52]),
                            ] {
                                let swatch = ui.add(
                                    egui::Button::new("")
                                        .fill(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                        .min_size(Vec2::new(16.0, 16.0)),
                                );
                                if swatch.on_hover_text(name).clicked() {
                                    self.caption.free_text_color = rgb;
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui
                                .checkbox(&mut self.caption.free_primary_timed, "On Timeline")
                                .on_hover_text("Toggle ON to place this text on the bottom timeline and set when it appears (OFF by default)")
                                .changed()
                                && self.caption.free_primary_timed
                                && self.caption.free_primary_start_secs.is_none()
                            {
                                self.caption.free_primary_start_secs = Some(cur_pos);
                                self.caption.free_primary_end_secs =
                                    Some((cur_pos + 3.0).min(dur_max));
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Center").clicked() {
                                    self.caption.pos_x = 0.5;
                                    self.caption.pos_y = 0.5;
                                    self.caption.free_rotation_deg = 0.0;
                                }
                            });
                        });
                        if self.caption.free_primary_timed {
                            ui.horizontal(|ui| {
                                let mut s = self.caption.free_primary_start_secs.unwrap_or(0.0);
                                let mut e = self
                                    .caption
                                    .free_primary_end_secs
                                    .unwrap_or(self.trim_end_secs.max(s + 0.1));
                                ui.label("Show");
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut s)
                                            .range(0.0..=(e - 0.05).max(0.0))
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    )
                                    .changed()
                                {
                                    self.caption.free_primary_start_secs = Some(s);
                                }
                                ui.label("to");
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut e)
                                            .range((s + 0.05).min(dur_max)..=dur_max)
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    )
                                    .changed()
                                {
                                    self.caption.free_primary_end_secs = Some(e);
                                }
                            });
                            if let Some(jt) = render_timed_text_transform_controls(
                                ui,
                                "free_primary_text_xf",
                                &mut self.txt_xf,
                                &mut self.caption.free_primary_fade_in_secs,
                                &mut self.caption.free_primary_fade_out_secs,
                                &mut self.caption.free_primary_keyframes,
                                EvaluatedOverlayPose {
                                    pos_x: self.caption.pos_x,
                                    pos_y: self.caption.pos_y,
                                    scale: self.caption.size_scale,
                                    rotation_deg: self.caption.free_rotation_deg,
                                    opacity: self.caption.free_primary_opacity,
                                },
                                self.caption.free_primary_start_secs,
                                self.caption.free_primary_end_secs,
                                0.1,
                                20.0,
                                cur_pos,
                                dur_max,
                                clip_s,
                                clip_e,
                            ) {
                                jump_to_text_kf = Some(jt);
                            }
                        }
                    } else if let Some(it) = self
                        .caption
                        .extra_free_texts
                        .iter_mut()
                        .find(|i| i.id == sel_id)
                    {
                        ui.add(
                            egui::TextEdit::multiline(&mut it.text)
                                .desired_rows(2)
                                .desired_width(ui.available_width())
                                .hint_text("Type floating text..."),
                        );
                        ui.add_space(3.0);
                        // Per-item Bold / Italic / Underline / Strikethrough
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Style").size(11.0));
                            ui.toggle_value(&mut it.style.bold, RichText::new("B").strong());
                            ui.toggle_value(&mut it.style.italic, RichText::new("I").italics());
                            ui.toggle_value(&mut it.style.underline, RichText::new("U").underline());
                            ui.toggle_value(
                                &mut it.style.strikethrough,
                                RichText::new("S").strikethrough(),
                            );
                        });
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Pos X"));
                            let mut x_pct = it.pos_x * 100.0;
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 56.0).max(70.0);
                            if ui
                                .add(
                                    egui::Slider::new(&mut x_pct, 0.0..=100.0)
                                        .clamping(egui::SliderClamping::Never)
                                        .show_value(false),
                                )
                                .changed()
                            {
                                it.pos_x = (x_pct / 100.0).clamp(-0.25, 1.25);
                            }
                            ui.monospace(format!("{:.0}%", x_pct));
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Pos Y"));
                            let mut y_pct = it.pos_y * 100.0;
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 56.0).max(70.0);
                            if ui
                                .add(
                                    egui::Slider::new(&mut y_pct, 0.0..=100.0)
                                        .clamping(egui::SliderClamping::Never)
                                        .show_value(false),
                                )
                                .changed()
                            {
                                it.pos_y = (y_pct / 100.0).clamp(-0.25, 1.25);
                            }
                            ui.monospace(format!("{:.0}%", y_pct));
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Size"));
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 62.0).max(60.0);
                            ui.add(
                                egui::Slider::new(&mut it.size_scale, 0.3..=3.0).show_value(false),
                            );
                            ui.add(
                                egui::DragValue::new(&mut it.size_scale)
                                    .range(0.1..=20.0)
                                    .speed(0.05)
                                    .fixed_decimals(2)
                                    .suffix("x"),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Rotate"));
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 62.0).max(60.0);
                            ui.add(
                                egui::Slider::new(&mut it.rotation_deg, -180.0..=180.0)
                                    .show_value(false),
                            );
                            ui.add(
                                egui::DragValue::new(&mut it.rotation_deg)
                                    .range(-360.0..=360.0)
                                    .speed(1.0)
                                    .fixed_decimals(0)
                                    .suffix("°"),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new(RichText::new("Color").size(11.0)));
                            ui.color_edit_button_srgb(&mut it.text_color);
                            for (name, rgb) in [
                                ("White", [255u8, 255, 255]),
                                ("Black", [16u8, 16, 16]),
                                ("Yellow", [255u8, 232, 48]),
                                ("Red", [235u8, 52, 52]),
                            ] {
                                let swatch = ui.add(
                                    egui::Button::new("")
                                        .fill(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                        .min_size(Vec2::new(16.0, 16.0)),
                                );
                                if swatch.on_hover_text(name).clicked() {
                                    it.text_color = rgb;
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            if ui
                                .checkbox(&mut it.timed, "On Timeline")
                                .on_hover_text("Toggle ON to place this text on the bottom timeline and set when it appears (OFF by default)")
                                .changed()
                                && it.timed
                                && it.start_secs.is_none()
                            {
                                it.start_secs = Some(cur_pos);
                                it.end_secs = Some((cur_pos + 3.0).min(dur_max));
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("Center").clicked() {
                                    it.pos_x = 0.5;
                                    it.pos_y = 0.5;
                                    it.rotation_deg = 0.0;
                                }
                            });
                        });
                        if it.timed {
                            ui.horizontal(|ui| {
                                let mut s = it.start_secs.unwrap_or(0.0);
                                let mut e = it.end_secs.unwrap_or(self.trim_end_secs.max(s + 0.1));
                                ui.label("Show");
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut s)
                                            .range(0.0..=(e - 0.05).max(0.0))
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    )
                                    .changed()
                                {
                                    it.start_secs = Some(s);
                                }
                                ui.label("to");
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut e)
                                            .range((s + 0.05).min(dur_max)..=dur_max)
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    )
                                    .changed()
                                {
                                    it.end_secs = Some(e);
                                }
                            });
                            let base_p = it.base_pose();
                            if let Some(jt) = render_timed_text_transform_controls(
                                ui,
                                &format!("extra_free_text_xf_{}", it.id),
                                &mut self.txt_xf,
                                &mut it.fade_in_secs,
                                &mut it.fade_out_secs,
                                &mut it.keyframes,
                                base_p,
                                it.start_secs,
                                it.end_secs,
                                0.1,
                                20.0,
                                cur_pos,
                                dur_max,
                                clip_s,
                                clip_e,
                            ) {
                                jump_to_text_kf = Some(jt);
                            }
                        }
                    }
                });
            }

            if let Some(t) = jump_to_text_kf {
                self.player.seek_to(t, ctx);
            }

            ui.add_space(4.0);
            // Global Formatting: Bold / Italic / Underline / Strikethrough + ALL CAPS
            ui.horizontal(|ui| {
                ui.toggle_value(
                    &mut self.caption.style.bold,
                    RichText::new("B").strong(),
                )
                .on_hover_text("Bold");
                ui.toggle_value(
                    &mut self.caption.style.italic,
                    RichText::new("I").italics(),
                )
                .on_hover_text("Italic");
                ui.toggle_value(
                    &mut self.caption.style.underline,
                    RichText::new("U").underline(),
                )
                .on_hover_text("Underline");
                ui.toggle_value(
                    &mut self.caption.style.strikethrough,
                    RichText::new("S").strikethrough(),
                )
                .on_hover_text("Strikethrough");
                ui.separator();
                ui.checkbox(&mut self.caption.uppercase, "CAPS");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("Clear").clicked() {
                        self.caption.caption_text.clear();
                        self.caption.top_text.clear();
                        self.caption.bottom_text.clear();
                        self.caption.free_text.clear();
                        self.caption.extra_free_texts.clear();
                        self.selected_free_text_id = 0;
                    }
                });
            });

            ui.add_space(8.0);

            // Font selection (4 built-in + explicit Scan System Fonts button + custom .ttf/.otf loader)
            ui.horizontal(|ui| {
                ui.add_sized([42.0, 22.0], egui::Label::new("Font"));
                let selected_label = self.caption.font.label();
                let filter_lower = self.font_filter.trim().to_ascii_lowercase();
                let font_combo_id = egui::Id::new("caption_font_combo");
                egui::ComboBox::from_id_salt("caption_font_combo")
                    .width((ui.available_width() - 122.0).max(95.0))
                    .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                    .selected_text(selected_label)
                    .show_ui(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.font_filter)
                                .desired_width(210.0)
                                .hint_text("Filter fonts..."),
                        );
                        ui.separator();
                        let mut picked = false;
                        for builtin in BuiltinFont::ALL {
                            let choice = FontChoice::Builtin(builtin);
                            if filter_lower.is_empty()
                                || choice.label().to_ascii_lowercase().contains(&filter_lower)
                            {
                                if ui
                                    .selectable_value(
                                        &mut self.caption.font,
                                        choice.clone(),
                                        choice.label(),
                                    )
                                    .clicked()
                                {
                                    picked = true;
                                }
                            }
                        }
                        let sys_fonts = self.font_catalog.system_fonts().to_vec();
                        if !sys_fonts.is_empty() {
                            ui.separator();
                            for choice in sys_fonts {
                                if filter_lower.is_empty()
                                    || choice.label().to_ascii_lowercase().contains(&filter_lower)
                                {
                                    if ui
                                        .selectable_value(
                                            &mut self.caption.font,
                                            choice.clone(),
                                            choice.label(),
                                        )
                                        .clicked()
                                    {
                                        picked = true;
                                    }
                                }
                            }
                        }
                        if picked {
                            let _ = font_combo_id;
                            ui.memory_mut(|m| m.close_popup());
                        }
                    });

                if ui
                    .small_button("Scan")
                    .on_hover_text("Scan OS font folders for installed system fonts")
                    .clicked()
                {
                    let count = self.font_catalog.rescan_system_fonts();
                    self.font_scan_status = Some(format!(
                        "Found {count} system fonts (select from dropdown above)"
                    ));
                }

                if ui
                    .add_enabled(
                        self.font_dialog_rx.is_none(),
                        egui::Button::new("File...").small(),
                    )
                    .on_hover_text("Load a custom .ttf or .otf font file")
                    .clicked()
                {
                    self.open_custom_font_picker(ctx);
                }
            });
            if let Some(msg) = &self.font_scan_status {
                ui.label(RichText::new(msg).size(10.0).color(theme::EMERALD_BRIGHT));
            }

            ui.add_space(5.0);

            // Emoji rendering style: Google Noto 3D Color vs Monochrome
            ui.horizontal(|ui| {
                ui.add_sized([42.0, 20.0], egui::Label::new("Emoji"));
                ui.selectable_value(
                    &mut self.caption.emoji_style,
                    EmojiStyle::Color3D,
                    EmojiStyle::Color3D.label(),
                )
                .on_hover_text(
                    "Render emojis using Google's latest Noto 3D full-color emoji set (Unicode 18.0)",
                );
                ui.selectable_value(
                    &mut self.caption.emoji_style,
                    EmojiStyle::Monochrome,
                    EmojiStyle::Monochrome.label(),
                )
                .on_hover_text("Render emojis as monochrome outlines tinted with your text color");
            });

            ui.add_space(6.0);

            // Dynamic Size Scale (auto-scales to video resolution)
            let (ref_w, ref_h) = self
                .player
                .media_info()
                .map(|m| (m.width, m.height))
                .unwrap_or((1280, 720));
            let est_px = if self.caption_preview_font_px > 0.0 && self.caption.is_active() {
                // Show source-resolution equivalent size
                compute_dynamic_font_px(ref_w, ref_h, self.caption.size_scale)
            } else {
                compute_dynamic_font_px(ref_w, ref_h, self.caption.size_scale)
            };

            ui.horizontal(|ui| {
                ui.add_sized([42.0, 20.0], egui::Label::new("Size"));
                ui.spacing_mut().slider_width = (ui.available_width() - 108.0).max(70.0);
                ui.add(
                    egui::Slider::new(&mut self.caption.size_scale, 0.3..=3.0)
                        .clamping(egui::SliderClamping::Never)
                        .show_value(false),
                );
                ui.add(
                    egui::DragValue::new(&mut self.caption.size_scale)
                        .range(0.1..=20.0)
                        .speed(0.05)
                        .fixed_decimals(2)
                        .suffix("x"),
                )
                .on_hover_text("Click to type any size multiplier (0.1x–20.0x)");
                if (self.caption.size_scale - 1.0).abs() > 0.01 && ui.small_button("1x").clicked() {
                    self.caption.size_scale = 1.0;
                }
            });
            ui.label(
                RichText::new(format!(
                    "Auto-scales to video (~{:.0} px at {}×{})",
                    est_px, ref_w, ref_h
                ))
                .size(11.0)
                .color(Color32::from_rgb(132, 142, 160)),
            );

            ui.add_space(8.0);

            // Outline toggle + thickness + color
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.caption.outline_enabled, "Text Outline");
                if self.caption.outline_enabled {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        egui::color_picker::color_edit_button_srgb(
                            ui,
                            &mut self.caption.outline_color,
                        );
                        ui.label(RichText::new("Color").size(11.5));
                    });
                }
            });

            if self.caption.outline_enabled {
                ui.horizontal(|ui| {
                    ui.add_sized([68.0, 20.0], egui::Label::new("Thickness"));
                    ui.spacing_mut().slider_width = (ui.available_width() - 48.0).max(80.0);
                    ui.add(
                        egui::Slider::new(&mut self.caption.outline_thickness, 0.3..=2.5)
                            .show_value(false),
                    );
                    ui.monospace(format!("{:.1}x", self.caption.outline_thickness));
                });
            }
        });
    }

    fn render_bottom_panel(&mut self, ctx: &egui::Context) {
        let mut ext_audios_dirty = false;
        let mut source_audio_dirty = false;
        let mut selected_audio_inputs_dirty = false;
        let mut selected_overlay_inputs_dirty = false;
        self.hovered_timeline_item = None;

        egui::TopBottomPanel::bottom("controls_and_meta_panel")
            .frame(
                Frame::new()
                    .fill(theme::BG_VOID)
                    .inner_margin(Margin::symmetric(14, 10)),
            )
            .show(ctx, |ui| {
                let deck_resp = theme::deck_frame()
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        let has_media = self.player.has_media();
                        let duration = self.player.duration_secs().max(0.0);
                        let (view_start, view_end) = self.timeline_view_window(duration);
                        let view_dur = (view_end - view_start).max(1e-6);

                        let displayed_pos = if self.scrubbing {
                            self.scrub_value
                        } else {
                            self.player.position_secs()
                        };
                        let displayed_frame = if self.scrubbing {
                            (self.scrub_value * self.player.fps()).round().max(0.0) as u64
                        } else {
                            self.player.current_frame()
                        };

                        // ---- ROW 1: PLAYHEAD + ZOOM CONTROLS + HOVER TIMESTAMP ----
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{}  f{}",
                                    format_timestamp(displayed_pos, true),
                                    displayed_frame
                                ))
                                .monospace()
                                .strong()
                                .color(theme::CYAN_BRIGHT),
                            );
                            ui.label(
                                RichText::new(format!("/ {}", format_timestamp(duration, true)))
                                    .monospace()
                                    .size(11.5)
                                    .color(theme::TEXT_SECONDARY),
                            );

                            ui.separator();

                            // Timeline Zoom controls
                            ui.add_enabled_ui(has_media && duration > 0.0, |ui| {
                                ui.label(
                                    RichText::new("Zoom")
                                        .size(11.0)
                                        .color(theme::TEXT_SECONDARY),
                                );
                                if ui
                                    .small_button("−")
                                    .on_hover_text("Zoom out timeline (or scroll down on timeline)")
                                    .clicked()
                                {
                                    self.zoom_timeline_around(
                                        self.timeline_zoom / 1.6,
                                        displayed_pos,
                                        duration,
                                    );
                                }
                                ui.label(
                                    RichText::new(format!("{:.1}×", self.timeline_zoom))
                                        .monospace()
                                        .size(11.0)
                                        .color(if self.timeline_zoom > 1.01 {
                                            theme::CYAN_BRIGHT
                                        } else {
                                            theme::TEXT_SECONDARY
                                        }),
                                );
                                if ui
                                    .small_button("+")
                                    .on_hover_text("Zoom in timeline (or scroll up on timeline)")
                                    .clicked()
                                {
                                    self.zoom_timeline_around(
                                        self.timeline_zoom * 1.6,
                                        displayed_pos,
                                        duration,
                                    );
                                }
                                if self.timeline_zoom > 1.01
                                    && ui
                                        .small_button("Fit")
                                        .on_hover_text("Reset timeline zoom to 1.0×")
                                        .clicked()
                                {
                                    self.timeline_zoom = 1.0;
                                    self.timeline_view_start = 0.0;
                                }
                            });

                            ui.separator();

                            // Undo / Redo quick toolbar buttons
                            if ui
                                .add_enabled(
                                    !self.undo_stack.is_empty() && !self.is_exporting(),
                                    egui::Button::new("Undo").small(),
                                )
                                .on_hover_text("Undo (Ctrl+Z)")
                                .clicked()
                            {
                                self.perform_undo(ctx);
                            }
                            if ui
                                .add_enabled(
                                    !self.redo_stack.is_empty() && !self.is_exporting(),
                                    egui::Button::new("Redo").small(),
                                )
                                .on_hover_text("Redo (Ctrl+Y)")
                                .clicked()
                            {
                                self.perform_redo(ctx);
                            }

                            ui.separator();

                            // Timeline Grouping Mode toggle + Group/Ungroup actions
                            let grp_btn = ui.add_enabled(
                                has_media && !self.is_exporting(),
                                egui::Button::new(
                                    RichText::new(if self.group_mode {
                                        "Group Mode: ON"
                                    } else {
                                        "Group Mode"
                                    })
                                    .size(10.5)
                                    .strong()
                                    .color(if self.group_mode {
                                        Color32::WHITE
                                    } else {
                                        theme::TEXT_SECONDARY
                                    }),
                                )
                                .fill(if self.group_mode {
                                    theme::VIOLET_DIM_BG
                                } else {
                                    theme::BG_BTN_IDLE
                                })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if self.group_mode {
                                        theme::VIOLET
                                    } else {
                                        theme::BORDER_WELL
                                    },
                                ))
                                .small(),
                            );
                            if grp_btn
                                .on_hover_text(
                                    "Click track headers in the timeline to select multiple items, then Group them to move them all together at once",
                                )
                                .clicked()
                            {
                                self.group_mode = !self.group_mode;
                                if !self.group_mode {
                                    self.group_selection.clear();
                                }
                            }
                            if self.group_mode {
                                let sel_cnt = self.group_selection.len();
                                if ui
                                    .add_enabled(
                                        sel_cnt >= 2,
                                        egui::Button::new(format!("Group ({sel_cnt})")).small(),
                                    )
                                    .on_hover_text("Link selected timeline tracks so dragging any one moves all of them together")
                                    .clicked()
                                {
                                    self.push_undo_now();
                                    let gid = self.next_group_id;
                                    self.next_group_id += 1;
                                    for &m in &self.group_selection {
                                        self.timeline_groups.insert(m, gid);
                                    }
                                    self.group_selection.clear();
                                }
                                if ui
                                    .add_enabled(
                                        sel_cnt >= 1,
                                        egui::Button::new("Ungroup").small(),
                                    )
                                    .on_hover_text("Remove selected tracks from their group")
                                    .clicked()
                                {
                                    self.push_undo_now();
                                    for &m in &self.group_selection {
                                        self.timeline_groups.remove(&m);
                                    }
                                    self.group_selection.clear();
                                }
                            }

                            // Paint-area mode banner
                            if let Some(target) = self.timeline_paint_target {
                                ui.separator();
                                let msg = match target {
                                    TimelinePaintTarget::Audio(_) => {
                                        "Drag across timeline to select audio area"
                                    }
                                    TimelinePaintTarget::Overlay(_) => {
                                        "Drag across timeline to select image duration"
                                    }
                                    TimelinePaintTarget::MuteRegion(_) => {
                                        "Drag across timeline to select muted source audio section"
                                    }
                                    TimelinePaintTarget::Effect(_) => {
                                        "Drag across timeline to select effect duration"
                                    }
                                };
                                ui.label(
                                    RichText::new(msg)
                                        .strong()
                                        .size(11.0)
                                        .color(theme::AMBER),
                                );
                                if ui.small_button("Cancel").clicked() {
                                    self.timeline_paint_target = None;
                                }
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let hover_pill_width = 148.0;
                                let (badge_bg, badge_stroke, text_color, hover_text) =
                                    if let Some(secs) = self.hovered_seek_secs {
                                        (
                                            theme::CYAN_DIM_BG,
                                            theme::CYAN,
                                            theme::CYAN_BRIGHT,
                                            format!("Hover {}", format_timestamp(secs, true)),
                                        )
                                    } else {
                                        (
                                            theme::BG_WELL,
                                            theme::BORDER_WELL,
                                            theme::TEXT_MUTED,
                                            "Hover --:--.---".to_string(),
                                        )
                                    };

                                Frame::new()
                                    .fill(badge_bg)
                                    .stroke(Stroke::new(1.0_f32, badge_stroke))
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(Margin::symmetric(8, 2))
                                    .show(ui, |ui| {
                                        ui.add_sized(
                                            [hover_pill_width - 18.0, 16.0],
                                            egui::Label::new(
                                                RichText::new(hover_text)
                                                    .monospace()
                                                    .size(11.5)
                                                    .color(text_color),
                                            ),
                                        );
                                    });
                            });
                        });

                        ui.add_space(5.0);

                        // ---- ROW 2: ZOOMABLE VIDEO RULER + CLIP BAR + MULTI-TRACK LANES ----
                        let show_lanes = !self.external_audios.is_empty()
                            || !self.source_audio.mute_regions.is_empty()
                            || !self.effects.is_empty()
                            || self.caption.has_any_timed_text()
                            || (self.images_enabled && !self.overlays.is_empty());
                        let gutter_w: f32 = if show_lanes { 112.0 } else { 0.0 };
                        let full_w = ui.available_width().max(180.0);
                        let rail_w = (full_w - gutter_w).max(120.0);

                        let mut current_hover_secs: Option<f64> = None;

                        // Helper closures for mapping between timestamp and X on the timeline rail
                        let time_to_x = |rail: egui::Rect, t: f64| -> f32 {
                            if duration <= 0.0 {
                                rail.left()
                            } else {
                                rail.left() + (((t - view_start) / view_dur) as f32) * rail.width()
                            }
                        };
                        let x_to_time = |rail: egui::Rect, x: f32| -> f64 {
                            if duration <= 0.0 || rail.width() <= 0.0 {
                                0.0
                            } else {
                                let frac = ((x - rail.left()) / rail.width()) as f64;
                                (view_start + frac * view_dur).clamp(0.0, duration)
                            }
                        };

                        // Main Video Ruler + Scrub/Clip Rail
                        let video_row_h = 38.0;
                        let (row_rect, _) =
                            ui.allocate_exact_size(Vec2::new(full_w, video_row_h), Sense::hover());
                        let mut timeline_overall_rect = row_rect;

                        let rail_rect = egui::Rect::from_min_max(
                            egui::pos2(row_rect.left() + gutter_w, row_rect.top()),
                            row_rect.max,
                        );
                        let video_rail_rect = rail_rect;

                        if show_lanes {
                            let gutter_rect = egui::Rect::from_min_max(
                                row_rect.min,
                                egui::pos2(rail_rect.left() - 6.0, row_rect.bottom()),
                            );
                            ui.painter().rect(
                                gutter_rect,
                                CornerRadius::same(4),
                                theme::BG_WELL,
                                Stroke::new(1.0_f32, theme::BORDER_WELL),
                                egui::StrokeKind::Inside,
                            );
                            ui.painter().text(
                                egui::pos2(gutter_rect.left() + 8.0, gutter_rect.center().y),
                                Align2::LEFT_CENTER,
                                "VIDEO",
                                egui::FontId::monospace(10.5),
                                theme::CYAN_BRIGHT,
                            );
                        }

                        let video_resp = ui.interact(
                            rail_rect,
                            Id::new("main_video_timeline_rail"),
                            if has_media && duration > 0.0 {
                                Sense::click_and_drag()
                            } else {
                                Sense::hover()
                            },
                        );

                        // Paint video track background + ruler + clip range
                        {
                            let painter = ui.painter();
                            let ruler_h = 15.0;
                            let bar_rect = egui::Rect::from_min_max(
                                egui::pos2(rail_rect.left(), rail_rect.top() + ruler_h),
                                rail_rect.max,
                            );

                            painter.rect(
                                rail_rect,
                                CornerRadius::same(4),
                                theme::BG_MONITOR,
                                Stroke::new(1.0_f32, theme::BORDER_DECK),
                                egui::StrokeKind::Inside,
                            );

                            // Adaptive ruler ticks
                            if has_media && duration > 0.0 {
                                let step = nice_timeline_step(view_dur, rail_rect.width());
                                let first_tick = (view_start / step).ceil() * step;
                                let mut t = first_tick;
                                let clipped = painter.with_clip_rect(rail_rect);
                                while t <= view_end + step * 0.01 {
                                    let tx = time_to_x(rail_rect, t);
                                    if tx >= rail_rect.left() - 2.0 && tx <= rail_rect.right() + 2.0
                                    {
                                        clipped.line_segment(
                                            [
                                                egui::pos2(tx, rail_rect.top() + 1.0),
                                                egui::pos2(tx, bar_rect.top()),
                                            ],
                                            Stroke::new(
                                                1.0_f32,
                                                Color32::from_rgba_unmultiplied(120, 140, 175, 110),
                                            ),
                                        );
                                        let show_ms = step < 1.0;
                                        let lbl = if show_ms {
                                            let ts = format_timestamp(t, true);
                                            // Keep compact 1 decimal when step >= 0.1
                                            if step >= 0.1 && ts.len() >= 2 {
                                                ts[..ts.len() - 2].to_string()
                                            } else {
                                                ts
                                            }
                                        } else {
                                            format_timestamp(t, false)
                                        };
                                        clipped.text(
                                            egui::pos2(tx + 3.0, rail_rect.top() + 2.0),
                                            Align2::LEFT_TOP,
                                            lbl,
                                            egui::FontId::monospace(9.0),
                                            theme::TEXT_MUTED,
                                        );
                                    }
                                    t += step;
                                }

                                // Clip range fill + draggable [ ] handles
                                let inner_bar = bar_rect.shrink2(Vec2::new(1.0, 2.0));
                                clipped.rect_filled(
                                    inner_bar,
                                    CornerRadius::same(2),
                                    theme::BG_WELL,
                                );

                                if self.trim_end_secs > self.trim_start_secs {
                                    let x0 = time_to_x(rail_rect, self.trim_start_secs);
                                    let x1 = time_to_x(rail_rect, self.trim_end_secs);
                                    let cx0 = x0.clamp(inner_bar.left(), inner_bar.right());
                                    let cx1 = x1.clamp(inner_bar.left(), inner_bar.right());
                                    if cx1 > cx0 {
                                        let clip_r = egui::Rect::from_min_max(
                                            egui::pos2(cx0, inner_bar.top()),
                                            egui::pos2(cx1.max(cx0 + 2.0), inner_bar.bottom()),
                                        );
                                        clipped.rect_filled(
                                            clip_r,
                                            CornerRadius::same(2),
                                            Color32::from_rgba_unmultiplied(0, 216, 255, 68),
                                        );
                                        clipped.rect_stroke(
                                            clip_r,
                                            CornerRadius::same(2),
                                            Stroke::new(1.0_f32, theme::CYAN),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    // Start handle
                                    if x0 >= rail_rect.left() - 4.0 && x0 <= rail_rect.right() + 4.0
                                    {
                                        clipped.rect_filled(
                                            egui::Rect::from_center_size(
                                                egui::pos2(x0, inner_bar.center().y),
                                                Vec2::new(5.0, inner_bar.height() + 2.0),
                                            ),
                                            CornerRadius::same(2),
                                            theme::CYAN_BRIGHT,
                                        );
                                    }
                                    // End handle
                                    if x1 >= rail_rect.left() - 4.0 && x1 <= rail_rect.right() + 4.0
                                    {
                                        clipped.rect_filled(
                                            egui::Rect::from_center_size(
                                                egui::pos2(x1, inner_bar.center().y),
                                                Vec2::new(5.0, inner_bar.height() + 2.0),
                                            ),
                                            CornerRadius::same(2),
                                            theme::CYAN_BRIGHT,
                                        );
                                    }
                                }

                                // Clip boundary dividers for multi-clip sequences
                                if self.segments.len() > 1 {
                                    let spans = sequence_spans(&self.segments);
                                    for &(seg_idx, s_start, s_end) in &spans {
                                        let sx0 = time_to_x(rail_rect, s_start);
                                        let sx1 = time_to_x(rail_rect, s_end);
                                        if seg_idx > 0
                                            && sx0 >= rail_rect.left()
                                            && sx0 <= rail_rect.right()
                                        {
                                            clipped.line_segment(
                                                [
                                                    egui::pos2(sx0, bar_rect.top()),
                                                    egui::pos2(sx0, bar_rect.bottom()),
                                                ],
                                                Stroke::new(1.5_f32, theme::AMBER),
                                            );
                                        }
                                        let vis_l = sx0.max(inner_bar.left());
                                        let vis_r = sx1.min(inner_bar.right());
                                        if vis_r - vis_l > 26.0 {
                                            clipped.text(
                                                egui::pos2(vis_l + 4.0, inner_bar.center().y),
                                                Align2::LEFT_CENTER,
                                                format!("#{}", seg_idx + 1),
                                                egui::FontId::monospace(9.0),
                                                if seg_idx == self.selected_segment_idx {
                                                    theme::AMBER
                                                } else {
                                                    Color32::from_rgba_unmultiplied(
                                                        230, 240, 255, 175,
                                                    )
                                                },
                                            );
                                        }
                                    }
                                }
                            }
                        }

                        // Handle interactions on the Main Video Rail
                        let alt_held = ctx.input(|i| i.modifiers.alt);
                        let mut alt_seek_target: Option<f64> = None;
                        if has_media && duration > 0.0 {
                            let pointer_pos = ctx.input(|i| i.pointer.interact_pos());
                            let hover_pos = ctx.input(|i| i.pointer.hover_pos());
                            let middle_down = ctx.input(|i| i.pointer.middle_down());

                            if let Some(hp) = hover_pos {
                                if rail_rect.contains(hp) && self.timeline_drag.is_none() {
                                    let sx = time_to_x(rail_rect, self.trim_start_secs);
                                    let ex = time_to_x(rail_rect, self.trim_end_secs);
                                    if alt_held {
                                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                    } else if self.timeline_paint_target.is_some() {
                                        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                    } else if (hp.x - sx).abs() <= 7.0 || (hp.x - ex).abs() <= 7.0 {
                                        ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                                    }
                                }
                            }

                            if video_resp.clicked() && alt_held && self.timeline_drag.is_none() {
                                if let Some(pos) = pointer_pos {
                                    let ex = time_to_x(rail_rect, self.trim_end_secs);
                                    let target = if (pos.x - ex).abs() <= 10.0 {
                                        self.trim_end_secs
                                    } else {
                                        self.trim_start_secs
                                    };
                                    alt_seek_target = Some(target);
                                }
                            } else if video_resp.drag_started() && !alt_held {
                                if let Some(pos) = ctx
                                    .input(|i| i.pointer.press_origin())
                                    .or(pointer_pos)
                                {
                                    if middle_down {
                                        self.timeline_drag = Some(TimelineDragOp::Pan {
                                            anchor_x: pos.x,
                                            orig_view_start: view_start,
                                        });
                                    } else if let Some(target) = self.timeline_paint_target {
                                        let t = x_to_time(rail_rect, pos.x);
                                        match target {
                                            TimelinePaintTarget::Audio(id) => {
                                                self.timeline_drag =
                                                    Some(TimelineDragOp::AudioPaint {
                                                        id,
                                                        anchor_secs: t,
                                                    });
                                            }
                                            TimelinePaintTarget::Overlay(id) => {
                                                self.timeline_drag =
                                                    Some(TimelineDragOp::OverlayPaint {
                                                        id,
                                                        anchor_secs: t,
                                                    });
                                            }
                                            TimelinePaintTarget::MuteRegion(id) => {
                                                self.timeline_drag =
                                                    Some(TimelineDragOp::MutePaint {
                                                        id,
                                                        anchor_secs: t,
                                                    });
                                            }
                                            TimelinePaintTarget::Effect(id) => {
                                                self.timeline_drag =
                                                    Some(TimelineDragOp::EffectPaint {
                                                        id,
                                                        anchor_secs: t,
                                                    });
                                            }
                                        }
                                    } else {
                                        let sx = time_to_x(rail_rect, self.trim_start_secs);
                                        let ex = time_to_x(rail_rect, self.trim_end_secs);
                                        if (pos.x - sx).abs() <= 7.0 {
                                            self.timeline_drag = Some(TimelineDragOp::ClipStart);
                                        } else if (pos.x - ex).abs() <= 7.0 {
                                            self.timeline_drag = Some(TimelineDragOp::ClipEnd);
                                        } else {
                                            let t = x_to_time(rail_rect, pos.x);
                                            self.timeline_drag = Some(TimelineDragOp::Scrub);
                                            self.was_playing_before_scrub = self.player.is_playing();
                                            if self.was_playing_before_scrub {
                                                self.player.pause();
                                            }
                                            self.scrubbing = true;
                                            self.scrub_value = t;
                                            self.player.preview_scrub(t, ctx);
                                        }
                                    }
                                }
                            } else if video_resp.clicked() && self.timeline_drag.is_none() {
                                if let Some(pos) = pointer_pos {
                                    let t = x_to_time(rail_rect, pos.x);
                                    self.player.seek_to(t, ctx);
                                }
                            }

                            // Instant 0ms hover frame preview popup on main video rail
                            if video_resp.hovered()
                                || matches!(self.timeline_drag, Some(TimelineDragOp::Scrub))
                            {
                                let (hover_x, hover_secs) = if self.scrubbing {
                                    (
                                        time_to_x(rail_rect, self.scrub_value)
                                            .clamp(rail_rect.left(), rail_rect.right()),
                                        self.scrub_value,
                                    )
                                } else if let Some(hp) = hover_pos {
                                    let x = hp.x.clamp(rail_rect.left(), rail_rect.right());
                                    (x, x_to_time(rail_rect, x))
                                } else {
                                    (rail_rect.left(), view_start)
                                };
                                current_hover_secs = Some(hover_secs);
                                self.player.request_hover_thumb(hover_secs, ctx);

                                ui.painter().line_segment(
                                    [
                                        egui::pos2(hover_x, rail_rect.top() + 2.0),
                                        egui::pos2(hover_x, rail_rect.bottom() - 2.0),
                                    ],
                                    Stroke::new(1.5_f32, theme::CYAN_BRIGHT),
                                );

                                let (tw, th) = self.player.thumb_size();
                                let thumb_scale = (220.0 / tw.max(1) as f32)
                                    .min(126.0 / th.max(1) as f32)
                                    .min(1.0);
                                let disp_w = (tw as f32 * thumb_scale).max(110.0);
                                let disp_h = (th as f32 * thumb_scale).max(62.0);
                                let card_w = disp_w + 10.0;
                                let card_h = disp_h + 10.0;

                                let screen = ctx.screen_rect();
                                let popup_x = (hover_x - card_w * 0.5).clamp(
                                    screen.left() + 12.0,
                                    (screen.right() - card_w - 12.0).max(screen.left() + 12.0),
                                );
                                let popup_y =
                                    (rail_rect.top() - card_h - 10.0).max(screen.top() + 12.0);

                                egui::Area::new(Id::new("seekbar_hover_thumb_popup"))
                                    .order(egui::Order::Foreground)
                                    .interactable(false)
                                    .fixed_pos(egui::pos2(popup_x, popup_y))
                                    .show(ctx, |ui| {
                                        Frame::new()
                                            .fill(theme::BG_MONITOR)
                                            .stroke(Stroke::new(1.2_f32, theme::CYAN))
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(Margin::same(5))
                                            .shadow(egui::Shadow {
                                                offset: [0, 4],
                                                blur: 16,
                                                spread: 0,
                                                color: Color32::from_black_alpha(180),
                                            })
                                            .show(ui, |ui| {
                                                let (thumb_rect, _) = ui.allocate_exact_size(
                                                    Vec2::new(disp_w, disp_h),
                                                    Sense::hover(),
                                                );
                                                let p = ui.painter();
                                                p.rect_filled(
                                                    thumb_rect,
                                                    CornerRadius::same(3),
                                                    theme::BG_MONITOR,
                                                );
                                                if let Some(tex) = self.player.hover_texture() {
                                                    p.image(
                                                        tex.id(),
                                                        thumb_rect,
                                                        egui::Rect::from_min_max(
                                                            egui::pos2(0.0, 0.0),
                                                            egui::pos2(1.0, 1.0),
                                                        ),
                                                        Color32::WHITE,
                                                    );
                                                } else {
                                                    p.text(
                                                        thumb_rect.center(),
                                                        Align2::CENTER_CENTER,
                                                        "Preview...",
                                                        egui::FontId::proportional(11.0),
                                                        theme::CYAN,
                                                    );
                                                }
                                            });
                                    });
                            }
                        }

                        // ---- MULTI-TRACK AUDIO & IMAGE OVERLAY LANES ----
                        let mut lanes_bottom = rail_rect.bottom();
                        if show_lanes && has_media && duration > 0.0 {
                            ui.add_space(4.0);
                            let lanes_area_resp = ScrollArea::vertical()
                                .id_salt("timeline_tracks_scroll")
                                .max_height(106.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    let hover_pos = ctx.input(|i| i.pointer.hover_pos());
                                    let pointer_pos = ctx.input(|i| i.pointer.interact_pos());

                                    // Source Clip Audio Mute Section lanes
                                    for idx in 0..self.source_audio.mute_regions.len() {
                                        let id = self.source_audio.mute_regions[idx].id;
                                        let enabled = self.source_audio.mute_regions[idx].enabled;
                                        let s = self.source_audio.mute_regions[idx]
                                            .start_secs
                                            .clamp(0.0, duration);
                                        let e = self.source_audio.mute_regions[idx]
                                            .end_secs
                                            .clamp((s + 0.05).min(duration), duration);
                                        let is_sel = self.selected_mute_region_id == Some(id);
                                        let is_paint = self.timeline_paint_target
                                            == Some(TimelinePaintTarget::MuteRegion(id));

                                        let lane_h = 20.0;
                                        let (lr, _) = ui.allocate_exact_size(
                                            Vec2::new(full_w, lane_h),
                                            Sense::hover(),
                                        );
                                        timeline_overall_rect = timeline_overall_rect.union(lr);
                                        lanes_bottom = lanes_bottom.max(lr.bottom());

                                        let g_rect = egui::Rect::from_min_max(
                                            lr.min,
                                            egui::pos2(lr.left() + gutter_w - 6.0, lr.bottom()),
                                        );
                                        let t_rect = egui::Rect::from_min_max(
                                            egui::pos2(lr.left() + gutter_w, lr.top()),
                                            egui::pos2(lr.left() + gutter_w + rail_w, lr.bottom()),
                                        );

                                        let g_resp = ui.interact(
                                            g_rect,
                                            Id::new(("tl_mute_gutter", id)),
                                            Sense::click(),
                                        );
                                        if g_resp.hovered() {
                                            self.hovered_timeline_item =
                                                Some(HoveredTimelineItem::MuteRegion(id));
                                        }
                                        let g_member = TimelineGroupMember::MuteRegion(id);
                                        let g_id_opt = self.timeline_groups.get(&g_member).copied();
                                        let g_sel = self.group_selection.contains(&g_member);
                                        if g_resp.clicked() {
                                            if self.group_mode {
                                                if !self.group_selection.remove(&g_member) {
                                                    self.group_selection.insert(g_member);
                                                }
                                            }
                                            self.selected_mute_region_id = Some(id);
                                            if alt_held {
                                                alt_seek_target = Some(s);
                                            }
                                        }
                                        {
                                            let p = ui.painter();
                                            p.rect(
                                                g_rect,
                                                CornerRadius::same(3),
                                                if g_sel {
                                                    theme::CYAN_DIM_BG
                                                } else if is_sel || is_paint {
                                                    Color32::from_rgba_unmultiplied(220, 38, 68, 52)
                                                } else {
                                                    theme::BG_WELL
                                                },
                                                Stroke::new(
                                                    if g_sel { 1.5 } else { 1.0_f32 },
                                                    if g_sel {
                                                        theme::CYAN_BRIGHT
                                                    } else if is_sel || is_paint {
                                                        theme::CRIMSON
                                                    } else {
                                                        theme::BORDER_WELL
                                                    },
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            let g_tag = g_id_opt
                                                .map(|g| format!("[G{g}] "))
                                                .unwrap_or_default();
                                            p.text(
                                                egui::pos2(g_rect.left() + 6.0, g_rect.center().y),
                                                Align2::LEFT_CENTER,
                                                format!("{g_tag}MUTE #{}", idx + 1),
                                                egui::FontId::monospace(9.5),
                                                if enabled {
                                                    Color32::from_rgb(255, 130, 148)
                                                } else {
                                                    theme::TEXT_MUTED
                                                },
                                            );
                                        }

                                        let l_resp = ui.interact(
                                            t_rect,
                                            Id::new(("tl_mute_lane", id)),
                                            Sense::click_and_drag(),
                                        );
                                        let x0 = time_to_x(t_rect, s);
                                        let x1 = time_to_x(t_rect, e);
                                        let bar_r = egui::Rect::from_min_max(
                                            egui::pos2(
                                                x0.clamp(t_rect.left(), t_rect.right()),
                                                t_rect.top() + 2.0,
                                            ),
                                            egui::pos2(
                                                x1.clamp(t_rect.left(), t_rect.right()).max(
                                                    x0.clamp(t_rect.left(), t_rect.right()) + 3.0,
                                                ),
                                                t_rect.bottom() - 2.0,
                                            ),
                                        );
                                        if l_resp.hovered() {
                                            self.hovered_timeline_item =
                                                Some(HoveredTimelineItem::MuteRegion(id));
                                            if let Some(hp) = hover_pos {
                                                current_hover_secs = Some(x_to_time(t_rect, hp.x));
                                                if alt_held {
                                                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                                } else if is_paint {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                                } else if (hp.x - x0).abs() <= 7.0
                                                    || (hp.x - x1).abs() <= 7.0
                                                {
                                                    ctx.set_cursor_icon(
                                                        egui::CursorIcon::ResizeHorizontal,
                                                    );
                                                } else if hp.x > x0 && hp.x < x1 {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                                } else {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                                }
                                            }
                                        }
                                        if l_resp.clicked() && alt_held {
                                            self.selected_mute_region_id = Some(id);
                                            alt_seek_target = Some(s);
                                        } else if l_resp.drag_started() && !alt_held {
                                            self.selected_mute_region_id = Some(id);
                                            if let Some(pos) = ctx
                                                .input(|i| i.pointer.press_origin())
                                                .or(pointer_pos)
                                            {
                                                let t = x_to_time(t_rect, pos.x);
                                                if is_paint {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::MutePaint {
                                                            id,
                                                            anchor_secs: t,
                                                        });
                                                } else if (pos.x - x0).abs() <= 7.0 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::MuteResizeStart { id });
                                                } else if (pos.x - x1).abs() <= 7.0 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::MuteResizeEnd { id });
                                                } else if pos.x > x0 && pos.x < x1 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::MuteMove {
                                                            id,
                                                            grab_offset_secs: t - s,
                                                            span_secs: (e - s).max(0.05),
                                                        });
                                                } else {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::MutePaint {
                                                            id,
                                                            anchor_secs: t,
                                                        });
                                                }
                                            }
                                        }
                                        {
                                            let p = ui.painter();
                                            p.rect(
                                                t_rect,
                                                CornerRadius::same(3),
                                                theme::BG_MONITOR,
                                                Stroke::new(
                                                    1.0_f32,
                                                    if is_paint {
                                                        theme::AMBER
                                                    } else {
                                                        theme::BORDER_WELL
                                                    },
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            let clipped = p.with_clip_rect(t_rect);
                                            if x1 >= t_rect.left() && x0 <= t_rect.right() {
                                                let fill = if !enabled {
                                                    Color32::from_rgba_unmultiplied(120, 60, 70, 42)
                                                } else if is_sel {
                                                    Color32::from_rgba_unmultiplied(235, 55, 85, 138)
                                                } else {
                                                    Color32::from_rgba_unmultiplied(220, 38, 68, 96)
                                                };
                                                clipped.rect(
                                                    bar_r,
                                                    CornerRadius::same(3),
                                                    fill,
                                                    Stroke::new(1.2_f32, theme::CRIMSON),
                                                    egui::StrokeKind::Inside,
                                                );
                                                if bar_r.width() > 42.0 {
                                                    clipped.text(
                                                        egui::pos2(
                                                            bar_r.left() + 6.0,
                                                            bar_r.center().y,
                                                        ),
                                                        Align2::LEFT_CENTER,
                                                        format!("MUTED ({:.1}s)", (e - s).max(0.0)),
                                                        egui::FontId::monospace(9.5),
                                                        Color32::WHITE,
                                                    );
                                                }
                                            }
                                            let px = time_to_x(t_rect, displayed_pos);
                                            if px >= t_rect.left() && px <= t_rect.right() {
                                                clipped.line_segment(
                                                    [
                                                        egui::pos2(px, t_rect.top()),
                                                        egui::pos2(px, t_rect.bottom()),
                                                    ],
                                                    Stroke::new(1.4_f32, Color32::WHITE),
                                                );
                                            }
                                        }
                                        ui.add_space(2.0);
                                    }

                                    // Audio track lanes
                                    for idx in 0..self.external_audios.len() {
                                        let id = self.external_audios[idx].id;
                                        let enabled = self.external_audios[idx].enabled;
                                        let name = self.external_audios[idx].name.clone();
                                        let (s, e) = self.external_audios[idx]
                                            .resolved_timeline_span(
                                                self.trim_start_secs,
                                                self.trim_end_secs,
                                                duration,
                                            );
                                        let is_sel = self.selected_audio_id == Some(id);
                                        let is_paint = self.timeline_paint_target
                                            == Some(TimelinePaintTarget::Audio(id));

                                        let lane_h = 22.0;
                                        let (lr, _) = ui.allocate_exact_size(
                                            Vec2::new(full_w, lane_h),
                                            Sense::hover(),
                                        );
                                        timeline_overall_rect = timeline_overall_rect.union(lr);
                                        lanes_bottom = lanes_bottom.max(lr.bottom());

                                        let g_rect = egui::Rect::from_min_max(
                                            lr.min,
                                            egui::pos2(lr.left() + gutter_w - 6.0, lr.bottom()),
                                        );
                                        let t_rect = egui::Rect::from_min_max(
                                            egui::pos2(lr.left() + gutter_w, lr.top()),
                                            egui::pos2(lr.left() + gutter_w + rail_w, lr.bottom()),
                                        );

                                        // Gutter label (click to select track, Alt+Click to jump playhead to start frame)
                                        let g_resp = ui.interact(
                                            g_rect,
                                            Id::new(("tl_aud_gutter", id)),
                                            Sense::click(),
                                        );
                                        if g_resp.hovered() {
                                            self.hovered_timeline_item =
                                                Some(HoveredTimelineItem::ExternalAudio(id));
                                        }
                                        let g_member = TimelineGroupMember::Audio(id);
                                        let g_id_opt = self.timeline_groups.get(&g_member).copied();
                                        let g_sel = self.group_selection.contains(&g_member);
                                        if g_resp.clicked() {
                                            if self.group_mode {
                                                if !self.group_selection.remove(&g_member) {
                                                    self.group_selection.insert(g_member);
                                                }
                                            }
                                            self.selected_audio_id = Some(id);
                                            selected_audio_inputs_dirty = true;
                                            if alt_held {
                                                alt_seek_target = Some(s);
                                            }
                                        }
                                        {
                                            let p = ui.painter();
                                            p.rect(
                                                g_rect,
                                                CornerRadius::same(3),
                                                if g_sel {
                                                    theme::CYAN_DIM_BG
                                                } else if is_sel || is_paint {
                                                    theme::VIOLET_DIM_BG
                                                } else {
                                                    theme::BG_WELL
                                                },
                                                Stroke::new(
                                                    if g_sel { 1.5 } else { 1.0_f32 },
                                                    if g_sel {
                                                        theme::CYAN_BRIGHT
                                                    } else if is_sel || is_paint {
                                                        theme::VIOLET
                                                    } else {
                                                        theme::BORDER_WELL
                                                    },
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            let g_tag = g_id_opt
                                                .map(|g| format!("[G{g}] "))
                                                .unwrap_or_default();
                                            let lbl = format!("{g_tag}♪ {}", truncate_middle(&name, 10));
                                            p.text(
                                                egui::pos2(g_rect.left() + 6.0, g_rect.center().y),
                                                Align2::LEFT_CENTER,
                                                lbl,
                                                egui::FontId::monospace(9.5),
                                                if enabled {
                                                    Color32::from_rgb(200, 175, 255)
                                                } else {
                                                    theme::TEXT_MUTED
                                                },
                                            );
                                        }

                                        // Interactive track lane
                                        let l_resp = ui.interact(
                                            t_rect,
                                            Id::new(("tl_aud_lane", id)),
                                            Sense::click_and_drag(),
                                        );

                                        let x0 = time_to_x(t_rect, s);
                                        let x1 = time_to_x(t_rect, e);
                                        let bar_r = egui::Rect::from_min_max(
                                            egui::pos2(
                                                x0.clamp(t_rect.left(), t_rect.right()),
                                                t_rect.top() + 2.0,
                                            ),
                                            egui::pos2(
                                                x1.clamp(t_rect.left(), t_rect.right())
                                                    .max(x0.clamp(t_rect.left(), t_rect.right()) + 3.0),
                                                t_rect.bottom() - 2.0,
                                            ),
                                        );

                                        if l_resp.hovered() {
                                            self.hovered_timeline_item =
                                                Some(HoveredTimelineItem::ExternalAudio(id));
                                            if let Some(hp) = hover_pos {
                                                current_hover_secs = Some(x_to_time(t_rect, hp.x));
                                                if alt_held {
                                                    ctx.set_cursor_icon(
                                                        egui::CursorIcon::PointingHand,
                                                    );
                                                } else if is_paint {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                                } else if (hp.x - x0).abs() <= 7.0
                                                    || (hp.x - x1).abs() <= 7.0
                                                {
                                                    ctx.set_cursor_icon(
                                                        egui::CursorIcon::ResizeHorizontal,
                                                    );
                                                } else if hp.x > x0 && hp.x < x1 {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                                } else {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                                }
                                            }
                                        }

                                        if l_resp.clicked() && alt_held {
                                            self.selected_audio_id = Some(id);
                                            selected_audio_inputs_dirty = true;
                                            alt_seek_target = Some(s);
                                        } else if l_resp.drag_started() && !alt_held {
                                            self.selected_audio_id = Some(id);
                                            selected_audio_inputs_dirty = true;
                                            if let Some(pos) = ctx
                                                .input(|i| i.pointer.press_origin())
                                                .or(pointer_pos)
                                            {
                                                let t = x_to_time(t_rect, pos.x);
                                                if is_paint {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::AudioPaint {
                                                            id,
                                                            anchor_secs: t,
                                                        });
                                                } else if (pos.x - x0).abs() <= 7.0 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::AudioResizeStart { id });
                                                } else if (pos.x - x1).abs() <= 7.0 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::AudioResizeEnd { id });
                                                } else if pos.x > x0 && pos.x < x1 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::AudioMove {
                                                            id,
                                                            grab_offset_secs: t - s,
                                                            span_secs: (e - s).max(0.05),
                                                        });
                                                } else {
                                                    // Dragging on empty lane area directly paints the audio region!
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::AudioPaint {
                                                            id,
                                                            anchor_secs: t,
                                                        });
                                                }
                                            }
                                        }

                                        // Paint lane & bar
                                        {
                                            let p = ui.painter();
                                            p.rect(
                                                t_rect,
                                                CornerRadius::same(3),
                                                theme::BG_MONITOR,
                                                Stroke::new(
                                                    1.0_f32,
                                                    if is_paint {
                                                        theme::AMBER
                                                    } else {
                                                        theme::BORDER_WELL
                                                    },
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            let clipped = p.with_clip_rect(t_rect);
                                            if x1 >= t_rect.left() && x0 <= t_rect.right() {
                                                let fill = if !enabled {
                                                    Color32::from_rgba_unmultiplied(110, 90, 150, 40)
                                                } else if is_sel {
                                                    Color32::from_rgba_unmultiplied(156, 86, 255, 130)
                                                } else {
                                                    Color32::from_rgba_unmultiplied(138, 72, 235, 92)
                                                };
                                                let border = if !enabled {
                                                    theme::TEXT_MUTED
                                                } else if is_sel {
                                                    Color32::from_rgb(212, 168, 255)
                                                } else {
                                                    theme::VIOLET
                                                };
                                                clipped.rect(
                                                    bar_r,
                                                    CornerRadius::same(3),
                                                    fill,
                                                    Stroke::new(1.2_f32, border),
                                                    egui::StrokeKind::Inside,
                                                );
                                                if bar_r.width() > 46.0 {
                                                    let tag = format!(
                                                        "{} ({:.1}s)",
                                                        truncate_middle(&name, 14),
                                                        (e - s).max(0.0)
                                                    );
                                                    clipped.text(
                                                        egui::pos2(
                                                            bar_r.left() + 6.0,
                                                            bar_r.center().y,
                                                        ),
                                                        Align2::LEFT_CENTER,
                                                        tag,
                                                        egui::FontId::monospace(9.5),
                                                        Color32::WHITE,
                                                    );
                                                }
                                            }
                                            // Playhead continuation across this lane
                                            let px = time_to_x(t_rect, displayed_pos);
                                            if px >= t_rect.left() && px <= t_rect.right() {
                                                clipped.line_segment(
                                                    [
                                                        egui::pos2(px, t_rect.top()),
                                                        egui::pos2(px, t_rect.bottom()),
                                                    ],
                                                    Stroke::new(1.4_f32, Color32::WHITE),
                                                );
                                            }
                                        }
                                        ui.add_space(2.0);
                                    }

                                    // Image overlay lanes (when images enabled)
                                    if self.images_enabled {
                                        for idx in (0..self.overlays.len()).rev() {
                                            let id = self.overlays[idx].id;
                                            let enabled = self.overlays[idx].enabled;
                                            let name = self.overlays[idx].name.clone();
                                            let s = self.overlays[idx]
                                                .start_secs
                                                .unwrap_or(self.trim_start_secs)
                                                .clamp(0.0, duration);
                                            let clip_e = if self.trim_end_secs > self.trim_start_secs
                                            {
                                                self.trim_end_secs
                                            } else {
                                                duration
                                            };
                                            let e = self.overlays[idx]
                                                .end_secs
                                                .unwrap_or(clip_e)
                                                .clamp((s + 0.05).min(duration), duration);
                                            let is_sel = self.selected_overlay_id == Some(id);
                                            let is_paint = self.timeline_paint_target
                                                == Some(TimelinePaintTarget::Overlay(id));

                                            let lane_h = 20.0;
                                            let (lr, _) = ui.allocate_exact_size(
                                                Vec2::new(full_w, lane_h),
                                                Sense::hover(),
                                            );
                                            timeline_overall_rect = timeline_overall_rect.union(lr);
                                            lanes_bottom = lanes_bottom.max(lr.bottom());

                                            let g_rect = egui::Rect::from_min_max(
                                                lr.min,
                                                egui::pos2(lr.left() + gutter_w - 6.0, lr.bottom()),
                                            );
                                            let t_rect = egui::Rect::from_min_max(
                                                egui::pos2(lr.left() + gutter_w, lr.top()),
                                                egui::pos2(
                                                    lr.left() + gutter_w + rail_w,
                                                    lr.bottom(),
                                                ),
                                            );

                                            let g_resp = ui.interact(
                                                g_rect,
                                                Id::new(("tl_img_gutter", id)),
                                                Sense::click(),
                                            );
                                            if g_resp.hovered() {
                                                self.hovered_timeline_item =
                                                    Some(HoveredTimelineItem::Overlay(id));
                                            }
                                            let g_member = TimelineGroupMember::Overlay(id);
                                            let g_id_opt = self.timeline_groups.get(&g_member).copied();
                                            let g_sel = self.group_selection.contains(&g_member);
                                            if g_resp.clicked() {
                                                if self.group_mode {
                                                    if !self.group_selection.remove(&g_member) {
                                                        self.group_selection.insert(g_member);
                                                    }
                                                }
                                                self.selected_overlay_id = Some(id);
                                                self.side_tab = SideTab::Images;
                                                selected_overlay_inputs_dirty = true;
                                                if alt_held {
                                                    alt_seek_target = Some(s);
                                                }
                                            }
                                            {
                                                let p = ui.painter();
                                                p.rect(
                                                    g_rect,
                                                    CornerRadius::same(3),
                                                    if g_sel {
                                                        theme::CYAN_DIM_BG
                                                    } else if is_sel || is_paint {
                                                        theme::EMERALD_FILL
                                                    } else {
                                                        theme::BG_WELL
                                                    },
                                                    Stroke::new(
                                                        if g_sel { 1.5 } else { 1.0_f32 },
                                                        if g_sel {
                                                            theme::CYAN_BRIGHT
                                                        } else if is_sel || is_paint {
                                                            theme::EMERALD
                                                        } else {
                                                            theme::BORDER_WELL
                                                        },
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let g_tag = g_id_opt
                                                    .map(|g| format!("[G{g}] "))
                                                    .unwrap_or_default();
                                                let lbl = format!(
                                                    "{g_tag}▣ {}",
                                                    truncate_middle(&name, 10)
                                                );
                                                p.text(
                                                    egui::pos2(
                                                        g_rect.left() + 6.0,
                                                        g_rect.center().y,
                                                    ),
                                                    Align2::LEFT_CENTER,
                                                    lbl,
                                                    egui::FontId::monospace(9.5),
                                                    if enabled {
                                                        theme::EMERALD_BRIGHT
                                                    } else {
                                                        theme::TEXT_MUTED
                                                    },
                                                );
                                            }

                                            let l_resp = ui.interact(
                                                t_rect,
                                                Id::new(("tl_img_lane", id)),
                                                Sense::click_and_drag(),
                                            );
                                            let x0 = time_to_x(t_rect, s);
                                            let x1 = time_to_x(t_rect, e);
                                            let bar_r = egui::Rect::from_min_max(
                                                egui::pos2(
                                                    x0.clamp(t_rect.left(), t_rect.right()),
                                                    t_rect.top() + 2.0,
                                                ),
                                                egui::pos2(
                                                    x1.clamp(t_rect.left(), t_rect.right()).max(
                                                        x0.clamp(t_rect.left(), t_rect.right())
                                                            + 3.0,
                                                    ),
                                                    t_rect.bottom() - 2.0,
                                                ),
                                            );

                                            if l_resp.hovered() {
                                                self.hovered_timeline_item =
                                                    Some(HoveredTimelineItem::Overlay(id));
                                                if let Some(hp) = hover_pos {
                                                    current_hover_secs =
                                                        Some(x_to_time(t_rect, hp.x));
                                                    if alt_held {
                                                        ctx.set_cursor_icon(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    } else if is_paint {
                                                        ctx.set_cursor_icon(
                                                            egui::CursorIcon::Crosshair,
                                                        );
                                                    } else if (hp.x - x0).abs() <= 7.0
                                                        || (hp.x - x1).abs() <= 7.0
                                                    {
                                                        ctx.set_cursor_icon(
                                                            egui::CursorIcon::ResizeHorizontal,
                                                        );
                                                    } else if hp.x > x0 && hp.x < x1 {
                                                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                                    } else {
                                                        ctx.set_cursor_icon(
                                                            egui::CursorIcon::Crosshair,
                                                        );
                                                    }
                                                }
                                            }

                                            if l_resp.clicked() && alt_held {
                                                self.selected_overlay_id = Some(id);
                                                self.side_tab = SideTab::Images;
                                                selected_overlay_inputs_dirty = true;
                                                alt_seek_target = Some(s);
                                            } else if l_resp.drag_started() && !alt_held {
                                                self.selected_overlay_id = Some(id);
                                                selected_overlay_inputs_dirty = true;
                                                if let Some(pos) = ctx
                                                    .input(|i| i.pointer.press_origin())
                                                    .or(pointer_pos)
                                                {
                                                    let t = x_to_time(t_rect, pos.x);
                                                    if is_paint {
                                                        self.timeline_drag =
                                                            Some(TimelineDragOp::OverlayPaint {
                                                                id,
                                                                anchor_secs: t,
                                                            });
                                                    } else if (pos.x - x0).abs() <= 7.0 {
                                                        self.timeline_drag = Some(
                                                            TimelineDragOp::OverlayResizeStart {
                                                                id,
                                                            },
                                                        );
                                                    } else if (pos.x - x1).abs() <= 7.0 {
                                                        self.timeline_drag = Some(
                                                            TimelineDragOp::OverlayResizeEnd { id },
                                                        );
                                                    } else if pos.x > x0 && pos.x < x1 {
                                                        self.timeline_drag =
                                                            Some(TimelineDragOp::OverlayMove {
                                                                id,
                                                                grab_offset_secs: t - s,
                                                                span_secs: (e - s).max(0.05),
                                                            });
                                                    } else {
                                                        self.timeline_drag =
                                                            Some(TimelineDragOp::OverlayPaint {
                                                                id,
                                                                anchor_secs: t,
                                                            });
                                                    }
                                                }
                                            }

                                            {
                                                let p = ui.painter();
                                                p.rect(
                                                    t_rect,
                                                    CornerRadius::same(3),
                                                    theme::BG_MONITOR,
                                                    Stroke::new(
                                                        1.0_f32,
                                                        if is_paint {
                                                            theme::AMBER
                                                        } else {
                                                            theme::BORDER_WELL
                                                        },
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let clipped = p.with_clip_rect(t_rect);
                                                if x1 >= t_rect.left() && x0 <= t_rect.right() {
                                                    let fill = if !enabled {
                                                        Color32::from_rgba_unmultiplied(
                                                            80, 120, 110, 40,
                                                        )
                                                    } else if is_sel {
                                                        Color32::from_rgba_unmultiplied(
                                                            16, 214, 150, 125,
                                                        )
                                                    } else {
                                                        Color32::from_rgba_unmultiplied(
                                                            16, 185, 130, 82,
                                                        )
                                                    };
                                                    let border = if !enabled {
                                                        theme::TEXT_MUTED
                                                    } else if is_sel {
                                                        theme::EMERALD_BRIGHT
                                                    } else {
                                                        theme::EMERALD
                                                    };
                                                    clipped.rect(
                                                        bar_r,
                                                        CornerRadius::same(3),
                                                        fill,
                                                        Stroke::new(1.2_f32, border),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                    if bar_r.width() > 46.0 {
                                                        let tag = format!(
                                                            "{} ({:.1}s)",
                                                            truncate_middle(&name, 14),
                                                            (e - s).max(0.0)
                                                        );
                                                        clipped.text(
                                                            egui::pos2(
                                                                bar_r.left() + 6.0,
                                                                bar_r.center().y,
                                                            ),
                                                            Align2::LEFT_CENTER,
                                                            tag,
                                                            egui::FontId::monospace(9.5),
                                                            Color32::WHITE,
                                                        );
                                                    }
                                                }
                                                let px = time_to_x(t_rect, displayed_pos);
                                                if px >= t_rect.left() && px <= t_rect.right() {
                                                    clipped.line_segment(
                                                        [
                                                            egui::pos2(px, t_rect.top()),
                                                            egui::pos2(px, t_rect.bottom()),
                                                        ],
                                                        Stroke::new(1.4_f32, Color32::WHITE),
                                                    );
                                                }
                                            }
                                            ui.add_space(2.0);
                                        }
                                    }

                                    // Timed Text lanes (only shown for texts with 'On Timeline' toggled ON)
                                    if self.caption.has_any_timed_text() {
                                        let clip_e = if self.trim_end_secs > self.trim_start_secs {
                                            self.trim_end_secs
                                        } else {
                                            duration
                                        };
                                        let mut timed_texts: Vec<(TimedTextTarget, String, f64, f64)> =
                                            Vec::new();
                                        if self.caption.is_top_bottom_enabled()
                                            && self.caption.top_bottom_timed
                                        {
                                            let s = self
                                                .caption
                                                .top_bottom_start_secs
                                                .unwrap_or(self.trim_start_secs)
                                                .clamp(0.0, duration);
                                            let e = self
                                                .caption
                                                .top_bottom_end_secs
                                                .unwrap_or(clip_e)
                                                .clamp((s + 0.05).min(duration), duration);
                                            timed_texts.push((
                                                TimedTextTarget::TopBottom,
                                                "Top/Bottom".to_string(),
                                                s,
                                                e,
                                            ));
                                        }
                                        if self.caption.is_free_enabled()
                                            && self.caption.free_primary_timed
                                        {
                                            let s = self
                                                .caption
                                                .free_primary_start_secs
                                                .unwrap_or(self.trim_start_secs)
                                                .clamp(0.0, duration);
                                            let e = self
                                                .caption
                                                .free_primary_end_secs
                                                .unwrap_or(clip_e)
                                                .clamp((s + 0.05).min(duration), duration);
                                            let lbl = if self.caption.free_text.trim().is_empty() {
                                                "Text #1".to_string()
                                            } else {
                                                truncate_middle(self.caption.free_text.trim(), 12)
                                            };
                                            timed_texts.push((
                                                TimedTextTarget::FreePrimary,
                                                lbl,
                                                s,
                                                e,
                                            ));
                                        }
                                        for it in &self.caption.extra_free_texts {
                                            if it.enabled && it.timed {
                                                let s = it
                                                    .start_secs
                                                    .unwrap_or(self.trim_start_secs)
                                                    .clamp(0.0, duration);
                                                let e = it
                                                    .end_secs
                                                    .unwrap_or(clip_e)
                                                    .clamp((s + 0.05).min(duration), duration);
                                                let lbl = if it.text.trim().is_empty() {
                                                    format!("Text #{}", it.id)
                                                } else {
                                                    truncate_middle(it.text.trim(), 12)
                                                };
                                                timed_texts.push((
                                                    TimedTextTarget::ExtraFree(it.id),
                                                    lbl,
                                                    s,
                                                    e,
                                                ));
                                            }
                                        }

                                        for (t_idx, (target, name, s, e)) in
                                            timed_texts.into_iter().enumerate()
                                        {
                                            let lane_h = 20.0;
                                            let (lr, _) = ui.allocate_exact_size(
                                                Vec2::new(full_w, lane_h),
                                                Sense::hover(),
                                            );
                                            timeline_overall_rect = timeline_overall_rect.union(lr);
                                            lanes_bottom = lanes_bottom.max(lr.bottom());

                                            let g_rect = egui::Rect::from_min_max(
                                                lr.min,
                                                egui::pos2(lr.left() + gutter_w - 6.0, lr.bottom()),
                                            );
                                            let t_rect = egui::Rect::from_min_max(
                                                egui::pos2(lr.left() + gutter_w, lr.top()),
                                                egui::pos2(
                                                    lr.left() + gutter_w + rail_w,
                                                    lr.bottom(),
                                                ),
                                            );

                                            let g_resp = ui.interact(
                                                g_rect,
                                                Id::new(("tl_txt_gutter", t_idx)),
                                                Sense::click(),
                                            );
                                            if g_resp.hovered() {
                                                self.hovered_timeline_item =
                                                    Some(HoveredTimelineItem::TimedText(target));
                                            }
                                            let g_member = TimelineGroupMember::TimedText(target);
                                            let g_id_opt = self.timeline_groups.get(&g_member).copied();
                                            let g_sel = self.group_selection.contains(&g_member);
                                            if g_resp.clicked() {
                                                if self.group_mode {
                                                    if !self.group_selection.remove(&g_member) {
                                                        self.group_selection.insert(g_member);
                                                    }
                                                }
                                                self.side_tab = SideTab::Text;
                                                match target {
                                                    TimedTextTarget::FreePrimary => {
                                                        self.selected_free_text_id = 0;
                                                    }
                                                    TimedTextTarget::ExtraFree(id) => {
                                                        self.selected_free_text_id = id;
                                                    }
                                                    TimedTextTarget::TopBottom => {}
                                                }
                                                if alt_held {
                                                    alt_seek_target = Some(s);
                                                }
                                            }
                                            {
                                                let p = ui.painter();
                                                p.rect(
                                                    g_rect,
                                                    CornerRadius::same(3),
                                                    if g_sel {
                                                        theme::CYAN_DIM_BG
                                                    } else {
                                                        Color32::from_rgba_unmultiplied(
                                                            245, 158, 11, 34,
                                                        )
                                                    },
                                                    Stroke::new(
                                                        if g_sel { 1.5 } else { 1.0_f32 },
                                                        if g_sel {
                                                            theme::CYAN_BRIGHT
                                                        } else {
                                                            theme::AMBER
                                                        },
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let g_tag = g_id_opt
                                                    .map(|g| format!("[G{g}] "))
                                                    .unwrap_or_default();
                                                p.text(
                                                    egui::pos2(
                                                        g_rect.left() + 6.0,
                                                        g_rect.center().y,
                                                    ),
                                                    Align2::LEFT_CENTER,
                                                    format!(
                                                        "{g_tag}T {}",
                                                        truncate_middle(&name, 9)
                                                    ),
                                                    egui::FontId::monospace(9.5),
                                                    theme::AMBER,
                                                );
                                            }

                                            let l_resp = ui.interact(
                                                t_rect,
                                                Id::new(("tl_txt_lane", t_idx)),
                                                Sense::click_and_drag(),
                                            );
                                            let x0 = time_to_x(t_rect, s);
                                            let x1 = time_to_x(t_rect, e);
                                            let bar_r = egui::Rect::from_min_max(
                                                egui::pos2(
                                                    x0.clamp(t_rect.left(), t_rect.right()),
                                                    t_rect.top() + 2.0,
                                                ),
                                                egui::pos2(
                                                    x1.clamp(t_rect.left(), t_rect.right()).max(
                                                        x0.clamp(t_rect.left(), t_rect.right())
                                                            + 3.0,
                                                    ),
                                                    t_rect.bottom() - 2.0,
                                                ),
                                            );
                                            if l_resp.hovered() {
                                                self.hovered_timeline_item =
                                                    Some(HoveredTimelineItem::TimedText(target));
                                                if let Some(hp) = hover_pos {
                                                    current_hover_secs =
                                                        Some(x_to_time(t_rect, hp.x));
                                                    if alt_held {
                                                        ctx.set_cursor_icon(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    } else if (hp.x - x0).abs() <= 7.0
                                                        || (hp.x - x1).abs() <= 7.0
                                                    {
                                                        ctx.set_cursor_icon(
                                                            egui::CursorIcon::ResizeHorizontal,
                                                        );
                                                    } else if hp.x > x0 && hp.x < x1 {
                                                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                                    }
                                                }
                                            }
                                            if l_resp.clicked() && alt_held {
                                                alt_seek_target = Some(s);
                                            } else if l_resp.drag_started() && !alt_held {
                                                if let Some(pos) = ctx
                                                    .input(|i| i.pointer.press_origin())
                                                    .or(pointer_pos)
                                                {
                                                    let t = x_to_time(t_rect, pos.x);
                                                    if (pos.x - x0).abs() <= 7.0 {
                                                        self.timeline_drag = Some(
                                                            TimelineDragOp::TextResizeStart {
                                                                target,
                                                            },
                                                        );
                                                    } else if (pos.x - x1).abs() <= 7.0 {
                                                        self.timeline_drag = Some(
                                                            TimelineDragOp::TextResizeEnd {
                                                                target,
                                                            },
                                                        );
                                                    } else if pos.x > x0 && pos.x < x1 {
                                                        self.timeline_drag =
                                                            Some(TimelineDragOp::TextMove {
                                                                target,
                                                                grab_offset_secs: t - s,
                                                                span_secs: (e - s).max(0.05),
                                                            });
                                                    }
                                                }
                                            }
                                            {
                                                let p = ui.painter();
                                                p.rect(
                                                    t_rect,
                                                    CornerRadius::same(3),
                                                    theme::BG_MONITOR,
                                                    Stroke::new(1.0_f32, theme::BORDER_WELL),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let clipped = p.with_clip_rect(t_rect);
                                                if x1 >= t_rect.left() && x0 <= t_rect.right() {
                                                    clipped.rect(
                                                        bar_r,
                                                        CornerRadius::same(3),
                                                        Color32::from_rgba_unmultiplied(
                                                            245, 158, 11, 108,
                                                        ),
                                                        Stroke::new(1.2_f32, theme::AMBER),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                    if bar_r.width() > 42.0 {
                                                        clipped.text(
                                                            egui::pos2(
                                                                bar_r.left() + 6.0,
                                                                bar_r.center().y,
                                                            ),
                                                            Align2::LEFT_CENTER,
                                                            format!(
                                                                "{} ({:.1}s)",
                                                                name,
                                                                (e - s).max(0.0)
                                                            ),
                                                            egui::FontId::monospace(9.5),
                                                            Color32::WHITE,
                                                        );
                                                    }
                                                }
                                                let px = time_to_x(t_rect, displayed_pos);
                                                if px >= t_rect.left() && px <= t_rect.right() {
                                                    clipped.line_segment(
                                                        [
                                                            egui::pos2(px, t_rect.top()),
                                                            egui::pos2(px, t_rect.bottom()),
                                                        ],
                                                        Stroke::new(1.4_f32, Color32::WHITE),
                                                    );
                                                }
                                            }
                                            ui.add_space(2.0);
                                        }
                                    }

                                    // Timed Video Effects lanes
                                    for idx in 0..self.effects.len() {
                                        let id = self.effects[idx].id;
                                        let enabled = self.effects[idx].enabled;
                                        let label_name = self.effects[idx].kind.label();
                                        let s = self.effects[idx].start_secs.clamp(0.0, duration);
                                        let e = self.effects[idx]
                                            .end_secs
                                            .clamp((s + 0.05).min(duration), duration);
                                        let is_sel = self.selected_effect_id == Some(id);
                                        let is_paint = self.timeline_paint_target
                                            == Some(TimelinePaintTarget::Effect(id));

                                        let lane_h = 20.0;
                                        let (lr, _) = ui.allocate_exact_size(
                                            Vec2::new(full_w, lane_h),
                                            Sense::hover(),
                                        );
                                        timeline_overall_rect = timeline_overall_rect.union(lr);
                                        lanes_bottom = lanes_bottom.max(lr.bottom());

                                        let g_rect = egui::Rect::from_min_max(
                                            lr.min,
                                            egui::pos2(lr.left() + gutter_w - 6.0, lr.bottom()),
                                        );
                                        let t_rect = egui::Rect::from_min_max(
                                            egui::pos2(lr.left() + gutter_w, lr.top()),
                                            egui::pos2(lr.left() + gutter_w + rail_w, lr.bottom()),
                                        );

                                        let g_resp = ui.interact(
                                            g_rect,
                                            Id::new(("tl_fx_gutter", id)),
                                            Sense::click(),
                                        );
                                        if g_resp.hovered() {
                                            self.hovered_timeline_item =
                                                Some(HoveredTimelineItem::Effect(id));
                                        }
                                        let g_member = TimelineGroupMember::Effect(id);
                                        let g_id_opt = self.timeline_groups.get(&g_member).copied();
                                        let g_sel = self.group_selection.contains(&g_member);
                                        if g_resp.clicked() {
                                            if self.group_mode {
                                                if !self.group_selection.remove(&g_member) {
                                                    self.group_selection.insert(g_member);
                                                }
                                            }
                                            self.selected_effect_id = Some(id);
                                            self.side_tab = SideTab::Effects;
                                            if alt_held {
                                                alt_seek_target = Some(s);
                                            }
                                        }
                                        {
                                            let p = ui.painter();
                                            p.rect(
                                                g_rect,
                                                CornerRadius::same(3),
                                                if g_sel {
                                                    theme::CYAN_DIM_BG
                                                } else if is_sel || is_paint {
                                                    Color32::from_rgba_unmultiplied(236, 72, 153, 52)
                                                } else {
                                                    theme::BG_WELL
                                                },
                                                Stroke::new(
                                                    if g_sel { 1.5 } else { 1.0_f32 },
                                                    if g_sel {
                                                        theme::CYAN_BRIGHT
                                                    } else if is_sel || is_paint {
                                                        Color32::from_rgb(244, 114, 182)
                                                    } else {
                                                        theme::BORDER_WELL
                                                    },
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            let g_tag = g_id_opt
                                                .map(|g| format!("[G{g}] "))
                                                .unwrap_or_default();
                                            p.text(
                                                egui::pos2(g_rect.left() + 6.0, g_rect.center().y),
                                                Align2::LEFT_CENTER,
                                                format!(
                                                    "{g_tag}FX {}",
                                                    truncate_middle(label_name, 8)
                                                ),
                                                egui::FontId::monospace(9.5),
                                                if enabled {
                                                    Color32::from_rgb(249, 168, 212)
                                                } else {
                                                    theme::TEXT_MUTED
                                                },
                                            );
                                        }

                                        let l_resp = ui.interact(
                                            t_rect,
                                            Id::new(("tl_fx_lane", id)),
                                            Sense::click_and_drag(),
                                        );
                                        let x0 = time_to_x(t_rect, s);
                                        let x1 = time_to_x(t_rect, e);
                                        let bar_r = egui::Rect::from_min_max(
                                            egui::pos2(
                                                x0.clamp(t_rect.left(), t_rect.right()),
                                                t_rect.top() + 2.0,
                                            ),
                                            egui::pos2(
                                                x1.clamp(t_rect.left(), t_rect.right()).max(
                                                    x0.clamp(t_rect.left(), t_rect.right()) + 3.0,
                                                ),
                                                t_rect.bottom() - 2.0,
                                            ),
                                        );
                                        if l_resp.hovered() {
                                            self.hovered_timeline_item =
                                                Some(HoveredTimelineItem::Effect(id));
                                            if let Some(hp) = hover_pos {
                                                current_hover_secs = Some(x_to_time(t_rect, hp.x));
                                                if alt_held {
                                                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                                } else if is_paint {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                                } else if (hp.x - x0).abs() <= 7.0
                                                    || (hp.x - x1).abs() <= 7.0
                                                {
                                                    ctx.set_cursor_icon(
                                                        egui::CursorIcon::ResizeHorizontal,
                                                    );
                                                } else if hp.x > x0 && hp.x < x1 {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                                } else {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                                }
                                            }
                                        }
                                        if l_resp.clicked() && alt_held {
                                            self.selected_effect_id = Some(id);
                                            self.side_tab = SideTab::Effects;
                                            alt_seek_target = Some(s);
                                        } else if l_resp.drag_started() && !alt_held {
                                            self.selected_effect_id = Some(id);
                                            if let Some(pos) = ctx
                                                .input(|i| i.pointer.press_origin())
                                                .or(pointer_pos)
                                            {
                                                let t = x_to_time(t_rect, pos.x);
                                                if is_paint {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::EffectPaint {
                                                            id,
                                                            anchor_secs: t,
                                                        });
                                                } else if (pos.x - x0).abs() <= 7.0 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::EffectResizeStart {
                                                            id,
                                                        });
                                                } else if (pos.x - x1).abs() <= 7.0 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::EffectResizeEnd {
                                                            id,
                                                        });
                                                } else if pos.x > x0 && pos.x < x1 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::EffectMove {
                                                            id,
                                                            grab_offset_secs: t - s,
                                                            span_secs: (e - s).max(0.05),
                                                        });
                                                } else {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::EffectPaint {
                                                            id,
                                                            anchor_secs: t,
                                                        });
                                                }
                                            }
                                        }
                                        {
                                            let p = ui.painter();
                                            p.rect(
                                                t_rect,
                                                CornerRadius::same(3),
                                                theme::BG_MONITOR,
                                                Stroke::new(
                                                    1.0_f32,
                                                    if is_paint {
                                                        theme::AMBER
                                                    } else {
                                                        theme::BORDER_WELL
                                                    },
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            let clipped = p.with_clip_rect(t_rect);
                                            if x1 >= t_rect.left() && x0 <= t_rect.right() {
                                                let fill = if !enabled {
                                                    Color32::from_rgba_unmultiplied(120, 70, 100, 40)
                                                } else if is_sel {
                                                    Color32::from_rgba_unmultiplied(236, 72, 153, 138)
                                                } else {
                                                    Color32::from_rgba_unmultiplied(219, 39, 119, 96)
                                                };
                                                clipped.rect(
                                                    bar_r,
                                                    CornerRadius::same(3),
                                                    fill,
                                                    Stroke::new(
                                                        1.2_f32,
                                                        Color32::from_rgb(244, 114, 182),
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                                if bar_r.width() > 42.0 {
                                                    clipped.text(
                                                        egui::pos2(
                                                            bar_r.left() + 6.0,
                                                            bar_r.center().y,
                                                        ),
                                                        Align2::LEFT_CENTER,
                                                        format!(
                                                            "{} ({:.1}s)",
                                                            label_name,
                                                            (e - s).max(0.0)
                                                        ),
                                                        egui::FontId::monospace(9.5),
                                                        Color32::WHITE,
                                                    );
                                                }
                                            }
                                            let px = time_to_x(t_rect, displayed_pos);
                                            if px >= t_rect.left() && px <= t_rect.right() {
                                                clipped.line_segment(
                                                    [
                                                        egui::pos2(px, t_rect.top()),
                                                        egui::pos2(px, t_rect.bottom()),
                                                    ],
                                                    Stroke::new(1.4_f32, Color32::WHITE),
                                                );
                                            }
                                        }
                                        ui.add_space(2.0);
                                    }
                                });
                            timeline_overall_rect =
                                timeline_overall_rect.union(lanes_area_resp.inner_rect);
                        }

                        // Paint playhead needle on the main video rail on top
                        if has_media && duration > 0.0 {
                            let px = time_to_x(video_rail_rect, displayed_pos);
                            if px >= video_rail_rect.left() && px <= video_rail_rect.right() {
                                let p = ui.painter();
                                p.line_segment(
                                    [
                                        egui::pos2(px, video_rail_rect.top()),
                                        egui::pos2(px, video_rail_rect.bottom()),
                                    ],
                                    Stroke::new(2.0_f32, Color32::WHITE),
                                );
                                // Crisp top playhead triangle cap
                                p.add(egui::Shape::convex_polygon(
                                    vec![
                                        egui::pos2(px - 5.0, video_rail_rect.top()),
                                        egui::pos2(px + 5.0, video_rail_rect.top()),
                                        egui::pos2(px, video_rail_rect.top() + 7.0),
                                    ],
                                    Color32::WHITE,
                                    Stroke::NONE,
                                ));
                            }
                        }

                        // ---- ACTIVE DRAG UPDATES (processed smoothly regardless of pointer leaving track) ----
                        if let Some(op) = self.timeline_drag {
                            let pointer_down = ctx.input(|i| {
                                i.pointer.primary_down() || i.pointer.middle_down()
                            });
                            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                                let t = x_to_time(video_rail_rect, pos.x);
                                current_hover_secs = Some(t);
                                match op {
                                    TimelineDragOp::Scrub => {
                                        self.scrubbing = true;
                                        self.scrub_value = t;
                                        self.player.preview_scrub(t, ctx);
                                    }
                                    TimelineDragOp::Pan {
                                        anchor_x,
                                        orig_view_start,
                                    } => {
                                        let dx = (pos.x - anchor_x) as f64;
                                        let dt = (dx / video_rail_rect.width().max(1.0) as f64)
                                            * view_dur;
                                        let max_s = (duration - view_dur).max(0.0);
                                        self.timeline_view_start =
                                            (orig_view_start - dt).clamp(0.0, max_s);
                                    }
                                    TimelineDragOp::ClipStart => {
                                        let max_s = (self.trim_end_secs - 0.05).max(0.0);
                                        self.set_trim_start(t.clamp(0.0, max_s));
                                    }
                                    TimelineDragOp::ClipEnd => {
                                        let min_e = (self.trim_start_secs + 0.05).min(duration);
                                        self.set_trim_end(t.clamp(min_e, duration));
                                    }
                                    TimelineDragOp::AudioMove {
                                        id,
                                        grab_offset_secs,
                                        span_secs,
                                    } => {
                                        let mut delta = 0.0;
                                        if let Some(ext) =
                                            self.external_audios.iter_mut().find(|e| e.id == id)
                                        {
                                            let old_s =
                                                ext.play_at_secs.unwrap_or(self.trim_start_secs);
                                            let ns = (t - grab_offset_secs)
                                                .clamp(0.0, (duration - span_secs).max(0.0));
                                            let ne = (ns + span_secs).min(duration);
                                            delta = ns - old_s;
                                            ext.play_at_secs = Some(ns);
                                            ext.end_at_secs = Some(ne);
                                            selected_audio_inputs_dirty = true;
                                        }
                                        let (ed, sd) = self.shift_grouped_peers(
                                            TimelineGroupMember::Audio(id),
                                            delta,
                                            duration,
                                        );
                                        if ed {
                                            selected_overlay_inputs_dirty = true;
                                        }
                                        if sd {
                                            source_audio_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::AudioResizeStart { id } => {
                                        if let Some(ext) =
                                            self.external_audios.iter_mut().find(|e| e.id == id)
                                        {
                                            let (_, cur_e) = ext.resolved_timeline_span(
                                                self.trim_start_secs,
                                                self.trim_end_secs,
                                                duration,
                                            );
                                            let ns = t.clamp(0.0, (cur_e - 0.05).max(0.0));
                                            ext.play_at_secs = Some(ns);
                                            selected_audio_inputs_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::AudioResizeEnd { id } => {
                                        if let Some(ext) =
                                            self.external_audios.iter_mut().find(|e| e.id == id)
                                        {
                                            let cur_s =
                                                ext.play_at_secs.unwrap_or(self.trim_start_secs);
                                            let ne = t.clamp((cur_s + 0.05).min(duration), duration);
                                            ext.end_at_secs = Some(ne);
                                            selected_audio_inputs_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::AudioPaint { id, anchor_secs } => {
                                        if let Some(ext) =
                                            self.external_audios.iter_mut().find(|e| e.id == id)
                                        {
                                            let ns = anchor_secs.min(t);
                                            let ne = anchor_secs.max(t).max(ns + 0.05).min(duration);
                                            ext.play_at_secs = Some(ns);
                                            ext.end_at_secs = Some(ne);
                                            selected_audio_inputs_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::OverlayMove {
                                        id,
                                        grab_offset_secs,
                                        span_secs,
                                    } => {
                                        let mut delta = 0.0;
                                        if let Some(ov) =
                                            self.overlays.iter_mut().find(|o| o.id == id)
                                        {
                                            let old_s =
                                                ov.start_secs.unwrap_or(self.trim_start_secs);
                                            let ns = (t - grab_offset_secs)
                                                .clamp(0.0, (duration - span_secs).max(0.0));
                                            let ne = (ns + span_secs).min(duration);
                                            delta = ns - old_s;
                                            ov.start_secs = Some(ns);
                                            ov.end_secs = Some(ne);
                                            selected_overlay_inputs_dirty = true;
                                        }
                                        let (ed, sd) = self.shift_grouped_peers(
                                            TimelineGroupMember::Overlay(id),
                                            delta,
                                            duration,
                                        );
                                        if ed {
                                            selected_audio_inputs_dirty = true;
                                        }
                                        if sd {
                                            source_audio_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::OverlayResizeStart { id } => {
                                        if let Some(ov) =
                                            self.overlays.iter_mut().find(|o| o.id == id)
                                        {
                                            let clip_e = if self.trim_end_secs > self.trim_start_secs
                                            {
                                                self.trim_end_secs
                                            } else {
                                                duration
                                            };
                                            let cur_e = ov.end_secs.unwrap_or(clip_e);
                                            let ns = t.clamp(0.0, (cur_e - 0.05).max(0.0));
                                            ov.start_secs = Some(ns);
                                            selected_overlay_inputs_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::OverlayResizeEnd { id } => {
                                        if let Some(ov) =
                                            self.overlays.iter_mut().find(|o| o.id == id)
                                        {
                                            let cur_s =
                                                ov.start_secs.unwrap_or(self.trim_start_secs);
                                            let ne = t.clamp((cur_s + 0.05).min(duration), duration);
                                            ov.end_secs = Some(ne);
                                            selected_overlay_inputs_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::OverlayPaint { id, anchor_secs } => {
                                        if let Some(ov) =
                                            self.overlays.iter_mut().find(|o| o.id == id)
                                        {
                                            let ns = anchor_secs.min(t);
                                            let ne = anchor_secs.max(t).max(ns + 0.05).min(duration);
                                            ov.start_secs = Some(ns);
                                            ov.end_secs = Some(ne);
                                            selected_overlay_inputs_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::MuteMove {
                                        id,
                                        grab_offset_secs,
                                        span_secs,
                                    } => {
                                        let mut delta = 0.0;
                                        if let Some(m) = self
                                            .source_audio
                                            .mute_regions
                                            .iter_mut()
                                            .find(|r| r.id == id)
                                        {
                                            let old_s = m.start_secs;
                                            let ns = (t - grab_offset_secs)
                                                .clamp(0.0, (duration - span_secs).max(0.0));
                                            delta = ns - old_s;
                                            m.start_secs = ns;
                                            m.end_secs = (ns + span_secs).min(duration);
                                        }
                                        let (ed, _) = self.shift_grouped_peers(
                                            TimelineGroupMember::MuteRegion(id),
                                            delta,
                                            duration,
                                        );
                                        if ed {
                                            ext_audios_dirty = true;
                                            selected_audio_inputs_dirty = true;
                                            selected_overlay_inputs_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::MuteResizeStart { id } => {
                                        if let Some(m) = self
                                            .source_audio
                                            .mute_regions
                                            .iter_mut()
                                            .find(|r| r.id == id)
                                        {
                                            m.start_secs =
                                                t.clamp(0.0, (m.end_secs - 0.05).max(0.0));
                                        }
                                    }
                                    TimelineDragOp::MuteResizeEnd { id } => {
                                        if let Some(m) = self
                                            .source_audio
                                            .mute_regions
                                            .iter_mut()
                                            .find(|r| r.id == id)
                                        {
                                            m.end_secs = t
                                                .clamp((m.start_secs + 0.05).min(duration), duration);
                                        }
                                    }
                                    TimelineDragOp::MutePaint { id, anchor_secs } => {
                                        if let Some(m) = self
                                            .source_audio
                                            .mute_regions
                                            .iter_mut()
                                            .find(|r| r.id == id)
                                        {
                                            let ns = anchor_secs.min(t);
                                            let ne = anchor_secs.max(t).max(ns + 0.05).min(duration);
                                            m.start_secs = ns;
                                            m.end_secs = ne;
                                        }
                                    }
                                    TimelineDragOp::TextMove {
                                        target,
                                        grab_offset_secs,
                                        span_secs,
                                    } => {
                                        let ns = (t - grab_offset_secs)
                                            .clamp(0.0, (duration - span_secs).max(0.0));
                                        let ne = (ns + span_secs).min(duration);
                                        let old_s = match target {
                                            TimedTextTarget::TopBottom => self
                                                .caption
                                                .top_bottom_start_secs
                                                .unwrap_or(self.trim_start_secs),
                                            TimedTextTarget::FreePrimary => self
                                                .caption
                                                .free_primary_start_secs
                                                .unwrap_or(self.trim_start_secs),
                                            TimedTextTarget::ExtraFree(id) => self
                                                .caption
                                                .extra_free_texts
                                                .iter()
                                                .find(|x| x.id == id)
                                                .and_then(|x| x.start_secs)
                                                .unwrap_or(self.trim_start_secs),
                                        };
                                        let delta = ns - old_s;
                                        match target {
                                            TimedTextTarget::TopBottom => {
                                                self.caption.top_bottom_start_secs = Some(ns);
                                                self.caption.top_bottom_end_secs = Some(ne);
                                            }
                                            TimedTextTarget::FreePrimary => {
                                                self.caption.free_primary_start_secs = Some(ns);
                                                self.caption.free_primary_end_secs = Some(ne);
                                            }
                                            TimedTextTarget::ExtraFree(id) => {
                                                if let Some(it) = self
                                                    .caption
                                                    .extra_free_texts
                                                    .iter_mut()
                                                    .find(|x| x.id == id)
                                                {
                                                    it.start_secs = Some(ns);
                                                    it.end_secs = Some(ne);
                                                }
                                            }
                                        }
                                        let (ed, sd) = self.shift_grouped_peers(
                                            TimelineGroupMember::TimedText(target),
                                            delta,
                                            duration,
                                        );
                                        if ed {
                                            ext_audios_dirty = true;
                                            selected_audio_inputs_dirty = true;
                                            selected_overlay_inputs_dirty = true;
                                        }
                                        if sd {
                                            source_audio_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::TextResizeStart { target } => {
                                        let clip_e = if self.trim_end_secs > self.trim_start_secs {
                                            self.trim_end_secs
                                        } else {
                                            duration
                                        };
                                        match target {
                                            TimedTextTarget::TopBottom => {
                                                let ce =
                                                    self.caption.top_bottom_end_secs.unwrap_or(clip_e);
                                                self.caption.top_bottom_start_secs =
                                                    Some(t.clamp(0.0, (ce - 0.05).max(0.0)));
                                            }
                                            TimedTextTarget::FreePrimary => {
                                                let ce = self
                                                    .caption
                                                    .free_primary_end_secs
                                                    .unwrap_or(clip_e);
                                                self.caption.free_primary_start_secs =
                                                    Some(t.clamp(0.0, (ce - 0.05).max(0.0)));
                                            }
                                            TimedTextTarget::ExtraFree(id) => {
                                                if let Some(it) = self
                                                    .caption
                                                    .extra_free_texts
                                                    .iter_mut()
                                                    .find(|x| x.id == id)
                                                {
                                                    let ce = it.end_secs.unwrap_or(clip_e);
                                                    it.start_secs =
                                                        Some(t.clamp(0.0, (ce - 0.05).max(0.0)));
                                                }
                                            }
                                        }
                                    }
                                    TimelineDragOp::TextResizeEnd { target } => {
                                        match target {
                                            TimedTextTarget::TopBottom => {
                                                let cs = self
                                                    .caption
                                                    .top_bottom_start_secs
                                                    .unwrap_or(self.trim_start_secs);
                                                self.caption.top_bottom_end_secs = Some(
                                                    t.clamp((cs + 0.05).min(duration), duration),
                                                );
                                            }
                                            TimedTextTarget::FreePrimary => {
                                                let cs = self
                                                    .caption
                                                    .free_primary_start_secs
                                                    .unwrap_or(self.trim_start_secs);
                                                self.caption.free_primary_end_secs = Some(
                                                    t.clamp((cs + 0.05).min(duration), duration),
                                                );
                                            }
                                            TimedTextTarget::ExtraFree(id) => {
                                                if let Some(it) = self
                                                    .caption
                                                    .extra_free_texts
                                                    .iter_mut()
                                                    .find(|x| x.id == id)
                                                {
                                                    let cs =
                                                        it.start_secs.unwrap_or(self.trim_start_secs);
                                                    it.end_secs = Some(
                                                        t.clamp((cs + 0.05).min(duration), duration),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    TimelineDragOp::EffectMove {
                                        id,
                                        grab_offset_secs,
                                        span_secs,
                                    } => {
                                        let mut delta = 0.0;
                                        if let Some(fx) =
                                            self.effects.iter_mut().find(|e| e.id == id)
                                        {
                                            let old_s = fx.start_secs;
                                            let ns = (t - grab_offset_secs)
                                                .clamp(0.0, (duration - span_secs).max(0.0));
                                            delta = ns - old_s;
                                            fx.start_secs = ns;
                                            fx.end_secs = (ns + span_secs).min(duration);
                                        }
                                        let (ed, sd) = self.shift_grouped_peers(
                                            TimelineGroupMember::Effect(id),
                                            delta,
                                            duration,
                                        );
                                        if ed {
                                            ext_audios_dirty = true;
                                            selected_audio_inputs_dirty = true;
                                            selected_overlay_inputs_dirty = true;
                                        }
                                        if sd {
                                            source_audio_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::EffectResizeStart { id } => {
                                        if let Some(fx) =
                                            self.effects.iter_mut().find(|e| e.id == id)
                                        {
                                            fx.start_secs =
                                                t.clamp(0.0, (fx.end_secs - 0.05).max(0.0));
                                        }
                                    }
                                    TimelineDragOp::EffectResizeEnd { id } => {
                                        if let Some(fx) =
                                            self.effects.iter_mut().find(|e| e.id == id)
                                        {
                                            fx.end_secs = t.clamp(
                                                (fx.start_secs + 0.05).min(duration),
                                                duration,
                                            );
                                        }
                                    }
                                    TimelineDragOp::EffectPaint { id, anchor_secs } => {
                                        if let Some(fx) =
                                            self.effects.iter_mut().find(|e| e.id == id)
                                        {
                                            let ns = anchor_secs.min(t);
                                            let ne = anchor_secs.max(t).max(ns + 0.05).min(duration);
                                            fx.start_secs = ns;
                                            fx.end_secs = ne;
                                        }
                                    }
                                }
                            }
                            if !pointer_down {
                                match op {
                                    TimelineDragOp::Scrub => {
                                        self.scrubbing = false;
                                        let resume = self.was_playing_before_scrub;
                                        self.was_playing_before_scrub = false;
                                        self.player.seek_to(self.scrub_value, ctx);
                                        if resume {
                                            self.player.play(ctx);
                                        }
                                    }
                                    TimelineDragOp::AudioMove { .. }
                                    | TimelineDragOp::AudioResizeStart { .. }
                                    | TimelineDragOp::AudioResizeEnd { .. }
                                    | TimelineDragOp::AudioPaint { .. } => {
                                        ext_audios_dirty = true;
                                        if matches!(op, TimelineDragOp::AudioPaint { .. }) {
                                            self.timeline_paint_target = None;
                                        }
                                    }
                                    TimelineDragOp::OverlayMove { .. }
                                    | TimelineDragOp::OverlayResizeStart { .. }
                                    | TimelineDragOp::OverlayResizeEnd { .. }
                                    | TimelineDragOp::OverlayPaint { .. } => {
                                        ext_audios_dirty = true;
                                        if matches!(op, TimelineDragOp::OverlayPaint { .. }) {
                                            self.timeline_paint_target = None;
                                        }
                                    }
                                    TimelineDragOp::MuteMove { .. }
                                    | TimelineDragOp::MuteResizeStart { .. }
                                    | TimelineDragOp::MuteResizeEnd { .. }
                                    | TimelineDragOp::MutePaint { .. } => {
                                        source_audio_dirty = true;
                                        if matches!(op, TimelineDragOp::MutePaint { .. }) {
                                            self.timeline_paint_target = None;
                                        }
                                    }
                                    TimelineDragOp::EffectPaint { .. } => {
                                        self.timeline_paint_target = None;
                                    }
                                    _ => {}
                                }
                                self.timeline_drag = None;
                            }
                        }

                        // Mouse-wheel zoom ONLY when hovering the main video clip rail (or holding Ctrl),
                        // so scrolling vertically over the multi-track lanes smoothly scrolls the tracks!
                        if has_media && duration > 0.0 {
                            if let Some(hp) = ctx.input(|i| i.pointer.hover_pos()) {
                                let (scroll_delta, shift, ctrl) = ctx.input(|i| {
                                    (i.raw_scroll_delta, i.modifiers.shift, i.modifiers.command || i.modifiers.ctrl)
                                });
                                let over_clip_rail = video_rail_rect.contains(hp);
                                let over_any_timeline = timeline_overall_rect.contains(hp);
                                if (over_clip_rail || (ctrl && over_any_timeline))
                                    && scroll_delta.y.abs() > 0.5
                                    && !shift
                                {
                                    let factor = if scroll_delta.y > 0.0 {
                                        1.25
                                    } else {
                                        1.0 / 1.25
                                    };
                                    let anchor = x_to_time(video_rail_rect, hp.x);
                                    self.zoom_timeline_around(
                                        self.timeline_zoom * factor,
                                        anchor,
                                        duration,
                                    );
                                } else if over_any_timeline
                                    && (scroll_delta.x.abs() > 0.5
                                        || (shift && scroll_delta.y.abs() > 0.5))
                                {
                                    let delta = if scroll_delta.x.abs() > 0.5 {
                                        scroll_delta.x
                                    } else {
                                        scroll_delta.y
                                    };
                                    let max_s = (duration - view_dur).max(0.0);
                                    self.timeline_view_start = (self.timeline_view_start
                                        - (delta as f64 / video_rail_rect.width().max(1.0) as f64)
                                            * view_dur)
                                        .clamp(0.0, max_s);
                                }
                            }
                        }

                        // ---- OVERVIEW PAN SCROLLBAR (when zoomed in > 1x) ----
                        if has_media && duration > 0.0 && self.timeline_zoom > 1.01 {
                            ui.add_space(3.0);
                            let (pan_row, _) = ui.allocate_exact_size(
                                Vec2::new(full_w, 10.0),
                                Sense::hover(),
                            );
                            let pan_rect = egui::Rect::from_min_max(
                                egui::pos2(pan_row.left() + gutter_w, pan_row.top()),
                                pan_row.max,
                            );
                            let pan_resp = ui.interact(
                                pan_rect,
                                Id::new("timeline_zoom_pan_bar"),
                                Sense::click_and_drag(),
                            );
                            if pan_resp.dragged() || pan_resp.clicked() {
                                if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                                    let frac = ((pos.x - pan_rect.left())
                                        / pan_rect.width().max(1.0))
                                    .clamp(0.0, 1.0) as f64;
                                    let center = frac * duration;
                                    let max_s = (duration - view_dur).max(0.0);
                                    self.timeline_view_start =
                                        (center - view_dur * 0.5).clamp(0.0, max_s);
                                }
                            }
                            let p = ui.painter();
                            p.rect(
                                pan_rect,
                                CornerRadius::same(4),
                                theme::BG_WELL,
                                Stroke::new(0.8_f32, theme::BORDER_WELL),
                                egui::StrokeKind::Inside,
                            );
                            let tx0 = pan_rect.left()
                                + (view_start / duration) as f32 * pan_rect.width();
                            let tx1 = pan_rect.left()
                                + (view_end / duration) as f32 * pan_rect.width();
                            let thumb_r = egui::Rect::from_min_max(
                                egui::pos2(tx0, pan_rect.top() + 1.0),
                                egui::pos2(tx1.max(tx0 + 14.0).min(pan_rect.right()), pan_rect.bottom() - 1.0),
                            );
                            p.rect_filled(
                                thumb_r,
                                CornerRadius::same(3),
                                Color32::from_rgba_unmultiplied(0, 216, 255, 130),
                            );
                        }

                        if let Some(target_secs) = alt_seek_target {
                            let snapped = snap_to_exact_frame(target_secs, self.player.fps())
                                .clamp(0.0, duration);
                            self.player.seek_to(snapped, ctx);
                        }

                        self.hovered_seek_secs = current_hover_secs;

                        // ---- MULTI-CLIP SEQUENCE STRIP (when >1 clip or still image duration editable) ----
                        let show_seq_strip = self.segments.len() > 1
                            || self.segments.first().map(|s| s.is_still_image).unwrap_or(false);
                        if show_seq_strip {
                            ui.add_space(5.0);
                            let spans = sequence_spans(&self.segments);
                            let mut pending_move: Option<(usize, isize)> = None;
                            let mut pending_remove: Option<usize> = None;
                            let mut pending_still_dur: Option<(usize, f64)> = None;
                            let mut pending_seek: Option<f64> = None;
                            let active_play_seg = self.player.active_segment_index();
                            let seg_count = self.segments.len();

                            ScrollArea::horizontal()
                                .id_salt("sequence_clip_strip_scroll")
                                .max_height(32.0)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("CLIPS ({seg_count})"))
                                                .monospace()
                                                .size(10.0)
                                                .color(theme::AMBER),
                                        );
                                        for idx in 0..seg_count {
                                            let seg = &self.segments[idx];
                                            let is_sel = idx == self.selected_segment_idx;
                                            let is_active = idx == active_play_seg;
                                            let seg_start = spans.get(idx).map(|s| s.1).unwrap_or(0.0);
                                            let seg_dur = seg.duration_secs();
                                            let bg = if is_sel {
                                                Color32::from_rgba_unmultiplied(245, 158, 11, 48)
                                            } else if is_active {
                                                theme::CYAN_DIM_BG
                                            } else {
                                                theme::BG_WELL
                                            };
                                            let border = if is_sel {
                                                theme::AMBER
                                            } else if is_active {
                                                theme::CYAN
                                            } else {
                                                theme::BORDER_WELL
                                            };

                                            let chip_resp = Frame::new()
                                                .fill(bg)
                                                .stroke(Stroke::new(1.0_f32, border))
                                                .corner_radius(CornerRadius::same(4))
                                                .inner_margin(Margin::symmetric(6, 2))
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 4.0;
                                                        let kind = if seg.is_still_image {
                                                            "IMG"
                                                        } else if crate::media::is_animated_image_codec(
                                                            &seg.media.video_codec,
                                                        ) {
                                                            "GIF"
                                                        } else {
                                                            "VID"
                                                        };
                                                        let trim_mark = if seg.is_trimmed() { " [trim]" } else { "" };
                                                        let label = format!(
                                                            "#{} [{}] {} ({:.1}s){trim_mark}",
                                                            idx + 1,
                                                            kind,
                                                            truncate_middle(&seg.display_name(), 16),
                                                            seg_dur
                                                        );
                                                        let btn = ui
                                                            .add(
                                                                egui::Button::new(
                                                                    RichText::new(label)
                                                                        .monospace()
                                                                        .size(10.0)
                                                                        .color(if is_sel {
                                                                            Color32::WHITE
                                                                        } else {
                                                                            theme::TEXT_PRIMARY
                                                                        }),
                                                                )
                                                                .frame(false),
                                                            )
                                                            .on_hover_text(
                                                                "Click to select clip for per-clip Start/End trim & Audio/Subs tracks • Alt+Click to jump to clip start",
                                                            );
                                                        if btn.clicked() {
                                                            self.selected_segment_idx = idx;
                                                            if alt_held {
                                                                pending_seek = Some(seg_start);
                                                            }
                                                        }

                                                        if seg.is_still_image {
                                                            let mut dur_val = seg.still_duration_secs;
                                                            let dv = ui.add(
                                                                egui::DragValue::new(&mut dur_val)
                                                                    .range(0.1..=600.0)
                                                                    .speed(0.1)
                                                                    .suffix("s")
                                                                    .max_decimals(2),
                                                            );
                                                            if dv.changed() {
                                                                pending_still_dur = Some((idx, dur_val));
                                                            }
                                                        }

                                                        if seg_count > 1 {
                                                            if idx > 0
                                                                && ui
                                                                    .small_button("<")
                                                                    .on_hover_text("Move clip earlier")
                                                                    .clicked()
                                                            {
                                                                pending_move = Some((idx, -1));
                                                            }
                                                            if idx + 1 < seg_count
                                                                && ui
                                                                    .small_button(">")
                                                                    .on_hover_text("Move clip later")
                                                                    .clicked()
                                                            {
                                                                pending_move = Some((idx, 1));
                                                            }
                                                            if ui
                                                                .small_button("x")
                                                                .on_hover_text("Remove clip from sequence")
                                                                .clicked()
                                                            {
                                                                pending_remove = Some(idx);
                                                            }
                                                        }
                                                    });
                                                });
                                            if seg_count > 1 && chip_resp.response.hovered() {
                                                self.hovered_timeline_item =
                                                    Some(HoveredTimelineItem::Segment(idx));
                                            }
                                        }

                                        if ui
                                            .small_button("+ Add Clip")
                                            .on_hover_text("Append another video, image, or GIF after the last clip")
                                            .clicked()
                                        {
                                            self.open_add_clips_picker(ctx);
                                        }
                                    });
                                });

                            if let Some((idx, new_dur)) = pending_still_dur {
                                let old_total = sequence_total_duration(&self.segments);
                                if let Some(seg) = self.segments.get_mut(idx) {
                                    seg.still_duration_secs = new_dur.clamp(0.1, 600.0);
                                }
                                self.sync_segments_after_edit(old_total, ctx);
                            }
                            if let Some((idx, delta)) = pending_move {
                                self.move_segment(idx, delta, ctx);
                            }
                            if let Some(idx) = pending_remove {
                                self.remove_segment_at(idx, ctx);
                            }
                            if let Some(t) = pending_seek {
                                let snapped = snap_to_exact_frame(t, self.player.fps())
                                    .clamp(0.0, self.player.duration_secs());
                                self.player.seek_to(snapped, ctx);
                            }

                            // Per-clip Start / End trim bar for the selected clip when sequencing 2+ clips
                            if self.segments.len() > 1 {
                                self.refresh_selected_segment_trim_inputs(false);
                                let sel_idx =
                                    self.selected_segment_idx.min(self.segments.len() - 1);
                                let sel_seg = &self.segments[sel_idx];
                                let sel_is_still = sel_seg.is_still_image;
                                let sel_raw_dur = sel_seg.media.duration_secs.max(0.05);
                                let (sel_s, sel_e) = sel_seg.resolved_trim_bounds();
                                let sel_is_trimmed = sel_seg.is_trimmed();
                                let sel_span = sequence_spans(&self.segments)
                                    .get(sel_idx)
                                    .copied()
                                    .unwrap_or((sel_idx, 0.0, sel_seg.duration_secs()));
                                // Playhead's corresponding timestamp inside the selected clip's source file (if playhead is inside this clip)
                                let playhead_in_sel_src = if displayed_pos >= sel_span.1 - 0.02
                                    && displayed_pos <= sel_span.2 + 0.02
                                {
                                    Some(
                                        (sel_s + (displayed_pos - sel_span.1).max(0.0))
                                            .clamp(0.0, sel_raw_dur),
                                    )
                                } else {
                                    None
                                };

                                if !sel_is_still {
                                    ui.add_space(4.0);
                                    let mut apply_start: Option<(f64, bool)> = None;
                                    let mut apply_end: Option<(Option<f64>, bool)> = None;
                                    let mut reset_full = false;
                                    let mut jump_to_clip = false;

                                    Frame::new()
                                        .fill(theme::BG_WELL)
                                        .stroke(Stroke::new(1.0_f32, theme::BORDER_WELL))
                                        .corner_radius(CornerRadius::same(4))
                                        .inner_margin(Margin::symmetric(8, 3))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                ui.label(
                                                    RichText::new(format!("Clip #{} Trim", sel_idx + 1))
                                                        .monospace()
                                                        .strong()
                                                        .size(10.5)
                                                        .color(theme::AMBER),
                                                );

                                                ui.label(
                                                    RichText::new("Start")
                                                        .size(11.0)
                                                        .color(theme::TEXT_SECONDARY),
                                                );
                                                let mut s_edit = egui::TextEdit::singleline(
                                                    &mut self.seg_trim_start_input,
                                                )
                                                .desired_width(78.0)
                                                .font(egui::TextStyle::Monospace)
                                                .hint_text("00:00.000");
                                                if !self.seg_trim_start_valid {
                                                    s_edit = s_edit.text_color(theme::CRIMSON);
                                                }
                                                let s_resp = ui.add(s_edit).on_hover_text(
                                                    "Start timestamp inside this clip's source file (MM:SS.mmm or seconds)",
                                                );
                                                if s_resp.changed() {
                                                    match parse_timestamp(&self.seg_trim_start_input) {
                                                        Ok(v) => {
                                                            self.seg_trim_start_valid = true;
                                                            apply_start = Some((v, false));
                                                        }
                                                        Err(_) => {
                                                            self.seg_trim_start_valid = false;
                                                        }
                                                    }
                                                }
                                                if s_resp.lost_focus() {
                                                    if let Ok(v) =
                                                        parse_timestamp(&self.seg_trim_start_input)
                                                    {
                                                        apply_start = Some((v, true));
                                                    }
                                                }
                                                if ui
                                                    .add_enabled(
                                                        playhead_in_sel_src.is_some(),
                                                        egui::Button::new("Now").small(),
                                                    )
                                                    .on_hover_text(
                                                        "Set this clip's Start to the current playhead position (scrub inside this clip first)",
                                                    )
                                                    .clicked()
                                                {
                                                    if let Some(t) = playhead_in_sel_src {
                                                        apply_start = Some((t, true));
                                                    }
                                                }

                                                ui.label(
                                                    RichText::new("End")
                                                        .size(11.0)
                                                        .color(theme::TEXT_SECONDARY),
                                                );
                                                let mut e_edit = egui::TextEdit::singleline(
                                                    &mut self.seg_trim_end_input,
                                                )
                                                .desired_width(78.0)
                                                .font(egui::TextStyle::Monospace)
                                                .hint_text(format_timestamp(sel_raw_dur, true));
                                                if !self.seg_trim_end_valid {
                                                    e_edit = e_edit.text_color(theme::CRIMSON);
                                                }
                                                let e_resp = ui.add(e_edit).on_hover_text(
                                                    "End timestamp inside this clip's source file (MM:SS.mmm or seconds)",
                                                );
                                                if e_resp.changed() {
                                                    let tr = self.seg_trim_end_input.trim();
                                                    if tr.is_empty() {
                                                        self.seg_trim_end_valid = true;
                                                        apply_end = Some((None, false));
                                                    } else {
                                                        match parse_timestamp(tr) {
                                                            Ok(v) => {
                                                                self.seg_trim_end_valid = true;
                                                                apply_end = Some((Some(v), false));
                                                            }
                                                            Err(_) => {
                                                                self.seg_trim_end_valid = false;
                                                            }
                                                        }
                                                    }
                                                }
                                                if e_resp.lost_focus() {
                                                    let tr = self.seg_trim_end_input.trim();
                                                    if tr.is_empty() {
                                                        apply_end = Some((None, true));
                                                    } else if let Ok(v) = parse_timestamp(tr) {
                                                        apply_end = Some((Some(v), true));
                                                    }
                                                }
                                                if ui
                                                    .add_enabled(
                                                        playhead_in_sel_src.is_some(),
                                                        egui::Button::new("Now").small(),
                                                    )
                                                    .on_hover_text(
                                                        "Set this clip's End to the current playhead position (scrub inside this clip first)",
                                                    )
                                                    .clicked()
                                                {
                                                    if let Some(t) = playhead_in_sel_src {
                                                        apply_end = Some((Some(t), true));
                                                    }
                                                }

                                                if sel_is_trimmed
                                                    && ui
                                                        .small_button("Full")
                                                        .on_hover_text("Reset this clip to its full untrimmed length")
                                                        .clicked()
                                                {
                                                    reset_full = true;
                                                }
                                                if ui
                                                    .small_button("Go")
                                                    .on_hover_text("Jump playhead to start of this clip")
                                                    .clicked()
                                                {
                                                    jump_to_clip = true;
                                                }

                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "{:.2}s / {:.2}s src",
                                                                (sel_e - sel_s).max(0.0),
                                                                sel_raw_dur
                                                            ))
                                                            .monospace()
                                                            .size(10.0)
                                                            .color(theme::TEXT_MUTED),
                                                        );
                                                    },
                                                );
                                            });
                                        });

                                    if reset_full {
                                        let old_total = sequence_total_duration(&self.segments);
                                        if let Some(seg) = self.segments.get_mut(sel_idx) {
                                            seg.trim_start_secs = 0.0;
                                            seg.trim_end_secs = None;
                                        }
                                        self.refresh_selected_segment_trim_inputs(true);
                                        self.sync_segments_after_edit(old_total, ctx);
                                    } else if let Some((v, reformat)) = apply_start {
                                        self.set_selected_segment_trim_start(v, reformat, ctx);
                                    } else if let Some((v, reformat)) = apply_end {
                                        self.set_selected_segment_trim_end(v, reformat, ctx);
                                    }
                                    if jump_to_clip {
                                        let snapped = snap_to_exact_frame(
                                            sel_span.1,
                                            self.player.fps(),
                                        )
                                        .clamp(0.0, self.player.duration_secs());
                                        self.player.seek_to(snapped, ctx);
                                    }
                                }
                            }
                        }

                        ui.add_space(6.0);

                        // Buttons + per-clip track selectors + volume row
                        let target_seg_idx = if self.segments.is_empty() {
                            0
                        } else {
                            self.selected_segment_idx.min(self.segments.len() - 1)
                        };
                        let audio_tracks = self
                            .segments
                            .get(target_seg_idx)
                            .map(|s| s.media.audio_tracks.clone())
                            .or_else(|| {
                                self.player
                                    .media_info()
                                    .map(|m| m.audio_tracks.clone())
                            })
                            .unwrap_or_default();
                        let subtitle_tracks = self
                            .segments
                            .get(target_seg_idx)
                            .map(|s| s.media.subtitle_tracks.clone())
                            .or_else(|| {
                                self.player
                                    .media_info()
                                    .map(|m| m.subtitle_tracks.clone())
                            })
                            .unwrap_or_default();

                        let current_seg_audio = self
                            .segments
                            .get(target_seg_idx)
                            .map(|s| s.audio_track)
                            .unwrap_or_else(|| self.player.selected_audio_track());
                        let current_seg_sub = self
                            .segments
                            .get(target_seg_idx)
                            .map(|s| s.subtitle_track)
                            .unwrap_or_else(|| self.player.selected_subtitle_track());
                        let mut next_audio = current_seg_audio;
                        let mut next_subtitle = current_seg_sub;
                        let multi_clip = self.segments.len() > 1;

                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new("-5s").min_size(Vec2::new(42.0, 28.0)),
                                )
                                .on_hover_text("Seek backward 5s (Left Arrow)")
                                .clicked()
                            {
                                self.player.seek_relative(-5.0, ctx);
                            }

                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new("-1f").min_size(Vec2::new(40.0, 28.0)),
                                )
                                .on_hover_text("Previous frame (,)")
                                .clicked()
                            {
                                self.player.step_frames(-1, ctx);
                            }

                            let play_label = if self.player.is_playing() {
                                "Pause"
                            } else {
                                "Play"
                            };
                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new(RichText::new(play_label).strong())
                                        .min_size(Vec2::new(62.0, 28.0)),
                                )
                                .on_hover_text("Play / Pause (Space)")
                                .clicked()
                            {
                                self.toggle_play_pause_in_clip(ctx);
                            }

                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new("+1f").min_size(Vec2::new(40.0, 28.0)),
                                )
                                .on_hover_text("Next frame (.)")
                                .clicked()
                            {
                                self.player.step_frames(1, ctx);
                            }

                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new("+5s").min_size(Vec2::new(42.0, 28.0)),
                                )
                                .on_hover_text("Seek forward 5s (Right Arrow)")
                                .clicked()
                            {
                                self.player.seek_relative(5.0, ctx);
                            }

                            ui.separator();

                            // Audio track selector
                            let audio_lbl = if multi_clip {
                                format!("Clip #{} Audio", target_seg_idx + 1)
                            } else {
                                "Audio".to_string()
                            };
                            ui.label(
                                RichText::new(audio_lbl)
                                    .size(12.0)
                                    .color(if multi_clip {
                                        theme::AMBER
                                    } else {
                                        Color32::from_rgb(154, 163, 178)
                                    }),
                            );
                            let audio_selected_label = match next_audio {
                                Some(idx) => audio_tracks
                                    .get(idx)
                                    .map(|t| t.label())
                                    .unwrap_or_else(|| "None".to_string()),
                                None => "None".to_string(),
                            };
                            ui.add_enabled_ui(has_media && !audio_tracks.is_empty(), |ui| {
                                egui::ComboBox::from_id_salt("audio_track_combo")
                                    .width(114.0)
                                    .selected_text(audio_selected_label)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut next_audio, None, "None");
                                        for track in &audio_tracks {
                                            ui.selectable_value(
                                                &mut next_audio,
                                                Some(track.track_index),
                                                track.label(),
                                            );
                                        }
                                    });
                            });

                            let ext_count = self.external_audios.len();
                            let ext_audio_active = ext_count > 0;
                            let ext_btn_text = if ext_audio_active {
                                format!("+ Audio ({ext_count})")
                            } else {
                                "+ Audio".to_string()
                            };
                            let ext_audio_btn = ui.add_enabled(
                                has_media && !self.is_exporting() && self.audio_dialog_rx.is_none(),
                                egui::Button::new(
                                    RichText::new(ext_btn_text)
                                        .size(11.5)
                                        .color(if ext_audio_active {
                                            Color32::WHITE
                                        } else {
                                            theme::TEXT_PRIMARY
                                        }),
                                )
                                .fill(if ext_audio_active {
                                    theme::CYAN_FILL
                                } else {
                                    theme::BG_BTN_IDLE
                                })
                                .stroke(if ext_audio_active {
                                    Stroke::new(1.0_f32, theme::CYAN)
                                } else {
                                    Stroke::new(1.0_f32, theme::BORDER_WELL)
                                })
                                .min_size(Vec2::new(72.0, 26.0)),
                            );
                            let ext_hover = if ext_audio_active {
                                format!(
                                    "{ext_count} external audio track(s) loaded.\nClick to add another audio track"
                                )
                            } else {
                                "Add one or more external audio tracks (mix or mute original)"
                                    .to_string()
                            };
                            if ext_audio_btn.on_hover_text(ext_hover).clicked() {
                                self.open_external_audio_picker(ctx);
                            }

                            ui.add_space(4.0);

                            // Subtitle track selector
                            let subs_lbl = if multi_clip {
                                format!("Clip #{} Subs", target_seg_idx + 1)
                            } else {
                                "Subs".to_string()
                            };
                            ui.label(
                                RichText::new(subs_lbl)
                                    .size(12.0)
                                    .color(if multi_clip {
                                        theme::AMBER
                                    } else {
                                        Color32::from_rgb(154, 163, 178)
                                    }),
                            );
                            let sub_selected_label = match next_subtitle {
                                Some(idx) => subtitle_tracks
                                    .get(idx)
                                    .map(|t| t.label())
                                    .unwrap_or_else(|| "Off".to_string()),
                                None => "Off".to_string(),
                            };
                            ui.add_enabled_ui(has_media && !subtitle_tracks.is_empty(), |ui| {
                                egui::ComboBox::from_id_salt("subtitle_track_combo")
                                    .width(124.0)
                                    .selected_text(sub_selected_label)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut next_subtitle, None, "Off");
                                        for track in &subtitle_tracks {
                                            ui.selectable_value(
                                                &mut next_subtitle,
                                                Some(track.track_index),
                                                track.label(),
                                            );
                                        }
                                    });
                            });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let mut vol = self.player.volume() * 100.0;
                                ui.spacing_mut().slider_width = 90.0;
                                if ui
                                    .add(
                                        egui::Slider::new(&mut vol, 0.0..=100.0)
                                            .show_value(false),
                                    )
                                    .on_hover_text(format!("Volume: {:.0}%", vol))
                                    .changed()
                                {
                                    self.player.set_volume(vol / 100.0);
                                }

                                let mute_label =
                                    if self.player.is_muted() || self.player.volume() == 0.0 {
                                        "Unmute"
                                    } else {
                                        "Mute"
                                    };
                                if ui
                                    .add(
                                        egui::Button::new(mute_label)
                                            .min_size(Vec2::new(58.0, 28.0)),
                                    )
                                    .on_hover_text("Mute / Unmute (M)")
                                    .clicked()
                                {
                                    self.player.toggle_mute();
                                }
                            });
                        });

                        if next_audio != current_seg_audio {
                            if let Some(seg) = self.segments.get_mut(target_seg_idx) {
                                seg.audio_track = next_audio;
                            }
                            self.player
                                .set_segment_audio_track(target_seg_idx, next_audio, ctx);
                        }
                        if next_subtitle != current_seg_sub {
                            if let Some(seg) = self.segments.get_mut(target_seg_idx) {
                                seg.subtitle_track = next_subtitle;
                            }
                            self.player
                                .set_segment_subtitle_track(target_seg_idx, next_subtitle, ctx);
                        }
                    });

                theme::paint_top_glow_line(
                    ui.painter(),
                    deck_resp.response.rect,
                    theme::CYAN,
                    theme::VIOLET,
                );

                ui.add_space(7.0);

                // Metadata telemetry strip
                theme::deck_frame()
                    .inner_margin(Margin::symmetric(12, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if let Some(info) = self.player.media_info() {
                                ui.label(
                                    RichText::new(&info.title)
                                        .strong()
                                        .color(theme::TEXT_PRIMARY),
                                )
                                .on_hover_text(info.path.display().to_string());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(info.summary())
                                            .monospace()
                                            .size(11.5)
                                            .color(theme::CYAN_BRIGHT),
                                    );
                                });
                            } else {
                                ui.label(
                                    RichText::new("Ready")
                                        .strong()
                                        .color(theme::CYAN),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(
                                            "Space: Play/Pause  •  , / .: ±1f  •  I / O: Set Start/Finish  •  Ctrl+O: Open",
                                        )
                                        .size(11.5)
                                        .color(theme::TEXT_MUTED),
                                    );
                                });
                            }
                        });
                    });
            });

        if selected_audio_inputs_dirty {
            self.refresh_selected_audio_inputs(true);
        }
        if selected_overlay_inputs_dirty {
            self.refresh_selected_overlay_time_inputs(true);
        }
        if ext_audios_dirty {
            self.sync_external_audios_to_player(ctx);
        }
        if source_audio_dirty {
            self.sync_source_audio_to_player(ctx);
        }
    }

    fn render_viewport(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::BG_VOID)
                    .inner_margin(Margin {
                        left: 14,
                        right: 10,
                        top: 0,
                        bottom: 0,
                    }),
            )
            .show(ctx, |ui| {
                let outer_rect = ui.available_rect_before_wrap();
                let painter = ui.painter();
                painter.rect(
                    outer_rect,
                    CornerRadius::same(6),
                    theme::BG_MONITOR,
                    Stroke::new(1.0_f32, theme::BORDER_DECK),
                    egui::StrokeKind::Inside,
                );

                // Tactical HUD corner brackets around the optical viewport
                let bracket_color = if self.player.has_media() {
                    Color32::from_rgba_unmultiplied(0, 216, 255, 165)
                } else {
                    Color32::from_rgba_unmultiplied(0, 216, 255, 90)
                };
                theme::paint_hud_brackets(&painter, outer_rect, 16.0, bracket_color);

                let inner_rect = outer_rect.shrink(8.0);

                let player_tex_info = self
                    .player
                    .texture()
                    .map(|t| (t.id(), t.size_vec2()));
                if let Some((raw_tex_id, tex_size)) = player_tex_info {
                    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));

                    // Compute vid_rect (and optional simultaneous AboveContent banner rect)
                    let (vid_rect, above_banner): (egui::Rect, Option<(egui::TextureId, egui::Rect)>) =
                        if let Some(cap_tex) = self.caption_banner_texture.as_ref() {
                            let cap_size = cap_tex.size_vec2();
                            let total_w = tex_size.x.max(1.0);
                            let total_h = tex_size.y + cap_size.y;
                            let scale = (inner_rect.width() / total_w)
                                .min(inner_rect.height() / total_h);

                            let disp_w = total_w * scale;
                            let disp_cap_h = cap_size.y * scale;
                            let disp_vid_h = tex_size.y * scale;
                            let combined = egui::Rect::from_center_size(
                                inner_rect.center(),
                                Vec2::new(disp_w, disp_cap_h + disp_vid_h),
                            );
                            let cap_rect = egui::Rect::from_min_size(
                                combined.min,
                                Vec2::new(disp_w, disp_cap_h),
                            );
                            let v_rect = egui::Rect::from_min_size(
                                egui::pos2(combined.min.x, combined.min.y + disp_cap_h),
                                Vec2::new(disp_w, disp_vid_h),
                            );
                            (v_rect, Some((cap_tex.id(), cap_rect)))
                        } else {
                            let scale = (inner_rect.width() / tex_size.x)
                                .min(inner_rect.height() / tex_size.y);
                            let display_size = tex_size * scale;
                            let v_rect = egui::Rect::from_center_size(
                                inner_rect.center(),
                                display_size,
                            );
                            (v_rect, None)
                        };

                    // 1. Paint optional top caption banner
                    if let Some((cap_id, cap_rect)) = above_banner {
                        painter.image(cap_id, cap_rect, uv, Color32::WHITE);
                    }

                    // 2. Paint video frame with live Video Effects preview (Zoom / Shake / Flash / Fade / Vignette / Invert / Grayscale / Blur / RGB Split)
                    let viewport_time = if self.scrubbing {
                        self.scrub_value
                    } else {
                        self.player.position_secs()
                    };
                    let fx_eval = evaluate_effects_preview(&self.effects, viewport_time);
                    let active_video_tex_id = if fx_eval.has_pixel_fx() {
                        if let Some((frame, frame_seq)) = self.player.displayed_frame() {
                            let mut hasher = std::collections::hash_map::DefaultHasher::new();
                            frame_seq.hash(&mut hasher);
                            fx_eval.pixel_fx_hash().hash(&mut hasher);
                            let key = hasher.finish();
                            if self.fx_preview_key != Some(key) || self.fx_preview_texture.is_none()
                            {
                                let filtered = apply_pixel_effects_preview(
                                    &frame.rgba,
                                    frame.width,
                                    frame.height,
                                    &fx_eval,
                                );
                                let cimg = ColorImage::from_rgba_unmultiplied(
                                    [frame.width, frame.height],
                                    &filtered,
                                );
                                match &mut self.fx_preview_texture {
                                    Some(tex) => tex.set(cimg, TextureOptions::LINEAR),
                                    None => {
                                        self.fx_preview_texture = Some(ctx.load_texture(
                                            "video_fx_preview_frame",
                                            cimg,
                                            TextureOptions::LINEAR,
                                        ));
                                    }
                                }
                                self.fx_preview_key = Some(key);
                            }
                            self.fx_preview_texture
                                .as_ref()
                                .map(|t| t.id())
                                .unwrap_or(raw_tex_id)
                        } else {
                            raw_tex_id
                        }
                    } else {
                        raw_tex_id
                    };
                    let vid_uv = if fx_eval.zoom_factor > 1.005
                        || fx_eval.shake_offset_norm.0.abs() > 1e-4
                        || fx_eval.shake_offset_norm.1.abs() > 1e-4
                    {
                        let z = fx_eval.zoom_factor.clamp(1.0, 5.0);
                        let span = 1.0 / z;
                        let u0 = ((fx_eval.focus_x * (1.0 - span)) + fx_eval.shake_offset_norm.0)
                            .clamp(0.0, 1.0 - span);
                        let v0 = ((fx_eval.focus_y * (1.0 - span)) + fx_eval.shake_offset_norm.1)
                            .clamp(0.0, 1.0 - span);
                        egui::Rect::from_min_max(
                            egui::pos2(u0, v0),
                            egui::pos2(u0 + span, v0 + span),
                        )
                    } else {
                        uv
                    };
                    painter.image(active_video_tex_id, vid_rect, vid_uv, Color32::WHITE);

                    if let Some((col, alpha)) = fx_eval.color_wash {
                        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
                        painter.rect_filled(
                            vid_rect,
                            CornerRadius::ZERO,
                            Color32::from_rgba_unmultiplied(col[0], col[1], col[2], a),
                        );
                    }
                    if fx_eval.vignette_alpha > 0.01 {
                        let va = (fx_eval.vignette_alpha * 160.0).round().clamp(0.0, 210.0) as u8;
                        painter.rect_stroke(
                            vid_rect,
                            CornerRadius::ZERO,
                            Stroke::new(
                                (vid_rect.width().min(vid_rect.height()) * 0.14).max(16.0),
                                Color32::from_rgba_unmultiplied(0, 0, 0, va),
                            ),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if !fx_eval.active_badges.is_empty() {
                        let badge_text = format!("FX: {}", fx_eval.active_badges.join(" + "));
                        paint_transform_hud_badge(
                            &painter,
                            egui::pos2(vid_rect.left() + 8.0, vid_rect.top() + 8.0),
                            &badge_text,
                        );
                    }

                    // 3. Paint all enabled image overlays visible at the current playhead time
                    let clip_end = self.trim_end_secs;
                    let hover_pos = ctx.input(|i| i.pointer.hover_pos());
                    let ctrl_held = ctx.input(|i| i.modifiers.ctrl || i.modifiers.command);
                    // Cover the entire viewport frame so corners extending beyond vid_rect stay draggable
                    let interact_rect = outer_rect;

                    // Determine hover target: check selected overlay handles first, then overlay bodies
                    enum ViewportHover {
                        None,
                        RotateHandle(u64),
                        ResizeCorner(u64, Vec2),
                        Body(u64),
                    }
                    let mut viewport_hover = ViewportHover::None;
                    if self.images_enabled && !self.is_exporting() {
                        if let Some(hp) = hover_pos {
                            // 1) Check selected overlay's rotate & corner resize handles first (when on Images tab)
                            if self.side_tab == SideTab::Images {
                                if let Some(sel_id) = self.selected_overlay_id {
                                    if let Some(ov) = self.overlays.iter().find(|o| {
                                        o.id == sel_id
                                            && o.is_visible_at_in_clip(viewport_time, clip_end)
                                    }) {
                                        let pose = ov.evaluate_pose_at(
                                            viewport_time,
                                            self.trim_start_secs,
                                            clip_end,
                                        );
                                        let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(
                                            vid_rect.width(),
                                            vid_rect.height(),
                                            pose,
                                        );
                                        let r = egui::Rect::from_min_size(
                                            egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                                            Vec2::new(dw, dh),
                                        );
                                        let rot_pos =
                                            overlay_rotate_handle_pos(r, pose.rotation_deg, 22.0);
                                        if hp.distance(rot_pos) <= 12.0 {
                                            viewport_hover = ViewportHover::RotateHandle(ov.id);
                                        } else {
                                            let corners =
                                                overlay_rotated_corners(r, pose.rotation_deg);
                                            for c in corners {
                                                if hp.distance(c) <= 12.0 {
                                                    viewport_hover = ViewportHover::ResizeCorner(
                                                        ov.id,
                                                        c - r.center(),
                                                    );
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            // 2) Otherwise hit-test visible overlay bodies front-to-back (even outside vid_rect)
                            if matches!(viewport_hover, ViewportHover::None)
                                && outer_rect.contains(hp)
                            {
                                for ov in self.overlays.iter().rev() {
                                    if !ov.is_visible_at_in_clip(viewport_time, clip_end) {
                                        continue;
                                    }
                                    let pose = ov.evaluate_pose_at(
                                        viewport_time,
                                        self.trim_start_secs,
                                        clip_end,
                                    );
                                    let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(
                                        vid_rect.width(),
                                        vid_rect.height(),
                                        pose,
                                    );
                                    let r = egui::Rect::from_min_size(
                                        egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                                        Vec2::new(dw, dh),
                                    );
                                    if point_in_rotated_rect(hp, r, pose.rotation_deg) {
                                        viewport_hover = ViewportHover::Body(ov.id);
                                        break;
                                    }
                                }
                            }
                        }
                    }

                    let hovered_overlay_id = match viewport_hover {
                        ViewportHover::RotateHandle(id)
                        | ViewportHover::ResizeCorner(id, _)
                        | ViewportHover::Body(id) => Some(id),
                        ViewportHover::None => None,
                    };

                    if self.images_enabled {
                        // Sync animated GIF/WebP/APNG overlay textures to the current playhead timestamp
                        for ov in &self.overlays {
                            if !ov.is_animated()
                                || !ov.is_visible_at_in_clip(viewport_time, clip_end)
                            {
                                continue;
                            }
                            let frame_idx = ov.frame_index_at(viewport_time, self.trim_start_secs);
                            if self.overlay_texture_frame.get(&ov.id) != Some(&frame_idx) {
                                if let Some(ov_tex) = self.overlay_textures.get_mut(&ov.id) {
                                    let frame_img = &ov.anim_frames[frame_idx].image;
                                    let cimg = ColorImage::from_rgba_unmultiplied(
                                        [frame_img.width() as usize, frame_img.height() as usize],
                                        frame_img.as_raw(),
                                    );
                                    ov_tex.set(cimg, TextureOptions::LINEAR);
                                    self.overlay_texture_frame.insert(ov.id, frame_idx);
                                }
                            }
                        }

                        let clipped_painter = painter.with_clip_rect(vid_rect);
                        for ov in &self.overlays {
                            if !ov.is_visible_at_in_clip(viewport_time, clip_end) {
                                continue;
                            }
                            if let Some(ov_tex) = self.overlay_textures.get(&ov.id) {
                                let pose = ov.evaluate_pose_at(
                                    viewport_time,
                                    self.trim_start_secs,
                                    clip_end,
                                );
                                if pose.opacity <= 0.005 {
                                    continue;
                                }
                                let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(
                                    vid_rect.width(),
                                    vid_rect.height(),
                                    pose,
                                );
                                let r = egui::Rect::from_min_size(
                                    egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                                    Vec2::new(dw, dh),
                                );
                                let alpha = (pose.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
                                paint_rotated_image(
                                    &clipped_painter,
                                    ov_tex.id(),
                                    r,
                                    pose.rotation_deg,
                                    Color32::from_white_alpha(alpha),
                                );
                            }
                        }
                    }

                    // 4. Paint OnContent text overlay above image overlays (works simultaneously with Above Banner!)
                    if let Some(cap_tex) = self.caption_preview_texture.as_ref() {
                        painter.image(cap_tex.id(), vid_rect, uv, Color32::WHITE);
                    }

                    // 4b. Paint overlay & free-floating text selection outlines and interactive transform gizmos on top
                    let has_free_text = self.caption.is_free_enabled()
                        && !self.caption_floating_boxes.is_empty();
                    let free_box_rect = |fb: &FloatingTextBox| -> egui::Rect {
                        egui::Rect::from_center_size(
                            egui::pos2(
                                vid_rect.left() + fb.cx_norm * vid_rect.width(),
                                vid_rect.top() + fb.cy_norm * vid_rect.height(),
                            ),
                            Vec2::new(
                                (fb.w_norm * vid_rect.width()).max(22.0),
                                (fb.h_norm * vid_rect.height()).max(18.0),
                            ),
                        )
                    };

                    enum FreeTextHover {
                        None,
                        RotateHandle(u64),
                        ResizeCorner(u64, Vec2),
                        Body(u64),
                    }
                    let mut free_text_hover = FreeTextHover::None;
                    if has_free_text && !self.is_exporting() {
                        if let Some(hp) = hover_pos {
                            // 1) Check selected floating text block's rotate & corner resize handles first
                            if let Some(fb) = self
                                .caption_floating_boxes
                                .iter()
                                .find(|b| b.item_id == self.selected_free_text_id)
                            {
                                let r = free_box_rect(fb);
                                let rot_pos = overlay_rotate_handle_pos(r, fb.rotation_deg, 22.0);
                                if hp.distance(rot_pos) <= 11.0 {
                                    free_text_hover = FreeTextHover::RotateHandle(fb.item_id);
                                } else {
                                    for c in overlay_rotated_corners(r, fb.rotation_deg) {
                                        if hp.distance(c) <= 10.0 {
                                            free_text_hover = FreeTextHover::ResizeCorner(
                                                fb.item_id,
                                                c - r.center(),
                                            );
                                            break;
                                        }
                                    }
                                }
                            }
                            // 2) Otherwise hit-test floating text bodies front-to-back
                            if matches!(free_text_hover, FreeTextHover::None) {
                                for fb in self.caption_floating_boxes.iter().rev() {
                                    let r = free_box_rect(fb);
                                    if point_in_rotated_rect(hp, r, fb.rotation_deg) {
                                        free_text_hover = FreeTextHover::Body(fb.item_id);
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    let hovered_free_text_id = match free_text_hover {
                        FreeTextHover::RotateHandle(id)
                        | FreeTextHover::ResizeCorner(id, _)
                        | FreeTextHover::Body(id) => Some(id),
                        FreeTextHover::None => None,
                    };

                    if self.images_enabled && !self.is_exporting() {
                        for ov in &self.overlays {
                            if !ov.is_visible_at_in_clip(viewport_time, clip_end) {
                                continue;
                            }
                            // Only keep overlay highlighted when on the Images tab or actively dragging/clicking it
                            let is_selected = self.dragging_overlay_id == Some(ov.id)
                                || (self.side_tab == SideTab::Images
                                    && self.selected_overlay_id == Some(ov.id));
                            let is_hovered = hovered_overlay_id == Some(ov.id)
                                && (self.side_tab == SideTab::Images || ctrl_held);
                            if !is_selected && !is_hovered {
                                continue;
                            }
                            let pose = ov.evaluate_pose_at(
                                viewport_time,
                                self.trim_start_secs,
                                clip_end,
                            );
                            let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(
                                vid_rect.width(),
                                vid_rect.height(),
                                pose,
                            );
                            let r = egui::Rect::from_min_size(
                                egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                                Vec2::new(dw, dh),
                            );
                            let stroke_col = if is_selected {
                                theme::CYAN
                            } else {
                                Color32::from_rgba_unmultiplied(142, 240, 255, 175)
                            };
                            paint_overlay_transform_gizmo(
                                &painter,
                                r,
                                pose.rotation_deg,
                                is_selected,
                                stroke_col,
                                22.0,
                                5.0,
                                5.5,
                            );
                        }
                    }

                    if has_free_text && !self.is_exporting() {
                        for fb in &self.caption_floating_boxes {
                            let is_selected = self.dragging_free_text_id == Some(fb.item_id)
                                || (self.side_tab == SideTab::Text
                                    && self.selected_free_text_id == fb.item_id);
                            let is_hovered = hovered_free_text_id == Some(fb.item_id);
                            if !is_selected && !is_hovered {
                                continue;
                            }
                            let r = free_box_rect(fb);
                            let stroke_col = if is_selected {
                                theme::VIOLET
                            } else {
                                Color32::from_rgba_unmultiplied(196, 156, 255, 185)
                            };
                            paint_overlay_transform_gizmo(
                                &painter,
                                r,
                                fb.rotation_deg,
                                is_selected,
                                stroke_col,
                                22.0,
                                5.0,
                                5.5,
                            );
                        }
                    }

                    // 5. Interactive hit-test & drag-to-move/resize/rotate for image overlays and free-floating text
                    let has_visible_images = self.images_enabled
                        && self
                            .overlays
                            .iter()
                            .any(|o| o.is_visible_at_in_clip(viewport_time, clip_end));
                    let can_drag_anything = !self.is_exporting()
                        && (has_visible_images || self.caption.is_free_enabled());

                    if can_drag_anything {
                        let drag_resp = ui.interact(
                            interact_rect,
                            Id::new("video_overlay_drag_area"),
                            Sense::click_and_drag(),
                        );

                        if drag_resp.drag_started() {
                            self.dragging_overlay_id = None;
                            self.dragging_free_text_id = None;
                            if let Some(pos) = ctx.input(|i| {
                                i.pointer.press_origin().or_else(|| i.pointer.interact_pos())
                            }) {
                                let norm_x = (pos.x - vid_rect.left()) / vid_rect.width().max(1.0);
                                let norm_y = (pos.y - vid_rect.top()) / vid_rect.height().max(1.0);

                                // Helper closure to hit-test floating text blocks (handles first, then bodies)
                                let hit_test_free_text = |pos: egui::Pos2| -> Option<(u64, OverlayDragMode)> {
                                    if !has_free_text {
                                        return None;
                                    }
                                    let get_block_props = |id: u64| -> Option<(f32, f32, f32, f32)> {
                                        if id == 0 {
                                            let p = self.caption.evaluate_free_primary_pose_at(
                                                viewport_time,
                                                self.trim_start_secs,
                                                clip_end,
                                            );
                                            Some((p.pos_x, p.pos_y, p.scale, p.rotation_deg))
                                        } else {
                                            self.caption
                                                .extra_free_texts
                                                .iter()
                                                .find(|it| it.id == id)
                                                .map(|it| {
                                                    let p = it.evaluate_pose_at(
                                                        viewport_time,
                                                        self.trim_start_secs,
                                                        clip_end,
                                                    );
                                                    (p.pos_x, p.pos_y, p.scale, p.rotation_deg)
                                                })
                                        }
                                    };
                                    // 1) Selected block handles
                                    if let Some(fb) = self
                                        .caption_floating_boxes
                                        .iter()
                                        .find(|b| b.item_id == self.selected_free_text_id)
                                    {
                                        if let Some((_, _, orig_scale, orig_rot)) =
                                            get_block_props(fb.item_id)
                                        {
                                            let r = free_box_rect(fb);
                                            let center = r.center();
                                            let rot_pos = overlay_rotate_handle_pos(
                                                r,
                                                fb.rotation_deg,
                                                22.0,
                                            );
                                            if pos.distance(rot_pos) <= 11.0 {
                                                return Some((
                                                    fb.item_id,
                                                    OverlayDragMode::Rotate {
                                                        orig_rot_deg: orig_rot,
                                                        start_angle_rad: (pos - center).angle(),
                                                    },
                                                ));
                                            }
                                            if overlay_rotated_corners(r, fb.rotation_deg)
                                                .iter()
                                                .any(|c| pos.distance(*c) <= 10.0)
                                            {
                                                return Some((
                                                    fb.item_id,
                                                    OverlayDragMode::Resize {
                                                        orig_scale,
                                                        orig_dist_px: (pos - center)
                                                            .length()
                                                            .max(4.0),
                                                    },
                                                ));
                                            }
                                        }
                                    }
                                    // 2) Any floating text block body front-to-back
                                    for fb in self.caption_floating_boxes.iter().rev() {
                                        let r = free_box_rect(fb);
                                        if point_in_rotated_rect(pos, r, fb.rotation_deg) {
                                            if let Some((px, py, orig_scale, _)) =
                                                get_block_props(fb.item_id)
                                            {
                                                if ctrl_held {
                                                    let center = r.center();
                                                    return Some((
                                                        fb.item_id,
                                                        OverlayDragMode::Resize {
                                                            orig_scale,
                                                            orig_dist_px: (pos - center)
                                                                .length()
                                                                .max(12.0),
                                                        },
                                                    ));
                                                }
                                                return Some((
                                                    fb.item_id,
                                                    OverlayDragMode::Move {
                                                        grab_offset: (norm_x - px, norm_y - py),
                                                    },
                                                ));
                                            }
                                        }
                                    }
                                    None
                                };

                                // Check floating text first (it renders on top of image overlays!)
                                let hit_ft = hit_test_free_text(pos);
                                if let Some((ft_id, mode)) = hit_ft {
                                    self.dragging_free_text_id = Some(ft_id);
                                    self.selected_free_text_id = ft_id;
                                    self.free_text_drag_mode = mode;
                                } else {
                                    let mut hit_ov: Option<(u64, OverlayDragMode)> = None;
                                    if self.images_enabled {
                                        // 1) Check selected overlay's rotate & resize handles first (when on Images tab)
                                        if self.side_tab == SideTab::Images {
                                            if let Some(sel_id) = self.selected_overlay_id {
                                                if let Some(ov) = self.overlays.iter().find(|o| {
                                                    o.id == sel_id
                                                        && o.is_visible_at_in_clip(
                                                            viewport_time,
                                                            clip_end,
                                                        )
                                                }) {
                                                    let pose = ov.evaluate_pose_at(
                                                        viewport_time,
                                                        self.trim_start_secs,
                                                        clip_end,
                                                    );
                                                    let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(
                                                        vid_rect.width(),
                                                        vid_rect.height(),
                                                        pose,
                                                    );
                                                    let r = egui::Rect::from_min_size(
                                                        egui::pos2(
                                                            vid_rect.left() + lx,
                                                            vid_rect.top() + ty,
                                                        ),
                                                        Vec2::new(dw, dh),
                                                    );
                                                    let center = r.center();
                                                    let rot_pos = overlay_rotate_handle_pos(
                                                        r,
                                                        pose.rotation_deg,
                                                        22.0,
                                                    );
                                                    if pos.distance(rot_pos) <= 12.0 {
                                                        hit_ov = Some((
                                                            ov.id,
                                                            OverlayDragMode::Rotate {
                                                                orig_rot_deg: pose.rotation_deg,
                                                                start_angle_rad: (pos - center)
                                                                    .angle(),
                                                            },
                                                        ));
                                                    } else {
                                                        let corners = overlay_rotated_corners(
                                                            r,
                                                            pose.rotation_deg,
                                                        );
                                                        if corners
                                                            .iter()
                                                            .any(|c| pos.distance(*c) <= 12.0)
                                                        {
                                                            hit_ov = Some((
                                                                ov.id,
                                                                OverlayDragMode::Resize {
                                                                    orig_scale: pose.scale,
                                                                    orig_dist_px: (pos - center)
                                                                        .length()
                                                                        .max(4.0),
                                                                },
                                                            ));
                                                        }
                                                    }
                                                }
                                            }
                                        }

                                        // 2) Otherwise hit-test visible overlay bodies front-to-back (even outside vid_rect)
                                        if hit_ov.is_none() && outer_rect.contains(pos) {
                                            for ov in self.overlays.iter().rev() {
                                                if !ov.is_visible_at_in_clip(
                                                    viewport_time,
                                                    clip_end,
                                                ) {
                                                    continue;
                                                }
                                                let pose = ov.evaluate_pose_at(
                                                    viewport_time,
                                                    self.trim_start_secs,
                                                    clip_end,
                                                );
                                                let (lx, ty, dw, dh) = ov.rect_in_canvas_for_pose(
                                                    vid_rect.width(),
                                                    vid_rect.height(),
                                                    pose,
                                                );
                                                let r = egui::Rect::from_min_size(
                                                    egui::pos2(
                                                        vid_rect.left() + lx,
                                                        vid_rect.top() + ty,
                                                    ),
                                                    Vec2::new(dw, dh),
                                                );
                                                if point_in_rotated_rect(pos, r, pose.rotation_deg)
                                                {
                                                    if ctrl_held {
                                                        let center = r.center();
                                                        hit_ov = Some((
                                                            ov.id,
                                                            OverlayDragMode::Resize {
                                                                orig_scale: pose.scale,
                                                                orig_dist_px: (pos - center)
                                                                    .length()
                                                                    .max(12.0),
                                                            },
                                                        ));
                                                    } else {
                                                        hit_ov = Some((
                                                            ov.id,
                                                            OverlayDragMode::Move {
                                                                grab_offset: (
                                                                    norm_x - pose.pos_x,
                                                                    norm_y - pose.pos_y,
                                                                ),
                                                            },
                                                        ));
                                                    }
                                                    break;
                                                }
                                            }
                                        }
                                    }

                                    if let Some((id, mode)) = hit_ov {
                                        self.dragging_overlay_id = Some(id);
                                        self.selected_overlay_id = Some(id);
                                        self.side_tab = SideTab::Images;
                                        self.overlay_drag_mode = mode;
                                    } else if self.caption.is_free_enabled()
                                        && vid_rect.contains(pos)
                                    {
                                        // Dragging anywhere on empty canvas while in Free Floating mode repositions selected text directly
                                        self.dragging_free_text_id =
                                            Some(self.selected_free_text_id);
                                        self.free_text_drag_mode = OverlayDragMode::Move {
                                            grab_offset: (0.0, 0.0),
                                        };
                                    }
                                }
                            }
                        }

                        if drag_resp.dragged() {
                            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                                if vid_rect.width() > 1.0 && vid_rect.height() > 1.0 {
                                    let norm_x = (pos.x - vid_rect.left()) / vid_rect.width();
                                    let norm_y = (pos.y - vid_rect.top()) / vid_rect.height();
                                    let shift_held = ctx.input(|i| i.modifiers.shift);

                                    if let Some(drag_id) = self.dragging_overlay_id {
                                        if let Some(ov) =
                                            self.overlays.iter_mut().find(|o| o.id == drag_id)
                                        {
                                            let mut cur_pose = ov.evaluate_pose_at(
                                                viewport_time,
                                                self.trim_start_secs,
                                                clip_end,
                                            );
                                            let center = egui::pos2(
                                                vid_rect.left() + cur_pose.pos_x * vid_rect.width(),
                                                vid_rect.top() + cur_pose.pos_y * vid_rect.height(),
                                            );
                                            match self.overlay_drag_mode {
                                                OverlayDragMode::Move { grab_offset } => {
                                                    let nx = (norm_x - grab_offset.0)
                                                        .clamp(-0.25, 1.25);
                                                    let ny = (norm_y - grab_offset.1)
                                                        .clamp(-0.25, 1.25);
                                                    ov.pos_x = nx;
                                                    ov.pos_y = ny;
                                                    cur_pose.pos_x = nx;
                                                    cur_pose.pos_y = ny;
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                                }
                                                OverlayDragMode::Resize {
                                                    orig_scale,
                                                    orig_dist_px,
                                                } => {
                                                    let cur_dist = (pos - center).length().max(2.0);
                                                    let ns = (orig_scale
                                                        * (cur_dist / orig_dist_px))
                                                        .clamp(0.05, 4.0);
                                                    ov.scale = ns;
                                                    cur_pose.scale = ns;
                                                    ctx.set_cursor_icon(resize_cursor_for_delta(
                                                        pos - center,
                                                    ));
                                                    paint_transform_hud_badge(
                                                        &painter,
                                                        pos + Vec2::new(14.0, -14.0),
                                                        &format!("{:.0}%", ns * 100.0),
                                                    );
                                                }
                                                OverlayDragMode::Rotate {
                                                    orig_rot_deg,
                                                    start_angle_rad,
                                                } => {
                                                    let cur_angle = (pos - center).angle();
                                                    let delta_deg =
                                                        (cur_angle - start_angle_rad).to_degrees();
                                                    let mut deg =
                                                        normalize_deg_signed(orig_rot_deg + delta_deg);
                                                    if shift_held {
                                                        deg = normalize_deg_signed(
                                                            (deg / 15.0).round() * 15.0,
                                                        );
                                                    }
                                                    ov.rotation_deg = deg;
                                                    cur_pose.rotation_deg = deg;
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                                    let badge = if shift_held {
                                                        format!("{:.0}° (snap)", deg)
                                                    } else {
                                                        format!("{:.1}°", deg)
                                                    };
                                                    paint_transform_hud_badge(
                                                        &painter,
                                                        pos + Vec2::new(14.0, -14.0),
                                                        &badge,
                                                    );
                                                }
                                            }
                                            if !ov.keyframes.is_empty() {
                                                ov.upsert_keyframe(OverlayKeyframe {
                                                    time_secs: viewport_time,
                                                    pos_x: cur_pose.pos_x,
                                                    pos_y: cur_pose.pos_y,
                                                    scale: cur_pose.scale,
                                                    rotation_deg: cur_pose.rotation_deg,
                                                    opacity: cur_pose.opacity,
                                                });
                                            }
                                        }
                                    } else if let Some(ft_id) = self.dragging_free_text_id {
                                        let cur_pose_opt = if ft_id == 0 {
                                            Some(self.caption.evaluate_free_primary_pose_at(
                                                viewport_time,
                                                self.trim_start_secs,
                                                clip_end,
                                            ))
                                        } else {
                                            self.caption
                                                .extra_free_texts
                                                .iter()
                                                .find(|it| it.id == ft_id)
                                                .map(|it| {
                                                    it.evaluate_pose_at(
                                                        viewport_time,
                                                        self.trim_start_secs,
                                                        clip_end,
                                                    )
                                                })
                                        };
                                        let target: Option<(
                                            &mut f32,
                                            &mut f32,
                                            &mut f32,
                                            &mut f32,
                                            bool,
                                            &mut Vec<OverlayKeyframe>,
                                        )> = if ft_id == 0 {
                                            Some((
                                                &mut self.caption.pos_x,
                                                &mut self.caption.pos_y,
                                                &mut self.caption.size_scale,
                                                &mut self.caption.free_rotation_deg,
                                                self.caption.free_primary_timed,
                                                &mut self.caption.free_primary_keyframes,
                                            ))
                                        } else {
                                            self.caption
                                                .extra_free_texts
                                                .iter_mut()
                                                .find(|it| it.id == ft_id)
                                                .map(|it| {
                                                    (
                                                        &mut it.pos_x,
                                                        &mut it.pos_y,
                                                        &mut it.size_scale,
                                                        &mut it.rotation_deg,
                                                        it.timed,
                                                        &mut it.keyframes,
                                                    )
                                                })
                                        };
                                        if let (
                                            Some(mut cur_pose),
                                            Some((px, py, sc, rot, is_timed, kfs)),
                                        ) = (cur_pose_opt, target)
                                        {
                                            let center = egui::pos2(
                                                vid_rect.left() + cur_pose.pos_x * vid_rect.width(),
                                                vid_rect.top() + cur_pose.pos_y * vid_rect.height(),
                                            );
                                            match self.free_text_drag_mode {
                                                OverlayDragMode::Move { grab_offset } => {
                                                    let nx = (norm_x - grab_offset.0)
                                                        .clamp(-0.25, 1.25);
                                                    let ny = (norm_y - grab_offset.1)
                                                        .clamp(-0.25, 1.25);
                                                    *px = nx;
                                                    *py = ny;
                                                    cur_pose.pos_x = nx;
                                                    cur_pose.pos_y = ny;
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                                }
                                                OverlayDragMode::Resize {
                                                    orig_scale,
                                                    orig_dist_px,
                                                } => {
                                                    let cur_dist = (pos - center).length().max(2.0);
                                                    let ns = (orig_scale * (cur_dist / orig_dist_px))
                                                        .clamp(0.2, 12.0);
                                                    *sc = ns;
                                                    cur_pose.scale = ns;
                                                    ctx.set_cursor_icon(resize_cursor_for_delta(
                                                        pos - center,
                                                    ));
                                                    paint_transform_hud_badge(
                                                        &painter,
                                                        pos + Vec2::new(14.0, -14.0),
                                                        &format!("{:.2}x", ns),
                                                    );
                                                }
                                                OverlayDragMode::Rotate {
                                                    orig_rot_deg,
                                                    start_angle_rad,
                                                } => {
                                                    let cur_angle = (pos - center).angle();
                                                    let delta_deg =
                                                        (cur_angle - start_angle_rad).to_degrees();
                                                    let mut deg =
                                                        normalize_deg_signed(orig_rot_deg + delta_deg);
                                                    if shift_held {
                                                        deg = normalize_deg_signed(
                                                            (deg / 15.0).round() * 15.0,
                                                        );
                                                    }
                                                    *rot = deg;
                                                    cur_pose.rotation_deg = deg;
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                                    let badge = if shift_held {
                                                        format!("{:.0}° (snap)", deg)
                                                    } else {
                                                        format!("{:.1}°", deg)
                                                    };
                                                    paint_transform_hud_badge(
                                                        &painter,
                                                        pos + Vec2::new(14.0, -14.0),
                                                        &badge,
                                                    );
                                                }
                                            }
                                            if is_timed && !kfs.is_empty() {
                                                upsert_keyframe_in(
                                                    kfs,
                                                    OverlayKeyframe {
                                                        time_secs: viewport_time,
                                                        pos_x: cur_pose.pos_x,
                                                        pos_y: cur_pose.pos_y,
                                                        scale: cur_pose.scale,
                                                        rotation_deg: cur_pose.rotation_deg,
                                                        opacity: cur_pose.opacity,
                                                    },
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        } else if drag_resp.drag_stopped() {
                            self.dragging_overlay_id = None;
                            self.dragging_free_text_id = None;
                        } else if drag_resp.clicked() {
                            if let Some(ft_id) = hovered_free_text_id {
                                self.selected_free_text_id = ft_id;
                                self.side_tab = SideTab::Text;
                            } else if let Some(ov_id) = hovered_overlay_id {
                                self.selected_overlay_id = Some(ov_id);
                                self.side_tab = SideTab::Images;
                            } else if hover_pos.is_some_and(|p| vid_rect.contains(p)) {
                                self.toggle_play_pause_in_clip(ctx);
                            }
                        }

                        // Ctrl + mouse-wheel while hovering an image overlay or floating text scales freely at will
                        if ctrl_held && self.dragging_overlay_id.is_none() && self.dragging_free_text_id.is_none() {
                            let scroll_y = ctx.input(|i| i.raw_scroll_delta.y);
                            if scroll_y.abs() > 0.5 {
                                let factor = if scroll_y > 0.0 { 1.08_f32 } else { 1.0 / 1.08_f32 };
                                if let Some(ov_id) = hovered_overlay_id {
                                    if let Some(ov) = self.overlays.iter_mut().find(|o| o.id == ov_id) {
                                        ov.scale = (ov.scale * factor).clamp(0.05, 4.0);
                                        self.selected_overlay_id = Some(ov_id);
                                    }
                                } else if let Some(ft_id) = hovered_free_text_id {
                                    if ft_id == 0 {
                                        self.caption.size_scale = (self.caption.size_scale * factor).clamp(0.2, 12.0);
                                    } else if let Some(it) = self.caption.extra_free_texts.iter_mut().find(|t| t.id == ft_id) {
                                        it.size_scale = (it.size_scale * factor).clamp(0.2, 12.0);
                                    }
                                    self.selected_free_text_id = ft_id;
                                }
                            }
                            if hovered_overlay_id.is_some() || hovered_free_text_id.is_some() {
                                ctx.set_cursor_icon(egui::CursorIcon::ResizeNwSe);
                            }
                        } else if drag_resp.hovered() {
                            match free_text_hover {
                                FreeTextHover::RotateHandle(_) | FreeTextHover::Body(_) => {
                                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                }
                                FreeTextHover::ResizeCorner(_, delta) => {
                                    ctx.set_cursor_icon(resize_cursor_for_delta(delta));
                                }
                                FreeTextHover::None => match viewport_hover {
                                    ViewportHover::RotateHandle(_) => {
                                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                    }
                                    ViewportHover::ResizeCorner(_, delta) => {
                                        ctx.set_cursor_icon(resize_cursor_for_delta(delta));
                                    }
                                    ViewportHover::Body(_) => {
                                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                    }
                                    ViewportHover::None => {
                                        if self.caption_preview_mode == CaptionMode::OnContent
                                            && self.caption.free_position
                                            && hover_pos.is_some_and(|p| vid_rect.contains(p))
                                        {
                                            ctx.set_cursor_icon(egui::CursorIcon::Move);
                                        }
                                    }
                                },
                            }
                        }
                    } else {
                        let click_resp = ui.interact(
                            outer_rect,
                            Id::new("video_viewport_click"),
                            Sense::click(),
                        );
                        if click_resp.clicked() {
                            self.player.toggle_play_pause(ctx);
                        }
                    }
                } else if self.player.has_media() {
                    painter.text(
                        inner_rect.center(),
                        Align2::CENTER_CENTER,
                        "Decoding first frame...",
                        egui::FontId::proportional(15.0),
                        theme::CYAN,
                    );
                } else {
                    theme::paint_standby_hud(&painter, inner_rect);
                }

                let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
                if hovering_files {
                    painter.rect(
                        outer_rect,
                        CornerRadius::same(6),
                        Color32::from_rgba_unmultiplied(0, 216, 255, 36),
                        Stroke::new(2.0_f32, theme::CYAN),
                        egui::StrokeKind::Inside,
                    );
                    let drop_msg = if self.player.has_media() {
                        "Drop image, GIF, video overlay, or audio track"
                    } else {
                        "Drop video file to load"
                    };
                    painter.text(
                        inner_rect.center(),
                        Align2::CENTER_CENTER,
                        drop_msg,
                        egui::FontId::proportional(22.0),
                        theme::CYAN_BRIGHT,
                    );
                }
            });
    }

    fn render_batch_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("batch_export_panel")
            .resizable(true)
            .default_width(326.0)
            .min_width(290.0)
            .max_width(440.0)
            .frame(
                Frame::new()
                    .fill(theme::BG_VOID)
                    .inner_margin(Margin {
                        left: 0,
                        right: 14,
                        top: 0,
                        bottom: 12,
                    }),
            )
            .show(ctx, |ui| {
                let panel_resp = theme::deck_frame()
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            let running = self.is_batch_running();

                            // ---- OUTPUT DESTINATION ----
                            ui.label(theme::section_heading("BATCH OUTPUT"));
                            ui.add_space(6.0);

                            ui.add_enabled_ui(!running, |ui| {
                                ui.horizontal(|ui| {
                                    ui.selectable_value(
                                        &mut self.batch_output_mode,
                                        BatchOutputMode::NextToSource,
                                        "Next to source",
                                    );
                                    ui.selectable_value(
                                        &mut self.batch_output_mode,
                                        BatchOutputMode::SingleFolder,
                                        "Single folder",
                                    );
                                });

                                if self.batch_output_mode == BatchOutputMode::SingleFolder {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        let w = (ui.available_width() - 68.0).max(110.0);
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.batch_output_dir_input,
                                            )
                                            .desired_width(w)
                                            .hint_text("Output folder..."),
                                        );
                                        if ui
                                            .add_enabled(
                                                self.batch_out_dialog_rx.is_none(),
                                                egui::Button::new("Browse...").small(),
                                            )
                                            .clicked()
                                        {
                                            self.open_batch_output_picker(ctx);
                                        }
                                    });
                                    ui.checkbox(
                                        &mut self.batch_mirror_subdirs,
                                        "Mirror subdirectory structure",
                                    );
                                }

                                ui.checkbox(
                                    &mut self.batch_overwrite,
                                    "Overwrite existing output files",
                                );

                                ui.add_space(5.0);
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 20.0], egui::Label::new("Name pattern"));
                                    let w = (ui.available_width() - 44.0).max(110.0);
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.batch_name_template)
                                            .desired_width(w)
                                            .font(egui::TextStyle::Monospace)
                                            .hint_text("{name}"),
                                    )
                                    .on_hover_text(
                                        "Filename template for all items (e.g. sticker_{index} or {parent}_{name}). Per-item custom names override this.",
                                    );
                                    if !self.batch_name_template.is_empty()
                                        && ui
                                            .small_button("×")
                                            .on_hover_text("Reset to default filenames")
                                            .clicked()
                                    {
                                        self.batch_name_template.clear();
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.add_space(74.0);
                                    for tok in ["{name}", "{parent}", "{index}", "{format}"] {
                                        if ui
                                            .small_button(tok)
                                            .on_hover_text(format!("Insert {tok} into name pattern"))
                                            .clicked()
                                        {
                                            if !self.batch_name_template.is_empty()
                                                && !self.batch_name_template.ends_with('_')
                                                && !self.batch_name_template.ends_with('-')
                                            {
                                                self.batch_name_template.push('_');
                                            }
                                            self.batch_name_template.push_str(tok);
                                        }
                                    }
                                });
                            });

                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);

                            // ---- MODE TABS: FORMAT | TEXT | IMAGES (supports All Items OR per-item!) ----
                            let inspected_idx = self
                                .batch_inspected_id
                                .and_then(|id| self.batch_items.iter().position(|i| i.id == id));
                            if inspected_idx.is_none() {
                                self.batch_edit_per_item = false;
                            }
                            let effective_per_item =
                                self.batch_edit_per_item && inspected_idx.is_some();

                            ui.horizontal(|ui| {
                                let tab_w = ((ui.available_width() - 16.0) / 3.0).max(68.0);
                                let export_selected = self.side_tab == SideTab::Export;
                                let text_selected = self.side_tab == SideTab::Text;
                                let images_selected = self.side_tab == SideTab::Images;

                                let (text_on, active_img_count) =
                                    if let (true, Some(b_idx)) = (effective_per_item, inspected_idx) {
                                        let item = &self.batch_items[b_idx];
                                        let t_on = item
                                            .custom_caption
                                            .as_ref()
                                            .unwrap_or(&self.caption)
                                            .is_enabled();
                                        let img_cnt = match &item.custom_overlays {
                                            Some((true, ovs)) => {
                                                ovs.iter().filter(|o| o.enabled).count()
                                            }
                                            Some((false, _)) => 0,
                                            None => {
                                                if self.images_enabled {
                                                    self.overlays
                                                        .iter()
                                                        .filter(|o| o.enabled)
                                                        .count()
                                                } else {
                                                    0
                                                }
                                            }
                                        };
                                        (t_on, img_cnt)
                                    } else {
                                        let t_on = self.caption.is_enabled();
                                        let img_cnt = if self.images_enabled {
                                            self.overlays.iter().filter(|o| o.enabled).count()
                                        } else {
                                            0
                                        };
                                        (t_on, img_cnt)
                                    };
                                let images_on = active_img_count > 0;
                                let images_label = if active_img_count > 0 {
                                    format!("Images ({active_img_count})")
                                } else {
                                    "Images".to_string()
                                };

                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Format").strong().color(if export_selected {
                                                Color32::WHITE
                                            } else {
                                                theme::TEXT_SECONDARY
                                            }),
                                        )
                                        .fill(if export_selected {
                                            theme::CYAN_FILL
                                        } else {
                                            theme::BG_BTN_IDLE
                                        })
                                        .stroke(if export_selected {
                                            Stroke::new(1.3_f32, theme::CYAN)
                                        } else {
                                            Stroke::new(1.0_f32, theme::BORDER_WELL)
                                        })
                                        .min_size(Vec2::new(tab_w, 28.0)),
                                    )
                                    .clicked()
                                {
                                    self.side_tab = SideTab::Export;
                                }

                                let (text_fill, text_stroke, text_fg) = if text_selected {
                                    (
                                        theme::CYAN_FILL,
                                        Stroke::new(
                                            1.6_f32,
                                            if text_on { theme::EMERALD } else { theme::CYAN },
                                        ),
                                        Color32::WHITE,
                                    )
                                } else if text_on {
                                    (
                                        theme::EMERALD_FILL,
                                        Stroke::new(1.2_f32, theme::EMERALD),
                                        theme::EMERALD_BRIGHT,
                                    )
                                } else {
                                    (
                                        theme::BG_BTN_IDLE,
                                        Stroke::new(1.0_f32, theme::BORDER_WELL),
                                        theme::TEXT_SECONDARY,
                                    )
                                };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Text").strong().color(text_fg),
                                        )
                                        .fill(text_fill)
                                        .stroke(text_stroke)
                                        .min_size(Vec2::new(tab_w, 28.0)),
                                    )
                                    .clicked()
                                {
                                    self.side_tab = SideTab::Text;
                                }

                                let (img_fill, img_stroke, img_fg) = if images_selected {
                                    (
                                        theme::CYAN_FILL,
                                        Stroke::new(
                                            1.6_f32,
                                            if images_on { theme::EMERALD } else { theme::CYAN },
                                        ),
                                        Color32::WHITE,
                                    )
                                } else if images_on {
                                    (
                                        theme::EMERALD_FILL,
                                        Stroke::new(1.2_f32, theme::EMERALD),
                                        theme::EMERALD_BRIGHT,
                                    )
                                } else {
                                    (
                                        theme::BG_BTN_IDLE,
                                        Stroke::new(1.0_f32, theme::BORDER_WELL),
                                        theme::TEXT_SECONDARY,
                                    )
                                };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(images_label).strong().color(img_fg),
                                        )
                                        .fill(img_fill)
                                        .stroke(img_stroke)
                                        .min_size(Vec2::new(tab_w, 28.0)),
                                    )
                                    .clicked()
                                {
                                    self.side_tab = SideTab::Images;
                                }
                            });

                            ui.add_space(8.0);

                            if self.side_tab == SideTab::Text || self.side_tab == SideTab::Images {
                                // ---- EDIT SCOPE SWITCHER: ALL ITEMS (DEFAULT) vs SELECTED ITEM ----
                                let inspected_name = inspected_idx
                                    .map(|i| self.batch_items[i].display_name.clone());
                                theme::well_frame().show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new("APPLY TO")
                                                .monospace()
                                                .strong()
                                                .size(10.0)
                                                .color(theme::TEXT_SECONDARY),
                                        );
                                        ui.selectable_value(
                                            &mut self.batch_edit_per_item,
                                            false,
                                            "All Items (Default)",
                                        );
                                        ui.add_enabled_ui(inspected_idx.is_some(), |ui| {
                                            let lbl = match &inspected_name {
                                                Some(n) => {
                                                    format!("Item: {}", truncate_middle(n, 15))
                                                }
                                                None => "Selected Item".to_string(),
                                            };
                                            ui.selectable_value(
                                                &mut self.batch_edit_per_item,
                                                true,
                                                lbl,
                                            );
                                        });
                                    });
                                });

                                ui.add_space(6.0);

                                // Live WYSIWYG overlay preview on the inspected item's frame!
                                if let Some(b_idx) = inspected_idx {
                                    self.render_batch_live_overlay_preview(ui, ctx, b_idx, running);
                                    ui.add_space(6.0);
                                }

                                let editing_item_idx = if self.batch_edit_per_item {
                                    inspected_idx
                                } else {
                                    None
                                };

                                if self.side_tab == SideTab::Text {
                                    if let Some(b_idx) = editing_item_idx {
                                        let has_custom = self.batch_items[b_idx].custom_caption.is_some();
                                        let item_name = self.batch_items[b_idx].display_name.clone();
                                        if !has_custom {
                                            ui.label(
                                                RichText::new(format!(
                                                    "'{item_name}' currently uses the shared default text."
                                                ))
                                                .size(11.0)
                                                .color(theme::TEXT_SECONDARY),
                                            );
                                            ui.add_space(4.0);
                                            ui.add_enabled_ui(!running, |ui| {
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new("Customize Text")
                                                                    .strong()
                                                                    .color(Color32::WHITE),
                                                            )
                                                            .fill(theme::CYAN_FILL)
                                                            .stroke(Stroke::new(1.0_f32, theme::CYAN)),
                                                        )
                                                        .clicked()
                                                    {
                                                        let cloned = self.caption.clone();
                                                        self.batch_items[b_idx].custom_caption =
                                                            Some(cloned);
                                                        self.batch_caption_preview_key = None;
                                                    }
                                                    if ui
                                                        .button("Start Blank")
                                                        .on_hover_text(
                                                            "Create fresh per-item text without copying defaults",
                                                        )
                                                        .clicked()
                                                    {
                                                        let mut blank = CaptionConfig::default();
                                                        blank.switch_mode(CaptionMode::AboveContent);
                                                        self.batch_items[b_idx].custom_caption =
                                                            Some(blank);
                                                        self.batch_caption_preview_key = None;
                                                    }
                                                });
                                            });
                                        } else {
                                            let mut reset_to_default = false;
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Custom text for {item_name}"
                                                    ))
                                                    .strong()
                                                    .size(11.0)
                                                    .color(theme::EMERALD_BRIGHT),
                                                );
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add_enabled(
                                                                !running,
                                                                egui::Button::new("Reset to Default")
                                                                    .small(),
                                                            )
                                                            .clicked()
                                                        {
                                                            reset_to_default = true;
                                                        }
                                                    },
                                                );
                                            });
                                            ui.add_space(4.0);
                                            if reset_to_default {
                                                self.batch_items[b_idx].custom_caption = None;
                                                self.batch_caption_preview_key = None;
                                            } else if let Some(mut item_cap) =
                                                self.batch_items[b_idx].custom_caption.take()
                                            {
                                                std::mem::swap(&mut self.caption, &mut item_cap);
                                                self.render_text_editor_controls(ui, ctx, running);
                                                std::mem::swap(&mut self.caption, &mut item_cap);
                                                self.batch_items[b_idx].custom_caption =
                                                    Some(item_cap);
                                            }
                                        }
                                    } else {
                                        self.render_text_editor_controls(ui, ctx, running);
                                    }
                                } else {
                                    // SideTab::Images
                                    if let Some(b_idx) = editing_item_idx {
                                        let has_custom =
                                            self.batch_items[b_idx].custom_overlays.is_some();
                                        let item_name = self.batch_items[b_idx].display_name.clone();
                                        if !has_custom {
                                            ui.label(
                                                RichText::new(format!(
                                                    "'{item_name}' currently uses the shared default images."
                                                ))
                                                .size(11.0)
                                                .color(theme::TEXT_SECONDARY),
                                            );
                                            ui.add_space(4.0);
                                            ui.add_enabled_ui(!running, |ui| {
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new("Customize Images")
                                                                    .strong()
                                                                    .color(Color32::WHITE),
                                                            )
                                                            .fill(theme::CYAN_FILL)
                                                            .stroke(Stroke::new(1.0_f32, theme::CYAN)),
                                                        )
                                                        .clicked()
                                                    {
                                                        let cloned = self.clone_overlays_with_fresh_ids(
                                                            &self.overlays.clone(),
                                                            ctx,
                                                        );
                                                        self.batch_selected_overlay_id =
                                                            cloned.last().map(|o| o.id);
                                                        self.batch_items[b_idx].custom_overlays =
                                                            Some((self.images_enabled, cloned));
                                                    }
                                                    if ui
                                                        .button("Start Blank")
                                                        .on_hover_text(
                                                            "Start with no image overlays on this item",
                                                        )
                                                        .clicked()
                                                    {
                                                        self.batch_selected_overlay_id = None;
                                                        self.batch_items[b_idx].custom_overlays =
                                                            Some((true, Vec::new()));
                                                    }
                                                });
                                            });
                                        } else {
                                            let mut reset_to_default = false;
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Custom images for {item_name}"
                                                    ))
                                                    .strong()
                                                    .size(11.0)
                                                    .color(theme::EMERALD_BRIGHT),
                                                );
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add_enabled(
                                                                !running,
                                                                egui::Button::new("Reset to Default")
                                                                    .small(),
                                                            )
                                                            .clicked()
                                                        {
                                                            reset_to_default = true;
                                                        }
                                                    },
                                                );
                                            });
                                            ui.add_space(4.0);
                                            if reset_to_default {
                                                self.batch_items[b_idx].custom_overlays = None;
                                                self.batch_selected_overlay_id = None;
                                            } else if let Some((mut item_en, mut item_ovs)) =
                                                self.batch_items[b_idx].custom_overlays.take()
                                            {
                                                if !self.batch_selected_overlay_id.is_some_and(
                                                    |sid| item_ovs.iter().any(|o| o.id == sid),
                                                ) {
                                                    self.batch_selected_overlay_id =
                                                        item_ovs.last().map(|o| o.id);
                                                }
                                                let saved_en = self.images_enabled;
                                                let saved_sel = self.selected_overlay_id;
                                                let mut saved_ovs =
                                                    std::mem::replace(&mut self.overlays, item_ovs);
                                                self.images_enabled = item_en;
                                                self.selected_overlay_id =
                                                    self.batch_selected_overlay_id;

                                                self.render_images_controls(ui, ctx, running);

                                                item_en = self.images_enabled;
                                                self.batch_selected_overlay_id =
                                                    self.selected_overlay_id;
                                                item_ovs = std::mem::replace(
                                                    &mut self.overlays,
                                                    std::mem::take(&mut saved_ovs),
                                                );
                                                self.images_enabled = saved_en;
                                                self.selected_overlay_id = saved_sel;
                                                self.batch_items[b_idx].custom_overlays =
                                                    Some((item_en, item_ovs));
                                            }
                                        }
                                    } else {
                                        self.render_images_controls(ui, ctx, running);
                                    }
                                }
                            } else {
                                ui.label(theme::section_heading("ANIMATED EXPORT OPTIONS"));
                                ui.add_space(6.0);

                                ui.add_enabled_ui(!running, |ui| {
                                    // Reuse exact same animated format / quality / FPS / Loop / Ping-Pong / Advanced controls
                                    self.render_anim_export_controls(ui);

                                    ui.add_space(6.0);

                                    // Speed multiplier
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 22.0], egui::Label::new("Speed"));
                                        let speed_ok = self.parsed_speed().is_some();
                                        let mut edit = egui::TextEdit::singleline(
                                            &mut self.export_speed_input,
                                        )
                                        .desired_width(58.0)
                                        .font(egui::TextStyle::Monospace)
                                        .hint_text("1.0");
                                        if !speed_ok {
                                            edit = edit.text_color(theme::CRIMSON);
                                        }
                                        ui.add(edit);
                                        ui.label("x");
                                        for preset in ["0.5", "1.0", "1.5", "2.0"] {
                                            if ui.small_button(format!("{preset}x")).clicked() {
                                                self.export_speed_input = preset.to_string();
                                            }
                                        }
                                    });

                                    ui.add_space(6.0);

                                    // Resolution selector (up to 4K)
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 22.0], egui::Label::new("Resolution"));
                                        egui::ComboBox::from_id_salt("batch_res_combo")
                                            .width(ui.available_width())
                                            .selected_text(self.export_resolution.label())
                                            .show_ui(ui, |ui| {
                                                for res in ResolutionPreset::ALL {
                                                    ui.selectable_value(
                                                        &mut self.export_resolution,
                                                        res,
                                                        res.label(),
                                                    );
                                                }
                                            });
                                    });

                                    if self.export_resolution == ResolutionPreset::Custom {
                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            ui.add_sized([74.0, 22.0], egui::Label::new(""));
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.export_custom_w_input,
                                                )
                                                .desired_width(64.0)
                                                .hint_text("W (auto)"),
                                            );
                                            ui.label("×");
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.export_custom_h_input,
                                                )
                                                .desired_width(64.0)
                                                .hint_text("H (auto)"),
                                            );
                                        });
                                    }

                                    ui.add_space(4.0);

                                    // Aspect ratio selector (Original / 16:9 / 4:3 / Custom)
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 20.0], egui::Label::new("Aspect"));
                                        for ar in AspectRatioMode::ALL {
                                            ui.selectable_value(
                                                &mut self.export_aspect_ratio,
                                                ar,
                                                ar.label(),
                                            );
                                        }
                                    });

                                    if self.export_aspect_ratio == AspectRatioMode::Custom {
                                        ui.add_space(3.0);
                                        let custom_ar_res = self.parsed_custom_aspect();
                                        ui.horizontal(|ui| {
                                            ui.add_sized([74.0, 20.0], egui::Label::new("Ratio"));
                                            let mut edit = egui::TextEdit::singleline(
                                                &mut self.export_custom_aspect_input,
                                            )
                                            .desired_width(72.0)
                                            .font(egui::TextStyle::Monospace)
                                            .hint_text("9:16");
                                            if custom_ar_res.is_err() {
                                                edit = edit.text_color(theme::CRIMSON);
                                            }
                                            ui.add(edit);
                                            for quick in ["9:16", "1:1", "21:9"] {
                                                if ui.small_button(quick).clicked() {
                                                    self.export_custom_aspect_input =
                                                        quick.to_string();
                                                }
                                            }
                                        });
                                        if let Err(err) = custom_ar_res {
                                            ui.label(
                                                RichText::new(err)
                                                    .size(11.0)
                                                    .color(theme::CRIMSON_TEXT),
                                            );
                                        }
                                    }

                                    if self.export_aspect_ratio != AspectRatioMode::Original {
                                        ui.horizontal(|ui| {
                                            ui.add_sized([74.0, 20.0], egui::Label::new("Fit"));
                                            ui.selectable_value(
                                                &mut self.export_aspect_fit,
                                                AspectFitMode::Crop,
                                                AspectFitMode::Crop.label(),
                                            );
                                            ui.selectable_value(
                                                &mut self.export_aspect_fit,
                                                AspectFitMode::Pad,
                                                AspectFitMode::Pad.label(),
                                            );
                                        });
                                    }

                                    ui.add_space(8.0);
                                    self.render_anim_target_filesize_control(ui);
                                });
                            }

                            ui.add_space(12.0);
                            ui.separator();
                            ui.add_space(10.0);

                            // ---- BATCH PROGRESS / RUN BUTTON ----
                            if let Some(prog) = &self.batch_progress {
                                let overall = if prog.total > 0 {
                                    ((prog.current_index as f32 + prog.current_item_progress)
                                        / prog.total as f32)
                                        .clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                ui.label(
                                    RichText::new(format!(
                                        "Item {} / {}: {}",
                                        (prog.current_index + 1).min(prog.total),
                                        prog.total,
                                        prog.current_label
                                    ))
                                    .strong()
                                    .size(12.0)
                                    .color(theme::CYAN_BRIGHT),
                                );
                                ui.label(
                                    RichText::new(&prog.current_item_msg)
                                        .size(11.0)
                                        .color(theme::TEXT_SECONDARY),
                                );
                                ui.add_space(4.0);
                                ui.add(
                                    ProgressBar::new(overall)
                                        .fill(theme::CYAN)
                                        .desired_width(ui.available_width())
                                        .desired_height(12.0),
                                );
                                ui.add_space(8.0);
                                let cancel_btn = ui.add(
                                    egui::Button::new(
                                        RichText::new("Cancel Batch")
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(theme::CRIMSON_FILL)
                                    .stroke(Stroke::new(1.0_f32, theme::CRIMSON))
                                    .min_size(Vec2::new(ui.available_width(), 34.0)),
                                );
                                if cancel_btn.clicked() {
                                    self.cancel_batch_run();
                                }
                            } else {
                                let selected_count = self.batch_selected_visible_items().len();
                                let can_run = selected_count > 0
                                    && !self.is_loading()
                                    && self.parsed_speed().is_some()
                                    && self.custom_aspect_is_valid()
                                    && (!self.export_web_optimize
                                        || self.parsed_target_mb().is_some())
                                    && self.anim_format.is_available(&self.available_encoders)
                                    && (self.batch_output_mode == BatchOutputMode::NextToSource
                                        || !self.batch_output_dir_input.trim().is_empty());

                                let btn_label = format!(
                                    "Batch Export {selected_count} as {}...",
                                    self.anim_format.short_name()
                                );
                                let run_btn = ui.add_enabled(
                                    can_run,
                                    egui::Button::new(
                                        RichText::new(btn_label)
                                            .strong()
                                            .size(13.5)
                                            .color(Color32::WHITE),
                                    )
                                    .fill(theme::CYAN_FILL)
                                    .stroke(Stroke::new(1.2_f32, theme::CYAN))
                                    .min_size(Vec2::new(ui.available_width(), 36.0)),
                                );
                                if run_btn.clicked() {
                                    self.start_batch_run(ctx);
                                }
                            }
                        });
                    });
                theme::paint_top_glow_line(
                    ui.painter(),
                    panel_resp.response.rect,
                    theme::CYAN,
                    theme::VIOLET,
                );
            });
    }

    fn clone_overlays_with_fresh_ids(
        &mut self,
        src: &[ImageOverlay],
        ctx: &egui::Context,
    ) -> Vec<ImageOverlay> {
        let mut out = Vec::with_capacity(src.len());
        for orig in src {
            let new_id = self.next_overlay_id;
            self.next_overlay_id += 1;
            let mut copy = orig.clone();
            copy.id = new_id;
            let w = copy.image.width() as usize;
            let h = copy.image.height() as usize;
            let color_img = ColorImage::from_rgba_unmultiplied([w, h], copy.image.as_raw());
            let tex = ctx.load_texture(
                format!("image_overlay_{new_id}"),
                color_img,
                TextureOptions::LINEAR,
            );
            self.overlay_textures.insert(new_id, tex);
            out.push(copy);
        }
        out
    }

    /// Interactive WYSIWYG preview of the inspected batch item's first frame with its effective
    /// text caption and draggable image overlays.
    fn render_batch_live_overlay_preview(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        item_idx: usize,
        running: bool,
    ) {
        let item_id = self.batch_items[item_idx].id;
        let thumb_info = self
            .batch_preview_data
            .as_ref()
            .filter(|p| p.item_id == item_id)
            .and_then(|p| p.thumbs.first().map(|t| (t.texture.id(), t.texture.size_vec2())));

        let Some((frame_tex_id, frame_size)) = thumb_info else {
            return;
        };

        let editing_custom_cap = self.batch_edit_per_item
            && self.batch_items[item_idx].custom_caption.is_some();
        let editing_custom_ovs = self.batch_edit_per_item
            && self.batch_items[item_idx].custom_overlays.is_some();

        // Effective caption (for preview rendering)
        let eff_cap = self.batch_items[item_idx]
            .custom_caption
            .as_ref()
            .unwrap_or(&self.caption)
            .clone();

        // Refresh cached caption preview texture for batch preview canvas
        let vw = frame_size.x.round().max(32.0) as u32;
        let vh = frame_size.y.round().max(32.0) as u32;
        if !eff_cap.is_active() {
            self.batch_caption_preview_key = None;
            self.batch_caption_preview_texture = None;
            self.batch_caption_preview_mode = CaptionMode::Off;
        } else {
            let key = eff_cap.render_key(vw, vh);
            if self.batch_caption_preview_key != Some(key) {
                let font = self.font_catalog.resolve_font(&eff_cap.font);
                if let Some(rendered) = render_caption_image(&eff_cap, &font, vw, vh) {
                    let rw = rendered.image.width() as usize;
                    let rh = rendered.image.height() as usize;
                    let img = ColorImage::from_rgba_unmultiplied([rw, rh], rendered.image.as_raw());
                    match &mut self.batch_caption_preview_texture {
                        Some(tex) => tex.set(img, TextureOptions::LINEAR),
                        None => {
                            self.batch_caption_preview_texture = Some(ctx.load_texture(
                                "batch_live_caption_preview",
                                img,
                                TextureOptions::LINEAR,
                            ));
                        }
                    }
                    self.batch_caption_preview_mode = rendered.mode;
                    self.batch_caption_preview_key = Some(key);
                } else {
                    self.batch_caption_preview_texture = None;
                    self.batch_caption_preview_mode = CaptionMode::Off;
                    self.batch_caption_preview_key = Some(key);
                }
            }
        }

        let (eff_img_enabled, eff_ovs_snapshot): (bool, Vec<ImageOverlay>) =
            match &self.batch_items[item_idx].custom_overlays {
                Some((en, ovs)) => (*en, ovs.clone()),
                None => (self.images_enabled, self.overlays.clone()),
            };

        let banner_h_px = if self.batch_caption_preview_mode == CaptionMode::AboveContent {
            self.batch_caption_preview_texture
                .as_ref()
                .map(|t| t.size()[1] as f32)
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let total_src_w = frame_size.x.max(1.0);
        let total_src_h = frame_size.y.max(1.0) + banner_h_px;

        let max_w = (ui.available_width() - 8.0).clamp(160.0, 380.0);
        let max_h = 178.0;
        let scale = (max_w / total_src_w).min(max_h / total_src_h).min(1.0);
        let disp_w = (total_src_w * scale).max(40.0);
        let disp_banner_h = banner_h_px * scale;
        let disp_vid_h = (frame_size.y * scale).max(32.0);
        let total_disp_h = disp_banner_h + disp_vid_h;

        enum BatchOverlayEdit {
            Move(u64, f32, f32),
            Resize(u64, f32),
            Rotate(u64, f32),
        }
        let mut next_free_text_pos: Option<(f32, f32)> = None;
        let mut next_overlay_edit: Option<BatchOverlayEdit> = None;
        let mut clicked_ov_id: Option<u64> = None;

        theme::well_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("LIVE PREVIEW")
                        .monospace()
                        .strong()
                        .size(10.0)
                        .color(theme::CYAN),
                );
                ui.label(
                    RichText::new(truncate_middle(&self.batch_items[item_idx].display_name, 18))
                        .monospace()
                        .size(10.0)
                        .color(theme::TEXT_SECONDARY),
                );
            });
            ui.add_space(3.0);

            let (outer_rect, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), total_disp_h),
                Sense::hover(),
            );
            let canvas_rect = egui::Rect::from_center_size(
                outer_rect.center(),
                Vec2::new(disp_w, total_disp_h),
            );
            let vid_rect = egui::Rect::from_min_size(
                egui::pos2(canvas_rect.left(), canvas_rect.top() + disp_banner_h),
                Vec2::new(disp_w, disp_vid_h),
            );
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            let painter = ui.painter();

            // 1) AboveContent banner
            if disp_banner_h > 0.5 {
                if let Some(cap_tex) = self.batch_caption_preview_texture.as_ref() {
                    let cap_rect = egui::Rect::from_min_size(
                        canvas_rect.min,
                        Vec2::new(disp_w, disp_banner_h),
                    );
                    painter.image(cap_tex.id(), cap_rect, uv, Color32::WHITE);
                }
            }

            // 2) Frame thumbnail on transparency checkerboard
            paint_transparency_checkerboard(painter, vid_rect, 6.0);
            painter.image(frame_tex_id, vid_rect, uv, Color32::WHITE);

            let active_sel = if self.batch_edit_per_item {
                self.batch_selected_overlay_id
            } else {
                self.selected_overlay_id
            };

            // 3) Image overlays (with rotation support)
            if eff_img_enabled {
                let clipped = painter.with_clip_rect(vid_rect);
                for ov in &eff_ovs_snapshot {
                    if !ov.enabled || ov.opacity <= 0.005 {
                        continue;
                    }
                    if let Some(tex) = self.overlay_textures.get(&ov.id) {
                        let (lx, ty, dw, dh) =
                            ov.rect_in_canvas(vid_rect.width(), vid_rect.height());
                        let r = egui::Rect::from_min_size(
                            egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                            Vec2::new(dw, dh),
                        );
                        let alpha = (ov.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
                        paint_rotated_image(
                            &clipped,
                            tex.id(),
                            r,
                            ov.rotation_deg,
                            Color32::from_white_alpha(alpha),
                        );
                    }
                }
            }

            // 4) OnContent text overlay
            if self.batch_caption_preview_mode == CaptionMode::OnContent {
                if let Some(cap_tex) = self.batch_caption_preview_texture.as_ref() {
                    painter.image(cap_tex.id(), vid_rect, uv, Color32::WHITE);
                }
            }

            painter.rect_stroke(
                canvas_rect,
                CornerRadius::same(2),
                Stroke::new(1.0_f32, theme::BORDER_DECK),
                egui::StrokeKind::Inside,
            );

            // 4b) Transform gizmo on selected overlay
            let can_drag_img = !running
                && eff_img_enabled
                && eff_ovs_snapshot.iter().any(|o| o.enabled && o.opacity > 0.005)
                && (!self.batch_edit_per_item || editing_custom_ovs);
            let can_drag_txt = !running
                && self.batch_caption_preview_mode == CaptionMode::OnContent
                && eff_cap.free_position
                && (!self.batch_edit_per_item || editing_custom_cap);

            if can_drag_img {
                if let Some(sel_id) = active_sel.or(self.batch_dragging_overlay_id) {
                    if let Some(ov) = eff_ovs_snapshot
                        .iter()
                        .find(|o| o.id == sel_id && o.enabled && o.opacity > 0.005)
                    {
                        let (lx, ty, dw, dh) =
                            ov.rect_in_canvas(vid_rect.width(), vid_rect.height());
                        let r = egui::Rect::from_min_size(
                            egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                            Vec2::new(dw, dh),
                        );
                        paint_overlay_transform_gizmo(
                            painter,
                            r,
                            ov.rotation_deg,
                            true,
                            theme::CYAN_BRIGHT,
                            15.0,
                            3.8,
                            4.2,
                        );
                    }
                }
            }

            // 5) Direct drag-to-move/resize/rotate for images and free-position text!
            if can_drag_img || can_drag_txt {
                let drag_resp = ui.interact(
                    vid_rect.expand(18.0).intersect(outer_rect.expand(12.0)),
                    Id::new(("batch_live_preview_drag", item_id)),
                    Sense::click_and_drag(),
                );
                if drag_resp.drag_started() {
                    self.batch_dragging_overlay_id = None;
                    self.batch_dragging_free_text = false;
                    if let Some(pos) = ctx
                        .input(|i| i.pointer.press_origin().or_else(|| i.pointer.interact_pos()))
                    {
                        let mut hit: Option<(u64, OverlayDragMode)> = None;
                        if can_drag_img {
                            // 1) Check selected overlay's rotate & corner resize handles first
                            if let Some(sel_id) = active_sel {
                                if let Some(ov) = eff_ovs_snapshot
                                    .iter()
                                    .find(|o| o.id == sel_id && o.enabled && o.opacity > 0.005)
                                {
                                    let (lx, ty, dw, dh) =
                                        ov.rect_in_canvas(vid_rect.width(), vid_rect.height());
                                    let r = egui::Rect::from_min_size(
                                        egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                                        Vec2::new(dw, dh),
                                    );
                                    let center = r.center();
                                    let rot_pos =
                                        overlay_rotate_handle_pos(r, ov.rotation_deg, 15.0);
                                    if pos.distance(rot_pos) <= 9.0 {
                                        hit = Some((
                                            ov.id,
                                            OverlayDragMode::Rotate {
                                                orig_rot_deg: ov.rotation_deg,
                                                start_angle_rad: (pos - center).angle(),
                                            },
                                        ));
                                    } else {
                                        let corners = overlay_rotated_corners(r, ov.rotation_deg);
                                        if corners.iter().any(|c| pos.distance(*c) <= 8.0) {
                                            hit = Some((
                                                ov.id,
                                                OverlayDragMode::Resize {
                                                    orig_scale: ov.scale,
                                                    orig_dist_px: (pos - center)
                                                        .length()
                                                        .max(4.0),
                                                },
                                            ));
                                        }
                                    }
                                }
                            }
                            // 2) Otherwise hit-test visible overlay bodies front-to-back
                            if hit.is_none() && vid_rect.contains(pos) {
                                for ov in eff_ovs_snapshot.iter().rev() {
                                    if !ov.enabled || ov.opacity <= 0.005 {
                                        continue;
                                    }
                                    let (lx, ty, dw, dh) =
                                        ov.rect_in_canvas(vid_rect.width(), vid_rect.height());
                                    let r = egui::Rect::from_min_size(
                                        egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                                        Vec2::new(dw, dh),
                                    );
                                    if point_in_rotated_rect(pos, r, ov.rotation_deg) {
                                        let nx =
                                            (pos.x - vid_rect.left()) / vid_rect.width().max(1.0);
                                        let ny =
                                            (pos.y - vid_rect.top()) / vid_rect.height().max(1.0);
                                        hit = Some((
                                            ov.id,
                                            OverlayDragMode::Move {
                                                grab_offset: (nx - ov.pos_x, ny - ov.pos_y),
                                            },
                                        ));
                                        break;
                                    }
                                }
                            }
                        }
                        if let Some((oid, mode)) = hit {
                            self.batch_dragging_overlay_id = Some(oid);
                            self.batch_overlay_drag_mode = mode;
                            clicked_ov_id = Some(oid);
                        } else if can_drag_txt && vid_rect.contains(pos) {
                            self.batch_dragging_free_text = true;
                        }
                    }
                }
                if drag_resp.dragged() {
                    if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                        let nx = (pos.x - vid_rect.left()) / vid_rect.width().max(1.0);
                        let ny = (pos.y - vid_rect.top()) / vid_rect.height().max(1.0);
                        if let Some(oid) = self.batch_dragging_overlay_id {
                            if let Some(ov) = eff_ovs_snapshot.iter().find(|o| o.id == oid) {
                                let center = egui::pos2(
                                    vid_rect.left() + ov.pos_x * vid_rect.width(),
                                    vid_rect.top() + ov.pos_y * vid_rect.height(),
                                );
                                match self.batch_overlay_drag_mode {
                                    OverlayDragMode::Move { grab_offset } => {
                                        next_overlay_edit = Some(BatchOverlayEdit::Move(
                                            oid,
                                            (nx - grab_offset.0).clamp(-0.25, 1.25),
                                            (ny - grab_offset.1).clamp(-0.25, 1.25),
                                        ));
                                        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                    }
                                    OverlayDragMode::Resize {
                                        orig_scale,
                                        orig_dist_px,
                                    } => {
                                        let cur_dist = (pos - center).length().max(2.0);
                                        let new_scale = (orig_scale * (cur_dist / orig_dist_px))
                                            .clamp(0.05, 2.5);
                                        next_overlay_edit =
                                            Some(BatchOverlayEdit::Resize(oid, new_scale));
                                        ctx.set_cursor_icon(resize_cursor_for_delta(pos - center));
                                    }
                                    OverlayDragMode::Rotate {
                                        orig_rot_deg,
                                        start_angle_rad,
                                    } => {
                                        let shift_held = ctx.input(|i| i.modifiers.shift);
                                        let cur_angle = (pos - center).angle();
                                        let delta_deg = (cur_angle - start_angle_rad).to_degrees();
                                        let mut deg =
                                            normalize_deg_signed(orig_rot_deg + delta_deg);
                                        if shift_held {
                                            deg =
                                                normalize_deg_signed((deg / 15.0).round() * 15.0);
                                        }
                                        next_overlay_edit =
                                            Some(BatchOverlayEdit::Rotate(oid, deg));
                                        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                    }
                                }
                            }
                        } else if self.batch_dragging_free_text {
                            next_free_text_pos = Some((nx.clamp(-0.25, 1.25), ny.clamp(-0.25, 1.25)));
                        }
                    }
                }
                if drag_resp.drag_stopped() {
                    self.batch_dragging_overlay_id = None;
                    self.batch_dragging_free_text = false;
                }
            }
        });

        if let Some(oid) = clicked_ov_id {
            if self.batch_edit_per_item {
                self.batch_selected_overlay_id = Some(oid);
            } else {
                self.selected_overlay_id = Some(oid);
            }
        }
        if let Some(edit) = next_overlay_edit {
            let apply = |ov: &mut ImageOverlay, edit: &BatchOverlayEdit| match *edit {
                BatchOverlayEdit::Move(_, nx, ny) => {
                    ov.pos_x = nx;
                    ov.pos_y = ny;
                }
                BatchOverlayEdit::Resize(_, sc) => {
                    ov.scale = sc;
                }
                BatchOverlayEdit::Rotate(_, deg) => {
                    ov.rotation_deg = deg;
                }
            };
            let target_id = match edit {
                BatchOverlayEdit::Move(id, _, _)
                | BatchOverlayEdit::Resize(id, _)
                | BatchOverlayEdit::Rotate(id, _) => id,
            };
            if self.batch_edit_per_item {
                if let Some((_, ovs)) = &mut self.batch_items[item_idx].custom_overlays {
                    if let Some(ov) = ovs.iter_mut().find(|o| o.id == target_id) {
                        apply(ov, &edit);
                    }
                }
            } else if let Some(ov) = self.overlays.iter_mut().find(|o| o.id == target_id) {
                apply(ov, &edit);
            }
        }
        if let Some((nx, ny)) = next_free_text_pos {
            let apply_ft = |cap: &mut CaptionConfig, sel_id: u64, nx: f32, ny: f32| {
                if sel_id == 0 {
                    cap.pos_x = nx;
                    cap.pos_y = ny;
                } else if let Some(it) = cap.extra_free_texts.iter_mut().find(|i| i.id == sel_id) {
                    it.pos_x = nx;
                    it.pos_y = ny;
                } else {
                    cap.pos_x = nx;
                    cap.pos_y = ny;
                }
            };
            let sel_id = self.selected_free_text_id;
            if self.batch_edit_per_item {
                if let Some(cap) = &mut self.batch_items[item_idx].custom_caption {
                    apply_ft(cap, sel_id, nx, ny);
                }
            } else {
                apply_ft(&mut self.caption, sel_id, nx, ny);
            }
        }
    }

    fn render_batch_inspector_panel(&mut self, ctx: &egui::Context) {
        let Some(sel_id) = self.batch_inspected_id else {
            return;
        };
        if self.batch_items.is_empty() {
            return;
        }
        let Some(item_idx) = self.batch_items.iter().position(|i| i.id == sel_id) else {
            return;
        };
        let item = self.batch_items[item_idx].clone();
        let running = self.is_batch_running();
        let batch_settings_ok = self.build_batch_settings().ok();

        let mut open_frame_manager_for: Option<u64> = None;
        let mut clicked_lightbox: Option<BatchLightboxState> = None;
        let mut custom_name_buf = item.custom_output_name.clone();
        let mut custom_name_changed = false;
        let mut jump_edit_tab: Option<SideTab> = None;

        egui::TopBottomPanel::bottom("batch_inspector_panel")
            .resizable(true)
            .default_height(228.0)
            .min_height(162.0)
            .max_height(400.0)
            .frame(
                Frame::new()
                    .fill(theme::BG_VOID)
                    .inner_margin(Margin {
                        left: 14,
                        right: 10,
                        top: 0,
                        bottom: 12,
                    }),
            )
            .show(ctx, |ui| {
                let panel_resp = theme::deck_frame()
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ScrollArea::vertical()
                            .id_salt("batch_inspector_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                // Header row
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(theme::section_heading("DETECTION PREVIEW"));
                                    ui.label(
                                        RichText::new(&item.rel_path)
                                            .monospace()
                                            .strong()
                                            .size(11.5)
                                            .color(theme::TEXT_PRIMARY),
                                    );

                                    if let Some((active, total)) = item.sequence_frame_counts() {
                                        let btn_lbl = if active < total {
                                            format!("All Frames ({active}/{total})...")
                                        } else {
                                            format!("All Frames ({total})...")
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(btn_lbl)
                                                        .strong()
                                                        .size(11.0)
                                                        .color(Color32::WHITE),
                                                )
                                                .fill(theme::CYAN_FILL)
                                                .stroke(Stroke::new(1.0_f32, theme::CYAN)),
                                            )
                                            .on_hover_text(
                                                "View every frame in this sequence and choose frames to exclude",
                                            )
                                            .clicked()
                                        {
                                            open_frame_manager_for = Some(item.id);
                                        }
                                    }

                                    // Quick per-item Text & Images edit buttons
                                    ui.add_enabled_ui(!running, |ui| {
                                        let txt_lbl = if item.has_custom_caption() {
                                            "Edit Text*"
                                        } else {
                                            "Edit Text"
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(txt_lbl).size(10.5).color(
                                                        if item.has_custom_caption() {
                                                            theme::EMERALD_BRIGHT
                                                        } else {
                                                            theme::TEXT_PRIMARY
                                                        },
                                                    ),
                                                )
                                                .small(),
                                            )
                                            .on_hover_text(
                                                "Customize text caption specifically for this item",
                                            )
                                            .clicked()
                                        {
                                            jump_edit_tab = Some(SideTab::Text);
                                        }

                                        let img_lbl = if item.has_custom_overlays() {
                                            "Edit Images*"
                                        } else {
                                            "Edit Images"
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(img_lbl).size(10.5).color(
                                                        if item.has_custom_overlays() {
                                                            theme::EMERALD_BRIGHT
                                                        } else {
                                                            theme::TEXT_PRIMARY
                                                        },
                                                    ),
                                                )
                                                .small(),
                                            )
                                            .on_hover_text(
                                                "Customize image overlays specifically for this item",
                                            )
                                            .clicked()
                                        {
                                            jump_edit_tab = Some(SideTab::Images);
                                        }
                                    });
                                });

                                // Per-item custom output filename row
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("Output name:")
                                            .size(11.0)
                                            .color(theme::TEXT_SECONDARY),
                                    );
                                    let default_hint = item.default_stem();
                                    let ext = self.anim_format.extension();
                                    ui.add_enabled_ui(!running, |ui| {
                                        let resp = ui
                                            .add(
                                                egui::TextEdit::singleline(&mut custom_name_buf)
                                                    .desired_width(170.0)
                                                    .font(egui::TextStyle::Monospace)
                                                    .hint_text(&default_hint),
                                            )
                                            .on_hover_text(
                                                "Type a custom output filename for this item (leave blank to use default / name pattern)",
                                            );
                                        if resp.changed() {
                                            custom_name_changed = true;
                                        }
                                        ui.label(
                                            RichText::new(format!(".{ext}"))
                                                .monospace()
                                                .size(11.0)
                                                .color(theme::TEXT_MUTED),
                                        );
                                        if !custom_name_buf.is_empty()
                                            && ui
                                                .small_button("×")
                                                .on_hover_text("Reset to automatic filename")
                                                .clicked()
                                        {
                                            custom_name_buf.clear();
                                            custom_name_changed = true;
                                        }
                                    });

                                    if let Some(settings) = &batch_settings_ok {
                                        let mut preview_item = item.clone();
                                        preview_item.custom_output_name = custom_name_buf.clone();
                                        if let Ok(out_p) = resolve_output_path(
                                            &preview_item,
                                            settings,
                                            Some(item_idx),
                                        ) {
                                            let out_name = out_p
                                                .file_name()
                                                .map(|n| n.to_string_lossy().into_owned())
                                                .unwrap_or_else(|| out_p.display().to_string());
                                            ui.label(
                                                RichText::new(format!("→ {out_name}"))
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(theme::EMERALD_BRIGHT),
                                            )
                                            .on_hover_text(out_p.display().to_string());
                                        }
                                    }
                                });

                                ui.add_space(4.0);

                                let preview_ready = self
                                    .batch_preview_data
                                    .as_ref()
                                    .filter(|p| p.item_id == sel_id);
                                let loading_preview =
                                    self.batch_preview_rx.is_some() && preview_ready.is_none();

                                // Metadata summary line (wrapped cleanly so nothing gets cut off)
                                match &item.kind {
                                    BatchItemKind::ImageSequence {
                                        dir,
                                        frames,
                                        excluded,
                                        width,
                                        height,
                                        ..
                                    } => {
                                        let total = frames.len();
                                        let active = total.saturating_sub(
                                            excluded.iter().filter(|&&i| i < total).count(),
                                        );
                                        let speed = self.parsed_speed().unwrap_or(1.0);
                                        let eff_fps = (self.anim_advanced.fps * speed)
                                            .clamp(1.0, self.anim_format.max_fps());
                                        let est_dur = active as f64 / eff_fps;
                                        let pp_note = if self.anim_advanced.ping_pong {
                                            format!(" ({:.2}s ping-pong)", est_dur * 2.0)
                                        } else {
                                            String::new()
                                        };
                                        let frame_text = if active < total {
                                            format!("{active}/{total} frames included")
                                        } else {
                                            format!("{total} frames")
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!(
                                                    "Image Sequence  •  {frame_text}  •  {width}×{height}  •  ~{est_dur:.2}s at {eff_fps:.0} fps{pp_note}  •  {}",
                                                    dir.display()
                                                ))
                                                .monospace()
                                                .size(11.0)
                                                .color(theme::TEXT_SECONDARY),
                                            )
                                            .wrap(),
                                        );
                                    }
                                    BatchItemKind::AnimatedImage {
                                        path,
                                        file_size_bytes,
                                        format_label,
                                    } => {
                                        let meta_line = if let Some(prev) = preview_ready {
                                            let mut parts = vec![prev.format_desc.clone()];
                                            if prev.width > 0 && prev.height > 0 {
                                                parts.push(format!("{}×{}", prev.width, prev.height));
                                            }
                                            if let Some(fc) = prev.frame_count {
                                                parts.push(format!("{fc} frames"));
                                            }
                                            if let Some(dur) = prev.duration_secs {
                                                parts.push(format!("{dur:.2}s"));
                                            }
                                            if let Some(fps) = prev.fps {
                                                parts.push(format!("{fps:.1} fps"));
                                            }
                                            parts.push(format_file_size(*file_size_bytes));
                                            parts.push(path.display().to_string());
                                            parts.join("  •  ")
                                        } else {
                                            format!(
                                                "Animated {format_label}  •  {}  •  {}",
                                                format_file_size(*file_size_bytes),
                                                path.display()
                                            )
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(meta_line)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(theme::TEXT_SECONDARY),
                                            )
                                            .wrap(),
                                        );
                                    }
                                    BatchItemKind::Video {
                                        path,
                                        file_size_bytes,
                                    } => {
                                        let meta_line = if let Some(prev) = preview_ready {
                                            let mut parts = vec![prev.format_desc.clone()];
                                            if prev.width > 0 && prev.height > 0 {
                                                parts.push(format!("{}×{}", prev.width, prev.height));
                                            }
                                            if let Some(dur) = prev.duration_secs {
                                                parts.push(format_timestamp(dur, false));
                                            }
                                            if let Some(fps) = prev.fps {
                                                parts.push(format!("{fps:.1} fps"));
                                            }
                                            parts.push(format_file_size(*file_size_bytes));
                                            parts.push(path.display().to_string());
                                            parts.join("  •  ")
                                        } else {
                                            format!(
                                                "Video File  •  {}  •  {}",
                                                format_file_size(*file_size_bytes),
                                                path.display()
                                            )
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(meta_line)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(theme::TEXT_SECONDARY),
                                            )
                                            .wrap(),
                                        );
                                    }
                                }

                                // Transparency trim badge (if transparent borders detected)
                                if let Some(crop) = preview_ready.and_then(|p| p.trim_bounds) {
                                    ui.add_space(3.0);
                                    let (msg, fg) = if self.anim_advanced.trim_transparency {
                                        (
                                            format!(
                                                "Trim transparency active: {}×{} → {}×{} (crop at {}, {})",
                                                crop.src_w, crop.src_h, crop.w, crop.h, crop.x, crop.y
                                            ),
                                            theme::EMERALD_BRIGHT,
                                        )
                                    } else {
                                        (
                                            format!(
                                                "Transparent border detected: {}×{} → {}×{}  (enable 'Trim transparency' to auto-crop)",
                                                crop.src_w, crop.src_h, crop.w, crop.h
                                            ),
                                            theme::CYAN_BRIGHT,
                                        )
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(msg).monospace().size(10.5).color(fg),
                                        )
                                        .wrap(),
                                    );
                                }

                                if let BatchItemStatus::Failed(err) = &item.status {
                                    ui.add_space(3.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("Export Error: {err}"))
                                                .size(11.0)
                                                .color(theme::CRIMSON_TEXT),
                                        )
                                        .wrap(),
                                    );
                                }

                                ui.add_space(6.0);

                                // Preview frames strip (Videos, Animated Images, AND Image Sequences!)
                                if loading_preview {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label(
                                            RichText::new("Loading preview frames...")
                                                .size(11.5)
                                                .color(theme::TEXT_SECONDARY),
                                        );
                                    });
                                } else if let Some(prev) = preview_ready {
                                    if let Some(err) = &prev.error {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("Preview unavailable: {err}"))
                                                    .size(11.0)
                                                    .color(theme::CRIMSON_TEXT),
                                            )
                                            .wrap(),
                                        );
                                    } else if !prev.thumbs.is_empty() {
                                        let show_crop = self.anim_advanced.trim_transparency
                                            .then_some(prev.trim_bounds)
                                            .flatten();
                                        let is_seq = item.is_sequence();

                                        ScrollArea::horizontal()
                                            .id_salt("batch_inspector_thumbs_scroll")
                                            .auto_shrink([false, true])
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    for (t_idx, thumb) in
                                                        prev.thumbs.iter().enumerate()
                                                    {
                                                        let tsz = thumb.texture.size_vec2();
                                                        let scale = (132.0 / tsz.x.max(1.0))
                                                            .min(82.0 / tsz.y.max(1.0))
                                                            .min(1.0);
                                                        let disp = Vec2::new(
                                                            (tsz.x * scale).max(24.0),
                                                            (tsz.y * scale).max(24.0),
                                                        );

                                                        ui.vertical(|ui| {
                                                            let (rect, resp) = ui.allocate_exact_size(
                                                                disp + Vec2::splat(6.0),
                                                                Sense::click(),
                                                            );
                                                            let painter = ui.painter();
                                                            let border_col = if resp.hovered() {
                                                                theme::CYAN_BRIGHT
                                                            } else {
                                                                theme::BORDER_DECK
                                                            };
                                                            painter.rect(
                                                                rect,
                                                                CornerRadius::same(4),
                                                                theme::BG_MONITOR,
                                                                Stroke::new(
                                                                    if resp.hovered() { 1.5_f32 } else { 1.0_f32 },
                                                                    border_col,
                                                                ),
                                                                egui::StrokeKind::Inside,
                                                            );
                                                            let img_rect = rect.shrink(3.0);
                                                            paint_transparency_checkerboard(
                                                                painter, img_rect, 6.0,
                                                            );
                                                            painter.image(
                                                                thumb.texture.id(),
                                                                img_rect,
                                                                egui::Rect::from_min_max(
                                                                    egui::pos2(0.0, 0.0),
                                                                    egui::pos2(1.0, 1.0),
                                                                ),
                                                                Color32::WHITE,
                                                            );
                                                            if let Some(crop) = show_crop {
                                                                paint_trim_crop_overlay(
                                                                    painter, img_rect, crop,
                                                                );
                                                            }

                                                            let resp = resp
                                                                .on_hover_cursor(
                                                                    egui::CursorIcon::PointingHand,
                                                                )
                                                                .on_hover_text(
                                                                    "Click to inspect frame larger",
                                                                );
                                                            if resp.clicked() {
                                                                if is_seq {
                                                                    if let Some(fi) =
                                                                        thumb.frame_index
                                                                    {
                                                                        clicked_lightbox = Some(
                                                                            BatchLightboxState::SequenceFrame {
                                                                                item_id: item.id,
                                                                                frame_index: fi,
                                                                                loaded_frame_index: None,
                                                                                texture: None,
                                                                            },
                                                                        );
                                                                    }
                                                                } else {
                                                                    clicked_lightbox = Some(
                                                                        BatchLightboxState::PreviewThumb {
                                                                            item_id: item.id,
                                                                            thumb_index: t_idx,
                                                                        },
                                                                    );
                                                                }
                                                            }

                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{}  {}",
                                                                    thumb.label, thumb.subtitle
                                                                ))
                                                                .monospace()
                                                                .size(10.0)
                                                                .color(theme::TEXT_SECONDARY),
                                                            );
                                                        });
                                                        ui.add_space(6.0);
                                                    }

                                                    // Ordered frame summary beside thumbnails for ImageSequence
                                                    if let BatchItemKind::ImageSequence {
                                                        frames,
                                                        excluded,
                                                        ..
                                                    } = &item.kind
                                                    {
                                                        ui.vertical(|ui| {
                                                            ui.label(
                                                                RichText::new(
                                                                    "Detected Frame Order (click any preview or 'All Frames'):",
                                                                )
                                                                .strong()
                                                                .size(11.0)
                                                                .color(theme::CYAN),
                                                            );
                                                            let names: Vec<String> = frames
                                                                .iter()
                                                                .enumerate()
                                                                .map(|(i, p)| {
                                                                    let n = p
                                                                        .file_name()
                                                                        .map(|s| {
                                                                            s.to_string_lossy()
                                                                                .into_owned()
                                                                        })
                                                                        .unwrap_or_default();
                                                                    if excluded.contains(&i) {
                                                                        format!("#{}: [EXCL] {n}", i + 1)
                                                                    } else {
                                                                        format!("#{}: {n}", i + 1)
                                                                    }
                                                                })
                                                                .collect();
                                                            let shown = if names.len() <= 6 {
                                                                names.join("   ")
                                                            } else {
                                                                format!(
                                                                    "{}   ...   {}",
                                                                    names[..3].join("   "),
                                                                    names[names.len() - 2..]
                                                                        .join("   ")
                                                                )
                                                            };
                                                            ui.label(
                                                                RichText::new(shown)
                                                                    .monospace()
                                                                    .size(10.5)
                                                                    .color(theme::TEXT_PRIMARY),
                                                            );
                                                        });
                                                    }
                                                });
                                            });
                                    }
                                }
                            });
                    });
                theme::paint_top_glow_line(
                    ui.painter(),
                    panel_resp.response.rect,
                    theme::CYAN,
                    theme::VIOLET,
                );
            });

        if custom_name_changed {
            self.batch_items[item_idx].custom_output_name = custom_name_buf;
        }
        if let Some(tab) = jump_edit_tab {
            self.side_tab = tab;
            self.batch_edit_per_item = true;
            match tab {
                SideTab::Text => {
                    if self.batch_items[item_idx].custom_caption.is_none() {
                        let mut cap = self.caption.clone();
                        if !cap.is_enabled() {
                            cap.switch_mode(CaptionMode::AboveContent);
                        }
                        self.batch_items[item_idx].custom_caption = Some(cap);
                        self.batch_caption_preview_key = None;
                    }
                }
                SideTab::Images => {
                    if self.batch_items[item_idx].custom_overlays.is_none() {
                        let cloned =
                            self.clone_overlays_with_fresh_ids(&self.overlays.clone(), ctx);
                        self.batch_selected_overlay_id = cloned.last().map(|o| o.id);
                        self.batch_items[item_idx].custom_overlays = Some((true, cloned));
                    }
                }
                SideTab::Export | SideTab::Effects => {}
            }
        }
        if let Some(id) = open_frame_manager_for {
            self.open_sequence_frame_manager(id, ctx);
        }
        if let Some(lb) = clicked_lightbox {
            self.batch_lightbox = Some(lb);
        }
    }

    fn render_batch_workspace(&mut self, ctx: &egui::Context) {
        let has_inspector = self.batch_inspected_id.is_some() && !self.batch_items.is_empty();
        let mut open_frame_manager_for: Option<u64> = None;

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::BG_VOID)
                    .inner_margin(Margin {
                        left: 14,
                        right: 10,
                        top: 0,
                        bottom: if has_inspector { 8 } else { 12 },
                    }),
            )
            .show(ctx, |ui| {
                let outer_resp = theme::deck_frame()
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        let running = self.is_batch_running();

                        // Top filter + bulk selection toolbar
                        ui.horizontal_wrapped(|ui| {
                            for f in BatchFilter::ALL {
                                ui.selectable_value(&mut self.batch_filter, f, f.label());
                            }

                            ui.separator();

                            ui.add_enabled_ui(!running && !self.batch_items.is_empty(), |ui| {
                                if ui.small_button("All").clicked() {
                                    for item in &mut self.batch_items {
                                        if item.matches_filter(self.batch_filter) {
                                            item.selected = true;
                                        }
                                    }
                                }
                                if ui.small_button("None").clicked() {
                                    for item in &mut self.batch_items {
                                        if item.matches_filter(self.batch_filter) {
                                            item.selected = false;
                                        }
                                    }
                                }
                                if ui
                                    .small_button("Videos")
                                    .on_hover_text("Select only videos")
                                    .clicked()
                                {
                                    for item in &mut self.batch_items {
                                        item.selected = item.is_video();
                                    }
                                }
                                if ui
                                    .small_button("Animated")
                                    .on_hover_text("Select only GIF / WebP / APNG / AVIF files")
                                    .clicked()
                                {
                                    for item in &mut self.batch_items {
                                        item.selected = item.is_animated_image();
                                    }
                                }
                                if ui
                                    .small_button("Sequences")
                                    .on_hover_text("Select only image sequence folders")
                                    .clicked()
                                {
                                    for item in &mut self.batch_items {
                                        item.selected = item.is_sequence();
                                    }
                                }
                            });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.batch_search)
                                        .desired_width(150.0)
                                        .hint_text("Filter path..."),
                                );
                            });
                        });

                        ui.add_space(6.0);

                        let q = self.batch_search.trim().to_ascii_lowercase();
                        let visible_indices: Vec<usize> = self
                            .batch_items
                            .iter()
                            .enumerate()
                            .filter(|(_, item)| {
                                item.matches_filter(self.batch_filter)
                                    && (q.is_empty()
                                        || item.rel_path.to_ascii_lowercase().contains(&q)
                                        || item.display_name.to_ascii_lowercase().contains(&q))
                            })
                            .map(|(idx, _)| idx)
                            .collect();

                        let selected_vis = visible_indices
                            .iter()
                            .filter(|&&i| self.batch_items[i].selected)
                            .count();
                        let total_vids = self.batch_items.iter().filter(|i| i.is_video()).count();
                        let total_anims = self
                            .batch_items
                            .iter()
                            .filter(|i| i.is_animated_image())
                            .count();
                        let total_seqs =
                            self.batch_items.iter().filter(|i| i.is_sequence()).count();

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Detected: {total_vids} video(s)  •  {total_anims} animated image(s)  •  {total_seqs} image sequence(s)"
                                ))
                                .size(11.5)
                                .color(theme::TEXT_SECONDARY),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "Selected: {selected_vis} / {} shown",
                                        visible_indices.len()
                                    ))
                                    .monospace()
                                    .size(11.5)
                                    .color(theme::CYAN_BRIGHT),
                                );
                            });
                        });

                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(6.0);

                        if self.batch_items.is_empty() {
                            let avail = ui.available_rect_before_wrap();
                            let painter = ui.painter();
                            theme::paint_hud_brackets(
                                &painter,
                                avail,
                                14.0,
                                Color32::from_rgba_unmultiplied(0, 216, 255, 80),
                            );
                            painter.text(
                                avail.center() - Vec2::new(0.0, 20.0),
                                Align2::CENTER_CENTER,
                                "Batch Crawler",
                                egui::FontId::monospace(20.0),
                                theme::CYAN_BRIGHT,
                            );
                            painter.text(
                                avail.center() + Vec2::new(0.0, 6.0),
                                Align2::CENTER_CENTER,
                                "Pick a root folder above (or drag and drop a folder) to scan all subdirectories.",
                                egui::FontId::proportional(13.0),
                                theme::TEXT_PRIMARY,
                            );
                            painter.text(
                                avail.center() + Vec2::new(0.0, 28.0),
                                Align2::CENTER_CENTER,
                                "Finds videos, animated images (GIF/WebP/APNG/AVIF), and image sequence folders (e.g. dir_a: 1–6.png).",
                                egui::FontId::proportional(12.0),
                                theme::TEXT_SECONDARY,
                            );
                            return;
                        }

                        let batch_settings_preview = self.build_batch_settings().ok();

                        // Fill 100% of remaining vertical space in CentralPanel (inspector sits cleanly below!)
                        ScrollArea::vertical()
                            .id_salt("batch_items_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for (vis_order, idx) in visible_indices.into_iter().enumerate() {
                                    let item_id = self.batch_items[idx].id;
                                    let is_inspected = self.batch_inspected_id == Some(item_id);
                                    let is_seq = self.batch_items[idx].is_sequence();
                                    let rel_path = self.batch_items[idx].rel_path.clone();
                                    let detail = self.batch_items[idx].detail_summary();
                                    let status = self.batch_items[idx].status.clone();
                                    let has_custom_txt = self.batch_items[idx].has_custom_caption();
                                    let custom_img_count = self.batch_items[idx]
                                        .custom_overlays
                                        .as_ref()
                                        .map(|(en, ovs)| {
                                            if *en {
                                                ovs.iter().filter(|o| o.enabled).count()
                                            } else {
                                                0
                                            }
                                        });
                                    let has_custom_name =
                                        !self.batch_items[idx].custom_output_name.trim().is_empty();
                                    let resolved_out_name = batch_settings_preview
                                        .as_ref()
                                        .and_then(|s| {
                                            resolve_output_path(
                                                &self.batch_items[idx],
                                                s,
                                                Some(vis_order),
                                            )
                                            .ok()
                                        })
                                        .and_then(|p| {
                                            p.file_name()
                                                .map(|n| n.to_string_lossy().into_owned())
                                        });
                                    let seq_counts = self.batch_items[idx].sequence_frame_counts();
                                    let anim_fmt_label = match &self.batch_items[idx].kind {
                                        BatchItemKind::AnimatedImage { format_label, .. } => {
                                            Some(format_label.clone())
                                        }
                                        _ => None,
                                    };

                                    let row_fill = if is_inspected {
                                        theme::CYAN_DIM_BG
                                    } else {
                                        theme::BG_WELL
                                    };
                                    let row_stroke = if is_inspected {
                                        theme::CYAN
                                    } else {
                                        theme::BORDER_WELL
                                    };

                                    Frame::new()
                                        .fill(row_fill)
                                        .stroke(Stroke::new(1.0_f32, row_stroke))
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(Margin::symmetric(8, 5))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.add_enabled(
                                                    !running,
                                                    egui::Checkbox::without_text(
                                                        &mut self.batch_items[idx].selected,
                                                    ),
                                                );

                                                // Kind badge: VIDEO vs GIF/WEBP/APNG/AVIF vs SEQ (N)
                                                let (badge_text, badge_bg, badge_border, badge_fg) =
                                                    if let Some((active, total)) = seq_counts {
                                                        if active < total {
                                                            (
                                                                format!("SEQ ({active}/{total})"),
                                                                Color32::from_rgba_unmultiplied(
                                                                    255, 180, 40, 34,
                                                                ),
                                                                theme::AMBER,
                                                                theme::AMBER,
                                                            )
                                                        } else {
                                                            (
                                                                format!("SEQ ({total})"),
                                                                theme::EMERALD_FILL,
                                                                theme::EMERALD,
                                                                theme::EMERALD_BRIGHT,
                                                            )
                                                        }
                                                    } else if let Some(fmt_lbl) = anim_fmt_label {
                                                        (
                                                            fmt_lbl,
                                                            Color32::from_rgba_unmultiplied(
                                                                0, 216, 255, 28,
                                                            ),
                                                            theme::CYAN,
                                                            theme::CYAN_BRIGHT,
                                                        )
                                                    } else {
                                                        (
                                                            "VIDEO".to_string(),
                                                            theme::VIOLET_DIM_BG,
                                                            theme::VIOLET,
                                                            theme::TEXT_PRIMARY,
                                                        )
                                                    };

                                                let badge_resp = Frame::new()
                                                    .fill(badge_bg)
                                                    .stroke(Stroke::new(1.0_f32, badge_border))
                                                    .corner_radius(CornerRadius::same(3))
                                                    .inner_margin(Margin::symmetric(6, 1))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            RichText::new(badge_text)
                                                                .monospace()
                                                                .strong()
                                                                .size(10.5)
                                                                .color(badge_fg),
                                                        );
                                                    })
                                                    .response
                                                    .interact(Sense::click());
                                                if is_seq {
                                                    let badge_resp = badge_resp
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .on_hover_text(
                                                            "Click to view all frames & exclude unwanted ones",
                                                        );
                                                    if badge_resp.clicked() {
                                                        open_frame_manager_for = Some(item_id);
                                                    }
                                                    if ui
                                                        .add_enabled(
                                                            !running,
                                                            egui::Button::new(
                                                                RichText::new("Frames")
                                                                    .size(10.5)
                                                                    .color(theme::CYAN_BRIGHT),
                                                            )
                                                            .small(),
                                                        )
                                                        .on_hover_text(
                                                            "View all frames in this sequence and exclude any unwanted ones",
                                                        )
                                                        .clicked()
                                                    {
                                                        open_frame_manager_for = Some(item_id);
                                                    }
                                                }

                                                // Clickable path: single click inspects, double-click opens Sequence Frame Manager
                                                let shown_rel_path = truncate_middle(&rel_path, 48);
                                                let path_resp = ui.selectable_label(
                                                    is_inspected,
                                                    RichText::new(&shown_rel_path)
                                                        .strong()
                                                        .size(12.5)
                                                        .color(theme::TEXT_PRIMARY),
                                                );
                                                if is_seq {
                                                    path_resp.clone().on_hover_text(
                                                        "Click to preview • Double-click (or click Frames) to view all frames & choose exclusions",
                                                    );
                                                }
                                                if path_resp.double_clicked() && is_seq {
                                                    open_frame_manager_for = Some(item_id);
                                                } else if path_resp.clicked() {
                                                    self.batch_inspected_id = Some(item_id);
                                                }

                                                ui.label(
                                                    RichText::new(&detail)
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(if is_seq {
                                                            theme::CYAN_BRIGHT
                                                        } else {
                                                            theme::TEXT_SECONDARY
                                                        }),
                                                );

                                                if let Some(out_name) = &resolved_out_name {
                                                    if has_custom_name
                                                        || !self
                                                            .batch_name_template
                                                            .trim()
                                                            .is_empty()
                                                    {
                                                        ui.label(
                                                            RichText::new(format!("→ {out_name}"))
                                                                .monospace()
                                                                .size(10.5)
                                                                .color(if has_custom_name {
                                                                    theme::EMERALD_BRIGHT
                                                                } else {
                                                                    theme::TEXT_SECONDARY
                                                                }),
                                                        );
                                                    }
                                                }

                                                if has_custom_txt {
                                                    Frame::new()
                                                        .fill(theme::CYAN_DIM_BG)
                                                        .stroke(Stroke::new(1.0_f32, theme::CYAN))
                                                        .corner_radius(CornerRadius::same(3))
                                                        .inner_margin(Margin::symmetric(4, 1))
                                                        .show(ui, |ui| {
                                                            ui.label(
                                                                RichText::new("TXT")
                                                                    .monospace()
                                                                    .strong()
                                                                    .size(9.5)
                                                                    .color(theme::CYAN_BRIGHT),
                                                            );
                                                        });
                                                }
                                                if let Some(cnt) = custom_img_count {
                                                    Frame::new()
                                                        .fill(theme::EMERALD_FILL)
                                                        .stroke(Stroke::new(
                                                            1.0_f32,
                                                            theme::EMERALD,
                                                        ))
                                                        .corner_radius(CornerRadius::same(3))
                                                        .inner_margin(Margin::symmetric(4, 1))
                                                        .show(ui, |ui| {
                                                            ui.label(
                                                                RichText::new(format!("IMG ({cnt})"))
                                                                    .monospace()
                                                                    .strong()
                                                                    .size(9.5)
                                                                    .color(theme::EMERALD_BRIGHT),
                                                            );
                                                        });
                                                }

                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        match &status {
                                                            BatchItemStatus::Idle => {}
                                                            BatchItemStatus::Queued => {
                                                                ui.label(
                                                                    RichText::new("Queued")
                                                                        .monospace()
                                                                        .size(11.0)
                                                                        .color(theme::TEXT_MUTED),
                                                                );
                                                            }
                                                            BatchItemStatus::Running {
                                                                progress,
                                                                ..
                                                            } => {
                                                                ui.label(
                                                                    RichText::new(format!(
                                                                        "{:.0}%",
                                                                        progress * 100.0
                                                                    ))
                                                                    .monospace()
                                                                    .strong()
                                                                    .size(11.0)
                                                                    .color(theme::AMBER),
                                                                );
                                                                ui.spinner();
                                                            }
                                                            BatchItemStatus::Done {
                                                                output_path,
                                                                size_bytes,
                                                            } => {
                                                                ui.label(
                                                                    RichText::new(format!(
                                                                        "✓ {}",
                                                                        format_file_size(
                                                                            *size_bytes
                                                                        )
                                                                    ))
                                                                    .monospace()
                                                                    .strong()
                                                                    .size(11.0)
                                                                    .color(theme::EMERALD),
                                                                )
                                                                .on_hover_text(
                                                                    output_path
                                                                        .display()
                                                                        .to_string(),
                                                                );
                                                            }
                                                            BatchItemStatus::Failed(err) => {
                                                                ui.label(
                                                                    RichText::new("✗ Failed")
                                                                        .strong()
                                                                        .size(11.0)
                                                                        .color(theme::CRIMSON),
                                                                )
                                                                .on_hover_text(err);
                                                            }
                                                            BatchItemStatus::Cancelled => {
                                                                ui.label(
                                                                    RichText::new("Cancelled")
                                                                        .size(11.0)
                                                                        .color(theme::TEXT_MUTED),
                                                                );
                                                            }
                                                        }

                                                        if is_seq {
                                                            if ui
                                                                .add_enabled(
                                                                    !running,
                                                                    egui::Button::new(
                                                                        RichText::new("Frames...")
                                                                            .size(10.5)
                                                                            .color(
                                                                                theme::CYAN_BRIGHT,
                                                                            ),
                                                                    )
                                                                    .small(),
                                                                )
                                                                .on_hover_text(
                                                                    "View all frames in this sequence and exclude any unwanted ones",
                                                                )
                                                                .clicked()
                                                            {
                                                                open_frame_manager_for =
                                                                    Some(item_id);
                                                            }
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    ui.add_space(3.0);
                                }
                            });
                    });
                theme::paint_top_glow_line(
                    ui.painter(),
                    outer_resp.response.rect,
                    theme::CYAN,
                    theme::VIOLET,
                );
            });

        if let Some(id) = open_frame_manager_for {
            self.open_sequence_frame_manager(id, ctx);
        }
    }

    fn render_batch_frame_manager(&mut self, ctx: &egui::Context) {
        let Some(item_id) = self.batch_frame_manager_item_id else {
            return;
        };
        let Some(item_idx) = self.batch_items.iter().position(|i| i.id == item_id) else {
            self.close_sequence_frame_manager();
            return;
        };

        let (title, total_frames, frames_snapshot, excluded_snapshot) =
            match &self.batch_items[item_idx].kind {
                BatchItemKind::ImageSequence {
                    frames, excluded, ..
                } => (
                    self.batch_items[item_idx].rel_path.clone(),
                    frames.len(),
                    frames.clone(),
                    excluded.clone(),
                ),
                _ => {
                    self.close_sequence_frame_manager();
                    return;
                }
            };

        let active_count = total_frames
            .saturating_sub(excluded_snapshot.iter().filter(|&&i| i < total_frames).count());
        let running = self.is_batch_running();
        let show_crop = self
            .anim_advanced
            .trim_transparency
            .then(|| {
                self.batch_preview_data
                    .as_ref()
                    .filter(|p| p.item_id == item_id)
                    .and_then(|p| p.trim_bounds)
            })
            .flatten();

        let screen = ctx.screen_rect();
        let default_size = Vec2::new(
            (screen.width() * 0.82).clamp(520.0, 1180.0),
            (screen.height() * 0.78).clamp(380.0, 780.0),
        );

        let mut open = true;
        let mut exclusions_changed = false;
        let mut toggle_indices: Vec<usize> = Vec::new();
        let mut bulk_action: Option<u8> = None; // 1=all, 2=none, 3=invert, 4=every 2nd
        let mut open_lightbox_frame: Option<usize> = None;

        egui::Window::new(format!("Sequence Frames — {title}"))
            .id(Id::new("batch_sequence_frame_manager"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(default_size)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(theme::deck_frame().inner_margin(Margin::same(12)))
            .show(ctx, |ui| {
                // Toolbar
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Included: {active_count} / {total_frames} frames"
                        ))
                        .monospace()
                        .strong()
                        .size(12.0)
                        .color(if active_count == 0 {
                            theme::CRIMSON
                        } else if active_count < total_frames {
                            theme::AMBER
                        } else {
                            theme::EMERALD_BRIGHT
                        }),
                    );

                    ui.separator();

                    ui.add_enabled_ui(!running, |ui| {
                        if ui.small_button("Include All").clicked() {
                            bulk_action = Some(1);
                        }
                        if ui.small_button("Exclude All").clicked() {
                            bulk_action = Some(2);
                        }
                        if ui.small_button("Invert").clicked() {
                            bulk_action = Some(3);
                        }
                        if ui
                            .small_button("Keep Every 2nd")
                            .on_hover_text("Keep odd-numbered frames (#1, #3, #5...) and exclude even ones")
                            .clicked()
                        {
                            bulk_action = Some(4);
                        }
                    });

                    ui.separator();
                    ui.label(
                        RichText::new("Zoom")
                            .size(11.0)
                            .color(theme::TEXT_SECONDARY),
                    );
                    ui.add(
                        egui::Slider::new(&mut self.batch_grid_thumb_size, 84.0..=210.0)
                            .show_value(false),
                    );

                    if self.batch_grid_loader.is_some() {
                        ui.spinner();
                        ui.label(
                            RichText::new(format!(
                                "Loading {}/{total_frames}...",
                                self.batch_grid_thumbs.len()
                            ))
                            .size(10.5)
                            .color(theme::TEXT_MUTED),
                        );
                    }
                });

                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Click any thumbnail to inspect large • Toggle checkboxes (or right-click a frame) to exclude frames from the exported GIF",
                    )
                    .size(11.0)
                    .color(theme::TEXT_SECONDARY),
                );
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                // Responsive scrollable thumbnail grid
                let thumb_dim = self.batch_grid_thumb_size;
                let card_w = thumb_dim + 16.0;
                let cols = ((ui.available_width() / (card_w + 8.0)).floor() as usize).max(1);

                ScrollArea::vertical()
                    .id_salt("batch_frame_manager_grid_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for row_start in (0..total_frames).step_by(cols) {
                            let row_end = (row_start + cols).min(total_frames);
                            ui.horizontal(|ui| {
                                for f_idx in row_start..row_end {
                                    let is_excluded = excluded_snapshot.contains(&f_idx);
                                    let fname = frames_snapshot[f_idx]
                                        .file_name()
                                        .map(|s| s.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| format!("frame_{}", f_idx + 1));

                                    let card_fill = if is_excluded {
                                        Color32::from_rgba_unmultiplied(45, 16, 24, 180)
                                    } else {
                                        theme::BG_WELL
                                    };
                                    let card_stroke = if is_excluded {
                                        theme::CRIMSON
                                    } else {
                                        theme::BORDER_WELL
                                    };

                                    Frame::new()
                                        .fill(card_fill)
                                        .stroke(Stroke::new(1.0_f32, card_stroke))
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(Margin::same(6))
                                        .show(ui, |ui| {
                                            ui.set_width(thumb_dim + 4.0);
                                            ui.vertical(|ui| {
                                                // Clickable thumbnail area
                                                let box_size = Vec2::new(thumb_dim, thumb_dim * 0.78);
                                                let (rect, resp) = ui.allocate_exact_size(
                                                    box_size,
                                                    Sense::click(),
                                                );
                                                let painter = ui.painter();
                                                painter.rect_filled(
                                                    rect,
                                                    CornerRadius::same(3),
                                                    theme::BG_MONITOR,
                                                );

                                                if let Some(tex) =
                                                    self.batch_grid_thumbs.get(&f_idx)
                                                {
                                                    let tsz = tex.size_vec2();
                                                    let s = (rect.width() / tsz.x.max(1.0))
                                                        .min(rect.height() / tsz.y.max(1.0));
                                                    let draw_sz = tsz * s;
                                                    let img_rect = egui::Rect::from_center_size(
                                                        rect.center(),
                                                        draw_sz,
                                                    );
                                                    paint_transparency_checkerboard(
                                                        painter, img_rect, 6.0,
                                                    );
                                                    let tint = if is_excluded {
                                                        Color32::from_rgba_unmultiplied(
                                                            160, 120, 120, 135,
                                                        )
                                                    } else {
                                                        Color32::WHITE
                                                    };
                                                    painter.image(
                                                        tex.id(),
                                                        img_rect,
                                                        egui::Rect::from_min_max(
                                                            egui::pos2(0.0, 0.0),
                                                            egui::pos2(1.0, 1.0),
                                                        ),
                                                        tint,
                                                    );
                                                    if let Some(crop) = show_crop {
                                                        paint_trim_crop_overlay(
                                                            painter, img_rect, crop,
                                                        );
                                                    }
                                                } else {
                                                    painter.text(
                                                        rect.center(),
                                                        Align2::CENTER_CENTER,
                                                        "...",
                                                        egui::FontId::monospace(12.0),
                                                        theme::TEXT_MUTED,
                                                    );
                                                }

                                                if is_excluded {
                                                    painter.rect_filled(
                                                        egui::Rect::from_min_size(
                                                            rect.min + Vec2::new(4.0, 4.0),
                                                            Vec2::new(62.0, 16.0),
                                                        ),
                                                        CornerRadius::same(3),
                                                        Color32::from_rgba_unmultiplied(
                                                            180, 30, 50, 220,
                                                        ),
                                                    );
                                                    painter.text(
                                                        rect.min + Vec2::new(35.0, 12.0),
                                                        Align2::CENTER_CENTER,
                                                        "EXCLUDED",
                                                        egui::FontId::monospace(9.5),
                                                        Color32::WHITE,
                                                    );
                                                } else if resp.hovered() {
                                                    painter.rect_stroke(
                                                        rect,
                                                        CornerRadius::same(3),
                                                        Stroke::new(1.5_f32, theme::CYAN_BRIGHT),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                }

                                                let resp = resp
                                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                    .on_hover_text(
                                                        "Left-click: view large • Right-click: toggle include/exclude",
                                                    );
                                                if resp.clicked() {
                                                    open_lightbox_frame = Some(f_idx);
                                                } else if resp.secondary_clicked() && !running {
                                                    toggle_indices.push(f_idx);
                                                }

                                                ui.add_space(4.0);

                                                // Include checkbox + frame number & filename
                                                let mut included = !is_excluded;
                                                ui.horizontal(|ui| {
                                                    let cb = ui.add_enabled(
                                                        !running,
                                                        egui::Checkbox::without_text(&mut included),
                                                    );
                                                    if cb.changed() {
                                                        toggle_indices.push(f_idx);
                                                    }
                                                    let short_name = truncate_middle(&fname, 16);
                                                    let lbl = RichText::new(format!(
                                                        "#{} {short_name}",
                                                        f_idx + 1
                                                    ))
                                                    .monospace()
                                                    .size(10.0)
                                                    .color(if is_excluded {
                                                        theme::TEXT_MUTED
                                                    } else {
                                                        theme::TEXT_PRIMARY
                                                    });
                                                    let lbl = if is_excluded {
                                                        lbl.strikethrough()
                                                    } else {
                                                        lbl
                                                    };
                                                    ui.label(lbl).on_hover_text(&fname);
                                                });
                                            });
                                        });
                                    ui.add_space(4.0);
                                }
                            });
                            ui.add_space(4.0);
                        }
                    });
            });

        if !toggle_indices.is_empty() || bulk_action.is_some() {
            if let Some(BatchItemKind::ImageSequence {
                frames, excluded, ..
            }) = self.batch_items.get_mut(item_idx).map(|i| &mut i.kind)
            {
                let total = frames.len();
                match bulk_action {
                    Some(1) => excluded.clear(),
                    Some(2) => {
                        excluded.clear();
                        for i in 0..total {
                            excluded.insert(i);
                        }
                    }
                    Some(3) => {
                        let next: std::collections::BTreeSet<usize> =
                            (0..total).filter(|i| !excluded.contains(i)).collect();
                        *excluded = next;
                    }
                    Some(4) => {
                        excluded.clear();
                        for i in (1..total).step_by(2) {
                            excluded.insert(i);
                        }
                    }
                    _ => {}
                }
                for idx in toggle_indices {
                    if !excluded.remove(&idx) {
                        excluded.insert(idx);
                    }
                }
                exclusions_changed = true;
            }
        }

        if exclusions_changed {
            self.invalidate_batch_preview_if(item_id);
        }

        if let Some(f_idx) = open_lightbox_frame {
            self.batch_lightbox = Some(BatchLightboxState::SequenceFrame {
                item_id,
                frame_index: f_idx,
                loaded_frame_index: None,
                texture: None,
            });
        }

        if !open {
            self.close_sequence_frame_manager();
        }
    }

    fn render_batch_lightbox(&mut self, ctx: &egui::Context) {
        if self.batch_lightbox.is_none() {
            return;
        }

        // Escape closes lightbox
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.batch_lightbox = None;
            return;
        }

        let left_pressed = ctx.input(|i| i.key_pressed(Key::ArrowLeft));
        let right_pressed = ctx.input(|i| i.key_pressed(Key::ArrowRight));
        let space_pressed = ctx.input(|i| i.key_pressed(Key::Space));

        let mut close_lightbox = false;
        let mut toggle_seq_frame: Option<(u64, usize)> = None;
        let mut open_all_frames_for: Option<u64> = None;

        // First, if SequenceFrame needs to load high-res texture for current frame_index, do it now
        if let Some(BatchLightboxState::SequenceFrame {
            item_id,
            frame_index,
            loaded_frame_index,
            texture,
        }) = &mut self.batch_lightbox
        {
            if let Some(item) = self.batch_items.iter().find(|i| i.id == *item_id) {
                if let BatchItemKind::ImageSequence { frames, .. } = &item.kind {
                    if frames.is_empty() {
                        close_lightbox = true;
                    } else {
                        if left_pressed && *frame_index > 0 {
                            *frame_index -= 1;
                        }
                        if right_pressed && *frame_index + 1 < frames.len() {
                            *frame_index += 1;
                        }
                        *frame_index = (*frame_index).min(frames.len() - 1);
                        if *loaded_frame_index != Some(*frame_index) {
                            let path = &frames[*frame_index];
                            if let Ok((w, h, rgba)) = load_frame_thumbnail(path, 960) {
                                let img = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                                let tex = ctx.load_texture(
                                    format!("batch_lightbox_seq_{item_id}_{frame_index}"),
                                    img,
                                    TextureOptions::LINEAR,
                                );
                                *texture = Some(tex);
                                *loaded_frame_index = Some(*frame_index);
                            }
                        }
                    }
                } else {
                    close_lightbox = true;
                }
            } else {
                close_lightbox = true;
            }
        } else if let Some(BatchLightboxState::PreviewThumb {
            item_id,
            thumb_index,
        }) = &mut self.batch_lightbox
        {
            let count = self
                .batch_preview_data
                .as_ref()
                .filter(|p| p.item_id == *item_id)
                .map(|p| p.thumbs.len())
                .unwrap_or(0);
            if count == 0 {
                close_lightbox = true;
            } else {
                if left_pressed && *thumb_index > 0 {
                    *thumb_index -= 1;
                }
                if right_pressed && *thumb_index + 1 < count {
                    *thumb_index += 1;
                }
                *thumb_index = (*thumb_index).min(count - 1);
            }
        }

        if close_lightbox {
            self.batch_lightbox = None;
            return;
        }

        let screen = ctx.screen_rect();
        let max_img_w = (screen.width() * 0.72).clamp(320.0, 960.0);
        let max_img_h = (screen.height() * 0.64).clamp(240.0, 680.0);

        let mut open = true;
        let running = self.is_batch_running();
        let trim_on = self.anim_advanced.trim_transparency;

        egui::Window::new("Frame Preview")
            .id(Id::new("batch_frame_lightbox"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .frame(theme::deck_frame().inner_margin(Margin::same(12)))
            .show(ctx, |ui| match &mut self.batch_lightbox {
                Some(BatchLightboxState::PreviewThumb {
                    item_id,
                    thumb_index,
                }) => {
                    let Some(prev) = self
                        .batch_preview_data
                        .as_ref()
                        .filter(|p| p.item_id == *item_id)
                    else {
                        return;
                    };
                    let total = prev.thumbs.len();
                    let cur = (*thumb_index).min(total.saturating_sub(1));
                    let thumb = &prev.thumbs[cur];
                    let show_crop = trim_on.then_some(prev.trim_bounds).flatten();

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}  •  {}  ({} / {})",
                                thumb.label,
                                thumb.subtitle,
                                cur + 1,
                                total
                            ))
                            .monospace()
                            .strong()
                            .size(12.0)
                            .color(theme::CYAN_BRIGHT),
                        );
                        if prev.width > 0 && prev.height > 0 {
                            ui.label(
                                RichText::new(format!("{}×{}", prev.width, prev.height))
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::TEXT_SECONDARY),
                            );
                        }
                        if let Some(crop) = show_crop {
                            ui.label(
                                RichText::new(format!("→ Trim {}×{}", crop.w, crop.h))
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::EMERALD_BRIGHT),
                            );
                        }
                    });
                    ui.add_space(6.0);

                    let tsz = thumb.texture.size_vec2();
                    let scale = (max_img_w / tsz.x.max(1.0))
                        .min(max_img_h / tsz.y.max(1.0))
                        .min(2.0);
                    let disp = tsz * scale;
                    let (rect, _) = ui.allocate_exact_size(disp, Sense::hover());
                    let painter = ui.painter();
                    paint_transparency_checkerboard(painter, rect, 10.0);
                    painter.image(
                        thumb.texture.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    if let Some(crop) = show_crop {
                        paint_trim_crop_overlay(painter, rect, crop);
                    }
                    painter.rect_stroke(
                        rect,
                        CornerRadius::same(3),
                        Stroke::new(1.0_f32, theme::BORDER_DECK),
                        egui::StrokeKind::Inside,
                    );

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(cur > 0, egui::Button::new("◀ Prev"))
                            .clicked()
                        {
                            *thumb_index = cur - 1;
                        }
                        if ui
                            .add_enabled(cur + 1 < total, egui::Button::new("Next ▶"))
                            .clicked()
                        {
                            *thumb_index = cur + 1;
                        }
                        ui.label(
                            RichText::new("←/→ to navigate  •  Esc to close")
                                .size(10.5)
                                .color(theme::TEXT_MUTED),
                        );
                    });
                }
                Some(BatchLightboxState::SequenceFrame {
                    item_id,
                    frame_index,
                    texture,
                    ..
                }) => {
                    let id = *item_id;
                    let Some(item) = self.batch_items.iter().find(|i| i.id == id) else {
                        return;
                    };
                    let BatchItemKind::ImageSequence {
                        frames,
                        excluded,
                        width,
                        height,
                        ..
                    } = &item.kind
                    else {
                        return;
                    };
                    let total = frames.len();
                    let cur = (*frame_index).min(total.saturating_sub(1));
                    let is_excluded = excluded.contains(&cur);
                    let fname = frames[cur]
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let show_crop = trim_on
                        .then(|| {
                            self.batch_preview_data
                                .as_ref()
                                .filter(|p| p.item_id == id)
                                .and_then(|p| p.trim_bounds)
                        })
                        .flatten();

                    if space_pressed && !running {
                        toggle_seq_frame = Some((id, cur));
                    }

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("Frame #{} / {total}  •  {fname}", cur + 1))
                                .monospace()
                                .strong()
                                .size(12.0)
                                .color(theme::CYAN_BRIGHT),
                        );
                        if *width > 0 && *height > 0 {
                            ui.label(
                                RichText::new(format!("{width}×{height}"))
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::TEXT_SECONDARY),
                            );
                        }
                        if let Some(crop) = show_crop {
                            ui.label(
                                RichText::new(format!("→ Trim {}×{}", crop.w, crop.h))
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::EMERALD_BRIGHT),
                            );
                        }
                    });
                    ui.add_space(6.0);

                    if let Some(tex) = texture.as_ref() {
                        let tsz = tex.size_vec2();
                        let scale = (max_img_w / tsz.x.max(1.0))
                            .min(max_img_h / tsz.y.max(1.0))
                            .min(2.0);
                        let disp = tsz * scale;
                        let (rect, _) = ui.allocate_exact_size(disp, Sense::hover());
                        let painter = ui.painter();
                        paint_transparency_checkerboard(painter, rect, 10.0);
                        let tint = if is_excluded {
                            Color32::from_rgba_unmultiplied(180, 130, 130, 165)
                        } else {
                            Color32::WHITE
                        };
                        painter.image(
                            tex.id(),
                            rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            tint,
                        );
                        if let Some(crop) = show_crop {
                            paint_trim_crop_overlay(painter, rect, crop);
                        }
                        painter.rect_stroke(
                            rect,
                            CornerRadius::same(3),
                            Stroke::new(
                                1.5_f32,
                                if is_excluded {
                                    theme::CRIMSON
                                } else {
                                    theme::BORDER_DECK
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        if is_excluded {
                            painter.rect_filled(
                                egui::Rect::from_min_size(
                                    rect.min + Vec2::new(8.0, 8.0),
                                    Vec2::new(92.0, 22.0),
                                ),
                                CornerRadius::same(4),
                                Color32::from_rgba_unmultiplied(180, 30, 50, 230),
                            );
                            painter.text(
                                rect.min + Vec2::new(54.0, 19.0),
                                Align2::CENTER_CENTER,
                                "EXCLUDED",
                                egui::FontId::monospace(11.0),
                                Color32::WHITE,
                            );
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Loading frame...");
                        });
                    }

                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(cur > 0, egui::Button::new("◀ Prev"))
                            .clicked()
                        {
                            *frame_index = cur - 1;
                        }
                        if ui
                            .add_enabled(cur + 1 < total, egui::Button::new("Next ▶"))
                            .clicked()
                        {
                            *frame_index = cur + 1;
                        }

                        ui.separator();

                        let mut included = !is_excluded;
                        if ui
                            .add_enabled(
                                !running,
                                egui::Checkbox::new(&mut included, "Include this frame in export"),
                            )
                            .changed()
                        {
                            toggle_seq_frame = Some((id, cur));
                        }

                        if self.batch_frame_manager_item_id != Some(id) {
                            ui.separator();
                            if ui.button("Open All Frames Grid...").clicked() {
                                open_all_frames_for = Some(id);
                            }
                        }

                        ui.label(
                            RichText::new("←/→ step  •  Space toggle  •  Esc close")
                                .size(10.5)
                                .color(theme::TEXT_MUTED),
                        );
                    });
                }
                None => {}
            });

        if let Some((id, f_idx)) = toggle_seq_frame {
            if let Some(item) = self.batch_items.iter_mut().find(|i| i.id == id) {
                if let BatchItemKind::ImageSequence { excluded, .. } = &mut item.kind {
                    if !excluded.remove(&f_idx) {
                        excluded.insert(f_idx);
                    }
                }
            }
            self.invalidate_batch_preview_if(id);
        }

        if let Some(id) = open_all_frames_for {
            self.open_sequence_frame_manager(id, ctx);
        }

        if !open {
            self.batch_lightbox = None;
        }
    }

    fn render_anim_target_filesize_control(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(
            &mut self.export_web_optimize,
            RichText::new("Target filesize").strong(),
        );
        if self.export_web_optimize {
            ui.add_space(4.0);
            theme::well_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Target size");
                    let mb_ok = self.parsed_target_mb().is_some();
                    let mut edit = egui::TextEdit::singleline(&mut self.export_target_mb_input)
                        .desired_width(58.0)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("8.0");
                    if !mb_ok {
                        edit = edit.text_color(theme::CRIMSON);
                    }
                    ui.add(edit);
                    ui.label("MB");
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    for preset in ["2", "8", "10", "25"] {
                        if ui.small_button(format!("{preset} MB")).clicked() {
                            self.export_target_mb_input = format!("{preset}.0");
                        }
                    }
                });
                ui.add_space(2.0);
                ui.label(
                    RichText::new(
                        "Automatically lowers quality, dimensions, or FPS if output exceeds limit.",
                    )
                    .size(10.5)
                    .color(theme::TEXT_SECONDARY),
                );
            });
        }
    }

    fn render_global_output_dir_window(&mut self, ctx: &egui::Context) {
        if !self.show_output_dir_window {
            return;
        }

        let mut open = true;
        let mut apply_typed = false;
        let mut clear_dir = false;
        let mut quick_save_changed = false;

        egui::Window::new("Global Output Directory")
            .id(Id::new("global_output_dir_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(490.0, 170.0))
            .frame(theme::deck_frame().inner_margin(Margin::same(14)))
            .show(ctx, |ui| {
                ui.set_max_width(462.0);
                ui.label(
                    RichText::new(
                        "Default folder used for exports across Clip Editor, Batch Crawler, and Combine mode.",
                    )
                    .size(11.5)
                    .color(theme::TEXT_SECONDARY),
                );
                ui.add_space(8.0);

                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.global_output_dir_input)
                            .desired_width(360.0)
                            .font(egui::TextStyle::Monospace)
                            .hint_text("Choose or paste an output directory..."),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        apply_typed = true;
                    }
                    if ui
                        .add_enabled(
                            self.global_output_dir_dialog_rx.is_none(),
                            egui::Button::new("Browse...").min_size(Vec2::new(84.0, 26.0)),
                        )
                        .clicked()
                    {
                        self.open_global_output_dir_picker(ctx);
                    }
                });

                ui.add_space(8.0);
                if ui
                    .checkbox(
                        &mut self.quick_save_to_output_dir,
                        "Auto-save directly into Global Output Directory (skip Save As dialog)",
                    )
                    .on_hover_text(
                        "When checked and a Global Output Directory is set, Clip Editor and Combine exports save directly into that folder with automatic non-overwriting filenames.",
                    )
                    .changed()
                {
                    quick_save_changed = true;
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Save Directory").strong().color(Color32::WHITE),
                            )
                            .fill(theme::CYAN_FILL)
                            .stroke(Stroke::new(1.0_f32, theme::CYAN)),
                        )
                        .clicked()
                    {
                        apply_typed = true;
                    }
                    if self.global_output_dir.is_some()
                        && ui.button("Clear (Use Default)").clicked()
                    {
                        clear_dir = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            self.show_output_dir_window = false;
                        }
                    });
                });
            });

        if clear_dir {
            self.apply_global_output_dir(None);
            self.banner = BannerState::Success("Global output directory cleared.".to_string());
        } else if apply_typed {
            let trimmed = self.global_output_dir_input.trim();
            if trimmed.is_empty() {
                self.apply_global_output_dir(None);
            } else {
                let p = crate::loader::normalize_local_path(trimmed);
                let _ = std::fs::create_dir_all(&p);
                self.apply_global_output_dir(Some(p.clone()));
                self.banner = BannerState::Success(format!(
                    "Global output directory set to {}",
                    p.display()
                ));
            }
        } else if quick_save_changed {
            self.persist_global_settings();
        }

        if !open {
            self.show_output_dir_window = false;
        }
    }

    fn tick_combine_preview(&mut self, ctx: &egui::Context) {
        let enabled_items: Vec<&CombineItem> =
            self.combine_items.iter().filter(|i| i.enabled).collect();
        if enabled_items.is_empty() {
            self.combine_preview_tex = None;
            return;
        }

        let speed = self.parsed_speed().unwrap_or(1.0);
        let plan = compute_sync_plan(&self.combine_items, self.combine_sync_mode, speed);
        let any_anim = plan.per_item.iter().any(|p| p.is_animated);

        if self.combine_playing && any_anim {
            let now = Instant::now();
            if let Some(prev) = self.combine_last_tick {
                let dt = now.duration_since(prev).as_secs_f64().min(0.25);
                self.combine_play_clock =
                    (self.combine_play_clock + dt).rem_euclid(plan.output_duration_secs.max(0.05));
            }
            self.combine_last_tick = Some(now);
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        } else {
            self.combine_last_tick = None;
        }

        // Compute render key so we only re-composite when the quantized frame or any transform changes
        let quantized_step = (self.combine_play_clock * 30.0).floor() as u64;
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        mix(quantized_step);
        mix(self.combine_layout as u64);
        mix(self.combine_gap_px as u64);
        mix(self.combine_transparent_bg as u64);
        mix(u32::from_le_bytes([
            self.combine_bg_color[0],
            self.combine_bg_color[1],
            self.combine_bg_color[2],
            0,
        ]) as u64);
        mix((speed * 100.0) as u64);
        mix(match self.combine_sync_mode {
            LoopSyncMode::MatchLongest => 1,
            LoopSyncMode::MatchShortest => 2,
            LoopSyncMode::SmartMultiple => 3,
            LoopSyncMode::MatchItem(i) => 100 + i as u64,
            LoopSyncMode::Manual => 4,
        });
        for item in &self.combine_items {
            mix(item.id);
            mix(item.enabled as u64);
            mix(item.flip_h as u64);
            mix(item.flip_v as u64);
            mix(item.mirror as u64);
            mix((item.manual_speed * 100.0) as u64);
            mix(item.pos_x.to_bits() as u64);
            mix(item.pos_y.to_bits() as u64);
            mix(item.scale.to_bits() as u64);
            mix(item.opacity.to_bits() as u64);
        }

        if self.combine_last_render_key == h && self.combine_preview_tex.is_some() {
            return;
        }
        self.combine_last_render_key = h;

        let mut sampled_refs: Vec<&CombineItem> = Vec::new();
        let mut sampled_frames: Vec<image::RgbaImage> = Vec::new();
        for (idx, item) in self.combine_items.iter().enumerate() {
            if !item.enabled {
                continue;
            }
            let item_t = if plan.per_item[idx].is_animated {
                self.combine_play_clock * plan.per_item[idx].effective_speed
            } else {
                0.0
            };
            if let Some(raw) = item.sample_preview_frame(item_t) {
                let xformed = apply_item_transforms(raw, item.flip_h, item.flip_v, item.mirror);
                sampled_refs.push(item);
                sampled_frames.push(xformed);
            }
        }

        let bg_rgba = if self.combine_transparent_bg {
            [0, 0, 0, 0]
        } else {
            [
                self.combine_bg_color[0],
                self.combine_bg_color[1],
                self.combine_bg_color[2],
                255,
            ]
        };

        if let Some(comp) = composite_combine_frame(
            &sampled_refs,
            &sampled_frames,
            self.combine_layout,
            self.combine_layout_opts,
            self.combine_gap_px,
            bg_rgba,
        ) {
            let w = comp.width() as usize;
            let h = comp.height() as usize;
            let color_img = ColorImage::from_rgba_unmultiplied([w, h], comp.as_raw());
            match &mut self.combine_preview_tex {
                Some(tex) => tex.set(color_img, TextureOptions::LINEAR),
                None => {
                    self.combine_preview_tex = Some(ctx.load_texture(
                        "combine_live_preview",
                        color_img,
                        TextureOptions::LINEAR,
                    ));
                }
            }
        }
    }

    fn render_combine_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("combine_export_panel")
            .resizable(true)
            .default_width(328.0)
            .min_width(292.0)
            .max_width(440.0)
            .frame(
                Frame::new()
                    .fill(theme::BG_VOID)
                    .inner_margin(Margin {
                        left: 0,
                        right: 14,
                        top: 0,
                        bottom: 12,
                    }),
            )
            .show(ctx, |ui| {
                let panel_resp = theme::deck_frame()
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            let exporting = self.is_exporting();

                            ui.label(theme::section_heading("LAYOUT & LOOP SYNC"));
                            ui.add_space(6.0);

                            ui.add_enabled_ui(!exporting, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Layout"));
                                    egui::ComboBox::from_id_salt("combine_layout_combo")
                                        .width(ui.available_width())
                                        .selected_text(self.combine_layout.label())
                                        .show_ui(ui, |ui| {
                                            for lay in CombineLayout::ALL {
                                                ui.selectable_value(
                                                    &mut self.combine_layout,
                                                    lay,
                                                    lay.label(),
                                                );
                                            }
                                        });
                                });

                                if matches!(
                                    self.combine_layout,
                                    CombineLayout::SideBySide
                                        | CombineLayout::StackedVertical
                                        | CombineLayout::Grid
                                ) {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 20.0], egui::Label::new("Gap"));
                                        ui.add(
                                            egui::Slider::new(&mut self.combine_gap_px, 0..=40)
                                                .suffix(" px"),
                                        );
                                    });
                                }

                                if self.combine_layout == CombineLayout::Grid {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 20.0], egui::Label::new("Columns"));
                                        ui.add(
                                            egui::DragValue::new(
                                                &mut self.combine_layout_opts.grid_columns,
                                            )
                                            .range(0..=12),
                                        )
                                        .on_hover_text("0 = Auto square grid, or set exact column count");
                                        if self.combine_layout_opts.grid_columns == 0 {
                                            ui.label(
                                                RichText::new("(Auto)")
                                                    .size(10.5)
                                                    .color(theme::TEXT_MUTED),
                                            );
                                        }
                                    });
                                }

                                if self.combine_layout == CombineLayout::Freeform {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 20.0], egui::Label::new("Canvas"));
                                        ui.add(
                                            egui::DragValue::new(
                                                &mut self.combine_layout_opts.canvas_width,
                                            )
                                            .range(64..=4096)
                                            .speed(8)
                                            .suffix("w"),
                                        );
                                        ui.label("×");
                                        ui.add(
                                            egui::DragValue::new(
                                                &mut self.combine_layout_opts.canvas_height,
                                            )
                                            .range(64..=4096)
                                            .speed(8)
                                            .suffix("h"),
                                        );
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        if let Some(first) = self.combine_items.first() {
                                            if ui
                                                .small_button("Match #1")
                                                .on_hover_text("Match canvas dimensions to Item #1")
                                                .clicked()
                                            {
                                                self.combine_layout_opts.canvas_width =
                                                    first.src_width.clamp(64, 4096);
                                                self.combine_layout_opts.canvas_height =
                                                    first.src_height.clamp(64, 4096);
                                            }
                                        }
                                        for (lbl, cw, ch) in [
                                            ("512²", 512, 512),
                                            ("800×600", 800, 600),
                                            ("1280×720", 1280, 720),
                                            ("1080²", 1080, 1080),
                                        ] {
                                            if ui.small_button(lbl).clicked() {
                                                self.combine_layout_opts.canvas_width = cw;
                                                self.combine_layout_opts.canvas_height = ch;
                                            }
                                        }
                                    });
                                }

                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.checkbox(
                                        &mut self.combine_transparent_bg,
                                        "Transparent background",
                                    );
                                    if !self.combine_transparent_bg {
                                        ui.color_edit_button_srgb(&mut self.combine_bg_color);
                                    }
                                });

                                ui.add_space(6.0);

                                // Loop Sync selector
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Loop Sync"));
                                    egui::ComboBox::from_id_salt("combine_sync_combo")
                                        .width(ui.available_width())
                                        .selected_text(self.combine_sync_mode.label())
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut self.combine_sync_mode,
                                                LoopSyncMode::MatchLongest,
                                                LoopSyncMode::MatchLongest.label(),
                                            );
                                            ui.selectable_value(
                                                &mut self.combine_sync_mode,
                                                LoopSyncMode::MatchShortest,
                                                LoopSyncMode::MatchShortest.label(),
                                            );
                                            ui.selectable_value(
                                                &mut self.combine_sync_mode,
                                                LoopSyncMode::SmartMultiple,
                                                LoopSyncMode::SmartMultiple.label(),
                                            );
                                            for idx in 0..self.combine_items.len() {
                                                if self.combine_items[idx].is_animated {
                                                    let name = truncate_middle(
                                                        &self.combine_items[idx].name,
                                                        14,
                                                    );
                                                    ui.selectable_value(
                                                        &mut self.combine_sync_mode,
                                                        LoopSyncMode::MatchItem(idx),
                                                        format!("Match #{}: {name}", idx + 1),
                                                    );
                                                }
                                            }
                                            ui.selectable_value(
                                                &mut self.combine_sync_mode,
                                                LoopSyncMode::Manual,
                                                LoopSyncMode::Manual.label(),
                                            );
                                        });
                                });

                                // Live loop-sync summary badge
                                if !self.combine_items.is_empty() {
                                    let speed = self.parsed_speed().unwrap_or(1.0);
                                    let plan = compute_sync_plan(
                                        &self.combine_items,
                                        self.combine_sync_mode,
                                        speed,
                                    );
                                    ui.add_space(4.0);
                                    theme::telemetry_badge_frame().show(ui, |ui| {
                                        let mut parts = vec![format!(
                                            "Loop: {:.2}s",
                                            plan.output_duration_secs
                                        )];
                                        for (i, info) in plan.per_item.iter().enumerate() {
                                            if self.combine_items[i].enabled && info.is_animated {
                                                parts.push(format!(
                                                    "#{}: {:.2}× ({}×)",
                                                    i + 1,
                                                    info.effective_speed,
                                                    info.loop_count
                                                ));
                                            }
                                        }
                                        ui.label(
                                            RichText::new(parts.join("  •  "))
                                                .monospace()
                                                .size(10.5)
                                                .color(theme::CYAN_BRIGHT),
                                        );
                                    });
                                }
                            });

                            ui.add_space(10.0);
                            ui.separator();
                            ui.add_space(6.0);

                            ui.label(theme::section_heading("OUTPUT SETTINGS"));
                            ui.add_space(6.0);

                            ui.add_enabled_ui(!exporting, |ui| {
                                // Output filename
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Filename"));
                                    let w = (ui.available_width() - 38.0).max(90.0);
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.combine_output_name)
                                            .desired_width(w)
                                            .font(egui::TextStyle::Monospace)
                                            .hint_text("combined"),
                                    );
                                    ui.label(
                                        RichText::new(format!(".{}", self.anim_format.extension()))
                                            .monospace()
                                            .size(11.0)
                                            .color(theme::TEXT_MUTED),
                                    );
                                });

                                ui.add_space(6.0);

                                // Full shared animated export controls (GIF/WebP/AVIF/APNG, Quality, FPS, Loop, Ping-Pong, Trim Transparency, Advanced)
                                self.render_anim_export_controls(ui);

                                ui.add_space(6.0);

                                // Master speed
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Speed"));
                                    let speed_ok = self.parsed_speed().is_some();
                                    let mut edit =
                                        egui::TextEdit::singleline(&mut self.export_speed_input)
                                            .desired_width(58.0)
                                            .font(egui::TextStyle::Monospace)
                                            .hint_text("1.0");
                                    if !speed_ok {
                                        edit = edit.text_color(theme::CRIMSON);
                                    }
                                    ui.add(edit);
                                    ui.label("x");
                                    for preset in ["0.5", "1.0", "1.5", "2.0"] {
                                        if ui.small_button(format!("{preset}x")).clicked() {
                                            self.export_speed_input = preset.to_string();
                                        }
                                    }
                                });

                                ui.add_space(6.0);

                                // Resolution preset
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Resolution"));
                                    egui::ComboBox::from_id_salt("combine_res_combo")
                                        .width(ui.available_width())
                                        .selected_text(self.export_resolution.label())
                                        .show_ui(ui, |ui| {
                                            for res in ResolutionPreset::ALL {
                                                ui.selectable_value(
                                                    &mut self.export_resolution,
                                                    res,
                                                    res.label(),
                                                );
                                            }
                                        });
                                });

                                if self.export_resolution == ResolutionPreset::Custom {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 22.0], egui::Label::new(""));
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.export_custom_w_input,
                                            )
                                            .desired_width(64.0)
                                            .hint_text("W (auto)"),
                                        );
                                        ui.label("×");
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.export_custom_h_input,
                                            )
                                            .desired_width(64.0)
                                            .hint_text("H (auto)"),
                                        );
                                    });
                                }

                                ui.add_space(8.0);
                                self.render_anim_target_filesize_control(ui);
                            });

                            ui.add_space(12.0);
                            ui.separator();
                            ui.add_space(10.0);

                            // Export progress / action button
                            if let Some(status) = &self.export_status {
                                ui.label(
                                    RichText::new(&status.message)
                                        .strong()
                                        .size(12.0)
                                        .color(theme::CYAN_BRIGHT),
                                );
                                ui.add_space(4.0);
                                ui.add(
                                    ProgressBar::new(status.progress)
                                        .fill(theme::CYAN)
                                        .desired_width(ui.available_width())
                                        .desired_height(12.0),
                                );
                                ui.add_space(8.0);
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Cancel Export")
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(theme::CRIMSON_FILL)
                                        .stroke(Stroke::new(1.0_f32, theme::CRIMSON))
                                        .min_size(Vec2::new(ui.available_width(), 34.0)),
                                    )
                                    .clicked()
                                {
                                    self.cancel_export();
                                }
                            } else {
                                let enabled_cnt =
                                    self.combine_items.iter().filter(|i| i.enabled).count();
                                let can_export = enabled_cnt > 0
                                    && self.parsed_speed().is_some()
                                    && (!self.export_web_optimize
                                        || self.parsed_target_mb().is_some())
                                    && self.anim_format.is_available(&self.available_encoders)
                                    && self.combine_save_dialog_rx.is_none();

                                let btn_lbl = format!(
                                    "Export Combined {}...",
                                    self.anim_format.short_name()
                                );
                                if ui
                                    .add_enabled(
                                        can_export,
                                        egui::Button::new(
                                            RichText::new(btn_lbl)
                                                .strong()
                                                .size(13.5)
                                                .color(Color32::WHITE),
                                        )
                                        .fill(theme::CYAN_FILL)
                                        .stroke(Stroke::new(1.2_f32, theme::CYAN))
                                        .min_size(Vec2::new(ui.available_width(), 36.0)),
                                    )
                                    .clicked()
                                {
                                    self.trigger_combine_export(ctx);
                                }
                            }
                        });
                    });
                theme::paint_top_glow_line(
                    ui.painter(),
                    panel_resp.response.rect,
                    theme::CYAN,
                    theme::VIOLET,
                );
            });
    }

    fn render_combine_items_panel(&mut self, ctx: &egui::Context) {
        if self.combine_items.is_empty() {
            return;
        }

        let exporting = self.is_exporting();
        let speed = self.parsed_speed().unwrap_or(1.0);
        let plan = compute_sync_plan(&self.combine_items, self.combine_sync_mode, speed);
        let mut move_up: Option<usize> = None;
        let mut move_down: Option<usize> = None;
        let mut remove_idx: Option<usize> = None;
        let len = self.combine_items.len();

        egui::TopBottomPanel::bottom("combine_items_panel")
            .resizable(true)
            .default_height(215.0)
            .min_height(150.0)
            .max_height(360.0)
            .frame(
                Frame::new()
                    .fill(theme::BG_VOID)
                    .inner_margin(Margin {
                        left: 14,
                        right: 10,
                        top: 0,
                        bottom: 12,
                    }),
            )
            .show(ctx, |ui| {
                let resp = theme::deck_frame()
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(theme::section_heading("LAYERS / ITEMS (FLIP, MIRROR & SYNC)"));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(match self.combine_layout {
                                        CombineLayout::SideBySide => "Order: Left → Right",
                                        CombineLayout::StackedVertical => "Order: Top → Bottom",
                                        CombineLayout::Grid => {
                                            "Order: Grid (Left → Right, Top → Bottom)"
                                        }
                                        CombineLayout::Freeform => {
                                            "Order: Bottom → Top (drag layers in preview, Ctrl+wheel to resize)"
                                        }
                                    })
                                    .size(11.0)
                                    .color(theme::TEXT_SECONDARY),
                                );
                            });
                        });
                        ui.add_space(4.0);

                        ScrollArea::vertical()
                            .id_salt("combine_items_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for idx in 0..len {
                                    let id = self.combine_items[idx].id;
                                    let is_sel = self.combine_selected_id == Some(id);
                                    let sync_info = &plan.per_item[idx];

                                    Frame::new()
                                        .fill(if is_sel {
                                            theme::CYAN_DIM_BG
                                        } else {
                                            theme::BG_WELL
                                        })
                                        .stroke(Stroke::new(
                                            1.0_f32,
                                            if is_sel {
                                                theme::CYAN
                                            } else {
                                                theme::BORDER_WELL
                                            },
                                        ))
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(Margin::symmetric(8, 5))
                                        .show(ui, |ui| {
                                            ui.add_enabled_ui(!exporting, |ui| {
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.checkbox(
                                                        &mut self.combine_items[idx].enabled,
                                                        "",
                                                    );

                                                    // Index badge
                                                    Frame::new()
                                                        .fill(theme::VIOLET_DIM_BG)
                                                        .stroke(Stroke::new(1.0_f32, theme::VIOLET))
                                                        .corner_radius(CornerRadius::same(3))
                                                        .inner_margin(Margin::symmetric(5, 1))
                                                        .show(ui, |ui| {
                                                            ui.label(
                                                                RichText::new(format!("#{}", idx + 1))
                                                                    .monospace()
                                                                    .strong()
                                                                    .size(10.5)
                                                                    .color(theme::CYAN_BRIGHT),
                                                            );
                                                        });

                                                    if ui
                                                        .selectable_label(
                                                            is_sel,
                                                            RichText::new(truncate_middle(
                                                                &self.combine_items[idx].name,
                                                                20,
                                                            ))
                                                            .strong()
                                                            .size(12.0),
                                                        )
                                                        .on_hover_text(
                                                            self.combine_items[idx]
                                                                .path
                                                                .display()
                                                                .to_string(),
                                                        )
                                                        .clicked()
                                                    {
                                                        self.combine_selected_id = Some(id);
                                                    }

                                                    // Metadata + live synced speed badge
                                                    let meta = if self.combine_items[idx].is_animated {
                                                        format!(
                                                            "{}×{} • {:.2}s → {:.2}× ({} loop{})",
                                                            self.combine_items[idx].src_width,
                                                            self.combine_items[idx].src_height,
                                                            self.combine_items[idx].duration_secs,
                                                            sync_info.effective_speed,
                                                            sync_info.loop_count,
                                                            if sync_info.loop_count == 1 {
                                                                ""
                                                            } else {
                                                                "s"
                                                            }
                                                        )
                                                    } else {
                                                        format!(
                                                            "{}×{} • Static Image",
                                                            self.combine_items[idx].src_width,
                                                            self.combine_items[idx].src_height,
                                                        )
                                                    };
                                                    ui.label(
                                                        RichText::new(meta)
                                                            .monospace()
                                                            .size(10.5)
                                                            .color(theme::CYAN_BRIGHT),
                                                    );

                                                    ui.separator();

                                                    // Flip H / Flip V / Mirror right on the row!
                                                    let fh = &mut self.combine_items[idx].flip_h;
                                                    if ui
                                                        .selectable_label(*fh, "Flip H")
                                                        .on_hover_text("Flip horizontally (left ↔ right)")
                                                        .clicked()
                                                    {
                                                        *fh = !*fh;
                                                    }
                                                    let fv = &mut self.combine_items[idx].flip_v;
                                                    if ui
                                                        .selectable_label(*fv, "Flip V")
                                                        .on_hover_text("Flip vertically (top ↔ bottom)")
                                                        .clicked()
                                                    {
                                                        *fv = !*fv;
                                                    }

                                                    egui::ComboBox::from_id_salt(("combine_mirror", id))
                                                        .width(106.0)
                                                        .selected_text(
                                                            self.combine_items[idx].mirror.label(),
                                                        )
                                                        .show_ui(ui, |ui| {
                                                            for m in MirrorMode::ALL {
                                                                ui.selectable_value(
                                                                    &mut self.combine_items[idx]
                                                                        .mirror,
                                                                    m,
                                                                    m.label(),
                                                                );
                                                            }
                                                        });

                                                    if self.combine_sync_mode == LoopSyncMode::Manual
                                                        && self.combine_items[idx].is_animated
                                                    {
                                                        ui.label("Speed");
                                                        ui.add(
                                                            egui::DragValue::new(
                                                                &mut self.combine_items[idx]
                                                                    .manual_speed,
                                                            )
                                                            .range(0.1..=16.0)
                                                            .speed(0.05)
                                                            .fixed_decimals(2)
                                                            .suffix("×"),
                                                        );
                                                    }

                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            if ui
                                                                .small_button("×")
                                                                .on_hover_text("Remove item")
                                                                .clicked()
                                                            {
                                                                remove_idx = Some(idx);
                                                            }
                                                            if ui
                                                                .add_enabled(
                                                                    idx + 1 < len,
                                                                    egui::Button::new("▼").small(),
                                                                )
                                                                .on_hover_text("Move down / right / forward")
                                                                .clicked()
                                                            {
                                                                move_down = Some(idx);
                                                            }
                                                            if ui
                                                                .add_enabled(
                                                                    idx > 0,
                                                                    egui::Button::new("▲").small(),
                                                                )
                                                                .on_hover_text("Move up / left / back")
                                                                .clicked()
                                                            {
                                                                move_up = Some(idx);
                                                            }
                                                        },
                                                    );
                                                });

                                                // Extra positioning / scale / opacity row in OverlayOnTop / Freeform Canvas layout
                                                if self.combine_layout.supports_free_drag()
                                                    && is_sel
                                                {
                                                    ui.add_space(4.0);
                                                    ui.horizontal_wrapped(|ui| {
                                                        ui.label("Scale");
                                                        let mut sc =
                                                            self.combine_items[idx].scale * 100.0;
                                                        if ui
                                                            .add(
                                                                egui::DragValue::new(&mut sc)
                                                                    .range(5.0..=300.0)
                                                                    .speed(1.0)
                                                                    .fixed_decimals(0)
                                                                    .suffix("%"),
                                                            )
                                                            .changed()
                                                        {
                                                            self.combine_items[idx].scale =
                                                                (sc / 100.0).clamp(0.05, 3.0);
                                                        }

                                                        ui.label("Opacity");
                                                        let mut op =
                                                            self.combine_items[idx].opacity * 100.0;
                                                        if ui
                                                            .add(
                                                                egui::DragValue::new(&mut op)
                                                                    .range(0.0..=100.0)
                                                                    .speed(1.0)
                                                                    .fixed_decimals(0)
                                                                    .suffix("%"),
                                                            )
                                                            .changed()
                                                        {
                                                            self.combine_items[idx].opacity =
                                                                (op / 100.0).clamp(0.0, 1.0);
                                                        }

                                                        ui.label("X");
                                                        let mut px =
                                                            self.combine_items[idx].pos_x * 100.0;
                                                        if ui
                                                            .add(
                                                                egui::DragValue::new(&mut px)
                                                                    .range(-25.0..=125.0)
                                                                    .speed(0.5)
                                                                    .fixed_decimals(0)
                                                                    .suffix("%"),
                                                            )
                                                            .changed()
                                                        {
                                                            self.combine_items[idx].pos_x =
                                                                (px / 100.0).clamp(-0.25, 1.25);
                                                        }

                                                        ui.label("Y");
                                                        let mut py =
                                                            self.combine_items[idx].pos_y * 100.0;
                                                        if ui
                                                            .add(
                                                                egui::DragValue::new(&mut py)
                                                                    .range(-25.0..=125.0)
                                                                    .speed(0.5)
                                                                    .fixed_decimals(0)
                                                                    .suffix("%"),
                                                            )
                                                            .changed()
                                                        {
                                                            self.combine_items[idx].pos_y =
                                                                (py / 100.0).clamp(-0.25, 1.25);
                                                        }

                                                        if ui.small_button("Center").clicked() {
                                                            self.combine_items[idx].pos_x = 0.5;
                                                            self.combine_items[idx].pos_y = 0.5;
                                                        }
                                                        if ui.small_button("Reset 100%").clicked() {
                                                            self.combine_items[idx].scale = 1.0;
                                                            self.combine_items[idx].opacity = 1.0;
                                                        }
                                                    });
                                                }
                                            });
                                        });
                                    ui.add_space(3.0);
                                }
                            });
                    });
                theme::paint_top_glow_line(
                    ui.painter(),
                    resp.response.rect,
                    theme::CYAN,
                    theme::VIOLET,
                );
            });

        if let Some(i) = move_up {
            if i > 0 {
                self.combine_items.swap(i, i - 1);
                self.combine_last_render_key = 0;
            }
        }
        if let Some(i) = move_down {
            if i + 1 < self.combine_items.len() {
                self.combine_items.swap(i, i + 1);
                self.combine_last_render_key = 0;
            }
        }
        if let Some(i) = remove_idx {
            let removed = self.combine_items.remove(i);
            if self.combine_selected_id == Some(removed.id) {
                self.combine_selected_id = self.combine_items.last().map(|it| it.id);
            }
            if let LoopSyncMode::MatchItem(ref_idx) = self.combine_sync_mode {
                if ref_idx >= self.combine_items.len() {
                    self.combine_sync_mode = LoopSyncMode::MatchLongest;
                }
            }
            self.combine_last_render_key = 0;
        }
    }

    fn render_combine_viewport(&mut self, ctx: &egui::Context) {
        let has_items = !self.combine_items.is_empty();
        let speed = self.parsed_speed().unwrap_or(1.0);
        let plan = compute_sync_plan(&self.combine_items, self.combine_sync_mode, speed);
        let loop_dur = plan.output_duration_secs.max(0.05);

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::BG_VOID)
                    .inner_margin(Margin {
                        left: 14,
                        right: 10,
                        top: 0,
                        bottom: if has_items { 8 } else { 12 },
                    }),
            )
            .show(ctx, |ui| {
                let outer_resp = theme::deck_frame()
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        if !has_items {
                            let avail = ui.available_rect_before_wrap();
                            let painter = ui.painter();
                            theme::paint_hud_brackets(
                                painter,
                                avail,
                                14.0,
                                Color32::from_rgba_unmultiplied(0, 216, 255, 80),
                            );
                            painter.text(
                                avail.center() - Vec2::new(0.0, 22.0),
                                Align2::CENTER_CENTER,
                                "Combine Images & GIFs",
                                egui::FontId::monospace(20.0),
                                theme::CYAN_BRIGHT,
                            );
                            painter.text(
                                avail.center() + Vec2::new(0.0, 6.0),
                                Align2::CENTER_CENTER,
                                "Click '+ Add Images / GIFs...' above or drag & drop 2+ files here.",
                                egui::FontId::proportional(13.0),
                                theme::TEXT_PRIMARY,
                            );
                            painter.text(
                                avail.center() + Vec2::new(0.0, 28.0),
                                Align2::CENTER_CENTER,
                                "Place Side by Side, Stacked Top/Bottom, or On Top of each other • Flip / Mirror • Auto-sync loop speeds!",
                                egui::FontId::proportional(12.0),
                                theme::TEXT_SECONDARY,
                            );
                            return;
                        }

                        // Reserve compact playback strip at the bottom of the viewport
                        let ctrl_h = 30.0;
                        let canvas_h = (ui.available_height() - ctrl_h - 6.0).max(120.0);
                        let (canvas_area, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), canvas_h),
                            Sense::hover(),
                        );

                        if let Some(tex) = &self.combine_preview_tex {
                            let tsz = tex.size_vec2();
                            let scale = ((canvas_area.width() - 12.0) / tsz.x.max(1.0))
                                .min((canvas_area.height() - 12.0) / tsz.y.max(1.0))
                                .min(3.0);
                            let disp = tsz * scale;
                            let img_rect = egui::Rect::from_center_size(canvas_area.center(), disp);
                            let painter = ui.painter();
                            paint_transparency_checkerboard(painter, img_rect, 10.0);
                            painter.image(
                                tex.id(),
                                img_rect,
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                ),
                                Color32::WHITE,
                            );
                            painter.rect_stroke(
                                img_rect,
                                CornerRadius::same(2),
                                Stroke::new(1.0_f32, theme::BORDER_DECK),
                                egui::StrokeKind::Inside,
                            );

                            // Interactive drag-to-position & Ctrl+scroll resize in OverlayOnTop / Freeform Canvas!
                            if self.combine_layout.supports_free_drag() && !self.is_exporting() {
                                let drag_resp = ui.interact(
                                    img_rect,
                                    Id::new("combine_overlay_drag_area"),
                                    Sense::click_and_drag(),
                                );
                                if drag_resp.hovered()
                                    && ctx.input(|i| i.modifiers.ctrl || i.modifiers.command)
                                {
                                    let sy = ctx.input(|i| i.raw_scroll_delta.y);
                                    if sy.abs() > 0.5 {
                                        let factor = if sy > 0.0 { 1.08_f32 } else { 1.0 / 1.08_f32 };
                                        let tid = self.combine_selected_id.or_else(|| {
                                            self.combine_items
                                                .iter()
                                                .rev()
                                                .find(|it| it.enabled)
                                                .map(|it| it.id)
                                        });
                                        if let Some(tid) = tid {
                                            if let Some(it) = self
                                                .combine_items
                                                .iter_mut()
                                                .find(|i| i.id == tid)
                                            {
                                                it.scale = (it.scale * factor).clamp(0.05, 4.0);
                                            }
                                        }
                                    }
                                }
                                if drag_resp.drag_started() {
                                    self.combine_dragging_id = None;
                                    if let Some(pos) = ctx.input(|i| {
                                        i.pointer
                                            .press_origin()
                                            .or_else(|| i.pointer.interact_pos())
                                    }) {
                                        // Drag the selected item (or top-most enabled item)
                                        let target_id = self
                                            .combine_selected_id
                                            .filter(|sid| {
                                                self.combine_items
                                                    .iter()
                                                    .any(|it| it.id == *sid && it.enabled)
                                            })
                                            .or_else(|| {
                                                self.combine_items
                                                    .iter()
                                                    .rev()
                                                    .find(|it| it.enabled)
                                                    .map(|it| it.id)
                                            });
                                        if let Some(tid) = target_id {
                                            if let Some(it) =
                                                self.combine_items.iter().find(|i| i.id == tid)
                                            {
                                                let nx = (pos.x - img_rect.left())
                                                    / img_rect.width().max(1.0);
                                                let ny = (pos.y - img_rect.top())
                                                    / img_rect.height().max(1.0);
                                                self.combine_dragging_id = Some(tid);
                                                self.combine_selected_id = Some(tid);
                                                self.combine_drag_offset =
                                                    (nx - it.pos_x, ny - it.pos_y);
                                            }
                                        }
                                    }
                                }
                                if drag_resp.dragged() {
                                    if let (Some(tid), Some(pos)) = (
                                        self.combine_dragging_id,
                                        ctx.input(|i| i.pointer.interact_pos()),
                                    ) {
                                        let nx = (pos.x - img_rect.left())
                                            / img_rect.width().max(1.0);
                                        let ny = (pos.y - img_rect.top())
                                            / img_rect.height().max(1.0);
                                        let (ox, oy) = self.combine_drag_offset;
                                        if let Some(it) =
                                            self.combine_items.iter_mut().find(|i| i.id == tid)
                                        {
                                            it.pos_x = (nx - ox).clamp(-0.25, 1.25);
                                            it.pos_y = (ny - oy).clamp(-0.25, 1.25);
                                            self.combine_last_render_key = 0;
                                        }
                                    }
                                }
                                if drag_resp.drag_stopped() {
                                    self.combine_dragging_id = None;
                                }
                            }
                        }

                        ui.add_space(6.0);

                        // Compact loop playback bar
                        ui.horizontal(|ui| {
                            let play_lbl = if self.combine_playing { "Pause" } else { "Play" };
                            if ui
                                .add(egui::Button::new(play_lbl).min_size(Vec2::new(58.0, 24.0)))
                                .clicked()
                            {
                                self.combine_playing = !self.combine_playing;
                                if self.combine_playing {
                                    self.combine_last_tick = Some(Instant::now());
                                }
                            }
                            ui.label(
                                RichText::new(format!(
                                    "{:.2}s / {:.2}s",
                                    self.combine_play_clock, loop_dur
                                ))
                                .monospace()
                                .size(11.0)
                                .color(theme::CYAN_BRIGHT),
                            );
                            let sw = (ui.available_width() - 12.0).max(80.0);
                            ui.spacing_mut().slider_width = sw;
                            let mut pos = self.combine_play_clock.clamp(0.0, loop_dur);
                            if ui
                                .add(egui::Slider::new(&mut pos, 0.0..=loop_dur).show_value(false))
                                .changed()
                            {
                                self.combine_play_clock = pos;
                                self.combine_last_render_key = 0;
                            }
                        });
                    });
                theme::paint_top_glow_line(
                    ui.painter(),
                    outer_resp.response.rect,
                    theme::CYAN,
                    theme::VIOLET,
                );
            });
    }
}

impl eframe::App for ClipatronApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_tasks(ctx);
        self.handle_shortcuts_and_drops(ctx);

        self.render_top_panel(ctx);

        match self.app_mode {
            AppMode::SingleClip => {
                self.player.tick(ctx);
                // Auto-pause cleanly at Clip Finish instead of continuing past the end of the clip
                if self.player.is_playing()
                    && !self.scrubbing
                    && self.trim_end_secs > self.trim_start_secs + 0.02
                    && self.player.position_secs() >= self.trim_end_secs - 0.015
                {
                    self.player.pause();
                    let clamped_end = self.trim_end_secs.clamp(0.0, self.player.duration_secs());
                    if (self.player.position_secs() - clamped_end).abs() > 0.02 {
                        self.player.seek_to(clamped_end, ctx);
                    }
                }
                self.render_bottom_panel(ctx);
                self.render_export_panel(ctx);
                self.refresh_caption_preview(ctx);
                self.render_viewport(ctx);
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

        self.render_global_output_dir_window(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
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

fn paint_transparency_checkerboard(painter: &egui::Painter, rect: egui::Rect, cell: f32) {
    let dark = Color32::from_rgb(20, 24, 34);
    let light = Color32::from_rgb(36, 42, 56);
    painter.rect_filled(rect, CornerRadius::ZERO, dark);
    let cols = (rect.width() / cell).ceil() as usize;
    let rows = (rect.height() / cell).ceil() as usize;
    for r in 0..rows {
        for c in 0..cols {
            if (r + c) % 2 == 1 {
                let x0 = rect.min.x + c as f32 * cell;
                let y0 = rect.min.y + r as f32 * cell;
                let x1 = (x0 + cell).min(rect.max.x);
                let y1 = (y0 + cell).min(rect.max.y);
                painter.rect_filled(
                    egui::Rect::from_min_max(egui::pos2(x0, y0), egui::pos2(x1, y1)),
                    CornerRadius::ZERO,
                    light,
                );
            }
        }
    }
}

fn paint_trim_crop_overlay(painter: &egui::Painter, img_rect: egui::Rect, crop: AlphaCropBox) {
    if crop.src_w == 0 || crop.src_h == 0 || !crop.is_trimmed() {
        return;
    }
    let sx = img_rect.width() / crop.src_w as f32;
    let sy = img_rect.height() / crop.src_h as f32;
    let crop_rect = egui::Rect::from_min_size(
        egui::pos2(
            img_rect.min.x + crop.x as f32 * sx,
            img_rect.min.y + crop.y as f32 * sy,
        ),
        Vec2::new(crop.w as f32 * sx, crop.h as f32 * sy),
    );
    painter.rect_stroke(
        crop_rect,
        CornerRadius::ZERO,
        Stroke::new(1.5_f32, theme::EMERALD_BRIGHT),
        egui::StrokeKind::Inside,
    );
}

fn unique_path_in_dir(dir: &Path, filename: &str) -> PathBuf {
    let base = dir.join(filename);
    if !base.exists() {
        return base;
    }
    let stem = base
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "output".to_string());
    let ext = base
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    for n in 1..=9999 {
        let candidate = if ext.is_empty() {
            dir.join(format!("{stem}_{n}"))
        } else {
            dir.join(format!("{stem}_{n}.{ext}"))
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    base
}

fn nice_timeline_step(view_dur: f64, width_px: f32) -> f64 {
    let target_ticks = (width_px / 82.0).clamp(3.0, 20.0) as f64;
    let raw = (view_dur / target_ticks).max(0.01);
    const CANDIDATES: &[f64] = &[
        0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1200.0,
        1800.0, 3600.0,
    ];
    for &c in CANDIDATES {
        if c >= raw {
            return c;
        }
    }
    3600.0
}

fn truncate_middle(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars || max_chars < 6 {
        return s.to_string();
    }
    let keep_head = (max_chars - 1) / 2;
    let keep_tail = max_chars - 1 - keep_head;
    let head: String = s.chars().take(keep_head).collect();
    let tail: String = s.chars().skip(count - keep_tail).collect();
    format!("{head}…{tail}")
}

fn run_file_dialog<T, F>(ctx: &egui::Context, f: F) -> mpsc::Receiver<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let (tx, rx) = mpsc::channel();
    #[cfg(target_os = "macos")]
    {
        // AppKit file panels must run on the main thread on macOS.
        let result = f();
        let _ = tx.send(result);
        ctx.request_repaint();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let ctx_clone = ctx.clone();
        thread::spawn(move || {
            let result = f();
            let _ = tx.send(result);
            ctx_clone.request_repaint();
        });
    }
    rx
}

fn snap_to_exact_frame(secs: f64, fps: f64) -> f64 {
    let fps = if fps.is_finite() && fps > 0.1 {
        fps
    } else {
        30.0
    };
    ((secs.max(0.0) * fps).round() / fps).max(0.0)
}

fn normalize_deg_signed(deg: f32) -> f32 {
    let mut d = ((deg + 180.0).rem_euclid(360.0)) - 180.0;
    if d <= -180.0 {
        d += 360.0;
    }
    if d.abs() < 1e-4 {
        0.0
    } else {
        d
    }
}

fn rotate_vec2(v: Vec2, rad: f32) -> Vec2 {
    let (s, c) = rad.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

fn overlay_rotated_corners(rect: egui::Rect, rotation_deg: f32) -> [egui::Pos2; 4] {
    let center = rect.center();
    let rad = rotation_deg.to_radians();
    let hw = rect.width() * 0.5;
    let hh = rect.height() * 0.5;
    let local = [
        Vec2::new(-hw, -hh),
        Vec2::new(hw, -hh),
        Vec2::new(hw, hh),
        Vec2::new(-hw, hh),
    ];
    [
        center + rotate_vec2(local[0], rad),
        center + rotate_vec2(local[1], rad),
        center + rotate_vec2(local[2], rad),
        center + rotate_vec2(local[3], rad),
    ]
}

fn overlay_rotate_handle_pos(rect: egui::Rect, rotation_deg: f32, stem_px: f32) -> egui::Pos2 {
    let center = rect.center();
    let rad = rotation_deg.to_radians();
    let top_off = Vec2::new(0.0, -(rect.height() * 0.5 + stem_px));
    center + rotate_vec2(top_off, rad)
}

fn point_in_rotated_rect(pt: egui::Pos2, rect: egui::Rect, rotation_deg: f32) -> bool {
    let local = rotate_vec2(pt - rect.center(), -rotation_deg.to_radians());
    local.x.abs() <= rect.width() * 0.5 && local.y.abs() <= rect.height() * 0.5
}

fn paint_rotated_image(
    painter: &egui::Painter,
    tex_id: egui::TextureId,
    rect: egui::Rect,
    rotation_deg: f32,
    tint: Color32,
) {
    if rotation_deg.abs() < 0.01 {
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        painter.image(tex_id, rect, uv, tint);
        return;
    }
    let corners = overlay_rotated_corners(rect, rotation_deg);
    let uvs = [
        egui::pos2(0.0, 0.0),
        egui::pos2(1.0, 0.0),
        egui::pos2(1.0, 1.0),
        egui::pos2(0.0, 1.0),
    ];
    let mut mesh = egui::Mesh::with_texture(tex_id);
    for i in 0..4 {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: corners[i],
            uv: uvs[i],
            color: tint,
        });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(egui::Shape::mesh(mesh));
}

#[allow(clippy::too_many_arguments)]
fn paint_overlay_transform_gizmo(
    painter: &egui::Painter,
    rect: egui::Rect,
    rotation_deg: f32,
    show_handles: bool,
    stroke_col: Color32,
    stem_px: f32,
    corner_r: f32,
    rot_r: f32,
) {
    let corners = overlay_rotated_corners(rect, rotation_deg);
    let outline = Stroke::new(1.5_f32, stroke_col);
    for i in 0..4 {
        painter.line_segment([corners[i], corners[(i + 1) % 4]], outline);
    }
    if !show_handles {
        return;
    }

    // Top-center stem + rotate handle
    let top_mid = egui::pos2(
        (corners[0].x + corners[1].x) * 0.5,
        (corners[0].y + corners[1].y) * 0.5,
    );
    let rot_pos = overlay_rotate_handle_pos(rect, rotation_deg, stem_px);
    painter.line_segment([top_mid, rot_pos], Stroke::new(1.4_f32, stroke_col));
    painter.circle(
        rot_pos,
        rot_r,
        theme::BG_PANEL,
        Stroke::new(1.6_f32, theme::CYAN_BRIGHT),
    );
    painter.circle_filled(rot_pos, (rot_r * 0.35).max(1.5), theme::CYAN_BRIGHT);

    // 4 corner resize handles
    for c in corners {
        let hrect = egui::Rect::from_center_size(c, Vec2::splat(corner_r * 2.0));
        painter.rect(
            hrect,
            CornerRadius::same(2),
            theme::BG_PANEL,
            Stroke::new(1.6_f32, stroke_col),
            egui::StrokeKind::Inside,
        );
    }
}

fn resize_cursor_for_delta(delta: Vec2) -> egui::CursorIcon {
    let deg = delta.angle().to_degrees().rem_euclid(180.0);
    if !(22.5..157.5).contains(&deg) {
        egui::CursorIcon::ResizeHorizontal
    } else if deg < 67.5 {
        egui::CursorIcon::ResizeNwSe
    } else if deg < 112.5 {
        egui::CursorIcon::ResizeVertical
    } else {
        egui::CursorIcon::ResizeNeSw
    }
}

fn paint_transform_hud_badge(painter: &egui::Painter, pos: egui::Pos2, text: &str) {
    let font = egui::FontId::monospace(10.5);
    let galley = painter.layout_no_wrap(text.to_string(), font, theme::CYAN_BRIGHT);
    let pad = Vec2::new(6.0, 3.0);
    let bg_rect = egui::Rect::from_min_size(pos, galley.size() + pad * 2.0);
    painter.rect(
        bg_rect,
        CornerRadius::same(3),
        Color32::from_rgba_unmultiplied(9, 14, 24, 232),
        Stroke::new(1.0_f32, theme::CYAN),
        egui::StrokeKind::Inside,
    );
    painter.galley(bg_rect.min + pad, galley, theme::CYAN_BRIGHT);
}

struct TextTransformUiState {
    kind: OverlayTransformKind,
    from_secs: f64,
    to_secs: f64,
    start_rot: f32,
    end_rot: f32,
    start_x: f32,
    start_y: f32,
    end_x: f32,
    end_y: f32,
    start_scale: f32,
    end_scale: f32,
    start_opacity: f32,
    end_opacity: f32,
}

impl Default for TextTransformUiState {
    fn default() -> Self {
        Self {
            kind: OverlayTransformKind::Rotate,
            from_secs: 0.0,
            to_secs: 2.0,
            start_rot: 0.0,
            end_rot: 360.0,
            start_x: 0.2,
            start_y: 0.5,
            end_x: 0.8,
            end_y: 0.5,
            start_scale: 0.8,
            end_scale: 1.8,
            start_opacity: 1.0,
            end_opacity: 0.0,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_timed_text_transform_controls(
    ui: &mut egui::Ui,
    id_salt: &str,
    xf: &mut TextTransformUiState,
    fade_in_secs: &mut f64,
    fade_out_secs: &mut f64,
    keyframes: &mut Vec<OverlayKeyframe>,
    base_pose: EvaluatedOverlayPose,
    start_secs: Option<f64>,
    end_secs: Option<f64>,
    min_scale: f32,
    max_scale: f32,
    play_t: f64,
    dur_max: f64,
    clip_s: f64,
    clip_e: f64,
) -> Option<f64> {
    let mut jump_to: Option<f64> = None;
    ui.add_space(4.0);
    egui::CollapsingHeader::new(
        RichText::new(if keyframes.is_empty() && *fade_in_secs <= 0.005 && *fade_out_secs <= 0.005 {
            "Timed Transforms (Rotate / Move / Scale / Fade)".to_string()
        } else {
            format!("Timed Transforms ({} KFs)", keyframes.len())
        })
        .monospace()
        .size(10.0)
        .color(theme::VIOLET),
    )
    .id_salt(id_salt)
    .default_open(!keyframes.is_empty())
    .show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Fade In").size(10.5));
            ui.add(
                egui::DragValue::new(fade_in_secs)
                    .range(0.0..=30.0)
                    .speed(0.05)
                    .suffix("s")
                    .max_decimals(2),
            );
            ui.label(RichText::new("Out").size(10.5));
            ui.add(
                egui::DragValue::new(fade_out_secs)
                    .range(0.0..=30.0)
                    .speed(0.05)
                    .suffix("s")
                    .max_decimals(2),
            );
        });
        ui.add_space(3.0);
        ui.horizontal_wrapped(|ui| {
            for k in OverlayTransformKind::ALL {
                ui.selectable_value(&mut xf.kind, k, k.label());
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("From").size(10.5));
            ui.add(
                egui::DragValue::new(&mut xf.from_secs)
                    .range(0.0..=dur_max)
                    .speed(0.05)
                    .suffix("s")
                    .max_decimals(2),
            );
            if ui.small_button("Now").clicked() {
                xf.from_secs = play_t;
                if xf.to_secs <= xf.from_secs + 0.05 {
                    xf.to_secs = (play_t + 2.0).min(dur_max);
                }
            }
            ui.label(RichText::new("To").size(10.5));
            ui.add(
                egui::DragValue::new(&mut xf.to_secs)
                    .range(0.0..=dur_max)
                    .speed(0.05)
                    .suffix("s")
                    .max_decimals(2),
            );
            if ui.small_button("Now").clicked() {
                xf.to_secs = play_t.max(xf.from_secs + 0.05);
            }
        });

        match xf.kind {
            OverlayTransformKind::Rotate => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Angle").size(10.5));
                    ui.add(
                        egui::DragValue::new(&mut xf.start_rot)
                            .range(-1440.0..=1440.0)
                            .speed(2.0)
                            .suffix("°")
                            .max_decimals(0),
                    );
                    ui.label("→");
                    ui.add(
                        egui::DragValue::new(&mut xf.end_rot)
                            .range(-1440.0..=1440.0)
                            .speed(2.0)
                            .suffix("°")
                            .max_decimals(0),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    for (lbl, delta) in [
                        ("+90°", 90.0_f32),
                        ("+180°", 180.0),
                        ("+360°", 360.0),
                        ("-360°", -360.0),
                    ] {
                        if ui.small_button(lbl).clicked() {
                            xf.start_rot = base_pose.rotation_deg;
                            xf.end_rot = (base_pose.rotation_deg + delta).clamp(-1440.0, 1440.0);
                        }
                    }
                });
            }
            OverlayTransformKind::Move => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Start").size(10.5));
                    let mut sx = xf.start_x * 100.0;
                    let mut sy = xf.start_y * 100.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut sx)
                                .range(-25.0..=125.0)
                                .speed(1.0)
                                .prefix("X:")
                                .suffix("%")
                                .max_decimals(0),
                        )
                        .changed()
                    {
                        xf.start_x = sx / 100.0;
                    }
                    if ui
                        .add(
                            egui::DragValue::new(&mut sy)
                                .range(-25.0..=125.0)
                                .speed(1.0)
                                .prefix("Y:")
                                .suffix("%")
                                .max_decimals(0),
                        )
                        .changed()
                    {
                        xf.start_y = sy / 100.0;
                    }
                    if ui.small_button("Cur").clicked() {
                        xf.start_x = base_pose.pos_x;
                        xf.start_y = base_pose.pos_y;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new("End  ").size(10.5));
                    let mut ex = xf.end_x * 100.0;
                    let mut ey = xf.end_y * 100.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut ex)
                                .range(-25.0..=125.0)
                                .speed(1.0)
                                .prefix("X:")
                                .suffix("%")
                                .max_decimals(0),
                        )
                        .changed()
                    {
                        xf.end_x = ex / 100.0;
                    }
                    if ui
                        .add(
                            egui::DragValue::new(&mut ey)
                                .range(-25.0..=125.0)
                                .speed(1.0)
                                .prefix("Y:")
                                .suffix("%")
                                .max_decimals(0),
                        )
                        .changed()
                    {
                        xf.end_y = ey / 100.0;
                    }
                    if ui.small_button("Cur").clicked() {
                        xf.end_x = base_pose.pos_x;
                        xf.end_y = base_pose.pos_y;
                    }
                });
            }
            OverlayTransformKind::Scale => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Scale").size(10.5));
                    ui.add(
                        egui::DragValue::new(&mut xf.start_scale)
                            .range(min_scale..=max_scale)
                            .speed(0.05)
                            .suffix("x")
                            .max_decimals(2),
                    );
                    ui.label("→");
                    ui.add(
                        egui::DragValue::new(&mut xf.end_scale)
                            .range(min_scale..=max_scale)
                            .speed(0.05)
                            .suffix("x")
                            .max_decimals(2),
                    );
                });
            }
            OverlayTransformKind::Fade => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Opacity").size(10.5));
                    let mut o0 = xf.start_opacity * 100.0;
                    let mut o1 = xf.end_opacity * 100.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut o0)
                                .range(0.0..=100.0)
                                .speed(1.0)
                                .suffix("%")
                                .max_decimals(0),
                        )
                        .changed()
                    {
                        xf.start_opacity = o0 / 100.0;
                    }
                    ui.label("→");
                    if ui
                        .add(
                            egui::DragValue::new(&mut o1)
                                .range(0.0..=100.0)
                                .speed(1.0)
                                .suffix("%")
                                .max_decimals(0),
                        )
                        .changed()
                    {
                        xf.end_opacity = o1 / 100.0;
                    }
                    if ui.small_button("In").clicked() {
                        xf.start_opacity = 0.0;
                        xf.end_opacity = 1.0;
                    }
                    if ui.small_button("Out").clicked() {
                        xf.start_opacity = 1.0;
                        xf.end_opacity = 0.0;
                    }
                });
            }
        }

        let (sa, sb, ea, eb) = match xf.kind {
            OverlayTransformKind::Rotate => (xf.start_rot, 0.0, xf.end_rot, 0.0),
            OverlayTransformKind::Move => (xf.start_x, xf.start_y, xf.end_x, xf.end_y),
            OverlayTransformKind::Scale => (xf.start_scale, 0.0, xf.end_scale, 0.0),
            OverlayTransformKind::Fade => (xf.start_opacity, 0.0, xf.end_opacity, 0.0),
        };
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(format!(
                            "Apply {} ({:.2}s → {:.2}s)",
                            xf.kind.label(),
                            xf.from_secs,
                            xf.to_secs.max(xf.from_secs + 0.05)
                        ))
                        .size(10.5)
                        .strong(),
                    )
                    .fill(theme::VIOLET_DIM_BG),
                )
                .clicked()
            {
                apply_timed_transform_to_keyframes(
                    base_pose,
                    keyframes,
                    xf.kind,
                    xf.from_secs,
                    xf.to_secs,
                    sa,
                    sb,
                    ea,
                    eb,
                    min_scale,
                    max_scale,
                    clip_s,
                    clip_e,
                );
            }
            if ui
                .small_button("+ KF")
                .on_hover_text("Add keyframe at current playhead")
                .clicked()
            {
                let p = evaluate_keyframes_pose(
                    base_pose,
                    keyframes,
                    0.0,
                    0.0,
                    start_secs,
                    end_secs,
                    play_t,
                    clip_s,
                    clip_e,
                );
                upsert_keyframe_in(
                    keyframes,
                    OverlayKeyframe {
                        time_secs: play_t,
                        pos_x: p.pos_x,
                        pos_y: p.pos_y,
                        scale: p.scale,
                        rotation_deg: p.rotation_deg,
                        opacity: p.opacity,
                    },
                );
            }
            if !keyframes.is_empty() && ui.small_button("Clear").clicked() {
                keyframes.clear();
            }
        });

        if !keyframes.is_empty() {
            ui.add_space(2.0);
            let mut del_kf: Option<usize> = None;
            let mut resort = false;
            for (ki, kf) in keyframes.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("#{}", ki + 1))
                            .monospace()
                            .size(9.5)
                            .color(theme::CYAN),
                    );
                    if ui
                        .add(
                            egui::DragValue::new(&mut kf.time_secs)
                                .range(0.0..=dur_max)
                                .speed(0.05)
                                .suffix("s")
                                .max_decimals(2),
                        )
                        .changed()
                    {
                        resort = true;
                    }
                    ui.add(
                        egui::DragValue::new(&mut kf.rotation_deg)
                            .range(-1440.0..=1440.0)
                            .speed(2.0)
                            .suffix("°")
                            .max_decimals(0),
                    );
                    let mut op_pct = kf.opacity * 100.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut op_pct)
                                .range(0.0..=100.0)
                                .speed(1.0)
                                .suffix("%")
                                .max_decimals(0),
                        )
                        .changed()
                    {
                        kf.opacity = (op_pct / 100.0).clamp(0.0, 1.0);
                    }
                    if ui.small_button("Go").clicked() {
                        jump_to = Some(kf.time_secs);
                    }
                    if ui.small_button("×").clicked() {
                        del_kf = Some(ki);
                    }
                });
            }
            if let Some(ki) = del_kf {
                keyframes.remove(ki);
            }
            if resort {
                keyframes.sort_by(|a, b| {
                    a.time_secs
                        .partial_cmp(&b.time_secs)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            }
        }
    });
    jump_to
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_timeline_jump_to_exact_video_frame_boundary() {
        let fps = 30.0;
        let snapped = snap_to_exact_frame(1.01, fps);
        assert!((snapped - (30.0 / 30.0)).abs() < 1e-9);
        let snapped2 = snap_to_exact_frame(1.03, fps);
        assert!((snapped2 - (31.0 / 30.0)).abs() < 1e-9);
    }

    #[test]
    fn rotated_rect_hit_test_and_angle_normalization_work() {
        let r = egui::Rect::from_center_size(egui::pos2(100.0, 100.0), Vec2::new(80.0, 20.0));
        // Unrotated: (130, 100) is inside, (100, 130) is outside
        assert!(point_in_rotated_rect(egui::pos2(130.0, 100.0), r, 0.0));
        assert!(!point_in_rotated_rect(egui::pos2(100.0, 130.0), r, 0.0));
        // Rotated 90 degrees: (100, 130) is inside, (130, 100) is outside
        assert!(point_in_rotated_rect(egui::pos2(100.0, 130.0), r, 90.0));
        assert!(!point_in_rotated_rect(egui::pos2(130.0, 100.0), r, 90.0));

        assert!((normalize_deg_signed(270.0) - (-90.0)).abs() < 1e-4);
        assert!((normalize_deg_signed(-270.0) - 90.0).abs() < 1e-4);
        assert!((normalize_deg_signed(180.0) - 180.0).abs() < 1e-4);
    }

    #[test]
    fn drag_drop_never_replaces_loaded_source_clip() {
        let vid = PathBuf::from("/tmp/overlay_clip.mp4");
        let gif = PathBuf::from("/tmp/reaction.gif");
        let png = PathBuf::from("/tmp/sticker.png");
        let mp3 = PathBuf::from("/tmp/sfx.mp3");

        // Empty viewport -> loads initial source
        assert_eq!(
            classify_single_clip_drop(false, std::slice::from_ref(&vid)),
            SingleClipDropAction::LoadInitialSource(vid.clone())
        );

        // Source already loaded -> dropping a video, GIF, image, or audio NEVER replaces source!
        assert_eq!(
            classify_single_clip_drop(true, std::slice::from_ref(&vid)),
            SingleClipDropAction::AddMedia {
                overlays: vec![vid.clone()],
                audios: vec![],
            }
        );
        assert_eq!(
            classify_single_clip_drop(true, std::slice::from_ref(&gif)),
            SingleClipDropAction::AddMedia {
                overlays: vec![gif.clone()],
                audios: vec![],
            }
        );
        assert_eq!(
            classify_single_clip_drop(true, &[vid.clone(), gif.clone(), png.clone(), mp3.clone()]),
            SingleClipDropAction::AddMedia {
                overlays: vec![vid, gif, png],
                audios: vec![mp3],
            }
        );
    }
}
