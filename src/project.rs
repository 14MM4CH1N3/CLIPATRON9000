use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::anim_export::{AnimAdvancedSettings, AnimFormat};
use crate::caption::CaptionConfig;
use crate::combine::{CombineLayout, CombineLayoutOptions, LoopSyncMode, MirrorMode};
use crate::effects::VideoEffect;
use crate::export::{
    AdvancedExportSettings, AspectFitMode, AspectRatioMode, CodecPreset, ExternalAudioConfig,
    QualityPreset, ResolutionPreset, SourceAudioSettings, SpeedRegion,
};
use crate::image_export::{StillImageAdvancedSettings, StillImageFormat};
use crate::overlay::{OverlayKeyframe, OverlayShapeConfig, OverlayTransformEffect};

fn default_still_format() -> StillImageFormat {
    StillImageFormat::Png
}

fn default_quality_high() -> QualityPreset {
    QualityPreset::High
}

fn default_true() -> bool {
    true
}

fn default_one_f64() -> f64 {
    1.0
}

fn default_audio_ext() -> String {
    "mp3".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedClipSegment {
    pub path: PathBuf,
    pub trim_start_secs: f64,
    pub trim_end_secs: Option<f64>,
    pub still_duration_secs: f64,
    #[serde(default)]
    pub freeze_frame_secs: Option<f64>,
    #[serde(default = "default_one_f64")]
    pub playback_speed: f64,
    pub audio_track: Option<usize>,
    pub subtitle_track: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedOverlay {
    pub id: u64,
    pub name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub shape: Option<OverlayShapeConfig>,
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub video_enabled: bool,
    pub pos_x: f32,
    pub pos_y: f32,
    pub scale: f32,
    pub rotation_deg: f32,
    pub opacity: f32,
    pub start_secs: Option<f64>,
    pub end_secs: Option<f64>,
    pub keyframes: Vec<OverlayKeyframe>,
    #[serde(default)]
    pub applied_transforms: Vec<OverlayTransformEffect>,
    pub fade_in_secs: f64,
    pub fade_out_secs: f64,
    pub audio_enabled: bool,
    pub audio_volume: f32,
    #[serde(default)]
    pub audio_pitch_semitones: f32,
    pub playback_speed: f64,
    pub loop_playback: bool,
    #[serde(default)]
    pub source_start_secs: f64,
    #[serde(default)]
    pub source_end_secs: Option<f64>,
    #[serde(default)]
    pub audio_fx: crate::export::AudioFxSettings,
    #[serde(default)]
    pub item_effects: Vec<crate::effects::VideoEffect>,
    #[serde(default)]
    pub entrance_anim: crate::caption::TextAnimationKind,
    #[serde(default = "default_entrance_anim_dur")]
    pub entrance_anim_duration_secs: f32,
}

fn default_entrance_anim_dur() -> f32 {
    0.55
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedCombineItem {
    pub id: u64,
    pub path: PathBuf,
    pub enabled: bool,
    pub flip_h: bool,
    pub flip_v: bool,
    pub mirror: MirrorMode,
    pub manual_speed: f64,
    pub pos_x: f32,
    pub pos_y: f32,
    pub scale: f32,
    #[serde(default)]
    pub rotation_deg: f32,
    pub opacity: f32,
}

/// Complete serializable workspace state for explicit Save/Load (`.clipatron.json`) and Autosave.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectState {
    pub version: u32,
    pub source_input: String,
    pub segments: Vec<SavedClipSegment>,
    pub trim_start_secs: f64,
    pub trim_end_secs: f64,
    pub source_audio: SourceAudioSettings,
    #[serde(default)]
    pub mute_video_audio: bool,
    #[serde(default)]
    pub speed_regions: Vec<SpeedRegion>,
    #[serde(default)]
    pub audio_effect_regions: Vec<crate::export::AudioEffectRegion>,
    #[serde(default)]
    pub timeline_markers: Vec<f64>,
    #[serde(default)]
    pub output_fps: Option<f64>,
    pub external_audios: Vec<ExternalAudioConfig>,
    pub overlays: Vec<SavedOverlay>,
    pub images_enabled: bool,
    pub effects: Vec<VideoEffect>,
    pub caption: CaptionConfig,

    // Export settings
    pub export_mode_animated: bool,
    #[serde(default)]
    pub export_mode_still_image: bool,
    #[serde(default = "default_still_format")]
    pub export_still_format: StillImageFormat,
    #[serde(default = "default_quality_high")]
    pub export_still_quality: QualityPreset,
    #[serde(default)]
    pub export_still_advanced: StillImageAdvancedSettings,
    #[serde(default = "default_true")]
    pub export_still_use_current_time: bool,
    #[serde(default)]
    pub export_still_time_secs: f64,
    #[serde(default = "default_true")]
    pub export_include_video: bool,
    #[serde(default = "default_audio_ext")]
    pub export_audio_only_ext: String,
    pub export_codec: CodecPreset,
    pub export_quality: QualityPreset,
    pub export_advanced: AdvancedExportSettings,
    pub export_anim_format: AnimFormat,
    #[serde(default = "default_quality_high")]
    pub export_anim_quality: QualityPreset,
    pub export_anim_advanced: AnimAdvancedSettings,
    pub export_resolution: ResolutionPreset,
    pub export_aspect_ratio: AspectRatioMode,
    pub export_custom_aspect_input: String,
    pub export_aspect_fit: AspectFitMode,
    pub export_custom_w: String,
    pub export_custom_h: String,
    pub export_speed_input: String,
    pub export_web_optimize: bool,
    pub export_target_mb_input: String,
    #[serde(default = "default_true")]
    pub export_allow_resize: bool,

    // Combine workspace state
    #[serde(default)]
    pub combine_items: Vec<SavedCombineItem>,
    pub combine_layout: CombineLayout,
    pub combine_layout_opts: CombineLayoutOptions,
    pub combine_sync_mode: LoopSyncMode,
    pub combine_gap_px: u32,
    pub combine_transparent_bg: bool,
    pub combine_bg_color: [u8; 3],
}

pub fn autosave_file_path() -> PathBuf {
    crate::platform::app_config_dir().join("autosave.clipatron.json")
}

/// Separate persistent snapshot of the most recent session (including cleanly closed sessions
/// after export), so the top-right `Load Last Autosave` button can always restore it on demand.
pub fn last_autosave_file_path() -> PathBuf {
    crate::platform::app_config_dir().join("last_autosave.clipatron.json")
}

/// Write `ProjectState` atomically via `.tmp` + rename so interrupted saves never corrupt disk state.
pub fn save_project_to_path(path: &Path, state: &ProjectState) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Could not create project folder: {e}"))?;
    }
    let json = serde_json::to_string_pretty(state)
        .map_err(|e| format!("Failed to serialize project state: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json).map_err(|e| format!("Could not write project file: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Could not finalize project file: {e}")
    })
}

