use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use eframe::egui;

use crate::caption::{
    load_font_choice, render_caption_image, BuiltinFont, CaptionConfig, CaptionMode, FontChoice,
};
use crate::media::MediaInfo;
use crate::player::escape_ffmpeg_filter_path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AspectRatioMode {
    Original,
    Ratio16x9,
    Ratio4x3,
}

impl AspectRatioMode {
    pub const ALL: [AspectRatioMode; 3] = [
        AspectRatioMode::Original,
        AspectRatioMode::Ratio16x9,
        AspectRatioMode::Ratio4x3,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AspectRatioMode::Original => "Original",
            AspectRatioMode::Ratio16x9 => "16:9",
            AspectRatioMode::Ratio4x3 => "4:3",
        }
    }

    pub fn ratio(self) -> Option<f64> {
        match self {
            AspectRatioMode::Original => None,
            AspectRatioMode::Ratio16x9 => Some(16.0 / 9.0),
            AspectRatioMode::Ratio4x3 => Some(4.0 / 3.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

#[derive(Debug, Clone, PartialEq, Eq)]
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
        if let Ok(output) = Command::new("ffmpeg")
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
    pub output_path: PathBuf,
    pub start_secs: f64,
    pub end_secs: f64,
    pub speed: f64,
    pub codec: CodecPreset,
    pub advanced: AdvancedExportSettings,
    pub resolution: ResolutionPreset,
    pub aspect_ratio: AspectRatioMode,
    pub aspect_fit: AspectFitMode,
    pub custom_width: Option<u32>,
    pub custom_height: Option<u32>,
    pub audio_track: Option<usize>,
    pub subtitle_track: Option<usize>,
    pub caption: CaptionConfig,
    pub web_optimize: bool,
    pub target_size_mb: Option<f64>,
}

/// Compute the exact even output dimensions of the video frame (before any AboveContent banner).
pub fn compute_target_video_size(
    src_w: u32,
    src_h: u32,
    preset: ResolutionPreset,
    aspect_ratio: AspectRatioMode,
    custom_w: Option<u32>,
    custom_h: Option<u32>,
) -> (u32, u32) {
    let sw = src_w.max(2) as f64;
    let sh = src_h.max(2) as f64;
    let even = |v: f64| -> u32 { ((v.round() as u32).max(2)) & !1 };
    let target_ar = aspect_ratio.ratio().unwrap_or(sw / sh);

    if let Some(h) = preset.preset_height() {
        return (even(h as f64 * target_ar), h);
    }

    match preset {
        ResolutionPreset::Original => {
            if let Some(ar) = aspect_ratio.ratio() {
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
                if let Some(ar) = aspect_ratio.ratio() {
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
    let mut remaining = speed.clamp(0.25, 16.0);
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

fn run_export_sync(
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

    let speed = req.speed.clamp(0.25, 16.0);
    let output_duration = clip_duration / speed;
    let video_encoder = req
        .codec
        .resolve_video_encoder(avail)
        .map_err(ExportError::Message)?;

    let has_audio = req
        .audio_track
        .filter(|&i| i < req.media.audio_tracks.len())
        .is_some();

    let use_target_size = req.web_optimize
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

    let supports_two_pass = matches!(video_encoder, "libx264" | "libvpx-vp9" | "libx265");

    let (out_w, out_h) = compute_target_video_size(
        req.media.width,
        req.media.height,
        req.resolution,
        req.aspect_ratio,
        req.custom_width,
        req.custom_height,
    );

    // Pre-render pure-Rust caption banner or transparent meme overlay PNG once if active
    let caption_asset: Option<(PathBuf, CaptionMode, u32, u32)> = if req.caption.is_active() {
        let _ = fs::create_dir_all(pass_log_dir);
        let font = load_font_choice(&req.caption.font)
            .or_else(|| load_font_choice(&FontChoice::Builtin(BuiltinFont::CondensedBold)))
            .ok_or_else(|| ExportError::Message("Failed to load caption font.".to_string()))?;
        if let Some(rendered) = render_caption_image(&req.caption, &font, out_w, out_h) {
            let png_path = pass_log_dir.join("caption.png");
            rendered
                .image
                .save(&png_path)
                .map_err(|err| ExportError::Message(format!("Failed saving caption PNG: {err}")))?;
            Some((png_path, rendered.mode, out_w, out_h))
        } else {
            None
        }
    } else {
        None
    };
    let caption_ref = caption_asset
        .as_ref()
        .map(|(p, m, w, h)| (p.as_path(), *m, *w, *h));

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
            caption_ref,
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
            caption_ref,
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
            caption_ref,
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
    clip_duration: f64,
    speed: f64,
    target_budget: Option<BitrateBudget>,
    two_pass: Option<(u8, &Path)>,
    caption: Option<(&Path, CaptionMode, u32, u32)>,
) -> Command {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-y", "-v", "error", "-nostdin", "-nostats", "-progress", "pipe:1"]);

    cmd.args(["-ss", &format!("{:.6}", req.start_secs)]);
    cmd.args(["-t", &format!("{clip_duration:.6}")]);
    cmd.arg("-i").arg(&req.media.path);

    if let Some((png_path, mode, _, _)) = caption {
        if mode == CaptionMode::AboveContent {
            cmd.args(["-loop", "1"]);
        }
        cmd.arg("-i").arg(png_path);
    }

    let speed_changed = (speed - 1.0).abs() > 0.001;
    let scale_opt = if let Some((_, _, ow, oh)) = caption {
        Some(build_resize_filter(
            ow,
            oh,
            req.aspect_ratio,
            req.aspect_fit,
            false,
        ))
    } else if req.aspect_ratio != AspectRatioMode::Original {
        let (ow, oh) = compute_target_video_size(
            req.media.width,
            req.media.height,
            req.resolution,
            req.aspect_ratio,
            req.custom_width,
            req.custom_height,
        );
        Some(build_resize_filter(
            ow,
            oh,
            req.aspect_ratio,
            req.aspect_fit,
            false,
        ))
    } else {
        build_scale_filter(req.resolution, req.custom_width, req.custom_height)
    };
    let selected_sub = req
        .subtitle_track
        .and_then(|idx| req.media.subtitle_tracks.get(idx));

    let mut uses_filter_complex = false;

    if let Some((_, cap_mode, _, _)) = caption {
        uses_filter_complex = true;
        // Build [vbase] with optional subtitles + speed + exact scale
        let base_chain = match selected_sub {
            Some(track) if track.is_bitmap_subtitle() => {
                let mut c = format!("[0:v:0][0:s:{}]overlay=eof_action=pass", track.track_index);
                if speed_changed {
                    c.push_str(&format!(",setpts=(PTS-STARTPTS)/{speed:.6}"));
                }
                if let Some(scale) = &scale_opt {
                    c.push_str(&format!(",{scale}"));
                }
                c.push_str("[vbase]");
                c
            }
            Some(track) => {
                let escaped = escape_ffmpeg_filter_path(&req.media.path);
                let sub_filter = format!("subtitles=filename={escaped}:si={}", track.track_index);
                let mut f = Vec::new();
                if req.start_secs > 0.0001 {
                    f.push(format!("setpts=PTS+{:.6}/TB", req.start_secs));
                }
                f.push(sub_filter);
                if speed_changed {
                    f.push(format!("setpts=(PTS-STARTPTS)/{speed:.6}"));
                } else if req.start_secs > 0.0001 {
                    f.push("setpts=PTS-STARTPTS".to_string());
                }
                if let Some(scale) = &scale_opt {
                    f.push(scale.clone());
                }
                format!("[0:v:0]{}[vbase]", f.join(","))
            }
            None => {
                let mut f = Vec::new();
                if speed_changed {
                    f.push(format!("setpts=(PTS-STARTPTS)/{speed:.6}"));
                }
                if let Some(scale) = &scale_opt {
                    f.push(scale.clone());
                }
                if f.is_empty() {
                    "[0:v:0]null[vbase]".to_string()
                } else {
                    format!("[0:v:0]{}[vbase]", f.join(","))
                }
            }
        };

        let compose = match cap_mode {
            CaptionMode::AboveContent => {
                format!("{base_chain};[1:v]format=yuv420p[cap];[vbase]format=yuv420p[vb];[cap][vb]vstack=inputs=2:shortest=1[vout]")
            }
            CaptionMode::OnContent => {
                format!("{base_chain};[vbase][1:v]overlay=0:0:format=auto[vout]")
            }
            CaptionMode::Off => format!("{base_chain};[vbase]null[vout]"),
        };

        cmd.args(["-filter_complex", &compose, "-map", "[vout]"]);
    } else {
        match selected_sub {
            Some(track) if track.is_bitmap_subtitle() => {
                uses_filter_complex = true;
                let mut chain =
                    format!("[0:v:0][0:s:{}]overlay=eof_action=pass", track.track_index);
                if speed_changed {
                    chain.push_str(&format!(",setpts=(PTS-STARTPTS)/{speed:.6}"));
                }
                if let Some(scale) = &scale_opt {
                    chain.push_str(&format!(",{scale}"));
                } else {
                    chain.push_str(",scale=trunc(iw/2)*2:trunc(ih/2)*2");
                }
                chain.push_str("[vout]");
                cmd.args(["-filter_complex", &chain, "-map", "[vout]"]);
            }
            Some(track) => {
                let escaped = escape_ffmpeg_filter_path(&req.media.path);
                let sub_filter = format!("subtitles=filename={escaped}:si={}", track.track_index);
                let mut filters = Vec::new();
                if req.start_secs > 0.0001 {
                    filters.push(format!("setpts=PTS+{:.6}/TB", req.start_secs));
                }
                filters.push(sub_filter);
                if speed_changed {
                    filters.push(format!("setpts=(PTS-STARTPTS)/{speed:.6}"));
                } else if req.start_secs > 0.0001 {
                    filters.push("setpts=PTS-STARTPTS".to_string());
                }
                if let Some(scale) = &scale_opt {
                    filters.push(scale.clone());
                } else {
                    filters.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".to_string());
                }
                cmd.args(["-map", "0:v:0", "-vf", &filters.join(",")]);
            }
            None => {
                let mut filters = Vec::new();
                if speed_changed {
                    filters.push(format!("setpts=(PTS-STARTPTS)/{speed:.6}"));
                }
                if let Some(scale) = &scale_opt {
                    filters.push(scale.clone());
                } else if req.web_optimize || matches!(video_encoder, "libopenh264" | "libx264") {
                    filters.push("scale=trunc(iw/2)*2:trunc(ih/2)*2".to_string());
                }
                cmd.args(["-map", "0:v:0"]);
                if !filters.is_empty() {
                    cmd.args(["-vf", &filters.join(",")]);
                }
            }
        }
    }

    let is_pass1 = matches!(two_pass, Some((1, _)));

    let valid_audio = req
        .audio_track
        .filter(|&i| i < req.media.audio_tracks.len());
    if is_pass1 || valid_audio.is_none() {
        cmd.arg("-an");
    } else if let Some(track_idx) = valid_audio {
        cmd.args(["-map", &format!("0:a:{track_idx}")]);
        if speed_changed {
            cmd.args(["-af", &build_atempo_chain(speed)]);
        }
        append_audio_encoder_args(&mut cmd, req, avail, target_budget);
    }

    if !uses_filter_complex {
        cmd.arg("-sn");
    }

    cmd.args(["-c:v", video_encoder]);
    append_video_encoder_args(&mut cmd, req, video_encoder, target_budget);

    // Pixel format: web posting locks yuv420p for universal browser/Discord playback.
    let pix_fmt = if req.web_optimize || video_encoder == "libopenh264" {
        "yuv420p"
    } else if !req.advanced.pix_fmt.trim().is_empty() {
        req.advanced.pix_fmt.trim()
    } else {
        "yuv420p"
    };
    if video_encoder != "ffv1" {
        cmd.args(["-pix_fmt", pix_fmt]);
    }

    // Power-user extra FFmpeg args
    for token in split_extra_args(&req.advanced.extra_args) {
        cmd.arg(token);
    }

    if let Some((pass_num, pass_prefix)) = two_pass {
        cmd.args(["-pass", &pass_num.to_string(), "-passlogfile"])
            .arg(pass_prefix);
    }

    if is_pass1 {
        let null_sink = if cfg!(windows) { "NUL" } else { "/dev/null" };
        cmd.args(["-f", "null", null_sink]);
    } else {
        if req.codec.is_mp4() && req.web_optimize {
            cmd.args(["-movflags", "+faststart"]);
        }
        cmd.arg(&req.output_path);
    }

    cmd
}

fn append_video_encoder_args(
    cmd: &mut Command,
    req: &ExportRequest,
    encoder: &str,
    budget: Option<BitrateBudget>,
) {
    let adv = &req.advanced;
    let preset = adv.encoder_preset.trim();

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
            let crf = if adv.lossless { 0 } else { adv.crf.unwrap_or(23).min(51) };
            cmd.args([
                "-crf",
                &crf.to_string(),
                "-preset",
                if preset.is_empty() { "medium" } else { preset },
            ]);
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
                cmd.args(["-lossless", "1", "-b:v", "0"]);
            } else {
                let crf = adv.crf.unwrap_or(30).min(63);
                cmd.args(["-crf", &crf.to_string(), "-b:v", "0"]);
            }
            cmd.args([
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
            let crf = if adv.lossless { 0 } else { adv.crf.unwrap_or(30).min(63) };
            cmd.args([
                "-crf",
                &crf.to_string(),
                "-b:v",
                "0",
                "-cpu-used",
                if preset.is_empty() { "6" } else { preset },
            ]);
        }
        "libx265" => {
            if adv.lossless {
                cmd.args(["-x265-params", "lossless=1", "-tag:v", "hvc1"]);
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
            cmd.args(["-level", "3", "-g", "1"]);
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

    let stderr_thread = {
        let captured_stderr = Arc::clone(&captured_stderr);
        thread::spawn(move || {
            if let Some(stream) = stderr {
                let mut reader = BufReader::new(stream);
                let mut buf = String::new();
                let _ = reader.read_to_string(&mut buf);
                if let Ok(mut guard) = captured_stderr.lock() {
                    *guard = buf;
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
    let status = loop {
        while let Ok(line) = line_rx.try_recv() {
            if let Some(us_str) = line.strip_prefix("out_time_us=") {
                if let Ok(us) = us_str.trim().parse::<i64>() {
                    if us >= 0 && expected_duration_secs > 0.0 {
                        let local_ratio =
                            ((us as f64 / 1_000_000.0) / expected_duration_secs).clamp(0.0, 1.0)
                                as f32;
                        let total_ratio =
                            (progress_offset + local_ratio * progress_span).clamp(0.0, 0.99);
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

        // 4K & 1080p aspect ratio math
        assert_eq!(
            compute_target_video_size(1920, 1080, ResolutionPreset::P2160, AspectRatioMode::Ratio16x9, None, None),
            (3840, 2160)
        );
        assert_eq!(
            compute_target_video_size(1920, 1080, ResolutionPreset::P2160, AspectRatioMode::Ratio4x3, None, None),
            (2880, 2160)
        );
        assert_eq!(
            compute_target_video_size(1920, 1080, ResolutionPreset::P1080, AspectRatioMode::Ratio4x3, None, None),
            (1440, 1080)
        );
        assert_eq!(
            compute_target_video_size(1080, 1920, ResolutionPreset::P720, AspectRatioMode::Ratio16x9, None, None),
            (1280, 720)
        );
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
        let gen_status = Command::new("ffmpeg")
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

        // 1) H.264 trimmed [1.0s .. 3.0s] @ 2.0x speed, 480p, audio #1, subtitle #0
        let out_h264 = dir.path().join("out_h264.mp4");
        let req1 = ExportRequest {
            media: info.clone(),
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
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            audio_track: Some(1),
            subtitle_track: Some(0),
            caption: {
                let mut c = CaptionConfig::default();
                c.switch_mode(CaptionMode::AboveContent);
                c.caption_text = "WHEN THE BANNER EXPORT WORKS".to_string();
                c
            },
            web_optimize: false,
            target_size_mb: None,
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
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            audio_track: Some(0),
            subtitle_track: None,
            caption: {
                let mut c = CaptionConfig::default();
                c.switch_mode(CaptionMode::OnContent);
                c.top_text = "TOP MEME".to_string();
                c.bottom_text = "BOTTOM MEME".to_string();
                c
            },
            web_optimize: true,
            target_size_mb: Some(0.5),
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
                output_path: out_av1,
                start_secs: 0.5,
                end_secs: 2.5,
                speed: 1.0,
                codec: CodecPreset::Av1,
                advanced: custom_av1,
                resolution: ResolutionPreset::P360,
                aspect_ratio: AspectRatioMode::Original,
                aspect_fit: AspectFitMode::Crop,
                custom_width: None,
                custom_height: None,
                audio_track: Some(0),
                subtitle_track: Some(0),
                caption: CaptionConfig::default(),
                web_optimize: true,
                target_size_mb: Some(0.5),
            };
            let (path3, bytes3) =
                run_export_sync(&req3, &avail, dir.path(), &cancel, &noop).expect("av1 web export");
            assert!(bytes3 > 0 && bytes3 < 650_000);
            let probed3 = probe_media(&path3, None, None, false).expect("probe av1 out");
            assert_eq!(probed3.video_codec, "av1");

            let out_av1_ll = dir.path().join("out_av1_lossless.mp4");
            let req4 = ExportRequest {
                media: info,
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
                aspect_fit: AspectFitMode::Crop,
                custom_width: None,
                custom_height: None,
                audio_track: None,
                subtitle_track: None,
                caption: CaptionConfig::default(),
                web_optimize: false,
                target_size_mb: None,
            };
            let (path4, bytes4) = run_export_sync(&req4, &avail, dir.path(), &cancel, &noop)
                .expect("av1 lossless export");
            assert!(bytes4 > 0);
            let probed4 = probe_media(&path4, None, None, false).expect("probe av1 ll");
            assert_eq!(probed4.video_codec, "av1");
        }
    }
}
