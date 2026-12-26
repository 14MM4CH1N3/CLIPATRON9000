use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::caption::{
    load_font_choice, BuiltinFont, CaptionConfig, FontChoice,
};
use crate::media::{ClipSegment, MediaInfo};
use crate::overlay::{
    render_animated_overlay_apng, render_combined_overlay_frame, save_overlay_png, ImageOverlay,
};
use crate::player::escape_ffmpeg_filter_path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CodecPreset {
    H264,
    Vp9,
    Av1,
    H265,
    Ffv1,
}

impl CodecPreset {
    pub const ALL: [CodecPreset; 5] = [
        CodecPreset::H264,
        CodecPreset::Vp9,
        CodecPreset::Av1,
        CodecPreset::H265,
        CodecPreset::Ffv1,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CodecPreset::H264 => "H.264 (MP4)",
            CodecPreset::Vp9 => "VP9 (WebM)",
            CodecPreset::Av1 => "AV1 (MP4)",
            CodecPreset::H265 => "H.265 / HEVC (MP4)",
            CodecPreset::Ffv1 => "FFV1 Lossless (MKV)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            CodecPreset::H264 | CodecPreset::Av1 | CodecPreset::H265 => "mp4",
            CodecPreset::Vp9 => "webm",
            CodecPreset::Ffv1 => "mkv",
        }
    }

    pub fn is_mp4(self) -> bool {
        self.extension() == "mp4"
    }

    pub fn resolve_video_encoder(self, avail: &AvailableEncoders) -> Result<&'static str, String> {
        match self {
            CodecPreset::H264 => {
                if avail.has("libx264") {
                    Ok("libx264")
                } else if avail.has("libopenh264") {
                    Ok("libopenh264")
                } else {
                    Err("No H.264 encoder (libx264 / libopenh264) found in FFmpeg.".to_string())
                }
            }
            CodecPreset::Vp9 => {
                if avail.has("libvpx-vp9") {
                    Ok("libvpx-vp9")
                } else {
                    Err("VP9 encoder (libvpx-vp9) not found in FFmpeg.".to_string())
                }
            }
            CodecPreset::Av1 => {
                if avail.has("libsvtav1") {
                    Ok("libsvtav1")
                } else if avail.has("libaom-av1") {
                    Ok("libaom-av1")
                } else {
                    Err("No AV1 encoder (libsvtav1 / libaom-av1) found in FFmpeg.".to_string())
                }
            }
            CodecPreset::H265 => {
                if avail.has("libx265") {
                    Ok("libx265")
                } else {
                    Err("H.265 encoder (libx265) is not installed in this FFmpeg build.".to_string())
                }
            }
            CodecPreset::Ffv1 => {
                if avail.has("ffv1") {
                    Ok("ffv1")
                } else {
                    Err("FFV1 lossless encoder not found in FFmpeg.".to_string())
                }
            }
        }
    }

    pub fn is_available(self, avail: &AvailableEncoders) -> bool {
        self.resolve_video_encoder(avail).is_ok()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QualityPreset {
    Lossless,
    High,
    Medium,
    Low,
}

impl QualityPreset {
    pub const ALL: [QualityPreset; 4] = [
        QualityPreset::Lossless,
        QualityPreset::High,
        QualityPreset::Medium,
        QualityPreset::Low,
    ];

    pub fn label(self) -> &'static str {
        match self {
            QualityPreset::Lossless => "Lossless",
            QualityPreset::High => "High",
            QualityPreset::Medium => "Medium",
            QualityPreset::Low => "Low",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResolutionPreset {
    Original,
    P2160,
    P1440,
    P1080,
    P720,
    P480,
    P360,
    Custom,
}

impl ResolutionPreset {
    pub const ALL: [ResolutionPreset; 8] = [
        ResolutionPreset::Original,
        ResolutionPreset::P2160,
        ResolutionPreset::P1440,
        ResolutionPreset::P1080,
        ResolutionPreset::P720,
        ResolutionPreset::P480,
        ResolutionPreset::P360,
        ResolutionPreset::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ResolutionPreset::Original => "Original",
            ResolutionPreset::P2160 => "4K (2160p)",
            ResolutionPreset::P1440 => "1440p",
            ResolutionPreset::P1080 => "1080p",
            ResolutionPreset::P720 => "720p",
            ResolutionPreset::P480 => "480p",
            ResolutionPreset::P360 => "360p",
            ResolutionPreset::Custom => "Custom",
        }
    }

    pub fn preset_height(self) -> Option<u32> {
        match self {
            ResolutionPreset::P2160 => Some(2160),
            ResolutionPreset::P1440 => Some(1440),
            ResolutionPreset::P1080 => Some(1080),
            ResolutionPreset::P720 => Some(720),
            ResolutionPreset::P480 => Some(480),
            ResolutionPreset::P360 => Some(360),
            ResolutionPreset::Original | ResolutionPreset::Custom => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum AspectRatioMode {
    Original,
    Ratio16x9,
    Ratio4x3,
    Custom,
}

impl AspectRatioMode {
    pub const ALL: [AspectRatioMode; 4] = [
        AspectRatioMode::Original,
        AspectRatioMode::Ratio16x9,
        AspectRatioMode::Ratio4x3,
        AspectRatioMode::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AspectRatioMode::Original => "Original",
            AspectRatioMode::Ratio16x9 => "16:9",
            AspectRatioMode::Ratio4x3 => "4:3",
            AspectRatioMode::Custom => "Custom",
        }
    }

    pub fn resolve_ratio(self, custom_aspect: Option<f64>) -> Option<f64> {
        match self {
            AspectRatioMode::Original => None,
            AspectRatioMode::Ratio16x9 => Some(16.0 / 9.0),
            AspectRatioMode::Ratio4x3 => Some(4.0 / 3.0),
            AspectRatioMode::Custom => custom_aspect.filter(|r| r.is_finite() && *r > 0.1 && *r < 10.0),
        }
    }
}

/// Parse a user-typed aspect ratio like `"16:9"`, `"9:16"`, `"21:9"`, `"4/3"`, or `"2.35"`.
pub fn parse_aspect_ratio(raw: &str) -> Result<f64, String> {
    let cleaned = raw.trim();
    if cleaned.is_empty() {
        return Err("Enter an aspect ratio like 16:9, 9:16, or 1:1.".to_string());
    }
    let ratio = if let Some((a, b)) = cleaned.split_once(':').or_else(|| cleaned.split_once('/')) {
        let w = a
            .trim()
            .parse::<f64>()
            .map_err(|_| format!("Invalid width in aspect ratio '{raw}'"))?;
        let h = b
            .trim()
            .parse::<f64>()
            .map_err(|_| format!("Invalid height in aspect ratio '{raw}'"))?;
        if w <= 0.0 || h <= 0.0 {
            return Err("Aspect ratio values must be positive.".to_string());
        }
        w / h
    } else {
        cleaned
            .parse::<f64>()
            .map_err(|_| format!("Invalid aspect ratio '{raw}' (try e.g. 9:16 or 1.85)"))?
    };

    if !ratio.is_finite() || ratio < 0.1 || ratio > 10.0 {
        return Err("Aspect ratio must be between 1:10 and 10:1.".to_string());
    }
    Ok(ratio)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExternalAudioMode {
    Replace,
    Mix,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioMuteRegion {
    pub id: u64,
    pub start_secs: f64,
    pub end_secs: f64,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpeedRegion {
    pub id: u64,
    pub start_secs: f64,
    pub end_secs: f64,
    /// Relative speed multiplier during `[start_secs, end_secs]` (e.g. 0.5 = half speed, 2.0 = 2x speed).
    pub speed: f64,
    pub enabled: bool,
}

/// Partition `[clip_start, clip_end]` into contiguous `(src_start, src_end, effective_speed)`
/// pieces applying `base_speed` and all enabled `SpeedRegion`s.
pub fn build_speed_segments(
    clip_start: f64,
    clip_end: f64,
    base_speed: f64,
    regions: &[SpeedRegion],
) -> Vec<(f64, f64, f64)> {
    let base = base_speed.clamp(0.05, 100.0);
    if clip_end <= clip_start + 0.005 {
        return vec![(clip_start, clip_end, base)];
    }
    let mut cuts = vec![clip_start, clip_end];
    for r in regions {
        if !r.enabled || r.end_secs <= r.start_secs + 0.005 {
            continue;
        }
        let s = r.start_secs.clamp(clip_start, clip_end);
        let e = r.end_secs.clamp(clip_start, clip_end);
        if e > s + 0.005 {
            cuts.push(s);
            cuts.push(e);
        }
    }
    cuts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-4);

    let mut out: Vec<(f64, f64, f64)> = Vec::new();
    for pair in cuts.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if b - a <= 0.005 {
            continue;
        }
        let mid = 0.5 * (a + b);
        let mut mul = 1.0_f64;
        for r in regions {
            if r.enabled
                && r.end_secs > r.start_secs + 0.005
                && mid >= r.start_secs
                && mid <= r.end_secs
            {
                mul = r.speed.clamp(0.05, 100.0);
            }
        }
        let eff = (base * mul).clamp(0.05, 100.0);
        if let Some(last) = out.last_mut() {
            if (last.2 - eff).abs() < 1e-4 {
                last.1 = b;
                continue;
            }
        }
        out.push((a, b, eff));
    }
    if out.is_empty() {
        out.push((clip_start, clip_end, base));
    }
    out
}

pub(crate) fn has_active_speed_regions(
    clip_start: f64,
    clip_end: f64,
    base_speed: f64,
    regions: &[SpeedRegion],
) -> bool {
    let segs = build_speed_segments(clip_start, clip_end, base_speed, regions);
    segs.len() > 1 || (segs.len() == 1 && (segs[0].2 - base_speed).abs() > 0.001)
}

pub fn compute_output_duration_with_speed_regions(
    clip_start: f64,
    clip_end: f64,
    base_speed: f64,
    regions: &[SpeedRegion],
) -> f64 {
    build_speed_segments(clip_start, clip_end, base_speed, regions)
        .into_iter()
        .map(|(a, b, spd)| (b - a).max(0.0) / spd)
        .sum::<f64>()
        .max(0.05)
}

#[cfg(test)]
pub fn map_src_time_to_output_secs(
    t_src: f64,
    clip_start: f64,
    clip_end: f64,
    base_speed: f64,
    regions: &[SpeedRegion],
) -> f64 {
    let t = t_src.clamp(clip_start, clip_end);
    let mut acc = 0.0_f64;
    for (a, b, spd) in build_speed_segments(clip_start, clip_end, base_speed, regions) {
        if t <= a {
            break;
        }
        let end = t.min(b);
        if end > a {
            acc += (end - a) / spd;
        }
    }
    acc
}

/// Inverse of `map_src_time_to_output_secs`: maps wall-clock playback seconds elapsed since
/// `start_secs` back onto the source timeline timestamp in `[start_secs, clip_end]`.
pub fn map_output_elapsed_to_src_time(
    wall_elapsed: f64,
    start_secs: f64,
    clip_end: f64,
    base_speed: f64,
    regions: &[SpeedRegion],
) -> f64 {
    let mut rem_wall = wall_elapsed.max(0.0);
    let segs = build_speed_segments(start_secs, clip_end, base_speed, regions);
    for (a, b, spd) in &segs {
        let seg_src = (b - a).max(0.0);
        let seg_wall = seg_src / *spd;
        if rem_wall <= seg_wall + 1e-9 {
            return (a + rem_wall * *spd).clamp(*a, *b);
        }
        rem_wall -= seg_wall;
    }
    clip_end.max(start_secs)
}

/// Instantaneous effective playback speed multiplier at timeline timestamp `t_src`.
pub fn effective_speed_at(t_src: f64, base_speed: f64, regions: &[SpeedRegion]) -> f64 {
    let base = base_speed.clamp(0.05, 100.0);
    let mut mul = 1.0_f64;
    for r in regions {
        if r.enabled
            && r.end_secs > r.start_secs + 0.005
            && t_src >= r.start_secs
            && t_src <= r.end_secs
        {
            mul = r.speed.clamp(0.05, 100.0);
        }
    }
    (base * mul).clamp(0.05, 100.0)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceAudioSettings {
    /// Gain multiplier for the source clip's embedded audio (1.0 = 100%, up to 10.0 = 1000%).
    pub volume: f32,
    /// Pitch shift in semitones (-12.0 ..= +12.0).
    pub pitch_semitones: f32,
    /// Timed regions where the source clip's embedded audio is muted.
    pub mute_regions: Vec<AudioMuteRegion>,
    /// Expanded audio mixing FX (EQ bass/treble, echo, distortion, bitcrush, radio, flanger, tremolo, reverse).
    #[serde(default)]
    pub audio_fx: AudioFxSettings,
}

impl Default for SourceAudioSettings {
    fn default() -> Self {
        Self {
            volume: 1.0,
            pitch_semitones: 0.0,
            mute_regions: Vec::new(),
            audio_fx: AudioFxSettings::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioFxSettings {
    #[serde(default)]
    pub bass_db: f32,
    #[serde(default)]
    pub treble_db: f32,
    #[serde(default)]
    pub echo_mix: f32,
    #[serde(default = "default_echo_delay_ms")]
    pub echo_delay_ms: u32,
    #[serde(default)]
    pub distortion: f32,
    #[serde(default)]
    pub bitcrush: f32,
    #[serde(default)]
    pub radio_filter: bool,
    #[serde(default)]
    pub flanger: bool,
    #[serde(default)]
    pub tremolo_hz: f32,
    #[serde(default)]
    pub reverse: bool,
}

fn default_echo_delay_ms() -> u32 {
    280
}

impl Default for AudioFxSettings {
    fn default() -> Self {
        Self {
            bass_db: 0.0,
            treble_db: 0.0,
            echo_mix: 0.0,
            echo_delay_ms: 280,
            distortion: 0.0,
            bitcrush: 0.0,
            radio_filter: false,
            flanger: false,
            tremolo_hz: 0.0,
            reverse: false,
        }
    }
}

impl AudioFxSettings {
    pub fn is_active(&self) -> bool {
        self.bass_db.abs() > 0.1
            || self.treble_db.abs() > 0.1
            || self.echo_mix > 0.01
            || self.distortion > 0.01
            || self.bitcrush > 0.01
            || self.radio_filter
            || self.flanger
            || self.tremolo_hz > 0.05
            || self.reverse
    }

    pub fn hash_into<H: std::hash::Hasher>(&self, h: &mut H) {
        use std::hash::Hash;
        self.bass_db.to_bits().hash(h);
        self.treble_db.to_bits().hash(h);
        self.echo_mix.to_bits().hash(h);
        self.echo_delay_ms.hash(h);
        self.distortion.to_bits().hash(h);
        self.bitcrush.to_bits().hash(h);
        self.radio_filter.hash(h);
        self.flanger.hash(h);
        self.tremolo_hz.to_bits().hash(h);
        self.reverse.hash(h);
    }
}

pub fn build_audio_fx_filters(fx: &AudioFxSettings) -> Vec<String> {
    let mut out = Vec::new();
    if fx.radio_filter {
        out.push("highpass=f=320,lowpass=f=3000".to_string());
    }
    if fx.bass_db.abs() > 0.1 {
        let g = fx.bass_db.clamp(-24.0, 36.0);
        out.push(format!("bass=g={g:.1}:f=100"));
    }
    if fx.treble_db.abs() > 0.1 {
        let g = fx.treble_db.clamp(-24.0, 36.0);
        out.push(format!("treble=g={g:.1}:f=3500"));
    }
    if fx.distortion > 0.01 {
        let d = fx.distortion.clamp(0.0, 1.0);
        let boost = 1.0 + d * 18.0;
        out.push(format!("volume={boost:.2},alimiter=limit=0.55:attack=1:release=20"));
    }
    if fx.bitcrush > 0.01 {
        let b = fx.bitcrush.clamp(0.0, 1.0);
        let bits = (16.0 - b * 13.0).round().clamp(2.0, 16.0) as u32;
        let samples = (1.0 + b * 24.0).round().clamp(1.0, 64.0) as u32;
        out.push(format!("acrusher=bits={bits}:samples={samples}:mode=log"));
    }
    if fx.flanger {
        out.push("flanger=delay=4:depth=5:regen=35:speed=0.7".to_string());
    }
    if fx.tremolo_hz > 0.05 {
        let f = fx.tremolo_hz.clamp(0.1, 20.0);
        out.push(format!("tremolo=f={f:.2}:d=0.85"));
    }
    if fx.echo_mix > 0.01 {
        let m = fx.echo_mix.clamp(0.0, 1.0);
        let d_ms = fx.echo_delay_ms.clamp(40, 1500);
        out.push(format!("aecho=0.8:0.85:{d_ms}:{m:.2}"));
    }
    if fx.reverse {
        out.push("areverse".to_string());
    }
    out
}

/// Which audio track a timed paintable `AudioEffectRegion` applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AudioEffectTarget {
    /// Apply ONLY to the main clip's source audio (leaving sub-clips untouched).
    MainClipOnly,
    /// Apply to all mixed audio (main clip + all sub-clips).
    AllAudio,
    /// Apply ONLY to a specific external audio sub-clip (`ExternalAudioConfig.id`).
    ExternalAudio(u64),
    /// Apply ONLY to a specific video overlay's audio (`ImageOverlay.id`).
    OverlayAudio(u64),
}

impl Default for AudioEffectTarget {
    fn default() -> Self {
        Self::MainClipOnly
    }
}

/// A timed, paintable audio effect section on the timeline (works for Main Clip Only, All Audio,
/// or any individual external audio / video overlay sub-clip in both live preview and export).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioEffectRegion {
    pub id: u64,
    pub enabled: bool,
    pub start_secs: f64,
    pub end_secs: f64,
    #[serde(default)]
    pub target: AudioEffectTarget,
    /// Pitch shift in semitones during `[start_secs, end_secs]` (`-24..=+24`, default `0.0`).
    #[serde(default)]
    pub pitch_semitones: f32,
    #[serde(default)]
    pub fx: AudioFxSettings,
}

impl AudioEffectRegion {
    pub fn is_active(&self) -> bool {
        self.enabled
            && self.end_secs > self.start_secs + 0.005
            && (self.fx.is_active() || self.pitch_semitones.abs() > 0.05)
    }

    pub fn summary_label(&self) -> String {
        let mut tags: Vec<String> = Vec::new();
        if self.pitch_semitones.abs() > 0.05 {
            tags.push(format!("Pitch {:+.1}", self.pitch_semitones));
        }
        if self.fx.bass_db.abs() > 0.1 {
            tags.push(format!("Bass {:+.0}dB", self.fx.bass_db));
        }
        if self.fx.treble_db.abs() > 0.1 {
            tags.push(format!("Treble {:+.0}dB", self.fx.treble_db));
        }
        if self.fx.distortion > 0.01 {
            tags.push("Distort".to_string());
        }
        if self.fx.bitcrush > 0.01 {
            tags.push("Bitcrush".to_string());
        }
        if self.fx.echo_mix > 0.01 {
            tags.push("Echo".to_string());
        }
        if self.fx.radio_filter {
            tags.push("Radio".to_string());
        }
        if self.fx.flanger {
            tags.push("Flanger".to_string());
        }
        if self.fx.tremolo_hz > 0.05 {
            tags.push("Tremolo".to_string());
        }
        if self.fx.reverse {
            tags.push("Reverse".to_string());
        }
        if tags.is_empty() {
            "Audio FX".to_string()
        } else {
            tags.join(" + ")
        }
    }
}

/// Compile timed paintable `AudioEffectRegion`s matching `target` over `[clip_start, clip_end]` into
/// a dry/wet gated FFmpeg filter graph stage — shared by BOTH live preview (`player.rs`) and export!
#[allow(clippy::too_many_arguments)]
pub fn compile_timed_audio_fx_regions(
    regions: &[AudioEffectRegion],
    target: AudioEffectTarget,
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    in_label: &str,
    out_label: &str,
    tag_prefix: &str,
) -> Option<String> {
    let spd = speed.clamp(0.05, 100.0);
    let mut matching: Vec<(f64, f64, &AudioEffectRegion)> = Vec::new();
    for r in regions {
        if !r.is_active() || r.target != target {
            continue;
        }
        let s = r.start_secs.max(clip_start);
        let e = r.end_secs.min(clip_end);
        if e <= s + 0.005 {
            continue;
        }
        let rs = ((s - clip_start).max(0.0)) / spd;
        let re = ((e - clip_start).max(0.005)) / spd;
        matching.push((rs, re, r));
    }
    if matching.is_empty() {
        return None;
    }

    let mut parts: Vec<String> = Vec::new();
    let mut cur_in = in_label.to_string();
    for (idx, (rs, re, reg)) in matching.iter().enumerate() {
        let is_last = idx + 1 == matching.len();
        let stage_out = if is_last {
            out_label.to_string()
        } else {
            format!("[{tag_prefix}s{idx}]")
        };
        let tag = format!("{tag_prefix}r{idx}");
        let mut fx_no_rev = reg.fx.clone();
        let wants_reverse = fx_no_rev.reverse;
        fx_no_rev.reverse = false;

        let mut wet_filters: Vec<String> = Vec::new();
        if let Some(ps) = build_pitch_and_speed_audio_filter(1.0, reg.pitch_semitones, 48000) {
            wet_filters.push(ps);
        }
        wet_filters.extend(build_audio_fx_filters(&fx_no_rev));

        let expr = format!("between(t,{rs:.4},{re:.4})");
        if wants_reverse {
            let delay_ms = (rs * 1000.0).round().max(0.0) as u64;
            let mut seg_chain = format!(
                "atrim=start={rs:.4}:end={re:.4},asetpts=PTS-STARTPTS,areverse"
            );
            if !wet_filters.is_empty() {
                seg_chain.push(',');
                seg_chain.push_str(&wet_filters.join(","));
            }
            if delay_ms > 0 {
                seg_chain.push_str(&format!(",adelay={delay_ms}|{delay_ms}"));
            }
            parts.push(format!(
                "{cur_in}asplit[{tag}a][{tag}b];[{tag}a]volume=enable='{expr}':volume=0[{tag}ac];[{tag}b]{seg_chain}[{tag}bc];[{tag}ac][{tag}bc]amix=inputs=2:duration=first:dropout_transition=0:normalize=0{stage_out}"
            ));
        } else if !wet_filters.is_empty() {
            let chain = wet_filters.join(",");
            parts.push(format!(
                "{cur_in}asplit[{tag}a][{tag}b];[{tag}a]volume=enable='{expr}':volume=0[{tag}ac];[{tag}b]{chain},volume=enable='not({expr})':volume=0[{tag}bc];[{tag}ac][{tag}bc]amix=inputs=2:duration=first:dropout_transition=0:normalize=0{stage_out}"
            ));
        } else {
            continue;
        }
        cur_in = stage_out;
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join(";"))
    }
}

impl SourceAudioSettings {
    pub fn has_modifications(&self) -> bool {
        (self.volume - 1.0).abs() > 0.005
            || self.pitch_semitones.abs() > 0.01
            || self.audio_fx.is_active()
            || self
                .mute_regions
                .iter()
                .any(|m| m.enabled && m.end_secs > m.start_secs + 0.005)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExternalAudioConfig {
    pub id: u64,
    pub path: PathBuf,
    pub name: String,
    pub enabled: bool,
    pub mode: ExternalAudioMode,
    pub volume: f32,
    /// Start offset inside the external audio file itself (skip first N seconds of the file).
    pub offset_secs: f64,
    /// Optional stop timestamp inside the external audio file itself (`None` = play until audio ends).
    pub source_end_secs: Option<f64>,
    /// Optional timestamp on the video timeline when this audio begins playing (`None` = clip start).
    pub play_at_secs: Option<f64>,
    /// Optional timestamp on the video timeline when this audio stops playing (`None` = play full audio / clip end).
    pub end_at_secs: Option<f64>,
    /// Probed duration of the audio file itself (used for timeline bar sizing).
    pub audio_duration_secs: Option<f64>,
    /// Playback speed multiplier (`1.0` for normal audio; set from video overlay speed or audio speed slider).
    pub playback_speed: f64,
    /// Pitch shift in semitones (`-12.0..=+12.0`, default `0.0`).
    pub pitch_semitones: f32,
    /// Whether to loop audio when shorter than its active timeline window (used by looping video overlays).
    pub loop_audio: bool,
    /// Expanded audio mixing FX (EQ bass/treble, echo, distortion, bitcrush, radio, flanger, tremolo, reverse).
    #[serde(default)]
    pub audio_fx: AudioFxSettings,
}

impl ExternalAudioConfig {
    /// Effective source sub-range `[src_start, src_end]` inside the external audio file itself.
    pub fn resolved_source_window(&self) -> (f64, Option<f64>) {
        let probed = self
            .audio_duration_secs
            .filter(|d| d.is_finite() && *d > 0.0);
        let src_start = match probed {
            Some(ad) => self.offset_secs.clamp(0.0, (ad - 0.05).max(0.0)),
            None => self.offset_secs.max(0.0),
        };
        let src_end = match (self.source_end_secs.filter(|e| e.is_finite() && *e > 0.0), probed) {
            (Some(se), Some(ad)) => Some(se.min(ad).max(src_start + 0.05)),
            (Some(se), None) => Some(se.max(src_start + 0.05)),
            (None, Some(ad)) => Some(ad),
            (None, None) => None,
        };
        (src_start, src_end)
    }

    /// Resolve the `[start, end]` span on a video timeline:
    /// - Unspecified `play_at_secs` tracks `clip_start`.
    /// - Unspecified `end_at_secs` defaults to the shorter of `clip_end` and the audio clip's
    ///   actual remaining playable duration (`start + remaining_source_dur`), so a short 3s clip
    ///   ends cleanly at 3s while a longer track still caps at and grows with `clip_end`.
    pub fn resolved_timeline_span(
        &self,
        clip_start: f64,
        clip_end: f64,
        video_duration: f64,
    ) -> (f64, f64) {
        let dur = video_duration.max(0.05);
        let c_start = clip_start.clamp(0.0, dur);
        let c_end = clip_end.clamp(c_start, dur);
        let start = self.play_at_secs.unwrap_or(c_start).clamp(0.0, dur);
        let default_end = if !self.loop_audio {
            let (src_start, src_end) = self.resolved_source_window();
            if let Some(se) = src_end {
                let speed = self.playback_speed.clamp(0.1, 16.0);
                let playable = ((se - src_start).max(0.05)) / speed;
                c_end.min(start + playable)
            } else {
                c_end
            }
        } else {
            c_end
        };
        let end = self
            .end_at_secs
            .unwrap_or(default_end)
            .clamp((start + 0.05).min(dur), dur);
        (start, end)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AspectFitMode {
    Crop,
    Pad,
}

impl AspectFitMode {
    pub fn label(self) -> &'static str {
        match self {
            AspectFitMode::Crop => "Crop to fill",
            AspectFitMode::Pad => "Pad (bars)",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdvancedExportSettings {
    pub lossless: bool,
    pub crf: Option<u32>,
    pub video_bitrate_kbps: Option<u32>,
    pub encoder_preset: String,
    pub pix_fmt: String,
    pub audio_bitrate_kbps: u32,
    pub extra_args: String,
}

impl AdvancedExportSettings {
    pub fn from_preset(
        codec: CodecPreset,
        quality: QualityPreset,
        avail: &AvailableEncoders,
    ) -> Self {
        let encoder = codec.resolve_video_encoder(avail).unwrap_or("");
        let audio_bitrate_kbps = match quality {
            QualityPreset::Lossless => 320,
            QualityPreset::High => 192,
            QualityPreset::Medium => 128,
            QualityPreset::Low => 96,
        };

        match encoder {
            "libx264" => match quality {
                QualityPreset::Lossless => Self {
                    lossless: true,
                    crf: Some(0),
                    video_bitrate_kbps: None,
                    encoder_preset: "slow".to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                },
                QualityPreset::High => Self {
                    lossless: false,
                    crf: Some(18),
                    video_bitrate_kbps: None,
                    encoder_preset: "slow".to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                },
                QualityPreset::Medium => Self {
                    lossless: false,
                    crf: Some(23),
                    video_bitrate_kbps: None,
                    encoder_preset: "medium".to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                },
                QualityPreset::Low => Self {
                    lossless: false,
                    crf: Some(30),
                    video_bitrate_kbps: None,
                    encoder_preset: "fast".to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                },
            },
            "libopenh264" => {
                let (kbps, profile) = match quality {
                    QualityPreset::Lossless => (25_000, "high"),
                    QualityPreset::High => (8_000, "high"),
                    QualityPreset::Medium => (4_000, "high"),
                    QualityPreset::Low => (1_500, "main"),
                };
                Self {
                    lossless: false,
                    crf: None,
                    video_bitrate_kbps: Some(kbps),
                    encoder_preset: profile.to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                }
            }
            "libvpx-vp9" => match quality {
                QualityPreset::Lossless => Self {
                    lossless: true,
                    crf: Some(0),
                    video_bitrate_kbps: None,
                    encoder_preset: "2".to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                },
                QualityPreset::High => Self {
                    lossless: false,
                    crf: Some(20),
                    video_bitrate_kbps: None,
                    encoder_preset: "2".to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                },
                QualityPreset::Medium => Self {
                    lossless: false,
                    crf: Some(30),
                    video_bitrate_kbps: None,
                    encoder_preset: "3".to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                },
                QualityPreset::Low => Self {
                    lossless: false,
                    crf: Some(40),
                    video_bitrate_kbps: None,
                    encoder_preset: "4".to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                },
            },
            "libsvtav1" => match quality {
                QualityPreset::Lossless => Self {
                    lossless: true,
                    crf: Some(0),
                    video_bitrate_kbps: None,
                    encoder_preset: "6".to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                },
                QualityPreset::High => Self {
                    lossless: false,
                    crf: Some(24),
                    video_bitrate_kbps: None,
                    encoder_preset: "6".to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                },
                QualityPreset::Medium => Self {
                    lossless: false,
                    crf: Some(32),
                    video_bitrate_kbps: None,
                    encoder_preset: "7".to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                },
                QualityPreset::Low => Self {
                    lossless: false,
                    crf: Some(42),
                    video_bitrate_kbps: None,
                    encoder_preset: "8".to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                },
            },
            "libaom-av1" => {
                let (lossless, crf, cpu_used) = match quality {
                    QualityPreset::Lossless => (true, 0, "6"),
                    QualityPreset::High => (false, 24, "6"),
                    QualityPreset::Medium => (false, 32, "7"),
                    QualityPreset::Low => (false, 42, "8"),
                };
                Self {
                    lossless,
                    crf: Some(crf),
                    video_bitrate_kbps: None,
                    encoder_preset: cpu_used.to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                }
            }
            "libx265" => {
                let (lossless, crf, preset) = match quality {
                    QualityPreset::Lossless => (true, 0, "slow"),
                    QualityPreset::High => (false, 20, "slow"),
                    QualityPreset::Medium => (false, 26, "medium"),
                    QualityPreset::Low => (false, 33, "fast"),
                };
                Self {
                    lossless,
                    crf: Some(crf),
                    video_bitrate_kbps: None,
                    encoder_preset: preset.to_string(),
                    pix_fmt: "yuv420p".to_string(),
                    audio_bitrate_kbps,
                    extra_args: String::new(),
                }
            }
            "ffv1" => Self {
                lossless: true,
                crf: None,
                video_bitrate_kbps: None,
                encoder_preset: "level 3".to_string(),
                pix_fmt: "yuv420p".to_string(),
                audio_bitrate_kbps: 0,
                extra_args: String::new(),
            },
            _ => Self {
                lossless: false,
                crf: Some(23),
                video_bitrate_kbps: None,
                encoder_preset: "medium".to_string(),
                pix_fmt: "yuv420p".to_string(),
                audio_bitrate_kbps,
                extra_args: String::new(),
            },
        }
    }

    pub fn summary(
        &self,
        codec: CodecPreset,
        avail: &AvailableEncoders,
        web_optimize: bool,
        budget: Option<BitrateBudget>,
    ) -> String {
        let encoder = codec.resolve_video_encoder(avail).unwrap_or("unavailable");
        let mut parts = vec![encoder.to_string()];

        if let Some(b) = budget {
            parts.push(format!("{}k VBR", b.video_kbps));
            if !self.encoder_preset.is_empty() && encoder != "ffv1" {
                parts.push(format!(
                    "{} {}",
                    preset_short_label(encoder),
                    self.encoder_preset
                ));
            }
        } else if encoder == "ffv1" {
            parts.push("bit-exact lossless".to_string());
        } else if self.lossless {
            parts.push("lossless".to_string());
            if !self.encoder_preset.is_empty() {
                parts.push(format!(
                    "{} {}",
                    preset_short_label(encoder),
                    self.encoder_preset
                ));
            }
        } else {
            if let Some(crf) = self.crf {
                parts.push(format!("CRF {crf}"));
            } else if let Some(kbps) = self.video_bitrate_kbps {
                parts.push(format!("{kbps}k"));
            }
            if !self.encoder_preset.is_empty() {
                parts.push(format!(
                    "{} {}",
                    preset_short_label(encoder),
                    self.encoder_preset
                ));
            }
        }

        let effective_pix = if web_optimize {
            "yuv420p"
        } else {
            self.pix_fmt.as_str()
        };
        if !effective_pix.is_empty() && encoder != "ffv1" {
            parts.push(effective_pix.to_string());
        }

        if codec == CodecPreset::Ffv1 {
            parts.push("FLAC".to_string());
        } else {
            let a_codec = if codec == CodecPreset::Vp9 && avail.has("libopus") {
                "Opus"
            } else {
                "AAC"
            };
            let a_kbps = budget
                .map(|b| b.audio_kbps)
                .unwrap_or(self.audio_bitrate_kbps);
            if a_kbps > 0 {
                parts.push(format!("{a_codec} {a_kbps}k"));
            }
        }

        parts.join(" • ")
    }
}

pub fn preset_short_label(encoder: &str) -> &'static str {
    match encoder {
        "libvpx-vp9" | "libaom-av1" => "cpu-used",
        "libopenh264" => "profile",
        _ => "preset",
    }
}

pub fn preset_choices_for_encoder(encoder: &str) -> &'static [&'static str] {
    match encoder {
        "libx264" | "libx265" => &[
            "ultrafast",
            "superfast",
            "veryfast",
            "faster",
            "fast",
            "medium",
            "slow",
            "slower",
            "veryslow",
        ],
        "libsvtav1" => &["2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12"],
        "libvpx-vp9" => &["0", "1", "2", "3", "4", "5"],
        "libaom-av1" => &["4", "5", "6", "7", "8"],
        "libopenh264" => &["constrained_baseline", "main", "high"],
        _ => &[],
    }
}

pub fn encoder_supports_crf(encoder: &str) -> bool {
    matches!(
        encoder,
        "libx264" | "libx265" | "libvpx-vp9" | "libsvtav1" | "libaom-av1"
    )
}

pub fn encoder_supports_lossless(encoder: &str) -> bool {
    matches!(
        encoder,
        "libx264" | "libx265" | "libvpx-vp9" | "libsvtav1" | "libaom-av1" | "ffv1"
    )
}

pub fn encoder_crf_max(encoder: &str) -> u32 {
    match encoder {
        "libvpx-vp9" | "libsvtav1" | "libaom-av1" => 63,
        _ => 51,
    }
}

pub fn split_extra_args(raw: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;

    for ch in raw.chars() {
        match quote {
            Some(q) if ch == q => {
                quote = None;
            }
            Some(_) => current.push(ch),
            None if ch == '\'' || ch == '"' => {
                quote = Some(ch);
            }
            None if ch.is_whitespace() => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            None => current.push(ch),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

#[derive(Debug, Clone)]
pub struct AvailableEncoders {
    names: HashSet<String>,
}

impl AvailableEncoders {
    pub fn detect() -> Self {
        let mut names = HashSet::new();
        if let Ok(output) = crate::platform::tool_command("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .output()
        {
            let text = String::from_utf8_lossy(&output.stdout);
            for line in text.lines() {
                let trimmed = line.trim();
                let mut cols = trimmed.split_whitespace();
                let Some(flags) = cols.next() else { continue };
                let Some(name) = cols.next() else { continue };
                if flags.len() == 6 && (flags.starts_with('V') || flags.starts_with('A')) {
                    names.insert(name.to_string());
                }
            }
        }
        Self { names }
    }

    pub fn has(&self, encoder: &str) -> bool {
        self.names.contains(encoder)
    }
}

#[derive(Debug, Clone)]
pub struct ExportRequest {
    pub media: MediaInfo,
    /// Optional multi-clip sequence played back-to-back. If empty, falls back to single `media`.
    pub segments: Vec<ClipSegment>,
    pub output_path: PathBuf,
    pub start_secs: f64,
    pub end_secs: f64,
    pub speed: f64,
    pub codec: CodecPreset,
    pub advanced: AdvancedExportSettings,
    pub resolution: ResolutionPreset,
    pub aspect_ratio: AspectRatioMode,
    pub custom_aspect: Option<f64>,
    pub aspect_fit: AspectFitMode,
    pub custom_width: Option<u32>,
    pub custom_height: Option<u32>,
    pub audio_track: Option<usize>,
    pub source_audio: SourceAudioSettings,
    pub external_audios: Vec<ExternalAudioConfig>,
    pub subtitle_track: Option<usize>,
    pub caption: CaptionConfig,
    pub overlays: Vec<ImageOverlay>,
    pub effects: Vec<crate::effects::VideoEffect>,
    pub speed_regions: Vec<SpeedRegion>,
    /// Timed paintable audio effect regions targeting MainClipOnly, AllAudio, or individual sub-clips.
    pub audio_effect_regions: Vec<AudioEffectRegion>,
    /// Optional explicit output framerate (None = auto/source, preserving high-FPS overlays).
    pub output_fps: Option<f64>,
    /// When `false`, exports audio only (no video stream) from the active audio tracks.
    pub include_video: bool,
    pub web_optimize: bool,
    pub target_size_mb: Option<f64>,
    /// When `true` (default), target-filesize mode may also step down resolution on extreme budgets;
    /// when `false`, resolution is preserved and only bitrate is crushed to hit target size.
    pub allow_resolution_resize: bool,
}

/// One active clip slice overlapping `[start_secs, end_secs]` of a sequence export.
#[derive(Debug, Clone)]
pub(crate) struct ActiveClipSlice {
    pub seg: ClipSegment,
    pub local_start: f64,
    pub local_dur: f64,
}

pub(crate) fn resolve_active_clip_slices(
    segments: &[ClipSegment],
    fallback_media: &MediaInfo,
    fallback_audio: Option<usize>,
    fallback_sub: Option<usize>,
    start_secs: f64,
    end_secs: f64,
) -> Vec<ActiveClipSlice> {
    let eff_segs: Vec<ClipSegment> = if segments.is_empty() {
        let mut s = ClipSegment::from_media(1, fallback_media.clone());
        s.audio_track = fallback_audio;
        s.subtitle_track = fallback_sub;
        vec![s]
    } else {
        segments.to_vec()
    };
    let spans = crate::media::sequence_spans(&eff_segs);
    let mut out = Vec::new();
    for (idx, g_start, g_end) in spans {
        let ov_s = g_start.max(start_secs);
        let ov_e = g_end.min(end_secs);
        if ov_e <= ov_s + 0.005 {
            continue;
        }
        let seg = &eff_segs[idx];
        let seg_spd = seg.effective_speed();
        let (seg_trim_start, _) = seg.resolved_trim_bounds();
        out.push(ActiveClipSlice {
            seg: seg.clone(),
            local_start: if seg.is_static_duration() {
                seg_trim_start
            } else {
                seg_trim_start + (ov_s - g_start).max(0.0) * seg_spd
            },
            local_dur: (ov_e - ov_s).max(0.05),
        });
    }
    if out.is_empty() && !eff_segs.is_empty() {
        let (seg_trim_start, _) = eff_segs[0].resolved_trim_bounds();
        out.push(ActiveClipSlice {
            seg: eff_segs[0].clone(),
            local_start: seg_trim_start,
            local_dur: (end_secs - start_secs).max(0.05),
        });
    }
    out
}

/// Kind of overlay layer fed into FFmpeg's `filter_complex`.
pub(crate) enum OverlayLayerKind {
    StaticPng,
    AnimatedApng {
        loop_playback: bool,
    },
    Video {
        target_w: u32,
        target_h: u32,
        box_w: u32,
        box_h: u32,
        rotation_deg: f32,
        opacity: f32,
        effective_speed: f64,
        phase_secs: f64,
        loop_playback: bool,
    },
}

/// One overlay layer (static PNG, animated APNG, or direct video stream) with placement & timing.
pub(crate) struct TimedOverlayLayer {
    pub path: PathBuf,
    pub kind: OverlayLayerKind,
    pub x: i32,
    pub y: i32,
    pub enable_window: Option<(f64, f64)>,
    pub anim_fps: f64,
    pub item_fx_filters: Vec<String>,
}

impl TimedOverlayLayer {
    pub(crate) fn is_animated(&self) -> bool {
        !matches!(self.kind, OverlayLayerKind::StaticPng)
    }
}

/// Attach a `TimedOverlayLayer`'s input args to `cmd` (shared by video & animated exports).
pub(crate) fn attach_overlay_layer_input(cmd: &mut Command, layer: &TimedOverlayLayer) {
    match &layer.kind {
        OverlayLayerKind::StaticPng => {
            cmd.arg("-i").arg(&layer.path);
        }
        OverlayLayerKind::AnimatedApng { loop_playback } => {
            if *loop_playback {
                cmd.args(["-ignore_loop", "0"]);
            }
            cmd.arg("-i").arg(&layer.path);
        }
        OverlayLayerKind::Video {
            phase_secs,
            loop_playback,
            ..
        } => {
            if *loop_playback {
                cmd.args(["-stream_loop", "-1"]);
            }
            if *phase_secs > 0.005 {
                cmd.args(["-ss", &format!("{phase_secs:.6}")]);
            }
            cmd.arg("-i").arg(&layer.path);
        }
    }
}

/// Append the FFmpeg `filter_complex` stages for one `TimedOverlayLayer`, returning the next video label.
pub(crate) fn append_overlay_layer_filter(
    parts: &mut Vec<String>,
    current_v: &str,
    ov_idx: usize,
    layer_k: usize,
    layer: &TimedOverlayLayer,
) -> String {
    let next_v = format!("[vov{layer_k}]");
    let x = layer.x;
    let y = layer.y;
    let enable_clause = match layer.enable_window {
        Some((t0, t1)) => format!(":enable='between(t,{t0:.4},{t1:.4})'"),
        None => String::new(),
    };

    match &layer.kind {
        OverlayLayerKind::StaticPng => {
            parts.push(format!(
                "{current_v}[{ov_idx}:v]overlay=x={x}:y={y}:format=auto{enable_clause}{next_v}"
            ));
        }
        OverlayLayerKind::AnimatedApng { loop_playback } => {
            let t0 = layer.enable_window.map(|(s, _)| s).unwrap_or(0.0);
            let mut vf: Vec<String> = Vec::new();
            if t0 > 0.002 {
                vf.push(format!("setpts=PTS-STARTPTS+{t0:.4}/TB"));
            } else if !layer.item_fx_filters.is_empty() {
                vf.push("setpts=PTS-STARTPTS".to_string());
            }
            if !layer.item_fx_filters.is_empty() {
                vf.push("format=rgba".to_string());
                vf.extend(layer.item_fx_filters.iter().cloned());
            }
            let ov_label = if !vf.is_empty() {
                let shifted = format!("[ovsrc{layer_k}]");
                parts.push(format!("[{ov_idx}:v]{}{shifted}", vf.join(",")));
                shifted
            } else {
                format!("[{ov_idx}:v]")
            };
            let end_opt = if *loop_playback {
                "shortest=1"
            } else {
                "eof_action=pass"
            };
            parts.push(format!(
                "{current_v}{ov_label}overlay=x={x}:y={y}:format=auto:{end_opt}{enable_clause}{next_v}"
            ));
        }
        OverlayLayerKind::Video {
            target_w,
            target_h,
            box_w,
            box_h,
            rotation_deg,
            opacity,
            effective_speed,
            loop_playback,
            ..
        } => {
            let mut vf = vec![
                format!("scale={target_w}:{target_h}:flags=lanczos"),
                "format=rgba".to_string(),
            ];
            let t0 = layer.enable_window.map(|(s, _)| s).unwrap_or(0.0);
            let spd = effective_speed.clamp(0.0625, 32.0);
            if t0 > 0.002 {
                vf.push(format!("setpts=(PTS-STARTPTS)/{spd:.6}+{t0:.4}/TB"));
            } else if (spd - 1.0).abs() > 0.001 {
                vf.push(format!("setpts=(PTS-STARTPTS)/{spd:.6}"));
            } else {
                vf.push("setpts=PTS-STARTPTS".to_string());
            }
            if !layer.item_fx_filters.is_empty() {
                vf.extend(layer.item_fx_filters.iter().cloned());
                vf.push("format=rgba".to_string());
            }
            if *opacity < 0.995 {
                vf.push(format!("colorchannelmixer=aa={:.4}", opacity.clamp(0.0, 1.0)));
            }
            let norm_rot = rotation_deg.rem_euclid(360.0);
            if norm_rot >= 0.05 && (360.0 - norm_rot) >= 0.05 {
                let rad = rotation_deg.to_radians();
                vf.push(format!("rotate={rad:.6}:ow={box_w}:oh={box_h}:c=0x00000000"));
            }
            let ov_label = format!("[ovsrc{layer_k}]");
            parts.push(format!("[{ov_idx}:v:0]{}{ov_label}", vf.join(",")));

            let end_opt = if *loop_playback {
                "shortest=1"
            } else {
                "eof_action=pass"
            };
            parts.push(format!(
                "{current_v}{ov_label}overlay=x={x}:y={y}:format=auto:{end_opt}{enable_clause}{next_v}"
            ));
        }
    }

    next_v
}

/// Pre-rendered visual overlay assets (optional top banner + ordered image/on-video-text overlay layers).
pub(crate) struct PreparedVisualLayers {
    pub out_w: u32,
    pub out_h: u32,
    pub final_w: u32,
    pub final_h: u32,
    pub banner_png: Option<PathBuf>,
    /// Optional Demotivational poster frame PNG + `(vid_x, vid_y)` placement of the inner video.
    pub poster_png: Option<(PathBuf, u32, u32)>,
    pub overlay_layers: Vec<TimedOverlayLayer>,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_visual_layers_with_fps(
    caption: &CaptionConfig,
    overlays: &[ImageOverlay],
    out_w: u32,
    out_h: u32,
    clip_start_secs: f64,
    clip_end_secs: f64,
    speed: f64,
    base_fps_for_text: f64,
    work_dir: &Path,
) -> Result<PreparedVisualLayers, ExportError> {
    let mut final_w = out_w;
    let mut final_h = out_h;
    let mut banner_png = None;
    let mut poster_png = None;
    let mut on_video_text_img: Option<image::RgbaImage> = None;
    let mut timed_text_layers: Vec<crate::caption::TimedCaptionLayer> = Vec::new();
    let mut animated_text_layers: Vec<crate::caption::AnimatedCaptionLayer> = Vec::new();

    if caption.is_active() {
        let font = load_font_choice(&caption.font)
            .or_else(|| load_font_choice(&FontChoice::Builtin(BuiltinFont::CondensedBold)))
            .ok_or_else(|| ExportError::Message("Failed to load caption font.".to_string()))?;
        if let Some(rendered) = crate::caption::render_caption_layers(caption, &font, out_w, out_h) {
            if let Some(banner) = rendered.banner {
                let _ = fs::create_dir_all(work_dir);
                match caption.banner_position {
                    crate::caption::BannerPosition::Left
                    | crate::caption::BannerPosition::Right => {
                        final_w = out_w + banner.width();
                    }
                    crate::caption::BannerPosition::Above
                    | crate::caption::BannerPosition::Below => {
                        final_h = out_h + banner.height();
                    }
                }
                let path = work_dir.join("caption_banner.png");
                save_overlay_png(&banner, &path).map_err(ExportError::Message)?;
                banner_png = Some(path);
            }
            if let Some(poster) = rendered.poster {
                let _ = fs::create_dir_all(work_dir);
                final_w = poster.image.width();
                final_h = poster.image.height();
                let path = work_dir.join("caption_poster.png");
                save_overlay_png(&poster.image, &path).map_err(ExportError::Message)?;
                poster_png = Some((path, poster.vid_x, poster.vid_y));
            }
            for layer in rendered.on_video_layers {
                if layer.start_secs.is_none() && layer.end_secs.is_none() && on_video_text_img.is_none() {
                    on_video_text_img = Some(layer.image);
                } else {
                    timed_text_layers.push(layer);
                }
            }
            animated_text_layers = rendered.animated_text_layers;
        }
    }

    let speed = speed.clamp(0.25, 16.0);
    let clip_dur = (clip_end_secs - clip_start_secs).max(0.05);
    let out_dur = clip_dur / speed;

    // Preserve exact z-order across static images, animated images, and video overlays:
    // - Consecutive static overlays sharing an enable window collapse into one full-canvas PNG.
    // - Each animated image (GIF/WebP/APNG) becomes a tight-bounded lossless APNG layer.
    // - Each video overlay streams directly from its full-resolution video file in FFmpeg.
    enum LayerSpec {
        StaticGroup {
            window: Option<(f64, f64)>,
            overlays: Vec<ImageOverlay>,
        },
        AnimatedImage {
            window: Option<(f64, f64)>,
            phase_secs: f64,
            overlay: ImageOverlay,
        },
        KeyframedImage {
            window: Option<(f64, f64)>,
            overlay: ImageOverlay,
        },
        KeyframedVideo {
            window: Option<(f64, f64)>,
            phase_secs: f64,
            overlay: ImageOverlay,
        },
        Video {
            window: Option<(f64, f64)>,
            phase_secs: f64,
            overlay: ImageOverlay,
        },
    }

    let mut specs: Vec<LayerSpec> = Vec::new();
    for ov in overlays {
        if !ov.enabled || !ov.video_enabled || !ov.has_any_visible_opacity() {
            continue;
        }
        let window = if ov.has_custom_timing() {
            let s = ov.start_secs.unwrap_or(clip_start_secs).max(clip_start_secs);
            let e = ov.end_secs.unwrap_or(clip_end_secs).min(clip_end_secs);
            if e <= s + 0.005 {
                continue; // Outside exported clip range
            }
            let t0 = ((s - clip_start_secs) / speed).clamp(0.0, out_dur);
            let t1 = ((e - clip_start_secs) / speed).clamp(0.0, out_dur);
            if t0 <= 0.002 && t1 >= out_dur - 0.002 {
                None
            } else {
                Some((t0, t1))
            }
        } else {
            None
        };

        if ov.is_video {
            let ov_origin = ov.start_secs.unwrap_or(clip_start_secs);
            let ov_spd = ov.playback_speed.clamp(0.25, 8.0);
            let src_start = ov.source_start_secs.max(0.0);
            let src_end = ov
                .source_end_secs
                .filter(|&e| e > src_start + 0.05)
                .unwrap_or(ov.anim_duration_secs.max(src_start));
            let span = (src_end - src_start).max(0.0);
            let elapsed_media = if ov_origin < clip_start_secs {
                (clip_start_secs - ov_origin).max(0.0) * ov_spd
            } else {
                0.0
            };
            let phase_secs = if span > 0.05 {
                let offset = if ov.loop_playback {
                    elapsed_media.rem_euclid(span)
                } else {
                    elapsed_media.min(span)
                };
                src_start + offset
            } else {
                src_start + elapsed_media
            };
            if ov.has_motion_animation() {
                specs.push(LayerSpec::KeyframedVideo {
                    window,
                    phase_secs: elapsed_media / ov_spd,
                    overlay: ov.clone(),
                });
            } else {
                specs.push(LayerSpec::Video {
                    window,
                    phase_secs,
                    overlay: ov.clone(),
                });
            }
            continue;
        }

        let has_item_fx = ov.item_effects.iter().any(|e| e.enabled);
        if ov.has_motion_animation() || (!ov.is_animated_image() && has_item_fx) {
            specs.push(LayerSpec::KeyframedImage {
                window,
                overlay: ov.clone(),
            });
            continue;
        }

        if ov.is_animated_image() {
            let ov_origin = ov.start_secs.unwrap_or(clip_start_secs);
            let phase_secs = if ov_origin < clip_start_secs {
                (clip_start_secs - ov_origin).max(0.0)
            } else {
                0.0
            };
            specs.push(LayerSpec::AnimatedImage {
                window,
                phase_secs,
                overlay: ov.clone(),
            });
            continue;
        }

        let same_static_group = match specs.last() {
            Some(LayerSpec::StaticGroup {
                window: last_w, ..
            }) => match (last_w, window) {
                (None, None) => true,
                (Some((a0, a1)), Some((b0, b1))) => {
                    (a0 - b0).abs() < 1e-4 && (a1 - b1).abs() < 1e-4
                }
                _ => false,
            },
            _ => false,
        };
        if same_static_group {
            if let Some(LayerSpec::StaticGroup { overlays: list, .. }) = specs.last_mut() {
                list.push(ov.clone());
            }
        } else {
            specs.push(LayerSpec::StaticGroup {
                window,
                overlays: vec![ov.clone()],
            });
        }
    }

    let mut overlay_layers: Vec<TimedOverlayLayer> = Vec::new();
    let mut text_consumed = false;
    let total_specs = specs.len();
    for (idx, spec) in specs.into_iter().enumerate() {
        match spec {
            LayerSpec::StaticGroup {
                window,
                overlays: group_ovs,
            } => {
                let attach_text =
                    idx + 1 == total_specs && window.is_none() && on_video_text_img.is_some();
                let text_ref = if attach_text {
                    text_consumed = true;
                    on_video_text_img.as_ref()
                } else {
                    None
                };
                if let Some(combined) =
                    render_combined_overlay_frame(&group_ovs, text_ref, out_w, out_h)
                {
                    let _ = fs::create_dir_all(work_dir);
                    let path = work_dir.join(format!("overlay_layer_{idx}.png"));
                    save_overlay_png(&combined, &path).map_err(ExportError::Message)?;
                    overlay_layers.push(TimedOverlayLayer {
                        path,
                        kind: OverlayLayerKind::StaticPng,
                        x: 0,
                        y: 0,
                        enable_window: window,
                        anim_fps: 0.0,
                        item_fx_filters: Vec::new(),
                    });
                }
            }
            LayerSpec::AnimatedImage {
                window,
                phase_secs,
                overlay,
            } => {
                let _ = fs::create_dir_all(work_dir);
                let path = work_dir.join(format!("overlay_anim_{idx}.apng"));
                let (box_x, box_y) = render_animated_overlay_apng(
                    &overlay, out_w, out_h, phase_secs, speed, &path,
                )
                .map_err(ExportError::Message)?;
                let (_, _, box_w, box_h) = overlay.tight_rotated_box(out_w, out_h);
                let item_fx_filters = crate::effects::compile_item_effects_ffmpeg_filters(
                    &overlay.item_effects,
                    clip_start_secs,
                    clip_end_secs,
                    speed,
                    box_w.max(2),
                    box_h.max(2),
                    &format!("ovfx{idx}_"),
                );
                overlay_layers.push(TimedOverlayLayer {
                    path,
                    kind: OverlayLayerKind::AnimatedApng {
                        loop_playback: overlay.loop_playback,
                    },
                    x: box_x,
                    y: box_y,
                    enable_window: window,
                    anim_fps: (overlay.anim_fps() * speed).clamp(1.0, 60.0),
                    item_fx_filters,
                });
            }
            LayerSpec::KeyframedImage { window, overlay } => {
                let _ = fs::create_dir_all(work_dir);
                let path = work_dir.join(format!("overlay_kf_{idx}.apng"));
                let (box_x, box_y, box_w, box_h, kf_fps) =
                    crate::overlay::render_keyframed_overlay_apng(
                        &overlay,
                        out_w,
                        out_h,
                        clip_start_secs,
                        clip_end_secs,
                        speed,
                        &path,
                    )
                    .map_err(ExportError::Message)?;
                let item_fx_filters = crate::effects::compile_item_effects_ffmpeg_filters(
                    &overlay.item_effects,
                    clip_start_secs,
                    clip_end_secs,
                    speed,
                    box_w.max(2),
                    box_h.max(2),
                    &format!("ovfx{idx}_"),
                );
                overlay_layers.push(TimedOverlayLayer {
                    path,
                    kind: OverlayLayerKind::AnimatedApng {
                        loop_playback: false,
                    },
                    x: box_x,
                    y: box_y,
                    enable_window: window,
                    anim_fps: kf_fps.clamp(1.0, 60.0),
                    item_fx_filters,
                });
            }
            LayerSpec::KeyframedVideo {
                window,
                phase_secs,
                overlay,
            } => {
                let _ = fs::create_dir_all(work_dir);
                let path = work_dir.join(format!("overlay_kf_vid_{idx}.apng"));
                let (box_x, box_y, box_w, box_h, kf_fps) =
                    crate::overlay::render_keyframed_video_overlay_apng(
                        &overlay,
                        out_w,
                        out_h,
                        clip_start_secs,
                        clip_end_secs,
                        speed,
                        phase_secs,
                        &path,
                    )
                    .map_err(ExportError::Message)?;
                let item_fx_filters = crate::effects::compile_item_effects_ffmpeg_filters(
                    &overlay.item_effects,
                    clip_start_secs,
                    clip_end_secs,
                    speed,
                    box_w.max(2),
                    box_h.max(2),
                    &format!("ovfx{idx}_"),
                );
                overlay_layers.push(TimedOverlayLayer {
                    path,
                    kind: OverlayLayerKind::AnimatedApng {
                        loop_playback: false,
                    },
                    x: box_x,
                    y: box_y,
                    enable_window: window,
                    anim_fps: kf_fps.clamp(1.0, 60.0),
                    item_fx_filters,
                });
            }
            LayerSpec::Video {
                window,
                phase_secs,
                overlay,
            } => {
                let (_, _, draw_w, draw_h) = overlay.rect_in_canvas(out_w as f32, out_h as f32);
                let target_w = ((draw_w.round() as u32).max(2) + 1) & !1;
                let target_h = ((draw_h.round() as u32).max(2) + 1) & !1;
                let (box_x, box_y, box_w, box_h) = overlay.tight_rotated_box(out_w, out_h);
                let effective_speed =
                    (speed * overlay.playback_speed.clamp(0.25, 8.0)).clamp(0.0625, 32.0);
                let item_fx_filters = crate::effects::compile_item_effects_ffmpeg_filters(
                    &overlay.item_effects,
                    clip_start_secs,
                    clip_end_secs,
                    speed,
                    target_w,
                    target_h,
                    &format!("ovfx{idx}_"),
                );
                overlay_layers.push(TimedOverlayLayer {
                    path: overlay.path.clone(),
                    kind: OverlayLayerKind::Video {
                        target_w,
                        target_h,
                        box_w: box_w.max(2),
                        box_h: box_h.max(2),
                        rotation_deg: overlay.rotation_deg,
                        opacity: overlay.opacity.clamp(0.0, 1.0),
                        effective_speed,
                        phase_secs,
                        loop_playback: overlay.loop_playback,
                    },
                    x: box_x,
                    y: box_y,
                    enable_window: window,
                    anim_fps: (overlay.anim_fps() * speed).clamp(1.0, 60.0),
                    item_fx_filters,
                });
            }
        }
    }

    if !text_consumed {
        if let Some(text_img) = on_video_text_img.as_ref() {
            let _ = fs::create_dir_all(work_dir);
            let path = work_dir.join("overlay_text_layer.png");
            save_overlay_png(text_img, &path).map_err(ExportError::Message)?;
            overlay_layers.push(TimedOverlayLayer {
                path,
                kind: OverlayLayerKind::StaticPng,
                x: 0,
                y: 0,
                enable_window: None,
                anim_fps: 0.0,
                item_fx_filters: Vec::new(),
            });
        }
    }

    for (ti, tlayer) in timed_text_layers.iter().enumerate() {
        let s = tlayer.start_secs.unwrap_or(clip_start_secs);
        let e = tlayer.end_secs.unwrap_or(clip_end_secs);
        let ov_s = s.max(clip_start_secs);
        let ov_e = e.min(clip_end_secs);
        if ov_e <= ov_s + 0.005 {
            continue;
        }
        let rel_s = ((ov_s - clip_start_secs).max(0.0)) / speed;
        let rel_e = ((ov_e - clip_start_secs).max(0.0)) / speed;
        let window = if rel_s <= 0.005 && rel_e >= out_dur - 0.005 {
            None
        } else {
            Some((rel_s, rel_e))
        };
        let _ = fs::create_dir_all(work_dir);
        let path = work_dir.join(format!("overlay_timed_text_{ti}.png"));
        save_overlay_png(&tlayer.image, &path).map_err(ExportError::Message)?;
        overlay_layers.push(TimedOverlayLayer {
            path,
            kind: OverlayLayerKind::StaticPng,
            x: 0,
            y: 0,
            enable_window: window,
            anim_fps: 0.0,
            item_fx_filters: Vec::new(),
        });
    }

    for (ai, alayer) in animated_text_layers.iter().enumerate() {
        let s = alayer.start_secs.unwrap_or(clip_start_secs);
        let e = alayer.end_secs.unwrap_or(clip_end_secs);
        let ov_s = s.max(clip_start_secs);
        let ov_e = e.min(clip_end_secs);
        if ov_e <= ov_s + 0.005 {
            continue;
        }
        let rel_s = ((ov_s - clip_start_secs).max(0.0)) / speed;
        let rel_e = ((ov_e - clip_start_secs).max(0.0)) / speed;
        let window = if rel_s <= 0.005 && rel_e >= out_dur - 0.005 {
            None
        } else {
            Some((rel_s, rel_e))
        };
        let _ = fs::create_dir_all(work_dir);
        let mkv_path = work_dir.join(format!("overlay_anim_text_{ai}.mkv"));
        let target_text_fps = base_fps_for_text.clamp(15.0, 120.0);
        if let Ok((box_x, box_y, box_w, box_h, kf_fps)) =
            crate::caption::render_animated_caption_layer_mkv(
                alayer,
                out_w,
                out_h,
                clip_start_secs,
                clip_end_secs,
                speed,
                target_text_fps,
                &mkv_path,
            )
        {
            overlay_layers.push(TimedOverlayLayer {
                path: mkv_path,
                kind: OverlayLayerKind::Video {
                    target_w: box_w,
                    target_h: box_h,
                    box_w,
                    box_h,
                    rotation_deg: 0.0,
                    opacity: 1.0,
                    effective_speed: 1.0,
                    phase_secs: 0.0,
                    loop_playback: false,
                },
                x: box_x,
                y: box_y,
                enable_window: window,
                anim_fps: kf_fps.clamp(1.0, 240.0),
                item_fx_filters: Vec::new(),
            });
        } else {
            let path = work_dir.join(format!("overlay_anim_text_{ai}.apng"));
            let (box_x, box_y, kf_fps) = crate::caption::render_animated_caption_layer_apng(
                alayer,
                out_w,
                out_h,
                clip_start_secs,
                clip_end_secs,
                speed,
                &path,
            )
            .map_err(ExportError::Message)?;
            overlay_layers.push(TimedOverlayLayer {
                path,
                kind: OverlayLayerKind::AnimatedApng {
                    loop_playback: false,
                },
                x: box_x,
                y: box_y,
                enable_window: window,
                anim_fps: kf_fps.clamp(1.0, 60.0),
                item_fx_filters: Vec::new(),
            });
        }
    }

    Ok(PreparedVisualLayers {
        out_w,
        out_h,
        final_w,
        final_h,
        banner_png,
        poster_png,
        overlay_layers,
    })
}

/// Resolve a safe constant frame rate (`1..=240` fps) so AV1 encoders (SVT-AV1 max 240 fps)
/// and animated overlay composites never fail on VFR/high-timebase sources or speedups.
pub(crate) fn resolve_safe_video_fps(
    media_fps: f64,
    speed: f64,
    max_anim_overlay_fps: f64,
) -> f64 {
    let base = if media_fps.is_finite() && (1.0..=240.0).contains(&media_fps) {
        media_fps
    } else if media_fps.is_finite() && media_fps > 240.0 {
        60.0
    } else {
        30.0
    };
    let effective = base * speed.clamp(0.25, 16.0);
    let anim_floor = if max_anim_overlay_fps > 0.0 {
        max_anim_overlay_fps.clamp(1.0, 60.0)
    } else {
        0.0
    };
    let cap = base.max(60.0).min(240.0);
    effective.max(anim_floor).clamp(1.0, cap)
}

pub(crate) fn format_ffmpeg_fps(fps: f64) -> String {
    if (fps - 23.976_023_976).abs() < 0.01 {
        "24000/1001".to_string()
    } else if (fps - 29.970_029_97).abs() < 0.01 {
        "30000/1001".to_string()
    } else if (fps - 59.940_059_94).abs() < 0.01 {
        "60000/1001".to_string()
    } else if (fps - fps.round()).abs() < 0.005 {
        format!("{}", fps.round() as u32)
    } else {
        format!("{fps:.4}")
    }
}

/// Compute the exact even output dimensions of the video frame (before any AboveContent banner).
pub fn compute_target_video_size(
    src_w: u32,
    src_h: u32,
    preset: ResolutionPreset,
    aspect_ratio: AspectRatioMode,
    custom_aspect: Option<f64>,
    custom_w: Option<u32>,
    custom_h: Option<u32>,
) -> (u32, u32) {
    let sw = src_w.max(2) as f64;
    let sh = src_h.max(2) as f64;
    let even = |v: f64| -> u32 { ((v.round() as u32).max(2)) & !1 };
    let resolved_ar = aspect_ratio.resolve_ratio(custom_aspect);
    let target_ar = resolved_ar.unwrap_or(sw / sh);

    if let Some(h) = preset.preset_height() {
        return (even(h as f64 * target_ar), h);
    }

    match preset {
        ResolutionPreset::Original => {
            if let Some(ar) = resolved_ar {
                (even(sh * ar), even(sh))
            } else {
                (even(sw), even(sh))
            }
        }
        ResolutionPreset::Custom => match (
            custom_w.filter(|&w| w >= 2),
            custom_h.filter(|&h| h >= 2),
        ) {
            (Some(w), Some(h)) => (w & !1, h & !1),
            (Some(w), None) => {
                let ew = w & !1;
                (ew, even(ew as f64 / target_ar))
            }
            (None, Some(h)) => {
                let eh = h & !1;
                (even(eh as f64 * target_ar), eh)
            }
            (None, None) => {
                if let Some(ar) = resolved_ar {
                    (even(sh * ar), even(sh))
                } else {
                    (even(sw), even(sh))
                }
            }
        },
        _ => (even(sw), even(sh)),
    }
}

/// Build the FFmpeg scale (+ optional crop/pad for 16:9 / 4:3) video filter expression.
pub fn build_resize_filter(
    out_w: u32,
    out_h: u32,
    aspect_ratio: AspectRatioMode,
    aspect_fit: AspectFitMode,
    lanczos: bool,
) -> String {
    let flags = if lanczos { ":flags=lanczos" } else { "" };
    if aspect_ratio == AspectRatioMode::Original {
        format!("scale={out_w}:{out_h}{flags}")
    } else {
        match aspect_fit {
            AspectFitMode::Crop => format!(
                "scale={out_w}:{out_h}:force_original_aspect_ratio=increase{flags},crop={out_w}:{out_h}"
            ),
            AspectFitMode::Pad => format!(
                "scale={out_w}:{out_h}:force_original_aspect_ratio=decrease{flags},pad={out_w}:{out_h}:(ow-iw)/2:(oh-ih)/2:black"
            ),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BitrateBudget {
    pub video_kbps: u32,
    pub audio_kbps: u32,
}

pub fn compute_bitrate_budget(
    target_mb: f64,
    output_duration_secs: f64,
    has_audio: bool,
) -> BitrateBudget {
    let dur = output_duration_secs.max(0.1);
    let total_kbps = (target_mb.max(0.25) * 8_000.0 * 0.92) / dur;

    let audio_kbps: u32 = if !has_audio {
        0
    } else if total_kbps >= 900.0 {
        128
    } else if total_kbps >= 450.0 {
        96
    } else if total_kbps >= 240.0 {
        64
    } else {
        ((total_kbps * 0.25) as u32).clamp(32, 48)
    };

    let video_kbps = (total_kbps - audio_kbps as f64).max(80.0).round() as u32;
    BitrateBudget {
        video_kbps,
        audio_kbps,
    }
}

pub fn build_atempo_chain(speed: f64) -> String {
    let mut remaining = speed.clamp(0.05, 100.0);
    let mut parts = Vec::new();
    while remaining > 2.0 + 1e-6 {
        parts.push("atempo=2.0".to_string());
        remaining /= 2.0;
    }
    while remaining < 0.5 - 1e-6 {
        parts.push("atempo=0.5".to_string());
        remaining /= 0.5;
    }
    parts.push(format!("atempo={remaining:.6}"));
    parts.join(",")
}

/// Build an FFmpeg audio filter chain for pitch shifting (semitones) + speed change,
/// using only universal built-in filters (`asetrate`, `aresample`, `atempo`).
/// Assumes input audio is already normalized to `sample_rate` Hz.
pub fn build_pitch_and_speed_audio_filter(
    speed: f64,
    pitch_semitones: f32,
    sample_rate: u32,
) -> Option<String> {
    let spd = speed.clamp(0.05, 100.0);
    let pitch = pitch_semitones.clamp(-48.0, 48.0);
    let speed_changed = (spd - 1.0).abs() > 0.001;
    let pitch_changed = pitch.abs() > 0.01;
    if !speed_changed && !pitch_changed {
        return None;
    }
    if !pitch_changed {
        return Some(build_atempo_chain(spd));
    }
    let pitch_factor = 2.0_f64.powf(pitch as f64 / 12.0);
    let new_rate = (sample_rate as f64 * pitch_factor).clamp(2000.0, 384_000.0);
    let rem_tempo = (spd / pitch_factor).clamp(0.05, 100.0);
    let mut parts = vec![format!("asetrate={new_rate:.2},aresample={sample_rate}")];
    if (rem_tempo - 1.0).abs() > 0.001 {
        parts.push(build_atempo_chain(rem_tempo));
    }
    Some(parts.join(","))
}

/// Build FFmpeg `volume=enable='between(t,s,e)':volume=0` mute filters for all enabled mute regions
/// overlapping `[window_start, window_end]` (expressed in relative seconds from `window_start`).
pub fn build_mute_regions_filter(
    regions: &[AudioMuteRegion],
    window_start: f64,
    window_end: f64,
) -> Option<String> {
    let mut parts = Vec::new();
    for r in regions {
        if !r.enabled || r.end_secs <= r.start_secs + 0.005 {
            continue;
        }
        let s = r.start_secs.max(window_start);
        let e = r.end_secs.min(window_end);
        if e <= s + 0.005 {
            continue;
        }
        let rs = (s - window_start).max(0.0);
        let re = (e - window_start).max(rs + 0.001);
        parts.push(format!(
            "volume=enable='between(t,{rs:.4},{re:.4})':volume=0"
        ));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(","))
    }
}

/// Build the audio filter suffix (mute regions, boostable volume, pitch + speed) for source audio.
pub fn build_source_audio_filters(
    settings: &SourceAudioSettings,
    speed: f64,
    window_start: f64,
    window_end: f64,
    sample_rate: u32,
) -> Vec<String> {
    let mut parts = Vec::new();
    if let Some(mutes) =
        build_mute_regions_filter(&settings.mute_regions, window_start, window_end)
    {
        parts.push(mutes);
    }
    let vol = settings.volume.clamp(0.0, 100.0);
    if (vol - 1.0).abs() > 0.005 {
        parts.push(format!("volume={vol:.3}"));
    }
    if let Some(ps) =
        build_pitch_and_speed_audio_filter(speed, settings.pitch_semitones, sample_rate)
    {
        parts.push(ps);
    }
    parts.extend(build_audio_fx_filters(&settings.audio_fx));
    parts
}

pub fn build_scale_filter(
    preset: ResolutionPreset,
    custom_width: Option<u32>,
    custom_height: Option<u32>,
) -> Option<String> {
    if let Some(h) = preset.preset_height() {
        return Some(format!("scale=-2:{h}"));
    }
    match preset {
        ResolutionPreset::Original => None,
        ResolutionPreset::Custom => match (
            custom_width.filter(|&w| w >= 2),
            custom_height.filter(|&h| h >= 2),
        ) {
            (Some(w), Some(h)) => Some(format!("scale={}:{}", w & !1, h & !1)),
            (Some(w), None) => Some(format!("scale={}:-2", w & !1)),
            (None, Some(h)) => Some(format!("scale=-2:{}", h & !1)),
            (None, None) => None,
        },
        _ => None,
    }
}

#[derive(Debug)]
pub enum ExportEvent {
    Status(String),
    Progress(f32),
    Finished { path: PathBuf, size_bytes: u64 },
    Failed(String),
    Cancelled,
}

pub struct ExportHandle {
    pub(crate) cancel_flag: Arc<AtomicBool>,
    pub(crate) receiver: mpsc::Receiver<ExportEvent>,
}

impl ExportHandle {
    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    pub fn try_recv(&self) -> Result<ExportEvent, mpsc::TryRecvError> {
        self.receiver.try_recv()
    }
}

pub fn start_export(
    request: ExportRequest,
    avail: AvailableEncoders,
    pass_log_dir: PathBuf,
    ctx: egui::Context,
) -> ExportHandle {
    let (tx, rx) = mpsc::channel();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel_flag);

    thread::spawn(move || {
        let _cleanup = crate::export_common::ScopedWorkDir::new(pass_log_dir.clone());
        let send = |event: ExportEvent| {
            let _ = tx.send(event);
            ctx.request_repaint();
        };

        match run_export_sync(&request, &avail, &pass_log_dir, &worker_cancel, &send) {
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

#[derive(Debug)]
pub(crate) enum ExportError {
    Cancelled,
    Message(String),
}

pub(crate) fn run_export_sync(
    req: &ExportRequest,
    avail: &AvailableEncoders,
    pass_log_dir: &Path,
    cancel_flag: &Arc<AtomicBool>,
    send: &impl Fn(ExportEvent),
) -> Result<(PathBuf, u64), ExportError> {
    let clip_duration = req.end_secs - req.start_secs;
    if !clip_duration.is_finite() || clip_duration <= 0.05 {
        return Err(ExportError::Message(
            "Finish timestamp must be greater than Start timestamp.".to_string(),
        ));
    }

    let speed = req.speed.clamp(0.05, 100.0);
    let output_duration = compute_output_duration_with_speed_regions(
        req.start_secs,
        req.end_secs,
        speed,
        &req.speed_regions,
    );
    let video_encoder = if req.include_video {
        req.codec
            .resolve_video_encoder(avail)
            .map_err(ExportError::Message)?
    } else {
        "none"
    };

    let slices = resolve_active_clip_slices(
        &req.segments,
        &req.media,
        req.audio_track,
        req.subtitle_track,
        req.start_secs,
        req.end_secs,
    );
    let any_slice_audio = slices.iter().any(|sl| {
        !sl.seg.is_still_image
            && sl
                .seg
                .audio_track
                .is_some_and(|i| i < sl.seg.media.audio_tracks.len())
    });
    let enabled_ext_audios = req.external_audios.iter().any(|e| e.enabled);
    let enabled_video_ov_audios = req
        .overlays
        .iter()
        .any(|o| o.enabled && o.is_video && o.has_audio && o.audio_enabled && o.audio_volume > 0.001);
    let has_audio = any_slice_audio || enabled_ext_audios || enabled_video_ov_audios;

    if !req.include_video && !has_audio {
        return Err(ExportError::Message(
            "Video is turned off and no audio track is enabled to export.".to_string(),
        ));
    }

    let use_target_size = req.include_video
        && req.web_optimize
        && req.target_size_mb.is_some_and(|mb| mb > 0.0)
        && req.codec != CodecPreset::Ffv1;

    let budget = if use_target_size {
        Some(compute_bitrate_budget(
            req.target_size_mb.unwrap_or(8.0),
            output_duration,
            has_audio,
        ))
    } else {
        None
    };

    let supports_two_pass =
        req.include_video && matches!(video_encoder, "libx264" | "libvpx-vp9" | "libx265");

    let (mut out_w, mut out_h) = compute_target_video_size(
        req.media.width,
        req.media.height,
        req.resolution,
        req.aspect_ratio,
        req.custom_aspect,
        req.custom_width,
        req.custom_height,
    );
    // When target filesize is active AND user allows resolution resizing, step down overly-large
    // dimensions for very tight bitrate budgets; when unchecked, preserve exact dimensions and
    // crush bitrate directly.
    if let (Some(b), true) = (budget, req.allow_resolution_resize) {
        let max_h_for_bitrate = if b.video_kbps < 220 {
            360
        } else if b.video_kbps < 420 {
            480
        } else if b.video_kbps < 850 {
            720
        } else {
            out_h
        };
        if out_h > max_h_for_bitrate {
            let scale = max_h_for_bitrate as f64 / out_h as f64;
            out_w = (((out_w as f64 * scale).round() as u32).max(2)) & !1;
            out_h = max_h_for_bitrate & !1;
        }
    }

    let comp_speed = if has_active_speed_regions(
        req.start_secs,
        req.end_secs,
        speed,
        &req.speed_regions,
    ) {
        1.0
    } else {
        speed
    };

    let layers = if req.include_video {
        let text_target_fps = req
            .output_fps
            .filter(|f| f.is_finite() && *f > 0.5)
            .unwrap_or(req.media.fps)
            .clamp(15.0, 120.0);
        prepare_visual_layers_with_fps(
            &req.caption,
            &req.overlays,
            out_w,
            out_h,
            req.start_secs,
            req.end_secs,
            comp_speed,
            text_target_fps,
            pass_log_dir,
        )?
    } else {
        PreparedVisualLayers {
            out_w,
            out_h,
            final_w: out_w,
            final_h: out_h,
            banner_png: None,
            poster_png: None,
            overlay_layers: Vec::new(),
        }
    };

    if let (Some(budget), true) = (budget, supports_two_pass) {
        let _ = fs::create_dir_all(pass_log_dir);
        let pass_prefix = pass_log_dir.join("ffmpeg2pass");

        send(ExportEvent::Status("Encoding (Pass 1/2)...".to_string()));
        let mut pass1 = build_ffmpeg_command(
            req,
            avail,
            video_encoder,
            clip_duration,
            speed,
            Some(budget),
            Some((1, &pass_prefix)),
            &layers,
            pass_log_dir,
        );
        run_ffmpeg_with_progress(
            &mut pass1,
            output_duration,
            0.0,
            0.5,
            "Pass 1/2",
            cancel_flag,
            send,
        )?;

        send(ExportEvent::Status("Encoding (Pass 2/2)...".to_string()));
        let mut pass2 = build_ffmpeg_command(
            req,
            avail,
            video_encoder,
            clip_duration,
            speed,
            Some(budget),
            Some((2, &pass_prefix)),
            &layers,
            pass_log_dir,
        );
        run_ffmpeg_with_progress(
            &mut pass2,
            output_duration,
            0.5,
            0.5,
            "Pass 2/2",
            cancel_flag,
            send,
        )?;
    } else {
        send(ExportEvent::Status("Encoding video...".to_string()));
        let mut cmd = build_ffmpeg_command(
            req,
            avail,
            video_encoder,
            clip_duration,
            speed,
            budget,
            None,
            &layers,
            pass_log_dir,
        );
        run_ffmpeg_with_progress(
            &mut cmd,
            output_duration,
            0.0,
            1.0,
            "Encoding",
            cancel_flag,
            send,
        )?;
    }

    let size_bytes = fs::metadata(&req.output_path)
        .map(|m| m.len())
        .map_err(|err| ExportError::Message(format!("Output file missing after export: {err}")))?;

    send(ExportEvent::Progress(1.0));
    Ok((req.output_path.clone(), size_bytes))
}

#[allow(clippy::too_many_arguments)]
fn build_ffmpeg_command(
    req: &ExportRequest,
    avail: &AvailableEncoders,
    video_encoder: &str,
    _clip_duration: f64,
    speed: f64,
    target_budget: Option<BitrateBudget>,
    two_pass: Option<(u8, &Path)>,
    layers: &PreparedVisualLayers,
    work_dir: &Path,
) -> Command {
    let mut cmd = crate::platform::tool_command("ffmpeg");
    cmd.args(["-y", "-v", "error", "-nostdin", "-nostats", "-progress", "pipe:1"]);

    let slices = resolve_active_clip_slices(
        &req.segments,
        &req.media,
        req.audio_track,
        req.subtitle_track,
        req.start_secs,
        req.end_secs,
    );
    let is_multi_or_still = slices.len() > 1
        || slices[0].seg.is_static_duration()
        || (slices[0].seg.effective_speed() - 1.0).abs() > 0.001;
    let max_slice_fps = slices
        .iter()
        .map(|sl| sl.seg.media.fps)
        .filter(|f| f.is_finite() && *f > 0.5)
        .fold(0.0_f64, f64::max);
    let base_seq_fps = if max_slice_fps > 0.0 {
        max_slice_fps
    } else {
        req.media.fps
    };
    let seq_fps_str = format_ffmpeg_fps(resolve_safe_video_fps(base_seq_fps, 1.0, 0.0));

    let mut next_input: usize = 0;
    let anim_filter_trim = !is_multi_or_still
        && crate::media::is_animated_image_codec(&slices[0].seg.media.video_codec);
    if is_multi_or_still {
        for (si, sl) in slices.iter().enumerate() {
            if let Some(ft) = sl.seg.freeze_frame_secs {
                // Extract the exact frozen frame as a PNG once into the temp work dir (deterministic & fast).
                let _ = fs::create_dir_all(work_dir);
                let freeze_png = work_dir.join(format!(
                    ".clipatron_freeze_{}_{si}_{}.png",
                    sl.seg.id,
                    (ft * 1000.0).round() as u64
                ));
                let _ = crate::platform::tool_command("ffmpeg")
                    .args(["-y", "-v", "error", "-nostdin", "-ss"])
                    .arg(format!("{:.6}", ft.clamp(0.0, sl.seg.media.duration_secs.max(0.0))))
                    .arg("-i")
                    .arg(&sl.seg.media.path)
                    .args(["-frames:v", "1"])
                    .arg(&freeze_png)
                    .status();
                let src_for_loop = if freeze_png.is_file() {
                    freeze_png
                } else {
                    sl.seg.media.path.clone()
                };
                cmd.args([
                    "-loop",
                    "1",
                    "-framerate",
                    &seq_fps_str,
                    "-t",
                    &format!("{:.6}", sl.local_dur),
                ])
                .arg("-i")
                .arg(src_for_loop);
            } else if sl.seg.is_still_image {
                cmd.args([
                    "-loop",
                    "1",
                    "-framerate",
                    &seq_fps_str,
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
            next_input += 1;
        }
    } else {
        let sl0 = &slices[0];
        if !anim_filter_trim {
            cmd.args(["-ss", &format!("{:.6}", sl0.local_start)]);
            cmd.args(["-t", &format!("{:.6}", sl0.local_dur)]);
        }
        cmd.arg("-i").arg(&sl0.seg.media.path);
        next_input = 1;
    }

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

    let mut overlay_inputs: Vec<(usize, &TimedOverlayLayer)> = Vec::new();
    for layer in &layers.overlay_layers {
        attach_overlay_layer_input(&mut cmd, layer);
        let idx = next_input;
        next_input += 1;
        overlay_inputs.push((idx, layer));
    }

    let is_pass1 = matches!(two_pass, Some((1, _)));
    let speed_segs = build_speed_segments(req.start_secs, req.end_secs, speed, &req.speed_regions);
    let has_speed_regions = speed_segs.len() > 1
        || (speed_segs.len() == 1 && (speed_segs[0].2 - speed).abs() > 0.001);
    // When timed Speed Regions are active, composite ALL visual layers, overlays, captions,
    // effects, and audio tracks in 1.0x source-timeline space first, then apply the piecewise
    // Speed Regions to the ENTIRE composited video & mixed audio at the end so everything
    // (overlays, GIFs, text, FX, external audio, overlay audio) speeds up/slows down in lockstep!
    let comp_speed = if has_speed_regions { 1.0 } else { speed };
    let comp_duration = (req.end_secs - req.start_secs).max(0.05) / comp_speed;
    let output_duration = compute_output_duration_with_speed_regions(
        req.start_secs,
        req.end_secs,
        speed,
        &req.speed_regions,
    );
    let _ = output_duration;

    // Attach all enabled external audio tracks and video-overlay audio tracks that overlap [req.start_secs, req.end_secs].
    let enabled_exts: Vec<&ExternalAudioConfig> =
        req.external_audios.iter().filter(|e| e.enabled).collect();
    let mute_video_audio = enabled_exts
        .iter()
        .any(|e| e.mode == ExternalAudioMode::Replace);

    struct AttachedExtAudio {
        input_idx: usize,
        volume: f32,
        delay_ms: u64,
        effective_speed: f64,
        pitch_semitones: f32,
        audio_fx: AudioFxSettings,
        atrim_dur: Option<f64>,
        source_target: AudioEffectTarget,
    }
    let mut attached_exts: Vec<AttachedExtAudio> = Vec::new();
    if !is_pass1 {
        for ext in &enabled_exts {
            let (track_start, track_end) =
                ext.resolved_timeline_span(req.start_secs, req.end_secs, req.end_secs.max(0.05));
            let ov_start = track_start.max(req.start_secs);
            let ov_end = track_end.min(req.end_secs);
            if ov_end <= ov_start + 0.005 {
                continue;
            }
            let ext_spd = if ext.playback_speed.is_finite() && ext.playback_speed > 0.01 {
                ext.playback_speed.clamp(0.05, 100.0)
            } else {
                1.0
            };
            let effective_speed = (comp_speed * ext_spd).clamp(0.05, 100.0);
            let (src_start, src_end) = ext.resolved_source_window();
            let pre_elapsed = (ov_start - track_start).max(0.0) * ext_spd;
            let ext_seek = (src_start + pre_elapsed).max(0.0);
            let mut ext_read_dur = (ov_end - ov_start).max(0.05) * ext_spd;
            if let Some(se) = src_end {
                if !ext.loop_audio {
                    if ext_seek >= se - 0.01 {
                        continue;
                    }
                    ext_read_dur = ext_read_dur.min((se - ext_seek).max(0.05));
                }
            }
            let delay_ms = (((ov_start - req.start_secs).max(0.0) / comp_speed) * 1000.0)
                .round()
                .max(0.0) as u64;

            if ext.loop_audio {
                cmd.args(["-stream_loop", "-1"]);
            }
            if ext_seek > 0.005 {
                cmd.args(["-ss", &format!("{ext_seek:.6}")]);
            }
            cmd.args(["-t", &format!("{ext_read_dur:.6}")])
                .arg("-i")
                .arg(&ext.path);
            let idx = next_input;
            next_input += 1;
            attached_exts.push(AttachedExtAudio {
                input_idx: idx,
                volume: ext.volume.clamp(0.0, 100.0),
                delay_ms,
                effective_speed,
                pitch_semitones: ext.pitch_semitones.clamp(-48.0, 48.0),
                audio_fx: ext.audio_fx.clone(),
                atrim_dur: None,
                source_target: AudioEffectTarget::ExternalAudio(ext.id),
            });
        }

        // Attach audio from enabled video overlays that have audio enabled
        for ov in &req.overlays {
            if !ov.enabled
                || !ov.is_video
                || !ov.has_audio
                || !ov.audio_enabled
                || ov.audio_volume <= 0.001
            {
                continue;
            }
            let track_start = ov.start_secs.unwrap_or(req.start_secs).max(0.0);
            let track_end = ov
                .end_secs
                .map(|e| e.max(track_start))
                .unwrap_or(req.end_secs);
            let ov_start = track_start.max(req.start_secs);
            let ov_end = track_end.min(req.end_secs);
            if ov_end <= ov_start + 0.005 {
                continue;
            }
            let ov_speed = ov.playback_speed.clamp(0.05, 100.0);
            let effective_speed = (comp_speed * ov_speed).clamp(0.05, 100.0);
            let src_start_crop = ov.source_start_secs.max(0.0);
            let src_end_crop = ov
                .source_end_secs
                .filter(|&e| e > src_start_crop + 0.01)
                .unwrap_or(ov.anim_duration_secs.max(src_start_crop));
            let crop_span = (src_end_crop - src_start_crop).max(0.0);
            let raw_seek = (ov_start - track_start).max(0.0) * ov_speed;
            let src_read_dur = (ov_end - ov_start).max(0.05) * ov_speed;
            let delay_ms = (((ov_start - req.start_secs).max(0.0) / comp_speed) * 1000.0)
                .round()
                .max(0.0) as u64;

            let needs_loop = ov.loop_playback
                && crop_span > 0.05
                && (raw_seek + src_read_dur) > crop_span + 0.02;
            let ext_seek = if ov.loop_playback && crop_span > 0.05 {
                src_start_crop + raw_seek.rem_euclid(crop_span)
            } else {
                src_start_crop + raw_seek
            };
            if !ov.loop_playback && crop_span > 0.05 && ext_seek >= src_end_crop {
                continue;
            }

            if needs_loop {
                cmd.args(["-stream_loop", "-1"]);
                if ext_seek > 0.005 {
                    cmd.args(["-ss", &format!("{ext_seek:.6}")]);
                }
                cmd.arg("-i").arg(&ov.path);
            } else {
                if ext_seek > 0.005 {
                    cmd.args(["-ss", &format!("{ext_seek:.6}")]);
                }
                cmd.args(["-t", &format!("{src_read_dur:.6}")])
                    .arg("-i")
                    .arg(&ov.path);
            }
            let idx = next_input;
            next_input += 1;
            attached_exts.push(AttachedExtAudio {
                input_idx: idx,
                volume: ov.audio_volume.clamp(0.0, 100.0),
                delay_ms,
                effective_speed,
                pitch_semitones: ov.audio_pitch_semitones.clamp(-48.0, 48.0),
                audio_fx: ov.audio_fx.clone(),
                atrim_dur: needs_loop.then_some(src_read_dur),
                source_target: AudioEffectTarget::OverlayAudio(ov.id),
            });
        }
    }
    let _ = next_input;

    let speed_changed = (speed - 1.0).abs() > 0.001;
    let has_anim_overlays = layers.overlay_layers.iter().any(|l| l.is_animated());
    let max_anim_fps = layers
        .overlay_layers
        .iter()
        .map(|l| l.anim_fps)
        .fold(0.0_f64, f64::max);
    let is_av1 = matches!(video_encoder, "libsvtav1" | "libaom-av1" | "librav1e");
    let cfr_fps_str = if let Some(forced_fps) = req
        .output_fps
        .filter(|f| f.is_finite() && *f > 0.5)
    {
        Some(format_ffmpeg_fps(forced_fps.clamp(1.0, 240.0)))
    } else {
        let max_region_spd = speed_segs
            .iter()
            .map(|s| s.2)
            .fold(speed, f64::max);
        let needs_cfr_cap = is_av1
            || has_anim_overlays
            || is_multi_or_still
            || has_speed_regions
            || base_seq_fps > 240.0
            || (speed_changed && base_seq_fps * max_region_spd > 120.0);
        needs_cfr_cap
            .then(|| format_ffmpeg_fps(resolve_safe_video_fps(base_seq_fps, max_region_spd, max_anim_fps)))
    };

    let sl0 = &slices[0];
    let selected_sub = sl0
        .seg
        .subtitle_track
        .and_then(|idx| sl0.seg.media.subtitle_tracks.get(idx));
    let has_bitmap_sub = selected_sub.is_some_and(|t| t.is_bitmap_subtitle());
    let has_visual_layers = banner_idx.is_some() || poster_idx.is_some() || !overlay_inputs.is_empty();
    let valid_video_audio = sl0
        .seg
        .audio_track
        .filter(|&i| !sl0.seg.is_still_image && i < sl0.seg.media.audio_tracks.len());
    let any_slice_audio = slices.iter().any(|sl| {
        !sl.seg.is_still_image
            && sl
                .seg
                .audio_track
                .is_some_and(|i| i < sl.seg.media.audio_tracks.len())
    });
    let has_timed_audio_fx = req
        .audio_effect_regions
        .iter()
        .any(|r| r.is_active() && r.end_secs > req.start_secs + 0.005 && r.start_secs < req.end_secs - 0.005);
    let has_fx_audio = req
        .effects
        .iter()
        .any(|f| f.has_active_audio_filter() && f.end_secs > f.start_secs + 0.005);
    let needs_complex_audio = !attached_exts.is_empty()
        || mute_video_audio
        || is_multi_or_still
        || req.source_audio.has_modifications()
        || has_timed_audio_fx
        || has_fx_audio;

    let needs_phonk_audio_beats = req.effects.iter().any(|f| {
        f.enabled
            && f.kind == crate::effects::EffectKind::Phonk
            && f.effective_phonk_pulse_mode() == crate::effects::PhonkPulseMode::AudioBeatSync
            && f.phonk_custom_beats.is_none()
            && f.end_secs > f.start_secs + 0.005
    });
    let phonk_beat_times: Vec<f64> = if needs_phonk_audio_beats {
        let segs_for_beats: Vec<ClipSegment> = if req.segments.is_empty() {
            let mut s = ClipSegment::from_media(1, req.media.clone());
            s.audio_track = req.audio_track;
            vec![s]
        } else {
            req.segments.clone()
        };
        let total_dur = crate::media::sequence_total_duration(&segs_for_beats).max(req.end_secs);
        let beat_sources = crate::effects::collect_timeline_beat_sources(
            &segs_for_beats,
            &req.external_audios,
            &req.overlays,
            true,
            mute_video_audio,
            req.source_audio.volume,
            req.start_secs,
            req.end_secs,
            total_dur,
        );
        crate::effects::analyze_timeline_beat_envelope(&beat_sources, total_dur).beat_times
    } else {
        Vec::new()
    };

    let effect_filters = crate::effects::compile_effects_ffmpeg_filters_with_beats(
        &req.effects,
        req.start_secs,
        req.end_secs,
        comp_speed,
        layers.out_w,
        layers.out_h,
        &phonk_beat_times,
    );
    let has_effects = !effect_filters.is_empty();
    let has_post_effects = req
        .effects
        .iter()
        .any(|f| f.enabled && !f.main_clip_only && f.end_secs > f.start_secs + 0.005);
    let use_filter_complex = is_multi_or_still
        || has_visual_layers
        || has_bitmap_sub
        || needs_complex_audio
        || has_effects
        || has_post_effects
        || has_speed_regions
        || !req.include_video;

    let resized_by_budget = target_budget.is_some()
        && req.allow_resolution_resize
        && (layers.out_w != req.media.width || layers.out_h != req.media.height);
    let scale_opt = if has_visual_layers
        || req.aspect_ratio != AspectRatioMode::Original
        || resized_by_budget
    {
        Some(build_resize_filter(
            layers.out_w,
            layers.out_h,
            req.aspect_ratio,
            req.aspect_fit,
            false,
        ))
    } else {
        build_scale_filter(req.resolution, req.custom_width, req.custom_height)
    };

    if use_filter_complex {
        let mut fc_parts: Vec<String> = Vec::new();
        let mut current_v = String::new();

        // 1) Video base chain -> [vbase] (skipped when video is turned off for audio-only export)
        if req.include_video {
            let uniform_v_speed = speed_changed && !has_speed_regions;
            if is_multi_or_still {
                let slice_resize = if req.aspect_ratio == AspectRatioMode::Original {
                    format!(
                        "scale={0}:{1}:force_original_aspect_ratio=decrease:flags=lanczos,pad={0}:{1}:(ow-iw)/2:(oh-ih)/2:color=black,setsar=1",
                        layers.out_w, layers.out_h
                    )
                } else {
                    build_resize_filter(
                        layers.out_w,
                        layers.out_h,
                        req.aspect_ratio,
                        req.aspect_fit,
                        false,
                    )
                };
                let mut seg_v_labels = Vec::with_capacity(slices.len());
                for (si, sl) in slices.iter().enumerate() {
                    let lbl = format!("[sv{si}]");
                    let sub = sl
                        .seg
                        .subtitle_track
                        .and_then(|idx| sl.seg.media.subtitle_tracks.get(idx));
                    let chain = match sub {
                        Some(track) if track.is_bitmap_subtitle() => {
                            format!(
                                "[{si}:v:0][{si}:s:{}]overlay=eof_action=pass,{slice_resize},fps={seq_fps_str},format=yuv420p,setpts=PTS-STARTPTS{lbl}",
                                track.track_index
                            )
                        }
                        Some(track) => {
                            let escaped = escape_ffmpeg_filter_path(&sl.seg.media.path);
                            let sub_f =
                                format!("subtitles=filename={escaped}:si={}", track.track_index);
                            let mut f = Vec::new();
                            if sl.local_start > 0.0001 {
                                f.push(format!("setpts=PTS+{:.6}/TB", sl.local_start));
                            }
                            f.push(sub_f);
                            f.push("setpts=PTS-STARTPTS".to_string());
                            f.push(slice_resize.clone());
                            f.push(format!("fps={seq_fps_str}"));
                            f.push(format!("trim=duration={:.6},setpts=PTS-STARTPTS", sl.local_dur));
                            f.push("format=yuv420p".to_string());
                            format!("[{si}:v:0]{}{lbl}", f.join(","))
                        }
                        None => {
                            let mut f = Vec::new();
                            let seg_spd = sl.seg.effective_speed();
                            if !sl.seg.is_static_duration()
                                && crate::media::is_animated_image_codec(&sl.seg.media.video_codec)
                            {
                                let raw_dur = (sl.local_dur * seg_spd).max(0.05);
                                f.push(format!(
                                    "trim=start={:.6}:duration={raw_dur:.6},setpts=PTS-STARTPTS",
                                    sl.local_start
                                ));
                            }
                            if !sl.seg.is_static_duration() && (seg_spd - 1.0).abs() > 0.001 {
                                f.push(format!("setpts=(PTS-STARTPTS)/{seg_spd:.6}"));
                            } else {
                                f.push("setpts=PTS-STARTPTS".to_string());
                            }
                            f.push(slice_resize.clone());
                            f.push(format!("fps={seq_fps_str}"));
                            f.push(format!("trim=duration={:.6},setpts=PTS-STARTPTS", sl.local_dur));
                            f.push("format=yuv420p".to_string());
                            format!("[{si}:v:0]{}{lbl}", f.join(","))
                        }
                    };
                    fc_parts.push(chain);
                    seg_v_labels.push(lbl);
                }
                if seg_v_labels.len() == 1 {
                    if uniform_v_speed {
                        fc_parts.push(format!(
                            "{}setpts=(PTS-STARTPTS)/{speed:.6}[vbase]",
                            seg_v_labels[0]
                        ));
                    } else {
                        fc_parts.push(format!("{}null[vbase]", seg_v_labels[0]));
                    }
                } else {
                    let mut cat = format!(
                        "{}concat=n={}:v=1:a=0",
                        seg_v_labels.join(""),
                        seg_v_labels.len()
                    );
                    if uniform_v_speed {
                        cat.push_str(&format!(",setpts=(PTS-STARTPTS)/{speed:.6}"));
                    }
                    cat.push_str("[vbase]");
                    fc_parts.push(cat);
                }
            } else {
                let base_chain = match selected_sub {
                    Some(track) if track.is_bitmap_subtitle() => {
                        let mut c =
                            format!("[0:v:0][0:s:{}]overlay=eof_action=pass", track.track_index);
                        if uniform_v_speed {
                            c.push_str(&format!(",setpts=(PTS-STARTPTS)/{speed:.6}"));
                        } else {
                            c.push_str(",setpts=PTS-STARTPTS");
                        }
                        if let Some(scale) = &scale_opt {
                            c.push_str(&format!(",{scale}"));
                        } else {
                            c.push_str(",scale=trunc(iw/2)*2:trunc(ih/2)*2");
                        }
                        c.push_str("[vbase]");
                        c
                    }
                    Some(track) => {
                        let escaped = escape_ffmpeg_filter_path(&sl0.seg.media.path);
                        let sub_filter =
                            format!("subtitles=filename={escaped}:si={}", track.track_index);
                        let mut f = Vec::new();
                        if sl0.local_start > 0.0001 {
                            f.push(format!("setpts=PTS+{:.6}/TB", sl0.local_start));
                        }
                        f.push(sub_filter);
                        if uniform_v_speed {
                            f.push(format!("setpts=(PTS-STARTPTS)/{speed:.6}"));
                        } else {
                            f.push("setpts=PTS-STARTPTS".to_string());
                        }
                        if let Some(scale) = &scale_opt {
                            f.push(scale.clone());
                        } else {
                            f.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".to_string());
                        }
                        format!("[0:v:0]{}[vbase]", f.join(","))
                    }
                    None => {
                        let mut f = Vec::new();
                        if anim_filter_trim {
                            f.push(format!(
                                "trim=start={:.6}:duration={:.6},setpts=PTS-STARTPTS",
                                sl0.local_start, sl0.local_dur
                            ));
                        }
                        if uniform_v_speed {
                            f.push(format!("setpts=(PTS-STARTPTS)/{speed:.6}"));
                        } else if !anim_filter_trim {
                            f.push("setpts=PTS-STARTPTS".to_string());
                        }
                        if let Some(scale) = &scale_opt {
                            f.push(scale.clone());
                        } else {
                            f.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".to_string());
                        }
                        format!("[0:v:0]{}[vbase]", f.join(","))
                    }
                };
                fc_parts.push(base_chain);
            }

            current_v = "[vbase]".to_string();

            // 1b) Optional timed Video Effects (Zoom, Flash, Shake, Fade, Vignette, Grayscale, Invert, Blur, RGB Split)
            if !effect_filters.is_empty() {
                fc_parts.push(format!("{current_v}{}[vfx]", effect_filters.join(",")));
                current_v = "[vfx]".to_string();
            }

            // 1c) Upgrade base stream to clean CFR BEFORE animated/video overlays so high-FPS
            // overlayed videos (e.g. 60fps video over a 15fps/30fps main clip) retain every frame!
            if let Some(fps_s) = &cfr_fps_str {
                if has_anim_overlays {
                    fc_parts.push(format!("{current_v}fps=fps={fps_s}[vcfrpre]"));
                    current_v = "[vcfrpre]".to_string();
                }
            }

            // 2) Optional image (static PNG / animated APNG), video, and on-video text overlays
            for (layer_k, (ov_idx, layer)) in overlay_inputs.iter().enumerate() {
                current_v =
                    append_overlay_layer_filter(&mut fc_parts, &current_v, *ov_idx, layer_k, layer);
            }

            // 3) Optional caption banner (Above / Below / Left / Right)
            if let Some(ban_idx) = banner_idx {
                let stack_expr = match req.caption.banner_position {
                    crate::caption::BannerPosition::Above => "[cap][vb]vstack=inputs=2:shortest=1[vout]",
                    crate::caption::BannerPosition::Below => "[vb][cap]vstack=inputs=2:shortest=1[vout]",
                    crate::caption::BannerPosition::Left => "[cap][vb]hstack=inputs=2:shortest=1[vout]",
                    crate::caption::BannerPosition::Right => "[vb][cap]hstack=inputs=2:shortest=1[vout]",
                };
                fc_parts.push(format!(
                    "[{ban_idx}:v]format=yuv420p[cap];{current_v}format=yuv420p[vb];{stack_expr}"
                ));
                current_v = "[vout]".to_string();
            }

            // 3b) Optional Demotivational poster frame wrapping the video + banner
            if let Some((p_idx, vx, vy)) = poster_idx {
                fc_parts.push(format!(
                    "[{p_idx}:v]format=yuv420p[poster];{current_v}format=yuv420p[vinner];[poster][vinner]overlay=x={vx}:y={vy}:shortest=1[vposter]"
                ));
                current_v = "[vposter]".to_string();
            }

            // 3a) Post-composite FX (e.g. Nightmare, Phonk, Tuff) applied OVER all overlays & text
            let post_fx = crate::effects::compile_post_composite_effects_ffmpeg_filters_with_beats(
                &req.effects,
                req.start_secs,
                req.end_secs,
                comp_speed,
                layers.final_w,
                layers.final_h,
                &phonk_beat_times,
            );
            if !post_fx.is_empty() {
                let mut chain = format!("{current_v}");
                chain.push_str(&post_fx.join(","));
                chain.push_str("[vpostfx]");
                fc_parts.push(chain);
                current_v = "[vpostfx]".to_string();
            }

            // 3a-2) Final unified timed Speed Regions applied AFTER all overlays, captions & FX
            // so EVERY visual layer speeds up and slows down together matching live preview!
            if has_speed_regions {
                let k = speed_segs.len();
                let split_outs: Vec<String> = (0..k).map(|i| format!("[spv{i}]")).collect();
                fc_parts.push(format!("{current_v}split={k}{}", split_outs.join("")));
                let seg_fps_str = cfr_fps_str
                    .clone()
                    .unwrap_or_else(|| format_ffmpeg_fps(base_seq_fps.clamp(1.0, 240.0)));
                let mut cat_ins = Vec::with_capacity(k);
                for (i, &(s0, s1, seg_spd)) in speed_segs.iter().enumerate() {
                    let rel_s = (s0 - req.start_secs).max(0.0);
                    let rel_e = (s1 - req.start_secs).max(rel_s + 0.005);
                    let out_lbl = format!("[spvo{i}]");
                    fc_parts.push(format!(
                        "[spv{i}]trim=start={rel_s:.6}:end={rel_e:.6},setpts=(PTS-STARTPTS)/{seg_spd:.6},fps=fps={seg_fps_str},setpts=PTS-STARTPTS{out_lbl}"
                    ));
                    cat_ins.push(out_lbl);
                }
                fc_parts.push(format!("{}concat=n={k}:v=1:a=0[vspd]", cat_ins.join("")));
                current_v = "[vspd]".to_string();
            }

            // 3b) Enforce clean CFR <= 240fps for AV1 / VFR / speed-warped sources
            if let Some(fps_s) = &cfr_fps_str {
                fc_parts.push(format!("{current_v}fps=fps={fps_s}[vcfr]"));
                current_v = "[vcfr]".to_string();
            }
        }

        // 4) Multi-track & multi-clip audio chain inside filter_complex
        let mut mapped_audio_label: Option<String> = None;
        if !is_pass1 {
            let keep_seq_audio = !mute_video_audio && any_slice_audio;
            // Source audio filters in `comp_speed` timeline space (mute regions, volume, pitch, audio FX).
            // When `has_speed_regions` is true, `comp_speed == 1.0` and the unified speed-region warp
            // runs AFTER mixing ALL tracks + audio FX so every track speeds up/slows down together!
            let src_audio_suffix = build_source_audio_filters(
                &req.source_audio,
                comp_speed,
                req.start_secs,
                req.end_secs,
                48000,
            );
            let append_src_speed_audio =
                |fc_parts: &mut Vec<String>, in_lbl: &str, out_lbl: &str| {
                    let mut c = format!("{in_lbl}anull");
                    for f in &src_audio_suffix {
                        c.push(',');
                        c.push_str(f);
                    }
                    c.push_str(out_lbl);
                    fc_parts.push(c);
                };
            if is_multi_or_still {
                if keep_seq_audio || !attached_exts.is_empty() {
                    let mut mix_labels: Vec<String> = Vec::new();
                    if keep_seq_audio {
                        let mut seg_a_labels = Vec::with_capacity(slices.len());
                        for (si, sl) in slices.iter().enumerate() {
                            let lbl = format!("[sa{si}]");
                            let valid_t = sl.seg.audio_track.filter(|&i| {
                                !sl.seg.is_static_duration() && i < sl.seg.media.audio_tracks.len()
                            });
                            if let Some(v_track) = valid_t {
                                let seg_spd = sl.seg.effective_speed();
                                let spd_f = if (seg_spd - 1.0).abs() > 0.001 {
                                    format!(",{}", build_atempo_chain(seg_spd))
                                } else {
                                    String::new()
                                };
                                fc_parts.push(format!(
                                    "[{si}:a:{v_track}]aformat=sample_rates=48000:channel_layouts=stereo{spd_f},apad=whole_dur={:.6},atrim=duration={:.6},asetpts=PTS-STARTPTS{lbl}",
                                    sl.local_dur,
                                    sl.local_dur
                                ));
                            } else {
                                fc_parts.push(format!(
                                    "anullsrc=r=48000:cl=stereo:d={:.6}{lbl}",
                                    sl.local_dur
                                ));
                            }
                            seg_a_labels.push(lbl);
                        }
                        if seg_a_labels.len() == 1 {
                            append_src_speed_audio(&mut fc_parts, &seg_a_labels[0], "[abase_raw]");
                        } else {
                            fc_parts.push(format!(
                                "{}concat=n={}:v=0:a=1[aconcat]",
                                seg_a_labels.join(""),
                                seg_a_labels.len()
                            ));
                            append_src_speed_audio(&mut fc_parts, "[aconcat]", "[abase_raw]");
                        }
                        let mut base_lbl = "[abase_raw]".to_string();
                        if let Some(mfx) = compile_timed_audio_fx_regions(
                            &req.audio_effect_regions,
                            AudioEffectTarget::MainClipOnly,
                            req.start_secs,
                            req.end_secs,
                            comp_speed,
                            &base_lbl,
                            "[abase_tfx]",
                            "tmc",
                        ) {
                            fc_parts.push(mfx);
                            base_lbl = "[abase_tfx]".to_string();
                        }
                        if let Some(mfx_v) = crate::effects::compile_effects_audio_filter_scoped(
                            &req.effects,
                            req.start_secs,
                            req.end_secs,
                            comp_speed,
                            &base_lbl,
                            "[abase_vfx]",
                            Some(true),
                            "afxmain",
                        ) {
                            fc_parts.push(mfx_v);
                            base_lbl = "[abase_vfx]".to_string();
                        }
                        mix_labels.push(base_lbl);
                    } else {
                        fc_parts.push(format!(
                            "anullsrc=r=48000:cl=stereo:d={comp_duration:.6}[abase]"
                        ));
                        mix_labels.push("[abase]".to_string());
                    }

                    for (k, att) in attached_exts.iter().enumerate() {
                        let mut e_chain = format!(
                            "[{}:a:0]aformat=sample_rates=48000:channel_layouts=stereo",
                            att.input_idx
                        );
                        if let Some(trim_d) = att.atrim_dur {
                            e_chain.push_str(&format!(
                                ",atrim=duration={trim_d:.6},asetpts=PTS-STARTPTS"
                            ));
                        }
                        e_chain.push_str(&format!(",volume={:.3}", att.volume));
                        if let Some(ps) = build_pitch_and_speed_audio_filter(
                            att.effective_speed,
                            att.pitch_semitones,
                            48000,
                        ) {
                            e_chain.push(',');
                            e_chain.push_str(&ps);
                        }
                        for fx_f in build_audio_fx_filters(&att.audio_fx) {
                            e_chain.push(',');
                            e_chain.push_str(&fx_f);
                        }
                        if att.delay_ms > 0 {
                            e_chain.push_str(&format!(",adelay={0}|{0}", att.delay_ms));
                        }
                        let mut lbl = format!("[ae{k}]");
                        e_chain.push_str(&lbl);
                        fc_parts.push(e_chain);
                        if let Some(sub_fx) = compile_timed_audio_fx_regions(
                            &req.audio_effect_regions,
                            att.source_target,
                            req.start_secs,
                            req.end_secs,
                            comp_speed,
                            &lbl,
                            &format!("[aefx{k}]"),
                            &format!("tsub{k}"),
                        ) {
                            fc_parts.push(sub_fx);
                            lbl = format!("[aefx{k}]");
                        }
                        mix_labels.push(lbl);
                    }

                    if mix_labels.len() == 1 {
                        mapped_audio_label = Some(mix_labels[0].clone());
                    } else {
                        let inputs_str = mix_labels.join("");
                        let n_inputs = mix_labels.len();
                        fc_parts.push(format!(
                            "{inputs_str}amix=inputs={n_inputs}:duration=first:dropout_transition=0:normalize=0[aout]"
                        ));
                        mapped_audio_label = Some("[aout]".to_string());
                    }
                } else if mute_video_audio {
                    fc_parts.push(format!(
                        "anullsrc=r=48000:cl=stereo:d={comp_duration:.6}[aout]"
                    ));
                    mapped_audio_label = Some("[aout]".to_string());
                }
            } else {
                let keep_video_audio = !mute_video_audio && valid_video_audio.is_some();
                if !attached_exts.is_empty() {
                    let mut mix_labels: Vec<String> = Vec::new();
                    if let (true, Some(v_track)) = (keep_video_audio, valid_video_audio) {
                        fc_parts.push(format!(
                            "[0:a:{v_track}]aformat=sample_rates=48000:channel_layouts=stereo,asetpts=PTS-STARTPTS[apre]"
                        ));
                        append_src_speed_audio(&mut fc_parts, "[apre]", "[abase_raw]");
                        let mut base_lbl = "[abase_raw]".to_string();
                        if let Some(mfx) = compile_timed_audio_fx_regions(
                            &req.audio_effect_regions,
                            AudioEffectTarget::MainClipOnly,
                            req.start_secs,
                            req.end_secs,
                            comp_speed,
                            &base_lbl,
                            "[abase_tfx]",
                            "tmc",
                        ) {
                            fc_parts.push(mfx);
                            base_lbl = "[abase_tfx]".to_string();
                        }
                        if let Some(mfx_v) = crate::effects::compile_effects_audio_filter_scoped(
                            &req.effects,
                            req.start_secs,
                            req.end_secs,
                            comp_speed,
                            &base_lbl,
                            "[abase_vfx]",
                            Some(true),
                            "afxmain",
                        ) {
                            fc_parts.push(mfx_v);
                            base_lbl = "[abase_vfx]".to_string();
                        }
                        mix_labels.push(base_lbl);
                    } else {
                        // Silent base bed of exact clip duration anchors amix so multiple spaced SFX tracks stay aligned.
                        fc_parts.push(format!(
                            "anullsrc=r=48000:cl=stereo:d={comp_duration:.6}[abase]"
                        ));
                        mix_labels.push("[abase]".to_string());
                    }

                    for (k, att) in attached_exts.iter().enumerate() {
                        let mut e_chain = format!(
                            "[{}:a:0]aformat=sample_rates=48000:channel_layouts=stereo",
                            att.input_idx
                        );
                        if let Some(trim_d) = att.atrim_dur {
                            e_chain.push_str(&format!(
                                ",atrim=duration={trim_d:.6},asetpts=PTS-STARTPTS"
                            ));
                        }
                        e_chain.push_str(&format!(",volume={:.3}", att.volume));
                        if let Some(ps) = build_pitch_and_speed_audio_filter(
                            att.effective_speed,
                            att.pitch_semitones,
                            48000,
                        ) {
                            e_chain.push(',');
                            e_chain.push_str(&ps);
                        }
                        for fx_f in build_audio_fx_filters(&att.audio_fx) {
                            e_chain.push(',');
                            e_chain.push_str(&fx_f);
                        }
                        if att.delay_ms > 0 {
                            e_chain.push_str(&format!(",adelay={0}|{0}", att.delay_ms));
                        }
                        let mut lbl = format!("[ae{k}]");
                        e_chain.push_str(&lbl);
                        fc_parts.push(e_chain);
                        if let Some(sub_fx) = compile_timed_audio_fx_regions(
                            &req.audio_effect_regions,
                            att.source_target,
                            req.start_secs,
                            req.end_secs,
                            comp_speed,
                            &lbl,
                            &format!("[aefx{k}]"),
                            &format!("tsub{k}"),
                        ) {
                            fc_parts.push(sub_fx);
                            lbl = format!("[aefx{k}]");
                        }
                        mix_labels.push(lbl);
                    }

                    let inputs_str = mix_labels.join("");
                    let n_inputs = mix_labels.len();
                    fc_parts.push(format!(
                        "{inputs_str}amix=inputs={n_inputs}:duration=first:dropout_transition=0:normalize=0[aout]"
                    ));
                    mapped_audio_label = Some("[aout]".to_string());
                } else if mute_video_audio {
                    fc_parts.push(format!(
                        "anullsrc=r=48000:cl=stereo:d={comp_duration:.6}[aout]"
                    ));
                    mapped_audio_label = Some("[aout]".to_string());
                } else if let Some(v_track) = valid_video_audio {
                    if !src_audio_suffix.is_empty()
                        || has_speed_regions
                        || has_timed_audio_fx
                        || has_fx_audio
                    {
                        fc_parts.push(format!(
                            "[0:a:{v_track}]aformat=sample_rates=48000:channel_layouts=stereo,asetpts=PTS-STARTPTS[apre]"
                        ));
                        append_src_speed_audio(&mut fc_parts, "[apre]", "[abase_raw]");
                        let mut base_lbl = "[abase_raw]".to_string();
                        if let Some(mfx) = compile_timed_audio_fx_regions(
                            &req.audio_effect_regions,
                            AudioEffectTarget::MainClipOnly,
                            req.start_secs,
                            req.end_secs,
                            comp_speed,
                            &base_lbl,
                            "[abase_tfx]",
                            "tmc",
                        ) {
                            fc_parts.push(mfx);
                            base_lbl = "[abase_tfx]".to_string();
                        }
                        if let Some(mfx_v) = crate::effects::compile_effects_audio_filter_scoped(
                            &req.effects,
                            req.start_secs,
                            req.end_secs,
                            comp_speed,
                            &base_lbl,
                            "[abase_vfx]",
                            Some(true),
                            "afxmain",
                        ) {
                            fc_parts.push(mfx_v);
                            base_lbl = "[abase_vfx]".to_string();
                        }
                        mapped_audio_label = Some(base_lbl);
                    } else {
                        mapped_audio_label = Some(format!("0:a:{v_track}"));
                    }
                }
            }
        }

        // 4b) Apply post-mix All-Audio timed FX + non-main-clip-only VideoEffect audio FX
        //     + unified final Speed Regions across ALL mixed audio tracks!
        if !is_pass1 {
            if let Some(ref cur_a) = mapped_audio_label {
                let mut cur_lbl = cur_a.clone();
                let ensure_norm = |parts: &mut Vec<String>, lbl: &mut String| {
                    if !lbl.starts_with('[') {
                        parts.push(format!(
                            "[{lbl}]aformat=sample_rates=48000:channel_layouts=stereo[anmpre]"
                        ));
                        *lbl = "[anmpre]".to_string();
                    }
                };
                if req.audio_effect_regions.iter().any(|r| {
                    r.is_active() && r.target == AudioEffectTarget::AllAudio
                }) {
                    ensure_norm(&mut fc_parts, &mut cur_lbl);
                    if let Some(all_fx) = compile_timed_audio_fx_regions(
                        &req.audio_effect_regions,
                        AudioEffectTarget::AllAudio,
                        req.start_secs,
                        req.end_secs,
                        comp_speed,
                        &cur_lbl,
                        "[atallout]",
                        "tall",
                    ) {
                        fc_parts.push(all_fx);
                        cur_lbl = "[atallout]".to_string();
                    }
                }
                if req
                    .effects
                    .iter()
                    .any(|f| !f.main_clip_only && f.has_active_audio_filter())
                {
                    ensure_norm(&mut fc_parts, &mut cur_lbl);
                    if let Some(afx_filter) = crate::effects::compile_effects_audio_filter_scoped(
                        &req.effects,
                        req.start_secs,
                        req.end_secs,
                        comp_speed,
                        &cur_lbl,
                        "[anmout]",
                        Some(false),
                        "afxall",
                    ) {
                        fc_parts.push(afx_filter);
                        cur_lbl = "[anmout]".to_string();
                    }
                }
                if has_speed_regions {
                    ensure_norm(&mut fc_parts, &mut cur_lbl);
                    let k = speed_segs.len();
                    let split_outs: Vec<String> = (0..k).map(|i| format!("[spa{i}]")).collect();
                    // Pad short audio cleanly to `comp_duration` before splitting so no speed slice is empty.
                    fc_parts.push(format!(
                        "{cur_lbl}aformat=sample_rates=48000:channel_layouts=stereo,apad=whole_dur={comp_duration:.6},asetpts=PTS-STARTPTS,asplit={k}{}",
                        split_outs.join("")
                    ));
                    let mut cat_ins = Vec::with_capacity(k);
                    for (i, &(s0, s1, seg_spd)) in speed_segs.iter().enumerate() {
                        let rel_s = (s0 - req.start_secs).max(0.0);
                        let rel_e = (s1 - req.start_secs).max(rel_s + 0.005);
                        let seg_out = format!("[spao{i}]");
                        let mut seg_c = format!(
                            "[spa{i}]atrim=start={rel_s:.6}:end={rel_e:.6},asetpts=PTS-STARTPTS"
                        );
                        if (seg_spd - 1.0).abs() > 0.001 {
                            seg_c.push(',');
                            seg_c.push_str(&build_atempo_chain(seg_spd));
                        }
                        seg_c.push_str(&seg_out);
                        fc_parts.push(seg_c);
                        cat_ins.push(seg_out);
                    }
                    fc_parts.push(format!(
                        "{}concat=n={k}:v=0:a=1[aspd]",
                        cat_ins.join("")
                    ));
                    cur_lbl = "[aspd]".to_string();
                }
                mapped_audio_label = Some(cur_lbl);
            }
        }

        if !fc_parts.is_empty() {
            cmd.args(["-filter_complex", &fc_parts.join(";")]);
        }
        if req.include_video {
            cmd.args(["-map", &current_v]);
        } else {
            cmd.arg("-vn");
        }
        if let Some(a_map) = mapped_audio_label {
            cmd.args(["-map", &a_map]);
            if req.include_video {
                append_audio_encoder_args(&mut cmd, req, avail, target_budget);
            } else {
                append_audio_only_encoder_args(&mut cmd, req, avail);
            }
        } else {
            cmd.arg("-an");
        }
    } else {
        // Simple filter path (single non-still clip, no overlay/banner/bitmap-sub/external-audio)
        match selected_sub {
            Some(track) => {
                let escaped = escape_ffmpeg_filter_path(&sl0.seg.media.path);
                let sub_filter = format!("subtitles=filename={escaped}:si={}", track.track_index);
                let mut filters = Vec::new();
                if sl0.local_start > 0.0001 {
                    filters.push(format!("setpts=PTS+{:.6}/TB", sl0.local_start));
                }
                filters.push(sub_filter);
                if speed_changed {
                    filters.push(format!("setpts=(PTS-STARTPTS)/{speed:.6}"));
                } else if sl0.local_start > 0.0001 {
                    filters.push("setpts=PTS-STARTPTS".to_string());
                }
                if let Some(scale) = &scale_opt {
                    filters.push(scale.clone());
                } else {
                    filters.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".to_string());
                }
                if let Some(fps_s) = &cfr_fps_str {
                    filters.push(format!("fps=fps={fps_s}"));
                }
                cmd.args(["-map", "0:v:0", "-vf", &filters.join(",")]);
            }
            None => {
                let mut filters = Vec::new();
                if anim_filter_trim {
                    filters.push(format!(
                        "trim=start={:.6}:duration={:.6},setpts=PTS-STARTPTS",
                        sl0.local_start, sl0.local_dur
                    ));
                }
                if speed_changed {
                    filters.push(format!("setpts=(PTS-STARTPTS)/{speed:.6}"));
                }
                if let Some(scale) = &scale_opt {
                    filters.push(scale.clone());
                } else if video_encoder != "ffv1" {
                    filters.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".to_string());
                }
                if let Some(fps_s) = &cfr_fps_str {
                    filters.push(format!("fps=fps={fps_s}"));
                }
                cmd.args(["-map", "0:v:0"]);
                if !filters.is_empty() {
                    cmd.args(["-vf", &filters.join(",")]);
                }
            }
        }

        if is_pass1 || valid_video_audio.is_none() {
            cmd.arg("-an");
        } else if let Some(track_idx) = valid_video_audio {
            cmd.args(["-map", &format!("0:a:{track_idx}")]);
            if speed_changed {
                cmd.args(["-af", &build_atempo_chain(speed)]);
            }
            append_audio_encoder_args(&mut cmd, req, avail, target_budget);
        }
        cmd.arg("-sn");
    }

    if req.include_video {
        cmd.args(["-c:v", video_encoder]);
        append_video_encoder_args(&mut cmd, req, video_encoder, target_budget);

        // Pixel format: web posting locks yuv420p for universal browser/Discord playback.
        // When true lossless mode is active (and not target-filesize constrained), preserve full
        // chroma/RGB fidelity instead of overriding with a second `-pix_fmt yuv420p`.
        let pix_fmt = if req.advanced.lossless && !req.web_optimize {
            match video_encoder {
                "libx264" | "libx265" | "libvpx-vp9" => "yuv444p",
                "libaom-av1" => "gbrp",
                "ffv1" => "bgra",
                _ => {
                    if !req.advanced.pix_fmt.trim().is_empty() {
                        req.advanced.pix_fmt.trim()
                    } else {
                        "yuv420p"
                    }
                }
            }
        } else if req.web_optimize || video_encoder == "libopenh264" {
            "yuv420p"
        } else if !req.advanced.pix_fmt.trim().is_empty() {
            req.advanced.pix_fmt.trim()
        } else {
            "yuv420p"
        };
        if video_encoder != "ffv1" && !(req.advanced.lossless && !req.web_optimize && matches!(video_encoder, "libx264" | "libx265" | "libvpx-vp9" | "libaom-av1")) {
            cmd.args(["-pix_fmt", pix_fmt]);
        }
    }

    // Power-user extra FFmpeg args
    for token in split_extra_args(&req.advanced.extra_args) {
        cmd.arg(token);
    }

    if let Some((pass_num, pass_prefix)) = two_pass {
        cmd.args(["-pass:v", &pass_num.to_string(), "-passlogfile:v"])
            .arg(pass_prefix);
    }

    if is_pass1 {
        let null_sink = if cfg!(windows) { "NUL" } else { "/dev/null" };
        cmd.args(["-f", "null", null_sink]);
    } else {
        if req.include_video && req.codec.is_mp4() && req.web_optimize {
            cmd.args(["-movflags", "+faststart"]);
        }
        cmd.arg(&req.output_path);
    }

    cmd
}

fn append_audio_only_encoder_args(
    cmd: &mut Command,
    req: &ExportRequest,
    avail: &AvailableEncoders,
) {
    let ext = req
        .output_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_else(|| "mp3".to_string());
    let kbps = req.advanced.audio_bitrate_kbps.clamp(64, 320);
    match ext.as_str() {
        "wav" => {
            cmd.args(["-c:a", "pcm_s16le"]);
        }
        "flac" => {
            cmd.args(["-c:a", "flac"]);
        }
        "ogg" | "opus" => {
            if avail.has("libopus") {
                cmd.args(["-c:a", "libopus", "-b:a", &format!("{kbps}k")]);
            } else {
                cmd.args(["-c:a", "vorbis", "-strict", "-2", "-b:a", &format!("{kbps}k")]);
            }
        }
        "mp3" => {
            if avail.has("libmp3lame") {
                cmd.args(["-c:a", "libmp3lame", "-b:a", &format!("{kbps}k")]);
            } else {
                cmd.args(["-c:a", "aac", "-b:a", &format!("{kbps}k")]);
            }
        }
        _ => {
            cmd.args(["-c:a", "aac", "-b:a", &format!("{kbps}k")]);
        }
    }
}

fn append_video_encoder_args(
    cmd: &mut Command,
    req: &ExportRequest,
    encoder: &str,
    budget: Option<BitrateBudget>,
) {
    let adv = &req.advanced;
    let raw_preset = adv.encoder_preset.trim();
    let valid_presets = preset_choices_for_encoder(encoder);
    let preset = if !raw_preset.is_empty()
        && (valid_presets.is_empty() || valid_presets.contains(&raw_preset))
    {
        raw_preset
    } else {
        ""
    };

    if let Some(b) = budget {
        let v = b.video_kbps;
        match encoder {
            "libx264" => {
                cmd.args([
                    "-b:v",
                    &format!("{v}k"),
                    "-maxrate",
                    &format!("{}k", (v as f64 * 1.25).round() as u32),
                    "-bufsize",
                    &format!("{}k", v * 2),
                    "-preset",
                    if preset.is_empty() { "medium" } else { preset },
                ]);
            }
            "libopenh264" => {
                cmd.args([
                    "-rc_mode",
                    "bitrate",
                    "-b:v",
                    &format!("{v}k"),
                    "-maxrate",
                    &format!("{}k", (v as f64 * 1.15).round() as u32),
                    "-bufsize",
                    &format!("{}k", v * 2),
                    "-profile:v",
                    if preset.is_empty() { "high" } else { preset },
                ]);
            }
            "libvpx-vp9" => {
                cmd.args([
                    "-b:v",
                    &format!("{v}k"),
                    "-maxrate",
                    &format!("{}k", (v as f64 * 1.25).round() as u32),
                    "-bufsize",
                    &format!("{}k", v * 2),
                    "-row-mt",
                    "1",
                    "-cpu-used",
                    if preset.is_empty() { "2" } else { preset },
                ]);
            }
            "libsvtav1" => {
                cmd.args([
                    "-b:v",
                    &format!("{v}k"),
                    "-preset",
                    if preset.is_empty() { "6" } else { preset },
                ]);
            }
            "libaom-av1" => {
                cmd.args([
                    "-b:v",
                    &format!("{v}k"),
                    "-row-mt",
                    "1",
                    "-cpu-used",
                    if preset.is_empty() { "6" } else { preset },
                ]);
            }
            "libx265" => {
                cmd.args([
                    "-b:v",
                    &format!("{v}k"),
                    "-preset",
                    if preset.is_empty() { "medium" } else { preset },
                    "-tag:v",
                    "hvc1",
                ]);
            }
            _ => {
                cmd.args(["-b:v", &format!("{v}k")]);
            }
        }
        return;
    }

    match encoder {
        "libx264" => {
            if adv.lossless {
                cmd.args([
                    "-crf",
                    "0",
                    "-qp",
                    "0",
                    "-pix_fmt",
                    "yuv444p",
                    "-preset",
                    if preset.is_empty() { "medium" } else { preset },
                ]);
            } else {
                let crf = adv.crf.unwrap_or(23).min(51);
                cmd.args([
                    "-crf",
                    &crf.to_string(),
                    "-preset",
                    if preset.is_empty() { "medium" } else { preset },
                ]);
            }
        }
        "libopenh264" => {
            let kbps = adv.video_bitrate_kbps.unwrap_or(4_000).max(100);
            cmd.args([
                "-rc_mode",
                "quality",
                "-b:v",
                &format!("{kbps}k"),
                "-profile:v",
                if preset.is_empty() { "high" } else { preset },
            ]);
        }
        "libvpx-vp9" => {
            if adv.lossless {
                cmd.args(["-lossless", "1", "-b:v", "0", "-pix_fmt", "yuv444p"]);
            } else {
                let crf = adv.crf.unwrap_or(30).min(63);
                cmd.args(["-crf", &crf.to_string(), "-b:v", "0"]);
            }
            cmd.args([
                "-row-mt",
                "1",
                "-cpu-used",
                if preset.is_empty() { "2" } else { preset },
            ]);
        }
        "libsvtav1" => {
            if adv.lossless {
                cmd.args(["-svtav1-params", "lossless=1"]);
            } else {
                let crf = adv.crf.unwrap_or(28).min(63);
                cmd.args(["-crf", &crf.to_string()]);
            }
            cmd.args([
                "-preset",
                if preset.is_empty() { "6" } else { preset },
            ]);
        }
        "libaom-av1" => {
            if adv.lossless {
                cmd.args([
                    "-lossless",
                    "1",
                    "-crf",
                    "0",
                    "-b:v",
                    "0",
                    "-pix_fmt",
                    "gbrp",
                    "-row-mt",
                    "1",
                    "-cpu-used",
                    if preset.is_empty() { "6" } else { preset },
                ]);
            } else {
                let crf = adv.crf.unwrap_or(30).min(63);
                cmd.args([
                    "-crf",
                    &crf.to_string(),
                    "-b:v",
                    "0",
                    "-row-mt",
                    "1",
                    "-cpu-used",
                    if preset.is_empty() { "6" } else { preset },
                ]);
            }
        }
        "libx265" => {
            if adv.lossless {
                cmd.args([
                    "-x265-params",
                    "lossless=1",
                    "-pix_fmt",
                    "yuv444p",
                    "-preset",
                    if preset.is_empty() { "medium" } else { preset },
                    "-tag:v",
                    "hvc1",
                ]);
            } else {
                let crf = adv.crf.unwrap_or(26).min(51);
                cmd.args([
                    "-crf",
                    &crf.to_string(),
                    "-preset",
                    if preset.is_empty() { "medium" } else { preset },
                    "-tag:v",
                    "hvc1",
                ]);
            }
        }
        "ffv1" => {
            cmd.args([
                "-level",
                "3",
                "-g",
                "1",
                "-slices",
                "24",
                "-slicecrc",
                "1",
                "-pix_fmt",
                "bgra",
            ]);
        }
        _ => {}
    }
}

fn append_audio_encoder_args(
    cmd: &mut Command,
    req: &ExportRequest,
    avail: &AvailableEncoders,
    budget: Option<BitrateBudget>,
) {
    if req.codec == CodecPreset::Ffv1 && avail.has("flac") {
        cmd.args(["-c:a", "flac"]);
        return;
    }

    let bitrate_kbps = budget
        .map(|b| b.audio_kbps)
        .unwrap_or(req.advanced.audio_bitrate_kbps)
        .clamp(32, 512);

    if req.codec == CodecPreset::Vp9 && avail.has("libopus") {
        cmd.args(["-c:a", "libopus", "-b:a", &format!("{bitrate_kbps}k")]);
    } else {
        cmd.args(["-c:a", "aac", "-b:a", &format!("{bitrate_kbps}k")]);
    }
}

pub(crate) fn extract_meaningful_ffmpeg_error(stderr: &str) -> String {
    let useful: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !line.starts_with("Svt[info]:")
                && !line.starts_with("Svt[warn]:")
                && !line.chars().all(|c| c == '-')
        })
        .collect();

    if useful.is_empty() {
        return "FFmpeg export failed.".to_string();
    }

    // Prefer explicit root-cause error lines over generic trailing muxer symptoms
    let root_lines: Vec<&str> = useful
        .iter()
        .copied()
        .filter(|line| {
            !line.contains("Nothing was written into output file")
                && !line.contains("Error sending frames to consumers")
                && !line.contains("Terminating thread with return code")
                && !line.contains("Task finished with error code")
        })
        .take(3)
        .collect();

    if !root_lines.is_empty() {
        root_lines.join(" | ")
    } else {
        useful
            .last()
            .copied()
            .unwrap_or("FFmpeg export failed.")
            .to_string()
    }
}

pub(crate) fn run_ffmpeg_with_progress(
    cmd: &mut Command,
    expected_duration_secs: f64,
    progress_offset: f32,
    progress_span: f32,
    stage_label: &str,
    cancel_flag: &Arc<AtomicBool>,
    send: &impl Fn(ExportEvent),
) -> Result<(), ExportError> {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| ExportError::Message(format!("Failed to start ffmpeg: {err}")))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let captured_stderr = Arc::new(Mutex::new(String::new()));
    let (stderr_pts_tx, stderr_pts_rx) = mpsc::channel::<f64>();

    let stderr_thread = {
        let captured_stderr = Arc::clone(&captured_stderr);
        thread::spawn(move || {
            if let Some(stream) = stderr {
                let reader = BufReader::new(stream);
                let mut err_buf = String::new();
                for line in reader.lines().map_while(Result::ok) {
                    if let Some(rest) = line.split("pts_time:").nth(1) {
                        if let Some(tok) = rest.split_whitespace().next() {
                            if let Ok(pts) = tok.parse::<f64>() {
                                if pts.is_finite() && pts >= 0.0 {
                                    let _ = stderr_pts_tx.send(pts);
                                }
                            }
                        }
                        continue;
                    }
                    // Skip benign `-v info` banners when collecting real error diagnostics
                    if line.starts_with("[Parsed_showinfo")
                        || line.starts_with("Input #")
                        || line.starts_with("Output #")
                        || line.starts_with("Stream ")
                        || line.starts_with("  ")
                        || line.starts_with("Press [q]")
                        || line.starts_with("frame=")
                        || line.starts_with("Metadata:")
                        || line.starts_with("Duration:")
                        || line.starts_with("Stream mapping:")
                        || line.starts_with("ffmpeg version")
                        || line.starts_with("  built with")
                        || line.starts_with("  configuration:")
                        || line.starts_with("  lib")
                    {
                        continue;
                    }
                    if err_buf.len() < 8192 {
                        err_buf.push_str(&line);
                        err_buf.push('\n');
                    }
                }
                if let Ok(mut guard) = captured_stderr.lock() {
                    *guard = err_buf;
                }
            }
        })
    };

    let (line_tx, line_rx) = mpsc::channel::<String>();
    let stdout_thread = thread::spawn(move || {
        if let Some(stream) = stdout {
            let reader = BufReader::new(stream);
            for line in reader.lines().map_while(Result::ok) {
                if line_tx.send(line).is_err() {
                    break;
                }
            }
        }
    });

    let mut latest_speed = String::new();
    let mut best_local_ratio: f32 = 0.0;
    let status = loop {
        while let Ok(pts) = stderr_pts_rx.try_recv() {
            if expected_duration_secs > 0.0 {
                let local_ratio = ((pts / expected_duration_secs).clamp(0.0, 0.98)) as f32;
                if local_ratio > best_local_ratio + 0.005 {
                    best_local_ratio = local_ratio;
                    let total_ratio =
                        (progress_offset + local_ratio * progress_span).clamp(0.0, 0.99);
                    send(ExportEvent::Progress(total_ratio));
                    send(ExportEvent::Status(format!(
                        "{stage_label}... {:.0}%",
                        total_ratio * 100.0
                    )));
                }
            }
        }
        while let Ok(line) = line_rx.try_recv() {
            if let Some(us_str) = line.strip_prefix("out_time_us=") {
                if let Ok(us) = us_str.trim().parse::<i64>() {
                    if us >= 0 && expected_duration_secs > 0.0 {
                        let local_ratio =
                            ((us as f64 / 1_000_000.0) / expected_duration_secs).clamp(0.0, 1.0)
                                as f32;
                        if local_ratio >= best_local_ratio {
                            best_local_ratio = local_ratio;
                        }
                        let total_ratio =
                            (progress_offset + best_local_ratio * progress_span).clamp(0.0, 0.99);
                        send(ExportEvent::Progress(total_ratio));
                        let speed_suffix = if latest_speed.is_empty() || latest_speed == "N/A" {
                            String::new()
                        } else {
                            format!("  •  {latest_speed}")
                        };
                        send(ExportEvent::Status(format!(
                            "{stage_label}... {:.0}%{speed_suffix}",
                            total_ratio * 100.0
                        )));
                    }
                }
            } else if let Some(spd) = line.strip_prefix("speed=") {
                latest_speed = spd.trim().to_string();
            }
        }

        if cancel_flag.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_thread.join();
            let _ = stderr_thread.join();
            return Err(ExportError::Cancelled);
        }

        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => thread::sleep(Duration::from_millis(40)),
            Err(err) => {
                let _ = child.kill();
                let _ = stdout_thread.join();
                let _ = stderr_thread.join();
                return Err(ExportError::Message(format!(
                    "Error monitoring ffmpeg export: {err}"
                )));
            }
        }
    };

    let _ = stdout_thread.join();
    let _ = stderr_thread.join();

    if cancel_flag.load(Ordering::Relaxed) {
        return Err(ExportError::Cancelled);
    }

    if !status.success() {
        let stderr_text = captured_stderr
            .lock()
            .map(|s| s.clone())
            .unwrap_or_default();
        return Err(ExportError::Message(extract_meaningful_ffmpeg_error(
            &stderr_text,
        )));
    }

    Ok(())
}

pub fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caption::CaptionMode;
    use crate::media::probe_media;

    #[test]
    fn chains_atempo_filters_for_extreme_speeds() {
        assert_eq!(build_atempo_chain(1.5), "atempo=1.500000");
        assert_eq!(build_atempo_chain(4.0), "atempo=2.0,atempo=2.000000");
        assert_eq!(build_atempo_chain(0.25), "atempo=0.5,atempo=0.500000");
    }

    #[test]
    fn computes_sensible_web_bitrate_budget() {
        let b = compute_bitrate_budget(8.0, 10.0, true);
        assert!(b.video_kbps > 5000 && b.video_kbps < 6500);
        assert_eq!(b.audio_kbps, 128);

        let tight = compute_bitrate_budget(1.0, 30.0, true);
        assert!(tight.audio_kbps <= 64);
        assert!(tight.video_kbps >= 80);
    }

    #[test]
    fn splits_extra_args_with_quotes() {
        assert_eq!(
            split_extra_args("-svtav1-params \"tune=0:film-grain=8\" -g 60"),
            vec!["-svtav1-params", "tune=0:film-grain=8", "-g", "60"]
        );
    }

    #[test]
    fn extracts_root_cause_ffmpeg_errors() {
        let sample = "Svt[info]: SVT [version]: 3.1.2\nSvt[error]: Instance 1: Max Bitrate only supported with CRF mode\n[out#0/mp4] Nothing was written into output file, because at least one of its streams received no packets.\n";
        let msg = extract_meaningful_ffmpeg_error(sample);
        assert!(msg.contains("Max Bitrate only supported with CRF mode"));
        assert!(!msg.contains("Nothing was written"));
    }

    #[test]
    fn builds_even_scale_filters() {
        assert_eq!(build_scale_filter(ResolutionPreset::Original, None, None), None);
        assert_eq!(
            build_scale_filter(ResolutionPreset::P2160, None, None),
            Some("scale=-2:2160".to_string())
        );
        assert_eq!(
            build_scale_filter(ResolutionPreset::P1440, None, None),
            Some("scale=-2:1440".to_string())
        );
        assert_eq!(
            build_scale_filter(ResolutionPreset::P720, None, None),
            Some("scale=-2:720".to_string())
        );
        assert_eq!(
            build_scale_filter(ResolutionPreset::Custom, Some(853), Some(481)),
            Some("scale=852:480".to_string())
        );
        assert_eq!(
            build_scale_filter(ResolutionPreset::Custom, Some(640), None),
            Some("scale=640:-2".to_string())
        );

        // 4K, 1080p, and custom aspect ratio math
        assert_eq!(
            compute_target_video_size(1920, 1080, ResolutionPreset::P2160, AspectRatioMode::Ratio16x9, None, None, None),
            (3840, 2160)
        );
        assert_eq!(
            compute_target_video_size(1920, 1080, ResolutionPreset::P2160, AspectRatioMode::Ratio4x3, None, None, None),
            (2880, 2160)
        );
        assert_eq!(
            compute_target_video_size(1920, 1080, ResolutionPreset::P1080, AspectRatioMode::Ratio4x3, None, None, None),
            (1440, 1080)
        );
        assert_eq!(
            compute_target_video_size(1080, 1920, ResolutionPreset::P720, AspectRatioMode::Ratio16x9, None, None, None),
            (1280, 720)
        );
        let ar_9_16 = parse_aspect_ratio("9:16").expect("9:16");
        assert_eq!(
            compute_target_video_size(1920, 1080, ResolutionPreset::P1080, AspectRatioMode::Custom, Some(ar_9_16), None, None),
            (608, 1080)
        );
        assert!((parse_aspect_ratio("2.35").unwrap() - 2.35).abs() < 1e-6);
        assert!(parse_aspect_ratio("0:9").is_err());
    }

    #[test]
    fn exports_trimmed_sped_up_subtitled_and_web_sized_videos() {
        let avail = AvailableEncoders::detect();
        if !CodecPreset::H264.is_available(&avail) || !CodecPreset::Vp9.is_available(&avail) {
            return;
        }

        let dir = tempfile::tempdir().expect("tempdir");
        let srt_path = dir.path().join("subs.srt");
        fs::write(
            &srt_path,
            "1\n00:00:00,500 --> 00:00:03,500\nEXPORT SUBTITLE CHECK\n",
        )
        .expect("write srt");

        let source = dir.path().join("source [clip] 'test'.mkv");
        let gen_status = crate::platform::tool_command("ffmpeg")
            .args([
                "-y", "-v", "error",
                "-f", "lavfi", "-i", "testsrc=duration=4:size=640x360:rate=30",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=4",
                "-f", "lavfi", "-i", "sine=frequency=880:duration=4",
                "-i",
            ])
            .arg(&srt_path)
            .args([
                "-map", "0:v:0", "-map", "1:a:0", "-map", "2:a:0", "-map", "3:s:0",
                "-c:v", "mpeg4", "-pix_fmt", "yuv420p", "-c:a", "aac", "-c:s", "srt",
            ])
            .arg(&source)
            .status()
            .expect("ffmpeg generate");
        assert!(gen_status.success());

        let info = probe_media(&source, None, None, false).expect("probe source");
        let cancel = Arc::new(AtomicBool::new(false));
        let noop = |_ev: ExportEvent| {};

        // Generate an external WAV audio clip for testing Mix / Replace
        let ext_wav = dir.path().join("ext_tone.wav");
        let ext_st = crate::platform::tool_command("ffmpeg")
            .args(["-y", "-v", "error", "-f", "lavfi", "-i", "sine=frequency=660:duration=4"])
            .arg(&ext_wav)
            .status()
            .expect("ffmpeg ext wav");
        assert!(ext_st.success());

        // 1) H.264 trimmed [1.0s .. 3.0s] @ 2.0x speed, 480p @ 4:3, mixed external audio, subtitle #0, AboveContent banner + image overlay
        let out_h264 = dir.path().join("out_h264.mp4");
        let mut sample_ov = ImageOverlay::from_rgba_image(
            1,
            "badge.png".to_string(),
            PathBuf::from("badge.png"),
            image::RgbaImage::from_pixel(32, 32, image::Rgba([255, 180, 0, 255])),
        );
        sample_ov.pos_x = 0.8;
        sample_ov.pos_y = 0.2;
        sample_ov.scale = 0.2;
        sample_ov.opacity = 0.9;
        let req1 = ExportRequest {
            media: info.clone(),
            segments: Vec::new(),
            output_path: out_h264,
            start_secs: 1.0,
            end_secs: 3.0,
            speed: 2.0,
            codec: CodecPreset::H264,
            advanced: AdvancedExportSettings::from_preset(
                CodecPreset::H264,
                QualityPreset::Medium,
                &avail,
            ),
            resolution: ResolutionPreset::P480,
            aspect_ratio: AspectRatioMode::Ratio4x3,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            audio_track: Some(1),
            source_audio: SourceAudioSettings::default(),
            external_audios: vec![
                ExternalAudioConfig {
                    id: 1,
                    path: ext_wav.clone(),
                    name: "ext_tone_1.wav".to_string(),
                    enabled: true,
                    mode: ExternalAudioMode::Mix,
                    volume: 0.8,
                    offset_secs: 0.0,
            source_end_secs: None,
                    play_at_secs: Some(1.2),
                    end_at_secs: Some(1.8),
                    audio_duration_secs: Some(4.0),
                    playback_speed: 1.0,
            pitch_semitones: 0.0,
                    loop_audio: false,
                audio_fx: AudioFxSettings::default(),
                },
                ExternalAudioConfig {
                    id: 2,
                    path: ext_wav,
                    name: "ext_tone_2.wav".to_string(),
                    enabled: true,
                    mode: ExternalAudioMode::Mix,
                    volume: 0.6,
                    offset_secs: 0.2,
                    source_end_secs: None,
                    play_at_secs: Some(2.0),
                    end_at_secs: Some(2.8),
                    audio_duration_secs: Some(4.0),
                    playback_speed: 1.0,
            pitch_semitones: 0.0,
                    loop_audio: false,
                audio_fx: AudioFxSettings::default(),
                },
            ],
            subtitle_track: Some(0),
            caption: {
                let mut c = CaptionConfig::default();
                c.switch_mode(CaptionMode::AboveContent);
                c.caption_text = "WHEN THE BANNER EXPORT WORKS".to_string();
                c
            },
            overlays: vec![{
                let mut timed_ov = sample_ov;
                timed_ov.start_secs = Some(1.2);
                timed_ov.end_secs = Some(2.4);
                timed_ov
            }],
            web_optimize: false,
            effects: Vec::new(),
            speed_regions: Vec::new(),
            audio_effect_regions: Vec::new(),
            include_video: true,
            target_size_mb: None,
            allow_resolution_resize: true,
            output_fps: None,
        };
        let (path1, bytes1) =
            run_export_sync(&req1, &avail, dir.path(), &cancel, &noop).expect("h264 export");
        assert!(bytes1 > 0);
        let probed1 = probe_media(&path1, None, None, false).expect("probe h264 out");
        assert_eq!(probed1.width, 640, "480p @ 4:3 should be 640px wide");
        assert!(
            probed1.height > 480 && probed1.height % 2 == 0,
            "AboveContent caption banner should increase total output height evenly, got {}",
            probed1.height
        );
        assert_eq!(probed1.audio_tracks.len(), 1);
        assert!((probed1.duration_secs - 1.0).abs() < 0.25);

        // 2) VP9 2-pass Web-optimized with 0.5 MB target file size + OnContent outlined meme
        let out_vp9 = dir.path().join("out_web.webm");
        let req2 = ExportRequest {
            media: info.clone(),
            segments: Vec::new(),
            output_path: out_vp9,
            start_secs: 0.5,
            end_secs: 3.5,
            speed: 1.0,
            codec: CodecPreset::Vp9,
            advanced: AdvancedExportSettings::from_preset(
                CodecPreset::Vp9,
                QualityPreset::High,
                &avail,
            ),
            resolution: ResolutionPreset::P360,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            audio_track: Some(0),
            source_audio: SourceAudioSettings::default(),
            external_audios: Vec::new(),
            subtitle_track: None,
            caption: {
                let mut c = CaptionConfig::default();
                c.switch_mode(CaptionMode::OnContent);
                c.top_text = "TOP MEME".to_string();
                c.bottom_text = "BOTTOM MEME".to_string();
                c
            },
            overlays: Vec::new(),
            web_optimize: true,
            effects: Vec::new(),
            speed_regions: Vec::new(),
            audio_effect_regions: Vec::new(),
            include_video: true,
            target_size_mb: Some(0.5),
            allow_resolution_resize: true,
            output_fps: None,
        };
        let (path2, bytes2) =
            run_export_sync(&req2, &avail, dir.path(), &cancel, &noop).expect("vp9 web export");
        assert!(bytes2 > 0 && bytes2 < 650_000);
        let probed2 = probe_media(&path2, None, None, false).expect("probe vp9 out");
        assert_eq!(probed2.height, 360);

        // 3) AV1 (libsvtav1) with custom advanced CRF + preset, Web VBR, and Lossless
        if CodecPreset::Av1.is_available(&avail) {
            let mut custom_av1 =
                AdvancedExportSettings::from_preset(CodecPreset::Av1, QualityPreset::High, &avail);
            custom_av1.crf = Some(28);
            custom_av1.encoder_preset = "8".to_string();

            let out_av1 = dir.path().join("out_av1_web.mp4");
            let req3 = ExportRequest {
                media: info.clone(),
            segments: Vec::new(),
                output_path: out_av1,
                start_secs: 0.5,
                end_secs: 2.5,
                speed: 1.0,
                codec: CodecPreset::Av1,
                advanced: custom_av1,
                resolution: ResolutionPreset::P360,
                aspect_ratio: AspectRatioMode::Original,
                custom_aspect: None,
                aspect_fit: AspectFitMode::Crop,
                custom_width: None,
                custom_height: None,
                audio_track: Some(0),
                source_audio: SourceAudioSettings::default(),
                external_audios: Vec::new(),
                subtitle_track: Some(0),
                caption: CaptionConfig::default(),
                overlays: Vec::new(),
                web_optimize: true,
            effects: Vec::new(),
                speed_regions: Vec::new(),
            audio_effect_regions: Vec::new(),
                include_video: true,
                target_size_mb: Some(0.5),
                allow_resolution_resize: true,
            output_fps: None,
            };
            let (path3, bytes3) =
                run_export_sync(&req3, &avail, dir.path(), &cancel, &noop).expect("av1 web export");
            assert!(bytes3 > 0 && bytes3 < 650_000);
            let probed3 = probe_media(&path3, None, None, false).expect("probe av1 out");
            assert_eq!(probed3.video_codec, "av1");

            let out_av1_ll = dir.path().join("out_av1_lossless.mp4");
            let req4 = ExportRequest {
                media: info,
            segments: Vec::new(),
                output_path: out_av1_ll,
                start_secs: 0.0,
                end_secs: 1.0,
                speed: 1.0,
                codec: CodecPreset::Av1,
                advanced: AdvancedExportSettings::from_preset(
                    CodecPreset::Av1,
                    QualityPreset::Lossless,
                    &avail,
                ),
                resolution: ResolutionPreset::P360,
                aspect_ratio: AspectRatioMode::Original,
                custom_aspect: None,
                aspect_fit: AspectFitMode::Crop,
                custom_width: None,
                custom_height: None,
                audio_track: None,
                source_audio: SourceAudioSettings::default(),
                external_audios: Vec::new(),
                subtitle_track: None,
                caption: CaptionConfig::default(),
                overlays: Vec::new(),
                web_optimize: false,
            effects: Vec::new(),
                speed_regions: Vec::new(),
            audio_effect_regions: Vec::new(),
                include_video: true,
                target_size_mb: None,
                allow_resolution_resize: true,
            output_fps: None,
            };
            let (path4, bytes4) = run_export_sync(&req4, &avail, dir.path(), &cancel, &noop)
                .expect("av1 lossless export");
            assert!(bytes4 > 0);
            let probed4 = probe_media(&path4, None, None, false).expect("probe av1 ll");
            assert_eq!(probed4.video_codec, "av1");
        }
    }

    #[test]
    fn loads_and_exports_odd_dimension_animated_gif_and_webp() {
        let dir = tempfile::tempdir().expect("tempdir");
        let gif_path = dir.path().join("input_odd.gif");
        let webp_path = dir.path().join("input_anim.webp");

        let st1 = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=2:size=161x121:rate=12",
                "-loop",
                "0",
            ])
            .arg(&gif_path)
            .status()
            .expect("generate odd gif");
        assert!(st1.success());

        let gif_info = probe_media(&gif_path, None, None, false).expect("probe gif");
        assert_eq!(gif_info.video_codec, "gif");
        assert_eq!(gif_info.width, 161);
        assert_eq!(gif_info.height, 121);
        assert!(
            gif_info.duration_secs > 1.5,
            "got dur {}",
            gif_info.duration_secs
        );
        assert!(gif_info.fps > 5.0, "got fps {}", gif_info.fps);

        // Also test animated WebP duration fallback (ffprobe omits format.duration for WebP)
        let avail = AvailableEncoders::detect();
        if avail.has("libwebp_anim") {
            let st2 = crate::platform::tool_command("ffmpeg")
                .args([
                    "-y",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc=duration=2:size=160x120:rate=10",
                    "-c:v",
                    "libwebp_anim",
                    "-loop",
                    "0",
                ])
                .arg(&webp_path)
                .status()
                .expect("generate webp");
            assert!(st2.success());
            let webp_info = probe_media(&webp_path, None, None, false).expect("probe webp");
            assert!(
                webp_info.duration_secs > 1.0,
                "animated webp duration fallback should detect ~2s, got {}",
                webp_info.duration_secs
            );
        }

        // Export trimmed mid-GIF (0.5s..1.5s) to H.264 MP4 with text overlay -> even dimensions
        let out_mp4 = dir.path().join("gif_to_mp4.mp4");
        let cancel = Arc::new(AtomicBool::new(false));
        let noop = |_ev: ExportEvent| {};
        let req = ExportRequest {
            media: gif_info,
            segments: Vec::new(),
            output_path: out_mp4,
            start_secs: 0.5,
            end_secs: 1.5,
            speed: 1.0,
            codec: CodecPreset::H264,
            advanced: AdvancedExportSettings::from_preset(
                CodecPreset::H264,
                QualityPreset::Medium,
                &avail,
            ),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            audio_track: None,
            source_audio: SourceAudioSettings::default(),
            external_audios: Vec::new(),
            subtitle_track: None,
            caption: {
                let mut c = CaptionConfig::default();
                c.switch_mode(CaptionMode::AboveContent);
                c.caption_text = "GIF INPUT WORKS".to_string();
                c
            },
            overlays: Vec::new(),
            web_optimize: false,
            effects: Vec::new(),
            speed_regions: Vec::new(),
            audio_effect_regions: Vec::new(),
            include_video: true,
            target_size_mb: None,
            allow_resolution_resize: true,
            output_fps: None,
        };
        let (path, bytes) =
            run_export_sync(&req, &avail, dir.path(), &cancel, &noop).expect("gif->mp4 export");
        assert!(bytes > 0);
        let probed = probe_media(&path, None, None, false).expect("probe mp4");
        assert_eq!(probed.width % 2, 0);
        assert_eq!(probed.height % 2, 0);
        assert!(probed.duration_secs > 0.7 && probed.duration_secs < 1.35);
    }

    #[test]
    fn exports_multi_audio_regions_and_timed_image_overlay_visibility() {
        let avail = AvailableEncoders::detect();
        let dir = tempfile::tempdir().expect("tempdir");
        let src_video = dir.path().join("dark.mp4");
        let sfx1 = dir.path().join("sfx1.wav");
        let sfx2 = dir.path().join("sfx2.wav");

        // Solid dark blue 2.4s video
        let st = crate::platform::tool_command("ffmpeg")
            .args([
                "-y", "-v", "error",
                "-f", "lavfi", "-i", "color=c=0x101830:s=160x120:r=15:d=2.4",
                "-c:v", "mpeg4", "-pix_fmt", "yuv420p",
            ])
            .arg(&src_video)
            .status()
            .expect("gen dark video");
        assert!(st.success());

        for (p, freq) in [(&sfx1, 440), (&sfx2, 880)] {
            let st_a = crate::platform::tool_command("ffmpeg")
                .args([
                    "-y", "-v", "error",
                    "-f", "lavfi", "-i", &format!("sine=frequency={freq}:duration=2"),
                ])
                .arg(p)
                .status()
                .expect("gen wav");
            assert!(st_a.success());
        }

        let info = probe_media(&src_video, None, None, false).expect("probe dark");
        // Bright red overlay visible ONLY between 0.8s and 1.6s on the video timeline!
        let mut timed_red = ImageOverlay::from_rgba_image(
            1,
            "red_popup.png".to_string(),
            dir.path().join("red.png"),
            image::RgbaImage::from_pixel(64, 64, image::Rgba([255, 20, 20, 255])),
        );
        timed_red.scale = 0.6;
        timed_red.start_secs = Some(0.8);
        timed_red.end_secs = Some(1.6);

        let out_mp4 = dir.path().join("mini_editor.mp4");
        let cancel = Arc::new(AtomicBool::new(false));
        let noop = |_ev: ExportEvent| {};
        let req = ExportRequest {
            media: info,
            segments: Vec::new(),
            output_path: out_mp4,
            start_secs: 0.0,
            end_secs: 2.4,
            speed: 1.0,
            codec: CodecPreset::H264,
            advanced: AdvancedExportSettings::from_preset(
                CodecPreset::H264,
                QualityPreset::High,
                &avail,
            ),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            audio_track: None,
            source_audio: SourceAudioSettings::default(),
            external_audios: vec![
                ExternalAudioConfig {
                    id: 1,
                    path: sfx1,
                    name: "sfx1.wav".to_string(),
                    enabled: true,
                    mode: ExternalAudioMode::Replace,
                    volume: 0.9,
                    offset_secs: 0.0,
            source_end_secs: None,
                    play_at_secs: Some(0.2),
                    end_at_secs: Some(0.9),
                    audio_duration_secs: Some(2.0),
                    playback_speed: 1.0,
            pitch_semitones: 0.0,
                    loop_audio: false,
                audio_fx: AudioFxSettings::default(),
                },
                ExternalAudioConfig {
                    id: 2,
                    path: sfx2,
                    name: "sfx2.wav".to_string(),
                    enabled: true,
                    mode: ExternalAudioMode::Replace,
                    volume: 0.9,
                    offset_secs: 0.1,
                    source_end_secs: None,
                    play_at_secs: Some(1.2),
                    end_at_secs: Some(2.1),
                    audio_duration_secs: Some(2.0),
                    playback_speed: 1.0,
            pitch_semitones: 0.0,
                    loop_audio: false,
                audio_fx: AudioFxSettings::default(),
                },
            ],
            subtitle_track: None,
            caption: CaptionConfig::default(),
            overlays: vec![timed_red],
            web_optimize: false,
            effects: Vec::new(),
            speed_regions: Vec::new(),
            audio_effect_regions: Vec::new(),
            include_video: true,
            target_size_mb: None,
            allow_resolution_resize: true,
            output_fps: None,
        };

        let (path, bytes) =
            run_export_sync(&req, &avail, dir.path(), &cancel, &noop).expect("mini editor export");
        assert!(bytes > 0);
        let probed = probe_media(&path, None, None, false).expect("probe out");
        assert_eq!(probed.audio_tracks.len(), 1);
        assert!((probed.duration_secs - 2.4).abs() < 0.35);

        // Verify center pixel is dark at t=0.25s, bright RED at t=1.2s, and dark again at t=2.0s!
        let sample_center_r = |ts: f64| -> u8 {
            let out = crate::platform::tool_command("ffmpeg")
                .args([
                    "-v", "error", "-nostdin",
                    "-ss", &format!("{ts:.2}"),
                    "-i",
                ])
                .arg(&path)
                .args(["-frames:v", "1", "-c:v", "png", "-f", "image2pipe", "pipe:1"])
                .output()
                .expect("extract frame");
            assert!(out.status.success());
            let img = image::load_from_memory(&out.stdout).expect("decode png").to_rgba8();
            img.get_pixel(img.width() / 2, img.height() / 2)[0]
        };

        let r_before = sample_center_r(0.25);
        let r_during = sample_center_r(1.20);
        let r_after = sample_center_r(2.00);
        assert!(r_before < 60, "overlay should be hidden at 0.25s, got R={r_before}");
        assert!(r_during > 180, "overlay should be bright red at 1.20s, got R={r_during}");
        assert!(r_after < 60, "overlay should be hidden again at 2.00s, got R={r_after}");
    }

    #[test]
    fn external_audio_unspecified_end_tracks_and_grows_with_clip_finish() {
        let ext = ExternalAudioConfig {
            id: 1,
            path: PathBuf::from("music.mp3"),
            name: "music.mp3".to_string(),
            enabled: true,
            mode: ExternalAudioMode::Mix,
            volume: 1.0,
            offset_secs: 0.0,
            source_end_secs: None,
            play_at_secs: Some(2.0),
            end_at_secs: None,
            audio_duration_secs: Some(30.0),
            playback_speed: 1.0,
            pitch_semitones: 0.0,
            loop_audio: false,
                audio_fx: AudioFxSettings::default(),
        };
        assert!(ext.resolved_timeline_span(1.0, 6.0, 20.0) == (2.0, 6.0));
        // Growing Clip Finish automatically grows the resolved audio end time
        assert_eq!(ext.resolved_timeline_span(1.0, 11.5, 20.0), (2.0, 11.5));
        // Short 3s audio clip defaults its end time to its actual 3s length instead of full Clip Finish!
        let mut short_aud = ext.clone();
        short_aud.audio_duration_secs = Some(3.0);
        short_aud.play_at_secs = Some(1.0);
        assert_eq!(short_aud.resolved_timeline_span(0.0, 15.0, 20.0), (1.0, 4.0));
        // Source sub-range In/Out (play seconds 2.0..4.5 of a 30s song -> 2.5s span on timeline)
        let mut sub_aud = ext.clone();
        sub_aud.offset_secs = 2.0;
        sub_aud.source_end_secs = Some(4.5);
        sub_aud.play_at_secs = Some(0.0);
        assert_eq!(sub_aud.resolved_timeline_span(0.0, 15.0, 20.0), (0.0, 2.5));
        // Explicit end_at_secs stays pinned even when Clip Finish grows
        let mut pinned = ext.clone();
        pinned.end_at_secs = Some(4.5);
        assert_eq!(pinned.resolved_timeline_span(1.0, 11.5, 20.0), (2.0, 4.5));
    }

    #[test]
    fn builds_audio_pitch_speed_and_mute_region_filters() {
        let f = build_pitch_and_speed_audio_filter(1.5, 4.0, 48000).expect("pitch+speed");
        assert!(f.contains("asetrate=") && f.contains("aresample=48000") && f.contains("atempo="));
        let mutes = build_mute_regions_filter(
            &[AudioMuteRegion {
                id: 1,
                start_secs: 2.0,
                end_secs: 4.5,
                enabled: true,
            }],
            1.0,
            6.0,
        )
        .expect("mute filter");
        assert!(mutes.contains("between(t,1.0000,3.5000)") && mutes.contains("volume=0"));
    }

    #[test]
    fn resolves_safe_video_fps_within_av1_240fps_ceiling() {
        assert!((resolve_safe_video_fps(30.0, 1.0, 0.0) - 30.0).abs() < 1e-6);
        assert!((resolve_safe_video_fps(60.0, 1.0, 0.0) - 60.0).abs() < 1e-6);
        assert!((resolve_safe_video_fps(240.0, 1.0, 0.0) - 240.0).abs() < 1e-6);
        // VFR 1000fps container timebase or high speedup never exceeds 240fps
        assert!(resolve_safe_video_fps(1000.0, 1.0, 0.0) <= 60.0);
        assert!(resolve_safe_video_fps(60.0, 8.0, 0.0) <= 240.0);
        // Slow base GIF upgraded to animate fast GIF overlays smoothly
        assert!((resolve_safe_video_fps(10.0, 1.0, 25.0) - 25.0).abs() < 1e-6);
    }

    #[test]
    fn exports_av1_with_multiple_animated_gif_overlays_and_high_fps_source() {
        let avail = AvailableEncoders::detect();
        if CodecPreset::Av1.resolve_video_encoder(&avail).is_err() {
            return;
        }

        let dir = tempfile::tempdir().expect("tempdir");
        // High-FPS (260fps) dark base video that would fail SVT-AV1's 240fps ceiling without CFR cap
        let src_video = dir.path().join("high_fps_base.mp4");
        let st = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=0x101018:s=160x120:d=1.8:r=260",
                "-c:v",
                "mpeg4",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&src_video)
            .status()
            .expect("generate high fps video");
        assert!(st.success());

        // Animated GIF #1: RED for 0.40s, LIME for 0.40s (loops every 0.80s)
        let gif1_path = dir.path().join("gif1.gif");
        let st1 = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=0xFF0000:s=48x48:d=0.40:r=5",
                "-f",
                "lavfi",
                "-i",
                "color=c=0x00FF00:s=48x48:d=0.40:r=5",
                "-filter_complex",
                "[0:v][1:v]concat=n=2:v=1[v]",
                "-map",
                "[v]",
                "-loop",
                "0",
            ])
            .arg(&gif1_path)
            .status()
            .expect("generate gif1");
        assert!(st1.success());

        // Animated GIF #2: BLUE for 0.30s, YELLOW for 0.30s (loops every 0.60s)
        let gif2_path = dir.path().join("gif2.gif");
        let st2 = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=0x0000FF:s=48x48:d=0.30:r=10",
                "-f",
                "lavfi",
                "-i",
                "color=c=0xFFFF00:s=48x48:d=0.30:r=10",
                "-filter_complex",
                "[0:v][1:v]concat=n=2:v=1[v]",
                "-map",
                "[v]",
                "-loop",
                "0",
            ])
            .arg(&gif2_path)
            .status()
            .expect("generate gif2");
        assert!(st2.success());

        let mut ov1 = ImageOverlay::load_from_path(1, gif1_path).expect("load gif1");
        assert!(ov1.is_animated(), "gif1 must decode as animated");
        ov1.pos_x = 0.25;
        ov1.pos_y = 0.50;
        ov1.scale = 0.35;
        ov1.rotation_deg = 12.0;

        let mut ov2 = ImageOverlay::load_from_path(2, gif2_path).expect("load gif2");
        assert!(ov2.is_animated(), "gif2 must decode as animated");
        ov2.pos_x = 0.75;
        ov2.pos_y = 0.50;
        ov2.scale = 0.35;
        ov2.start_secs = Some(0.40);
        ov2.end_secs = Some(1.30);

        let info = probe_media(&src_video, None, None, false).expect("probe high fps");
        let out_av1 = dir.path().join("av1_anim_overlays.mp4");
        let cancel = Arc::new(AtomicBool::new(false));
        let noop = |_ev: ExportEvent| {};
        let req = ExportRequest {
            media: info,
            segments: Vec::new(),
            output_path: out_av1,
            start_secs: 0.0,
            end_secs: 1.8,
            speed: 1.0,
            codec: CodecPreset::Av1,
            advanced: AdvancedExportSettings::from_preset(
                CodecPreset::Av1,
                QualityPreset::Low,
                &avail,
            ),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            audio_track: None,
            source_audio: SourceAudioSettings::default(),
            external_audios: Vec::new(),
            subtitle_track: None,
            caption: CaptionConfig::default(),
            overlays: vec![ov1, ov2],
            web_optimize: false,
            effects: Vec::new(),
            speed_regions: Vec::new(),
            audio_effect_regions: Vec::new(),
            include_video: true,
            target_size_mb: None,
            allow_resolution_resize: true,
            output_fps: None,
        };

        let (out_path, bytes) =
            run_export_sync(&req, &avail, dir.path(), &cancel, &noop).expect("AV1 animated overlay export");
        assert!(bytes > 0);
        let probed = probe_media(&out_path, None, None, false).expect("probe AV1 output");
        assert!(probed.fps <= 240.0 && probed.fps >= 1.0, "fps={}", probed.fps);

        let sample_rgb = |ts: f64, px: u32, py: u32| -> [u8; 3] {
            let out = crate::platform::tool_command("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-nostdin",
                    "-ss",
                    &format!("{ts:.2}"),
                    "-i",
                ])
                .arg(&out_path)
                .args(["-frames:v", "1", "-c:v", "png", "-f", "image2pipe", "pipe:1"])
                .output()
                .expect("extract frame");
            assert!(out.status.success());
            let img = image::load_from_memory(&out.stdout)
                .expect("decode png")
                .to_rgba8();
            let p = img.get_pixel(px, py);
            [p[0], p[1], p[2]]
        };

        // Left overlay (gif1): RED at 0.15s -> LIME at 0.55s -> RED again at 0.95s!
        let l1 = sample_rgb(0.15, 40, 60);
        let l2 = sample_rgb(0.55, 40, 60);
        let l3 = sample_rgb(0.95, 40, 60);
        assert!(l1[0] > 180 && l1[1] < 80, "gif1 @0.15s expected RED, got {l1:?}");
        assert!(l2[1] > 180 && l2[0] < 80, "gif1 @0.55s expected LIME, got {l2:?}");
        assert!(l3[0] > 180 && l3[1] < 80, "gif1 @0.95s expected RED loop, got {l3:?}");

        // Right overlay (gif2): hidden @0.15s -> BLUE @0.50s -> YELLOW @0.80s -> hidden @1.50s!
        let r0 = sample_rgb(0.15, 120, 60);
        let r1 = sample_rgb(0.50, 120, 60);
        let r2 = sample_rgb(0.80, 120, 60);
        let r3 = sample_rgb(1.50, 120, 60);
        assert!(r0[0] < 60 && r0[1] < 60 && r0[2] < 60, "gif2 @0.15s expected dark, got {r0:?}");
        assert!(r1[2] > 180 && r1[0] < 80, "gif2 @0.50s expected BLUE, got {r1:?}");
        assert!(r2[0] > 180 && r2[1] > 180 && r2[2] < 80, "gif2 @0.80s expected YELLOW, got {r2:?}");
        assert!(r3[0] < 60 && r3[1] < 60 && r3[2] < 60, "gif2 @1.50s expected dark, got {r3:?}");
    }

    #[test]
    fn exports_video_overlay_with_audio_toggle_and_custom_overlay_speed() {
        let avail = AvailableEncoders::detect();
        if CodecPreset::H264.resolve_video_encoder(&avail).is_err() {
            return;
        }

        let dir = tempfile::tempdir().expect("tempdir");
        // Silent dark base video (1.6s, 30fps)
        let base_video = dir.path().join("silent_base.mp4");
        let st_base = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=0x101018:s=160x120:d=1.6:r=30",
                "-c:v",
                "mpeg4",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&base_video)
            .status()
            .expect("generate base");
        assert!(st_base.success());

        // Overlaid video (0.8s, RED 0..0.4s then BLUE 0.4..0.8s) WITH 440Hz audio track
        let pip_video = dir.path().join("pip_with_audio.mp4");
        let st_pip = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=0xFF0000:s=64x64:d=0.40:r=25",
                "-f",
                "lavfi",
                "-i",
                "color=c=0x0000FF:s=64x64:d=0.40:r=25",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=0.80",
                "-filter_complex",
                "[0:v][1:v]concat=n=2:v=1[v]",
                "-map",
                "[v]",
                "-map",
                "2:a:0",
                "-c:v",
                "mpeg4",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
            ])
            .arg(&pip_video)
            .status()
            .expect("generate pip video");
        assert!(st_pip.success());

        let mut ov = ImageOverlay::load_from_path(1, pip_video).expect("load video overlay");
        assert!(ov.is_video);
        assert!(ov.has_audio);
        assert!(ov.audio_enabled);
        assert!(!ov.anim_frames.is_empty());

        // 2.0x speed -> RED 0..0.20s, BLUE 0.20..0.40s, loops back to RED 0.40..0.60s!
        ov.pos_x = 0.5;
        ov.pos_y = 0.5;
        ov.scale = 0.5;
        ov.playback_speed = 2.0;
        ov.loop_playback = true;

        let info = probe_media(&base_video, None, None, false).expect("probe base");
        assert!(info.audio_tracks.is_empty());

        let cancel = Arc::new(AtomicBool::new(false));
        let noop = |_ev: ExportEvent| {};

        // 1) Export with video overlay audio ON
        let out_with_aud = dir.path().join("out_pip_aud_on.mp4");
        let req_on = ExportRequest {
            media: info.clone(),
            segments: Vec::new(),
            output_path: out_with_aud,
            start_secs: 0.0,
            end_secs: 1.4,
            speed: 1.0,
            codec: CodecPreset::H264,
            advanced: AdvancedExportSettings::from_preset(
                CodecPreset::H264,
                QualityPreset::Medium,
                &avail,
            ),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            audio_track: None,
            source_audio: SourceAudioSettings::default(),
            external_audios: Vec::new(),
            subtitle_track: None,
            caption: CaptionConfig::default(),
            overlays: vec![ov.clone()],
            web_optimize: false,
            effects: Vec::new(),
            speed_regions: Vec::new(),
            audio_effect_regions: Vec::new(),
            include_video: true,
            target_size_mb: None,
            allow_resolution_resize: true,
            output_fps: None,
        };
        let (path_on, bytes_on) =
            run_export_sync(&req_on, &avail, dir.path(), &cancel, &noop).expect("export pip aud on");
        assert!(bytes_on > 0);
        let probed_on = probe_media(&path_on, None, None, false).expect("probe aud on");
        assert_eq!(
            probed_on.audio_tracks.len(),
            1,
            "video overlay audio should be preserved when enabled"
        );

        let sample_center = |p: &Path, ts: f64| -> [u8; 3] {
            let out = crate::platform::tool_command("ffmpeg")
                .args(["-v", "error", "-nostdin", "-ss", &format!("{ts:.2}"), "-i"])
                .arg(p)
                .args(["-frames:v", "1", "-c:v", "png", "-f", "image2pipe", "pipe:1"])
                .output()
                .expect("extract");
            assert!(out.status.success());
            let img = image::load_from_memory(&out.stdout)
                .expect("decode")
                .to_rgba8();
            let px = img.get_pixel(img.width() / 2, img.height() / 2);
            [px[0], px[1], px[2]]
        };
        let c0 = sample_center(&path_on, 0.08);
        let c1 = sample_center(&path_on, 0.28);
        let c2 = sample_center(&path_on, 0.48);
        assert!(c0[0] > 180 && c0[2] < 80, "pip @0.08s expected RED, got {c0:?}");
        assert!(c1[2] > 180 && c1[0] < 80, "pip @0.28s (2x speed) expected BLUE, got {c1:?}");
        assert!(c2[0] > 180 && c2[2] < 80, "pip @0.48s (2x looped) expected RED, got {c2:?}");

        // 2) Export with video overlay audio OFF -> silent output
        ov.audio_enabled = false;
        let out_muted = dir.path().join("out_pip_aud_off.mp4");
        let mut req_off = req_on;
        req_off.output_path = out_muted;
        req_off.overlays = vec![ov];
        let (path_off, bytes_off) = run_export_sync(&req_off, &avail, dir.path(), &cancel, &noop)
            .expect("export pip aud off");
        assert!(bytes_off > 0);
        let probed_off = probe_media(&path_off, None, None, false).expect("probe aud off");
        assert_eq!(
            probed_off.audio_tracks.len(),
            0,
            "video overlay audio should be excluded when audio_enabled is false"
        );
    }

    #[test]
    fn exports_multiclip_with_effects_keyframes_pitch_boost_mutes_and_multi_text() {
        let dir = tempfile::tempdir().expect("tempdir");
        let clip1 = dir.path().join("clip1.mp4");
        let clip2 = dir.path().join("clip2.mp4");
        let still_png = dir.path().join("mid.png");
        let ov_png = dir.path().join("badge.png");
        let out_mp4 = dir.path().join("mega_out.mp4");

        let avail = AvailableEncoders::detect();
        let src_enc = CodecPreset::H264
            .resolve_video_encoder(&avail)
            .unwrap_or("mpeg4");

        // Clip 1 (1.0s red + 440Hz tone)
        let s1 = crate::platform::tool_command("ffmpeg")
            .args([
                "-y", "-v", "error", "-nostdin",
                "-f", "lavfi", "-i", "color=c=red:s=320x180:r=24:d=1.0",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=1.0",
                "-c:v", src_enc, "-pix_fmt", "yuv420p", "-c:a", "aac",
            ])
            .arg(&clip1)
            .status()
            .expect("gen clip1");
        assert!(s1.success());

        // Clip 2 (1.0s blue + 880Hz tone)
        let s2 = crate::platform::tool_command("ffmpeg")
            .args([
                "-y", "-v", "error", "-nostdin",
                "-f", "lavfi", "-i", "color=c=blue:s=320x180:r=24:d=1.0",
                "-f", "lavfi", "-i", "sine=frequency=880:duration=1.0",
                "-c:v", src_enc, "-pix_fmt", "yuv420p", "-c:a", "aac",
            ])
            .arg(&clip2)
            .status()
            .expect("gen clip2");
        assert!(s2.success());

        // Still middle image (0.8s green)
        image::RgbaImage::from_pixel(320, 180, image::Rgba([0, 220, 0, 255]))
            .save(&still_png)
            .expect("save still");
        image::RgbaImage::from_pixel(40, 40, image::Rgba([255, 255, 0, 255]))
            .save(&ov_png)
            .expect("save ov");

        let m1 = probe_media(&clip1, None, None, false).expect("probe clip1");
        let m_still = probe_media(&still_png, None, None, false).expect("probe still");
        let m2 = probe_media(&clip2, None, None, false).expect("probe clip2");

        let mut seg_still = ClipSegment::from_media(2, m_still);
        seg_still.still_duration_secs = 0.8;
        let segs = vec![
            ClipSegment::from_media(1, m1.clone()),
            seg_still,
            ClipSegment::from_media(3, m2),
        ];

        // Keyframed moving + rotating + fading overlay
        let mut ov = ImageOverlay::load_from_path(1, ov_png).expect("load ov");
        ov.fade_in_secs = 0.3;
        ov.fade_out_secs = 0.3;
        ov.upsert_keyframe(crate::overlay::OverlayKeyframe {
            time_secs: 0.0,
            pos_x: 0.2,
            pos_y: 0.5,
            scale: 0.2,
            rotation_deg: 0.0,
            opacity: 1.0,
        });
        ov.upsert_keyframe(crate::overlay::OverlayKeyframe {
            time_secs: 2.5,
            pos_x: 0.8,
            pos_y: 0.5,
            scale: 0.25,
            rotation_deg: 90.0,
            opacity: 1.0,
        });

        // Simultaneous Above Banner + Timed Free Floating Emoji Text
        let mut cap = CaptionConfig::default();
        cap.mode = CaptionMode::OnContent;
        cap.above_enabled = true;
        cap.free_enabled = true;
        cap.caption_text = "MEGA 🔥".to_string();
        cap.free_text = "TEST".to_string();
        cap.free_primary_timed = true;
        cap.free_primary_start_secs = Some(0.5);
        cap.free_primary_end_secs = Some(2.0);
        cap.style.bold = true;
        cap.style.underline = true;

        // Timed effects
        let fx_zoom = crate::effects::VideoEffect::new(1, crate::effects::EffectKind::ZoomIn, 0.2, 2.8);
        let fx_flash = crate::effects::VideoEffect::new(2, crate::effects::EffectKind::Flash, 1.0, 2.8);
        let fx_gray = crate::effects::VideoEffect::new(3, crate::effects::EffectKind::Grayscale, 1.8, 2.8);

        let req = ExportRequest {
            media: m1,
            segments: segs,
            output_path: out_mp4,
            start_secs: 0.0,
            end_secs: 2.8,
            speed: 1.0,
            codec: CodecPreset::H264,
            advanced: AdvancedExportSettings::from_preset(
                CodecPreset::H264,
                QualityPreset::Medium,
                &avail,
            ),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            audio_track: Some(0),
            source_audio: SourceAudioSettings {
                volume: 3.5, // >200% boost!
                pitch_semitones: 3.0,
                audio_fx: AudioFxSettings::default(),
                mute_regions: vec![AudioMuteRegion {
                    id: 1,
                    start_secs: 0.4,
                    end_secs: 0.8,
                    enabled: true,
                }],
            },
            external_audios: Vec::new(),
            subtitle_track: None,
            caption: cap,
            overlays: vec![ov],
            effects: vec![fx_zoom, fx_flash, fx_gray],
            web_optimize: false,
            target_size_mb: None,
            speed_regions: Vec::new(),
            audio_effect_regions: Vec::new(),
            include_video: true,
            allow_resolution_resize: true,
            output_fps: None,
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let noop = |_: ExportEvent| {};
        let (path, bytes) =
            run_export_sync(&req, &avail, dir.path(), &cancel, &noop).expect("mega export");
        assert!(bytes > 1000);
        let probed = probe_media(&path, None, None, false).expect("probe mega");
        assert!(probed.duration_secs > 2.3 && probed.duration_secs < 3.3);
        assert!(probed.height > 180, "Above Video banner should expand output height");
        assert_eq!(probed.audio_tracks.len(), 1);
    }

    #[test]
    fn exports_multiclip_with_separate_per_clip_start_and_end_times() {
        let dir = tempfile::tempdir().expect("tempdir");
        let clip_a = dir.path().join("clip_a.mp4");
        let clip_b = dir.path().join("clip_b.mp4");
        let out_mp4 = dir.path().join("trimmed_seq.mp4");

        let avail = AvailableEncoders::detect();
        let enc = CodecPreset::H264
            .resolve_video_encoder(&avail)
            .unwrap_or("mpeg4");

        // Clip A: 0..1s RED, 1..2s GREEN
        let s1 = crate::platform::tool_command("ffmpeg")
            .args([
                "-y", "-v", "error", "-nostdin",
                "-f", "lavfi", "-i", "color=c=red:s=160x90:r=24:d=1.0",
                "-f", "lavfi", "-i", "color=c=green:s=160x90:r=24:d=1.0",
                "-filter_complex", "[0:v][1:v]concat=n=2:v=1:a=0[v]",
                "-map", "[v]", "-c:v", enc, "-pix_fmt", "yuv420p",
            ])
            .arg(&clip_a)
            .status()
            .expect("gen clip_a");
        assert!(s1.success());

        // Clip B: 0..1s BLUE, 1..2s YELLOW
        let s2 = crate::platform::tool_command("ffmpeg")
            .args([
                "-y", "-v", "error", "-nostdin",
                "-f", "lavfi", "-i", "color=c=blue:s=160x90:r=24:d=1.0",
                "-f", "lavfi", "-i", "color=c=yellow:s=160x90:r=24:d=1.0",
                "-filter_complex", "[0:v][1:v]concat=n=2:v=1:a=0[v]",
                "-map", "[v]", "-c:v", enc, "-pix_fmt", "yuv420p",
            ])
            .arg(&clip_b)
            .status()
            .expect("gen clip_b");
        assert!(s2.success());

        let ma = probe_media(&clip_a, None, None, false).expect("probe a");
        let mb = probe_media(&clip_b, None, None, false).expect("probe b");

        // Trim Clip 1 to [1.1..1.8] (0.7s of GREEN) and Clip 2 to [1.1..1.9] (0.8s of YELLOW)
        let mut seg1 = ClipSegment::from_media(1, ma.clone());
        seg1.trim_start_secs = 1.1;
        seg1.trim_end_secs = Some(1.8);
        assert!(seg1.is_trimmed());
        assert!((seg1.duration_secs() - 0.7).abs() < 0.01);

        let mut seg2 = ClipSegment::from_media(2, mb);
        seg2.trim_start_secs = 1.1;
        seg2.trim_end_secs = Some(1.9);
        assert!(seg2.is_trimmed());
        assert!((seg2.duration_secs() - 0.8).abs() < 0.01);

        let segs = vec![seg1, seg2];
        assert!((crate::media::sequence_total_duration(&segs) - 1.5).abs() < 0.02);

        let slices = resolve_active_clip_slices(&segs, &ma, None, None, 0.0, 1.5);
        assert_eq!(slices.len(), 2);
        assert!((slices[0].local_start - 1.1).abs() < 0.01);
        assert!((slices[0].local_dur - 0.7).abs() < 0.01);
        assert!((slices[1].local_start - 1.1).abs() < 0.01);
        assert!((slices[1].local_dur - 0.8).abs() < 0.01);

        let req = ExportRequest {
            media: ma,
            segments: segs,
            output_path: out_mp4,
            start_secs: 0.0,
            end_secs: 1.5,
            speed: 1.0,
            codec: CodecPreset::H264,
            advanced: AdvancedExportSettings::from_preset(
                CodecPreset::H264,
                QualityPreset::Medium,
                &avail,
            ),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            audio_track: None,
            source_audio: SourceAudioSettings::default(),
            external_audios: Vec::new(),
            subtitle_track: None,
            caption: CaptionConfig::default(),
            overlays: Vec::new(),
            effects: Vec::new(),
            web_optimize: false,
            target_size_mb: None,
            speed_regions: Vec::new(),
            audio_effect_regions: Vec::new(),
            include_video: true,
            allow_resolution_resize: true,
            output_fps: None,
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let noop = |_: ExportEvent| {};
        let (path, bytes) =
            run_export_sync(&req, &avail, dir.path(), &cancel, &noop).expect("export trimmed seq");
        assert!(bytes > 500);
        let probed = probe_media(&path, None, None, false).expect("probe trimmed seq");
        assert!(
            (probed.duration_secs - 1.5).abs() < 0.25,
            "expected ~1.5s trimmed sequence, got {:.2}s",
            probed.duration_secs
        );

        let sample_mid = |ts: f64| -> [u8; 3] {
            let out = crate::platform::tool_command("ffmpeg")
                .args(["-v", "error", "-nostdin", "-ss", &format!("{ts:.2}"), "-i"])
                .arg(&path)
                .args(["-frames:v", "1", "-c:v", "png", "-f", "image2pipe", "pipe:1"])
                .output()
                .expect("extract");
            assert!(out.status.success());
            let img = image::load_from_memory(&out.stdout).expect("decode").to_rgba8();
            let px = img.get_pixel(img.width() / 2, img.height() / 2);
            [px[0], px[1], px[2]]
        };
        let p_clip1 = sample_mid(0.3);
        let p_clip2 = sample_mid(1.1);
        assert!(p_clip1[1] > 100 && p_clip1[0] < 60, "Clip 1 trimmed portion should be GREEN, got {p_clip1:?}");
        assert!(p_clip2[0] > 180 && p_clip2[1] > 180 && p_clip2[2] < 60, "Clip 2 trimmed portion should be YELLOW, got {p_clip2:?}");
    }

    #[test]
    fn exports_invert_fx_and_timed_transform_on_video_overlay() {
        let dir = tempfile::tempdir().expect("tempdir");
        let base_mp4 = dir.path().join("base_red.mp4");
        let ov_mp4 = dir.path().join("ov_green.mp4");
        let out_mp4 = dir.path().join("out_inv_vidov.mp4");

        // Solid red 2.0s base video
        let st1 = crate::platform::tool_command("ffmpeg")
            .args([
                "-y", "-hide_banner", "-loglevel", "error",
                "-f", "lavfi", "-i", "color=c=red:s=240x160:d=2.0:r=15",
                "-c:v", "mpeg4", "-q:v", "2", "-pix_fmt", "yuv420p",
            ])
            .arg(&base_mp4)
            .status()
            .expect("gen base");
        assert!(st1.success());

        // Solid bright green 2.0s video overlay
        let st2 = crate::platform::tool_command("ffmpeg")
            .args([
                "-y", "-hide_banner", "-loglevel", "error",
                "-f", "lavfi", "-i", "color=c=lime:s=80x80:d=2.0:r=15",
                "-c:v", "mpeg4", "-q:v", "2", "-pix_fmt", "yuv420p",
            ])
            .arg(&ov_mp4)
            .status()
            .expect("gen ov");
        assert!(st2.success());

        let base_media = probe_media(&base_mp4, None, None, false).expect("probe base");
        let avail = AvailableEncoders::detect();

        let mut ov = crate::overlay::ImageOverlay::load_from_path(1, ov_mp4).expect("load vid ov");
        assert!(ov.is_video);
        ov.scale = 0.25;
        // Stack timed Move (left -> right) AND timed Rotate (0° -> 180°) on the video overlay!
        ov.apply_timed_transform(
            crate::overlay::OverlayTransformKind::Move,
            0.0,
            1.6,
            0.18,
            0.5,
            0.82,
            0.5,
            0.0,
            2.0,
        );
        ov.apply_timed_transform(
            crate::overlay::OverlayTransformKind::Rotate,
            0.2,
            1.4,
            0.0,
            0.0,
            180.0,
            0.0,
            0.0,
            2.0,
        );
        assert!(ov.has_motion_animation());

        // Invert Colors FX active ONLY from 0.8s to 1.8s on Main Clip Only (leaving green overlay untouched!)
        let mut inv_fx = crate::effects::VideoEffect::new(1, crate::effects::EffectKind::Invert, 0.8, 2.0);
        inv_fx.end_secs = 1.8;
        inv_fx.main_clip_only = true;

        let req = ExportRequest {
            media: base_media,
            segments: Vec::new(),
            output_path: out_mp4,
            start_secs: 0.0,
            end_secs: 2.0,
            speed: 1.0,
            codec: CodecPreset::H264,
            advanced: AdvancedExportSettings::from_preset(
                CodecPreset::H264,
                QualityPreset::Medium,
                &avail,
            ),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            audio_track: None,
            source_audio: SourceAudioSettings::default(),
            external_audios: Vec::new(),
            subtitle_track: None,
            caption: CaptionConfig::default(),
            overlays: vec![ov],
            effects: vec![inv_fx],
            web_optimize: false,
            target_size_mb: None,
            speed_regions: Vec::new(),
            audio_effect_regions: Vec::new(),
            include_video: true,
            allow_resolution_resize: true,
            output_fps: None,
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let noop = |_: ExportEvent| {};
        let (path, bytes) =
            run_export_sync(&req, &avail, dir.path(), &cancel, &noop).expect("export inv + vidov");
        assert!(bytes > 500);

        let grab = |ts: f64| -> image::RgbaImage {
            let out = crate::platform::tool_command("ffmpeg")
                .args(["-v", "error", "-nostdin", "-ss", &format!("{ts:.2}"), "-i"])
                .arg(&path)
                .args(["-frames:v", "1", "-c:v", "png", "-f", "image2pipe", "pipe:1"])
                .output()
                .expect("extract");
            assert!(out.status.success());
            image::load_from_memory(&out.stdout).expect("decode").to_rgba8()
        };

        // At t=0.2s: background corner (10,10) is NOT inverted -> RED; green video overlay is on LEFT
        let f_early = grab(0.2);
        let bg_early = f_early.get_pixel(10, 10);
        assert!(
            bg_early[0] > 180 && bg_early[1] < 60 && bg_early[2] < 60,
            "background before Invert FX should be RED, got {:?}",
            bg_early.0
        );
        let left_early = f_early.get_pixel((f_early.width() as f32 * 0.25) as u32, f_early.height() / 2);
        assert!(
            left_early[1] > 170 && left_early[0] < 80,
            "animated video overlay should be on LEFT at t=0.2s, got {:?}",
            left_early.0
        );

        // At t=1.5s: background corner (10,10) IS inverted -> CYAN; green video overlay has moved to RIGHT!
        let f_late = grab(1.5);
        let bg_late = f_late.get_pixel(10, 10);
        assert!(
            bg_late[0] < 60 && bg_late[1] > 180 && bg_late[2] > 180,
            "background during Invert FX should be CYAN, got {:?}",
            bg_late.0
        );
        let right_late = f_late.get_pixel((f_late.width() as f32 * 0.78) as u32, f_late.height() / 2);
        assert!(
            right_late[1] > 170 && right_late[0] < 80,
            "animated video overlay should have moved to RIGHT at t=1.5s, got {:?}",
            right_late.0
        );
    }

    #[test]
    fn exports_all_four_pixel_fx_grayscale_blur_invert_and_rgb_split() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src_mp4 = dir.path().join("testsrc.mp4");
        let st = crate::platform::tool_command("ffmpeg")
            .args([
                "-y", "-hide_banner", "-loglevel", "error",
                "-f", "lavfi", "-i", "testsrc=s=240x160:d=3.0:r=15",
                "-c:v", "mpeg4", "-q:v", "2", "-pix_fmt", "yuv420p",
            ])
            .arg(&src_mp4)
            .status()
            .expect("gen testsrc");
        assert!(st.success());

        let media = probe_media(&src_mp4, None, None, false).expect("probe");
        let avail = AvailableEncoders::detect();
        let cancel = Arc::new(AtomicBool::new(false));
        let noop = |_: ExportEvent| {};

        let grab = |path: &Path, ts: f64| -> image::RgbaImage {
            let out = crate::platform::tool_command("ffmpeg")
                .args(["-v", "error", "-nostdin", "-ss", &format!("{ts:.2}"), "-i"])
                .arg(path)
                .args(["-frames:v", "1", "-c:v", "png", "-f", "image2pipe", "pipe:1"])
                .output()
                .expect("extract");
            assert!(out.status.success());
            image::load_from_memory(&out.stdout).expect("decode").to_rgba8()
        };

        let mean_diff = |a: &image::RgbaImage, b: &image::RgbaImage| -> f64 {
            let n = a.as_raw().len().min(b.as_raw().len()).max(1);
            let s: u64 = a
                .as_raw()
                .iter()
                .zip(b.as_raw().iter())
                .map(|(&x, &y)| x.abs_diff(y) as u64)
                .sum();
            s as f64 / n as f64
        };

        // Baseline export (no FX)
        let base_out = dir.path().join("base.mp4");
        let mut req = ExportRequest {
            media: media.clone(),
            segments: Vec::new(),
            output_path: base_out,
            start_secs: 0.0,
            end_secs: 2.0,
            speed: 1.0,
            codec: CodecPreset::H264,
            advanced: AdvancedExportSettings::from_preset(
                CodecPreset::H264,
                QualityPreset::Medium,
                &avail,
            ),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            audio_track: None,
            source_audio: SourceAudioSettings::default(),
            external_audios: Vec::new(),
            subtitle_track: None,
            caption: CaptionConfig::default(),
            overlays: Vec::new(),
            effects: Vec::new(),
            web_optimize: false,
            target_size_mb: None,
            speed_regions: Vec::new(),
            audio_effect_regions: Vec::new(),
            include_video: true,
            allow_resolution_resize: true,
            output_fps: None,
        };
        let (base_p, _) = run_export_sync(&req, &avail, dir.path(), &cancel, &noop).expect("base");
        let base_mid = grab(&base_p, 1.0);

        for (name, kind) in [
            ("grayscale", crate::effects::EffectKind::Grayscale),
            ("blur", crate::effects::EffectKind::Blur),
            ("invert", crate::effects::EffectKind::Invert),
            ("rgbsplit", crate::effects::EffectKind::RgbSplit),
        ] {
            let mut fx = crate::effects::VideoEffect::new(1, kind, 0.5, 2.0);
            fx.end_secs = 1.6;
            req.output_path = dir.path().join(format!("fx_{name}.mp4"));
            req.effects = vec![fx];
            let (fx_p, _) = run_export_sync(&req, &avail, dir.path(), &cancel, &noop)
                .unwrap_or_else(|e| panic!("export {name} failed: {e:?}"));
            let fx_mid = grab(&fx_p, 1.0);
            let diff = mean_diff(&base_mid, &fx_mid);
            assert!(
                diff > 10.0,
                "FX '{name}' should visibly alter exported frames at t=1.0s (mean_diff={diff:.2})"
            );
        }

        // Also validate ZoomIn and Shake with eval=frame alter exported frames cleanly
        for (name, kind) in [
            ("zoomin", crate::effects::EffectKind::ZoomIn),
            ("shake", crate::effects::EffectKind::Shake),
        ] {
            let mut fx = crate::effects::VideoEffect::new(2, kind, 0.5, 2.0);
            fx.end_secs = 1.6;
            fx.intensity = 1.5;
            req.output_path = dir.path().join(format!("fx_{name}.mp4"));
            req.effects = vec![fx];
            let (fx_p, _) = run_export_sync(&req, &avail, dir.path(), &cancel, &noop)
                .unwrap_or_else(|e| panic!("export {name} failed: {e:?}"));
            let fx_mid = grab(&fx_p, 1.0);
            let diff = mean_diff(&base_mid, &fx_mid);
            assert!(
                diff > 8.0,
                "FX '{name}' (eval=frame) should visibly alter exported frames at t=1.0s (mean_diff={diff:.2})"
            );
        }
    }

    #[test]
    fn exports_overlayed_60fps_video_at_true_60fps_and_supports_video_off_audio_and_speed_regions() {
        let avail = AvailableEncoders::detect();
        if CodecPreset::H264.resolve_video_encoder(&avail).is_err() {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");

        // 1) 15fps static dark main video (2.0s) + 60fps fast-moving colorful overlay video (2.0s with 440Hz tone)
        let main_vid = dir.path().join("main_15fps.mp4");
        let st1 = crate::platform::tool_command("ffmpeg")
            .args([
                "-y", "-v", "error", "-f", "lavfi",
                "-i", "color=c=0x101018:s=320x180:r=15:d=2",
                "-f", "lavfi", "-i", "sine=frequency=220:duration=2",
                "-c:v", "mpeg4", "-q:v", "3", "-c:a", "aac", "-shortest",
            ])
            .arg(&main_vid)
            .status()
            .expect("gen main");
        assert!(st1.success());

        let ov_60fps = dir.path().join("overlay_60fps.mp4");
        let st2 = crate::platform::tool_command("ffmpeg")
            .args([
                "-y", "-v", "error", "-f", "lavfi",
                "-i", "testsrc2=size=160x120:rate=60:duration=2",
                "-f", "lavfi", "-i", "sine=frequency=660:duration=2",
                "-c:v", "mpeg4", "-q:v", "2", "-c:a", "aac", "-shortest",
            ])
            .arg(&ov_60fps)
            .status()
            .expect("gen 60fps overlay");
        assert!(st2.success());

        let main_info = probe_media(&main_vid, None, None, false).expect("probe main");
        let mut ov = ImageOverlay::load_from_path(1, ov_60fps.clone()).expect("load 60fps ov");
        assert!(ov.is_video && (ov.src_fps - 60.0).abs() < 1.5);
        ov.scale = 0.6;
        ov.pos_x = 0.5;
        ov.pos_y = 0.5;

        let cancel = Arc::new(AtomicBool::new(false));
        let noop = |_ev: ExportEvent| {};

        // 1a) Direct overlayed 60fps video on 15fps main clip -> output must be ~60fps AND
        //     consecutive 1/60s frames inside the overlay must actually change (not duplicated 15fps!)
        let out_60 = dir.path().join("out_60fps_ov.mp4");
        let mut req = ExportRequest {
            media: main_info.clone(),
            segments: Vec::new(),
            output_path: out_60.clone(),
            start_secs: 0.0,
            end_secs: 1.5,
            speed: 1.0,
            codec: CodecPreset::H264,
            advanced: AdvancedExportSettings::from_preset(
                CodecPreset::H264,
                QualityPreset::Medium,
                &avail,
            ),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            audio_track: Some(0),
            source_audio: SourceAudioSettings::default(),
            external_audios: Vec::new(),
            subtitle_track: None,
            caption: CaptionConfig::default(),
            overlays: vec![ov.clone()],
            effects: Vec::new(),
            speed_regions: Vec::new(),
            audio_effect_regions: Vec::new(),
            include_video: true,
            web_optimize: false,
            target_size_mb: None,
            allow_resolution_resize: true,
            output_fps: None,
        };
        let (p60, _) = run_export_sync(&req, &avail, &dir.path().join("w1"), &cancel, &noop)
            .expect("60fps overlay export");
        let probed60 = probe_media(&p60, None, None, false).expect("probe out60");
        assert!(
            probed60.fps >= 55.0,
            "Output FPS must upgrade to match 60fps overlayed video (got {:.2})",
            probed60.fps
        );
        // Decode first 12 consecutive frames from t=0.3s and verify majority of consecutive frame pairs differ!
        let raw_frames = crate::platform::tool_command("ffmpeg")
            .args(["-v", "error", "-ss", "0.3", "-i"])
            .arg(&p60)
            .args(["-frames:v", "12", "-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
            .output()
            .expect("decode 12 frames");
        let fsz = 320 * 180 * 3;
        assert!(raw_frames.stdout.len() >= fsz * 10);
        let mut changed_pairs = 0usize;
        for i in 0..9 {
            let a = &raw_frames.stdout[i * fsz..(i + 1) * fsz];
            let b = &raw_frames.stdout[(i + 1) * fsz..(i + 2) * fsz];
            let diff: u64 = a.iter().zip(b.iter()).map(|(&x, &y)| x.abs_diff(y) as u64).sum();
            if diff > 15_000 {
                changed_pairs += 1;
            }
        }
        assert!(
            changed_pairs >= 7,
            "Overlayed 60fps video must advance smoothly frame-by-frame (changed {changed_pairs}/9 consecutive 60fps pairs)"
        );

        // 2) Turn OFF overlay video (`video_enabled = false`) while keeping its audio ON:
        //    center pixels must stay dark background while audio still exports!
        let mut ov_audio_only = ov.clone();
        ov_audio_only.video_enabled = false;
        ov_audio_only.audio_enabled = true;
        req.overlays = vec![ov_audio_only];
        req.output_path = dir.path().join("out_ov_video_off.mp4");
        let (p_voff, _) = run_export_sync(&req, &avail, &dir.path().join("w2"), &cancel, &noop)
            .expect("overlay video_off export");
        let p_voff_info = probe_media(&p_voff, None, None, false).expect("probe voff");
        assert!(!p_voff_info.audio_tracks.is_empty());

        // 3) Main export with `include_video = false` (Audio Only .m4a)
        let out_aud = dir.path().join("audio_only.m4a");
        req.include_video = false;
        req.output_path = out_aud.clone();
        let (p_aud, sz_aud) =
            run_export_sync(&req, &avail, &dir.path().join("w3"), &cancel, &noop)
                .expect("audio-only export");
        assert!(sz_aud > 500);
        assert_eq!(p_aud, out_aud);

        // 4) Timed Speed Region (2.0x during 0.5s..1.5s of a 2.0s clip -> ~1.5s output duration)
        //    + Target Filesize with `allow_resolution_resize = false` keeps exact 320x180 dimensions!
        req.include_video = true;
        req.overlays = Vec::new();
        req.start_secs = 0.0;
        req.end_secs = 2.0;
        req.speed_regions = vec![SpeedRegion {
            id: 1,
            start_secs: 0.5,
            end_secs: 1.5,
            speed: 2.0,
            enabled: true,
        }];
        req.web_optimize = true;
        req.target_size_mb = Some(0.08);
        req.allow_resolution_resize = false;
        req.output_path = dir.path().join("out_speed_region.mp4");
        let (p_spd, _) = run_export_sync(&req, &avail, &dir.path().join("w4"), &cancel, &noop)
            .expect("speed region export");
        let probed_spd = probe_media(&p_spd, None, None, false).expect("probe spd");
        assert!(
            (probed_spd.duration_secs - 1.5).abs() < 0.25,
            "2.0s clip with 1.0s@2x speed region should export ~1.5s (got {:.2}s)",
            probed_spd.duration_secs
        );
        assert_eq!(
            (probed_spd.width, probed_spd.height),
            (320, 180),
            "allow_resolution_resize=false must preserve exact output dimensions"
        );
    }

    #[test]
    fn live_speed_preview_clock_mapping_matches_export_duration_and_regions() {
        let regions = vec![
            SpeedRegion {
                id: 1,
                start_secs: 2.0,
                end_secs: 4.0,
                speed: 2.0,
                enabled: true,
            },
            SpeedRegion {
                id: 2,
                start_secs: 6.0,
                end_secs: 8.0,
                speed: 0.5,
                enabled: true,
            },
        ];
        // Global speed 1.0x:
        // [0..2] @ 1.0x -> 2.0s wall
        // [2..4] @ 2.0x -> 1.0s wall (cum 3.0s)
        // [4..6] @ 1.0x -> 2.0s wall (cum 5.0s)
        // [6..8] @ 0.5x -> 4.0s wall (cum 9.0s)
        // [8..10] @ 1.0x -> 2.0s wall (cum 11.0s)
        for &t_src in &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.5, 10.0] {
            let wall = map_src_time_to_output_secs(t_src, 0.0, 10.0, 1.0, &regions);
            let back = map_output_elapsed_to_src_time(wall, 0.0, 10.0, 1.0, &regions);
            assert!(
                (back - t_src).abs() < 1e-4,
                "roundtrip mismatch at t_src={t_src}: wall={wall}, back={back}"
            );
        }
        // Global speed 2.0x halves every wall time:
        assert!((map_output_elapsed_to_src_time(1.0, 0.0, 10.0, 2.0, &[]) - 2.0).abs() < 1e-4);
        assert!((effective_speed_at(3.0, 1.5, &regions) - 3.0).abs() < 1e-4);
        assert!((effective_speed_at(7.0, 2.0, &regions) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn exports_heaven_lost_media_nightmare_per_overlay_fx_and_animated_text() {
        let dir = tempfile::tempdir().expect("tempdir");
        let main_mp4 = dir.path().join("main_v21.mp4");
        let ov_mp4 = dir.path().join("ov_v21.mp4");
        for (path, filter) in [
            (&main_mp4, "testsrc2=size=320x180:rate=24:duration=2.0"),
            (&ov_mp4, "smptebars=size=120x90:rate=24:duration=1.5"),
        ] {
            let st = crate::platform::tool_command("ffmpeg")
                .args([
                    "-y",
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    filter,
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:duration=2.0",
                    "-c:v",
                    "mpeg4",
                    "-q:v",
                    "5",
                    "-pix_fmt",
                    "yuv420p",
                    "-c:a",
                    "aac",
                    "-shortest",
                ])
                .arg(path)
                .status()
                .expect("ffmpeg gen");
            assert!(st.success());
        }

        let info = probe_media(&main_mp4, None, None, false).expect("probe main");
        let mut ov = ImageOverlay::load_from_path(1, ov_mp4).expect("load video overlay");
        ov.start_secs = Some(0.0);
        ov.end_secs = Some(1.5);
        ov.item_effects.push(crate::effects::VideoEffect::new(
            1,
            crate::effects::EffectKind::Invert,
            0.0,
            1.5,
        ));

        let mut cap = CaptionConfig::default();
        cap.switch_mode(crate::caption::CaptionMode::OnContent);
        cap.free_enabled = true;
        cap.free_text = "SLAM & TYPE 🔥".to_string();
        cap.free_primary_anim = crate::caption::TextAnimationKind::Typewriter;
        cap.free_primary_anim_duration = 0.6;
        cap.free_primary_bg.enabled = true;
        cap.free_primary_block_style.emoji_style = Some(crate::caption::EmojiStyle::Twemoji);

        let mut fx_nm = crate::effects::VideoEffect::new(1, crate::effects::EffectKind::Nightmare, 0.0, 2.0);
        fx_nm.end_secs = 0.6;
        fx_nm.intensity = 4.5;
        let mut fx_hv = crate::effects::VideoEffect::new(2, crate::effects::EffectKind::Heaven, 0.6, 2.0);
        fx_hv.end_secs = 1.2;
        fx_hv.intensity = 6.0;
        let mut fx_lm = crate::effects::VideoEffect::new(3, crate::effects::EffectKind::LostMedia, 1.2, 2.0);
        fx_lm.end_secs = 1.9;
        fx_lm.intensity = 3.5;
        let mut fx_cs = crate::effects::VideoEffect::new(4, crate::effects::EffectKind::ColorShift, 0.0, 2.0);
        fx_cs.tint_strength = 0.25;
        fx_cs.region = None;
        fx_cs.main_clip_only = true;

        let mut afx_main = AudioFxSettings::default();
        afx_main.bass_db = 12.0;
        afx_main.distortion = 0.5;
        let mut afx_rev = AudioFxSettings::default();
        afx_rev.reverse = true;
        let audio_fx_regions = vec![
            AudioEffectRegion {
                id: 1,
                enabled: true,
                start_secs: 0.2,
                end_secs: 0.9,
                target: AudioEffectTarget::MainClipOnly,
                pitch_semitones: 3.0,
                fx: afx_main,
            },
            AudioEffectRegion {
                id: 2,
                enabled: true,
                start_secs: 1.0,
                end_secs: 1.6,
                target: AudioEffectTarget::AllAudio,
                pitch_semitones: 0.0,
                fx: afx_rev,
            },
        ];

        let out_mp4 = dir.path().join("out_v21.mp4");
        let avail = AvailableEncoders::detect();
        let req = ExportRequest {
            media: info,
            segments: Vec::new(),
            output_path: out_mp4.clone(),
            start_secs: 0.0,
            end_secs: 1.8,
            codec: CodecPreset::H264,
            advanced: AdvancedExportSettings::from_preset(
                CodecPreset::H264,
                QualityPreset::Medium,
                &avail,
            ),
            speed: 1.0,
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
            source_audio: SourceAudioSettings::default(),
            external_audios: Vec::new(),
            subtitle_track: None,
            caption: cap,
            overlays: vec![ov],
            effects: vec![fx_nm, fx_hv, fx_lm, fx_cs],
            speed_regions: Vec::new(),
            audio_effect_regions: audio_fx_regions,
            output_fps: Some(24.0),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (p, sz) =
            run_export_sync(&req, &avail, &dir.path().join("w_v21"), &cancel, &|_| {})
                .expect("v2.1 full export must succeed");
        assert!(sz > 2000, "exported mp4 must contain real media");
        let probed = probe_media(&p, None, None, false).expect("probe exported mp4");
        assert!(probed.duration_secs >= 1.4 && !probed.audio_tracks.is_empty());
    }

    #[test]
    fn speed_regions_warp_all_composited_layers_overlays_shapes_and_audio_together() {
        let dir = tempfile::tempdir().expect("tempdir");
        let main_mp4 = dir.path().join("main_spd.mp4");
        let ext_wav = dir.path().join("ext_tone.wav");

        let st1 = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=240x160:rate=24:duration=4.0",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=4.0",
                "-c:v",
                "mpeg4",
                "-q:v",
                "5",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-b:a",
                "96k",
            ])
            .arg(&main_mp4)
            .status()
            .expect("gen main mp4");
        assert!(st1.success());

        let st2 = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=660:duration=4.0",
                "-c:a",
                "pcm_s16le",
            ])
            .arg(&ext_wav)
            .status()
            .expect("gen ext wav");
        assert!(st2.success());

        let info = probe_media(&main_mp4, None, None, false).expect("probe main");
        let mut shape_ov = crate::overlay::ImageOverlay::from_shape(
            1,
            crate::overlay::ShapeKind::Circle.default_config(),
        );
        shape_ov.start_secs = Some(0.5);
        shape_ov.end_secs = Some(3.5);
        shape_ov.apply_timed_transform(
            crate::overlay::OverlayTransformKind::Rotate,
            0.5,
            3.5,
            0.0,
            0.0,
            180.0,
            0.0,
            0.0,
            4.0,
        );

        let ext_audio = ExternalAudioConfig {
            id: 1,
            path: ext_wav,
            name: "ext_tone.wav".to_string(),
            enabled: true,
            mode: ExternalAudioMode::Mix,
            volume: 1.0,
            offset_secs: 0.0,
            source_end_secs: None,
            play_at_secs: Some(0.5),
            end_at_secs: Some(3.8),
            audio_duration_secs: Some(4.0),
            playback_speed: 1.0,
            pitch_semitones: 0.0,
            loop_audio: false,
            audio_fx: AudioFxSettings::default(),
        };

        let fx_flash = crate::effects::VideoEffect::new(
            1,
            crate::effects::EffectKind::Flash,
            1.5,
            3.0,
        );

        let speed_regions = vec![SpeedRegion {
            id: 1,
            start_secs: 2.0,
            end_secs: 4.0,
            speed: 2.0,
            enabled: true,
        }];
        let expected_dur = compute_output_duration_with_speed_regions(0.0, 4.0, 1.0, &speed_regions);
        assert!((expected_dur - 3.0).abs() < 1e-4);

        let avail = AvailableEncoders::detect();
        let out_mp4 = dir.path().join("out_spd_all.mp4");
        let req = ExportRequest {
            media: info,
            segments: Vec::new(),
            output_path: out_mp4,
            start_secs: 0.0,
            end_secs: 4.0,
            codec: CodecPreset::H264,
            advanced: AdvancedExportSettings::from_preset(
                CodecPreset::H264,
                QualityPreset::Medium,
                &avail,
            ),
            speed: 1.0,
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
            source_audio: SourceAudioSettings::default(),
            external_audios: vec![ext_audio],
            subtitle_track: None,
            caption: CaptionConfig::default(),
            overlays: vec![shape_ov],
            effects: vec![fx_flash],
            speed_regions,
            audio_effect_regions: Vec::new(),
            output_fps: Some(24.0),
        };

        // Verify filter_complex orders [vspd] AFTER [vpostfx] and [aspd] AFTER amix
        let work = dir.path().join("w_spd_all");
        std::fs::create_dir_all(&work).unwrap();
        let prepared = prepare_visual_layers_with_fps(
            &req.caption,
            &req.overlays,
            240,
            160,
            0.0,
            4.0,
            1.0,
            24.0,
            &work,
        )
        .unwrap();
        let cmd = build_ffmpeg_command(
            &req,
            &avail,
            "libx264",
            4.0,
            1.0,
            None,
            None,
            &prepared,
            &work,
        );
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let fc_idx = args.iter().position(|a| a == "-filter_complex").expect("fc");
        let fc = &args[fc_idx + 1];
        let vpost_pos = fc.find("[vpostfx]").expect("has [vpostfx]");
        let vspd_pos = fc.find("[vspd]").expect("has [vspd]");
        assert!(
            vspd_pos > vpost_pos,
            "Video speed-region warp [vspd] must run AFTER overlays & [vpostfx]: {fc}"
        );
        let amix_pos = fc.find("amix=").expect("has amix");
        let aspd_pos = fc.find("[aspd]").expect("has [aspd]");
        assert!(
            aspd_pos > amix_pos,
            "Audio speed-region warp [aspd] must run AFTER amix of all audio tracks: {fc}"
        );

        let cancel = Arc::new(AtomicBool::new(false));
        let (p, sz) = run_export_sync(&req, &avail, &dir.path().join("w_spd_run"), &cancel, &|_| {})
            .expect("unified speed-region export must succeed");
        assert!(sz > 2000);
        let probed = probe_media(&p, None, None, false).expect("probe speed-region mp4");
        assert!(
            (probed.duration_secs - 3.0).abs() <= 0.25 && !probed.audio_tracks.is_empty(),
            "Exported duration should match 3.0s (got {:.2}s)",
            probed.duration_secs
        );
    }
}