pub fn load_project_from_path(path: &Path) -> Result<ProjectState, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("Could not read project '{}': {e}", path.display()))?;
    serde_json::from_str(&text)
        .map_err(|e| format!("Invalid project file '{}': {e}", path.display()))
}

pub fn clear_autosave() {
    let _ = fs::remove_file(autosave_file_path());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::AvailableEncoders;

    #[test]
    fn roundtrips_full_project_state_json_atomically() {
        let dir = tempfile::tempdir().expect("tempdir");
        let proj_path = dir.path().join("session.clipatron.json");
        let avail = AvailableEncoders::detect();
        let state = ProjectState {
            version: 1,
            source_input: "/tmp/demo.mp4".to_string(),
            segments: vec![SavedClipSegment {
                path: PathBuf::from("/tmp/demo.mp4"),
                trim_start_secs: 0.5,
                trim_end_secs: Some(4.5),
                still_duration_secs: 3.0,
                audio_track: Some(0),
                subtitle_track: None,
                freeze_frame_secs: None,
                playback_speed: 1.0,
            }],
            trim_start_secs: 0.5,
            trim_end_secs: 4.5,
            source_audio: SourceAudioSettings::default(),
            mute_video_audio: false,
            speed_regions: vec![SpeedRegion {
                id: 1,
                start_secs: 1.0,
                end_secs: 2.5,
                speed: 2.0,
                enabled: true,
            }],
            audio_effect_regions: Vec::new(),
            timeline_markers: Vec::new(),
            output_fps: None,
            external_audios: Vec::new(),
            overlays: vec![SavedOverlay {
                id: 7,
                name: "Shape: Star".to_string(),
                path: PathBuf::new(),
                shape: Some(crate::overlay::ShapeKind::Star.default_config()),
                enabled: true,
                video_enabled: true,
                pos_x: 0.5,
                pos_y: 0.5,
                scale: 0.25,
                rotation_deg: 15.0,
                opacity: 1.0,
                start_secs: Some(0.5),
                end_secs: Some(3.0),
                keyframes: Vec::new(),
                applied_transforms: Vec::new(),
                fade_in_secs: 0.0,
                fade_out_secs: 0.0,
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
            }],
            images_enabled: true,
            effects: vec![VideoEffect::new(1, crate::effects::EffectKind::ZoomIn, 1.0, 4.0)],
            caption: CaptionConfig::default(),
            export_mode_animated: false,
            export_mode_still_image: false,
            export_still_format: StillImageFormat::Png,
            export_still_quality: QualityPreset::High,
            export_still_advanced: StillImageAdvancedSettings::default(),
            export_still_use_current_time: true,
            export_still_time_secs: 0.0,
            export_include_video: true,
            export_audio_only_ext: "mp3".to_string(),
            export_codec: CodecPreset::H264,
            export_quality: QualityPreset::High,
            export_advanced: AdvancedExportSettings::from_preset(
                CodecPreset::H264,
                QualityPreset::High,
                &avail,
            ),
            export_anim_format: AnimFormat::Gif,
            export_anim_quality: QualityPreset::High,
            export_anim_advanced: AnimAdvancedSettings::from_preset(
                AnimFormat::Gif,
                QualityPreset::High,
                15.0,
            ),
            export_resolution: ResolutionPreset::Original,
            export_aspect_ratio: AspectRatioMode::Original,
            export_custom_aspect_input: "16:9".to_string(),
            export_aspect_fit: AspectFitMode::Crop,
            export_custom_w: String::new(),
            export_custom_h: String::new(),
            export_speed_input: "1.0".to_string(),
            export_web_optimize: true,
            export_target_mb_input: "15.0".to_string(),
            export_allow_resize: false,
            combine_items: Vec::new(),
            combine_layout: CombineLayout::Freeform,
            combine_layout_opts: CombineLayoutOptions::default(),
            combine_sync_mode: LoopSyncMode::MatchLongest,
            combine_gap_px: 0,
            combine_transparent_bg: true,
            combine_bg_color: [0, 0, 0],
        };

        save_project_to_path(&proj_path, &state).expect("save project");
        let loaded = load_project_from_path(&proj_path).expect("load project");
        assert_eq!(loaded.version, 1);
        assert_eq!(loaded.segments.len(), 1);
        assert_eq!(loaded.speed_regions.len(), 1);
        assert_eq!(loaded.speed_regions[0].speed, 2.0);
        assert!(!loaded.export_allow_resize);
        assert_eq!(loaded.export_target_mb_input, "15.0");
        assert_eq!(loaded.overlays.len(), 1);
        assert_eq!(
            loaded.overlays[0].shape,
            Some(crate::overlay::ShapeKind::Star.default_config())
        );

        // AppSettings JSON roundtrip (including custom theme colors & export defaults)
        let mut s = crate::platform::AppSettings::default();
        s.default_export_kind = "image".to_string();
        s.default_still_format = StillImageFormat::WebP;
        s.theme_colors = crate::theme::ThemeColors::cyber_cyan();
        let js = serde_json::to_string(&s).expect("serialize settings");
        let back: crate::platform::AppSettings = serde_json::from_str(&js).expect("deserialize settings");
        assert_eq!(back.default_export_kind, "image");
        assert_eq!(back.default_still_format, StillImageFormat::WebP);
        assert_eq!(back.theme_colors, crate::theme::ThemeColors::cyber_cyan());
    }
}
