use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PhonkPulseMode {
    Off,
    #[default]
    Fixed130Bpm,
    AudioBeatSync,
}

impl PhonkPulseMode {
    pub const ALL: [PhonkPulseMode; 3] = [
        PhonkPulseMode::Off,
        PhonkPulseMode::Fixed130Bpm,
        PhonkPulseMode::AudioBeatSync,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PhonkPulseMode::Off => "Off",
            PhonkPulseMode::Fixed130Bpm => "BPM",
            PhonkPulseMode::AudioBeatSync => "Audio Beat Sync",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PhonkFlashMode {
    /// Sync Color Flash to the active Beat Pump source (BPM, Audio Beat Sync, or Custom Beats).
    #[default]
    FollowBeat,
    /// Flash independently at `phonk_flash_bpm` (works even when Beat Pump is Off, Audio Beat Sync, or Custom Beats).
    Bpm,
}

impl PhonkFlashMode {
    pub const ALL: [PhonkFlashMode; 2] = [PhonkFlashMode::FollowBeat, PhonkFlashMode::Bpm];

    pub fn label(self) -> &'static str {
        match self {
            PhonkFlashMode::FollowBeat => "Beat",
            PhonkFlashMode::Bpm => "BPM",
        }
    }
}

/// One audio source contributing to the timeline beat-sync analyzer.
#[derive(Debug, Clone)]
pub struct BeatAudioSource {
    pub path: PathBuf,
    pub audio_track: Option<usize>,
    pub source_start_secs: f64,
    pub source_end_secs: Option<f64>,
    pub timeline_start_secs: f64,
    pub timeline_end_secs: f64,
    pub playback_speed: f64,
    pub volume: f32,
    pub loop_audio: bool,
}

/// 50 Hz (20 ms hop) bass/kick beat-pump envelope extracted from the timeline's audio tracks.
#[derive(Debug, Clone, Default)]
pub struct BeatEnvelope {
    pub sample_rate_hz: f32,
    pub values: Vec<f32>,
    /// Normalized 0..=1 bass/kick RMS amplitude waveform at `sample_rate_hz` for UI visualization.
    pub rms: Vec<f32>,
    pub beat_times: Vec<f64>,
}

impl BeatEnvelope {
    /// Sample the smoothed beat-hit pump strength (`0.0..=1.0`) at `t_secs`.
    pub fn sample_at(&self, t_secs: f64) -> f32 {
        if self.values.is_empty() || self.sample_rate_hz <= 0.0 || t_secs < 0.0 {
            return 0.0;
        }
        let f = (t_secs as f32) * self.sample_rate_hz;
        let idx = f.floor() as usize;
        if idx >= self.values.len() {
            return 0.0;
        }
        let frac = f - idx as f32;
        let a = self.values[idx];
        let b = self.values.get(idx + 1).copied().unwrap_or(a);
        (a * (1.0 - frac) + b * frac).clamp(0.0, 1.0)
    }

    /// Sample a punchy exponential-decay beat hit (`0.0..=1.0`) directly from explicit beat
    /// timestamps (matching the FFmpeg export `exp(-(t-b0)*14.0)` curve).
    pub fn sample_from_beat_times(beat_times: &[f64], t_secs: f64) -> f32 {
        if beat_times.is_empty() {
            return 0.0;
        }
        // Fast path: if sorted (the normal case from bpm_grid_beats / audio detector), binary search
        // the window [t_secs - 0.45, t_secs]; fall back to linear scan only if unsorted.
        let is_sorted = beat_times.windows(2).all(|w| w[0] <= w[1]);
        let mut best = 0.0_f32;
        if is_sorted {
            let start = beat_times.partition_point(|&bt| bt < t_secs - 0.45);
            for &bt in &beat_times[start..] {
                if bt > t_secs {
                    break;
                }
                let dt = t_secs - bt;
                let v = (-dt as f32 * 14.0).exp();
                if v > best {
                    best = v;
                }
            }
        } else {
            for &bt in beat_times {
                let dt = t_secs - bt;
                if (0.0..=0.45).contains(&dt) {
                    let v = (-dt as f32 * 14.0).exp();
                    if v > best {
                        best = v;
                    }
                }
            }
        }
        best.clamp(0.0, 1.0)
    }
}

/// Generate an even beat-bump grid at `bpm` covering `[start_secs, end_secs]`.
pub fn bpm_grid_beats(start_secs: f64, end_secs: f64, bpm: f64) -> Vec<f64> {
    let step = 60.0 / bpm.clamp(10.0, 1000.0);
    let mut out = Vec::new();
    let s = start_secs.max(0.0);
    let e = end_secs.max(s);
    let mut t = s;
    while t <= e + 1e-4 && out.len() < 1000 {
        out.push((t * 1000.0).round() / 1000.0);
        t += step;
    }
    out
}

/// Analyze bass/kick beat energy across all active timeline audio tracks using bundled FFmpeg.
/// Runs fast (~30–60 ms for typical clips) by decoding 8 kHz mono low-passed (160 Hz) PCM.
pub fn analyze_timeline_beat_envelope(
    sources: &[BeatAudioSource],
    total_duration_secs: f64,
) -> BeatEnvelope {
    const HOP_HZ: usize = 50; // 20 ms per bin
    const SAMPLE_RATE: usize = 8000;
    const SAMPLES_PER_HOP: usize = SAMPLE_RATE / HOP_HZ; // 160 samples = 20 ms

    let total_dur = total_duration_secs.clamp(0.1, 3600.0);
    let num_bins = ((total_dur * HOP_HZ as f64).ceil() as usize).clamp(1, HOP_HZ * 3600);
    let mut energy = vec![0.0_f32; num_bins];

    for src in sources {
        if src.volume <= 0.001 || src.timeline_end_secs <= src.timeline_start_secs + 0.02 {
            continue;
        }
        let spd = src.playback_speed.clamp(0.05, 100.0);
        let tl_span = (src.timeline_end_secs - src.timeline_start_secs).max(0.05);
        let needed_src_dur = if src.loop_audio {
            src.source_end_secs
                .map(|e| (e - src.source_start_secs).max(0.05))
                .unwrap_or((tl_span * spd).min(300.0))
        } else {
            let max_by_end = src
                .source_end_secs
                .map(|e| (e - src.source_start_secs).max(0.05))
                .unwrap_or(f64::INFINITY);
            (tl_span * spd).min(max_by_end).min(300.0)
        };

        let mut cmd = crate::platform::tool_command("ffmpeg");
        cmd.args(["-v", "error", "-nostdin"]);
        if src.source_start_secs > 0.005 {
            cmd.args(["-ss", &format!("{:.3}", src.source_start_secs)]);
        }
        cmd.arg("-i").arg(&src.path);
        let map_spec = match src.audio_track {
            Some(idx) => format!("0:a:{idx}"),
            None => "0:a:0".to_string(),
        };
        cmd.args([
            "-map",
            &map_spec,
            "-vn",
            "-sn",
            "-dn",
            "-t",
            &format!("{needed_src_dur:.3}"),
            "-af",
            "lowpass=f=160,highpass=f=28",
            "-ac",
            "1",
            "-ar",
            "8000",
            "-f",
            "s16le",
            "pipe:1",
        ]);
        let Ok(out) = cmd.output() else {
            continue;
        };
        if !out.status.success() || out.stdout.len() < SAMPLES_PER_HOP * 2 {
            continue;
        }
        let pcm = &out.stdout;
        let total_samples = pcm.len() / 2;
        let src_hops = total_samples / SAMPLES_PER_HOP;
        if src_hops == 0 {
            continue;
        }
        let mut src_rms = Vec::with_capacity(src_hops);
        for h in 0..src_hops {
            let base = h * SAMPLES_PER_HOP * 2;
            let mut sum_sq = 0.0_f64;
            for k in 0..SAMPLES_PER_HOP {
                let b0 = pcm[base + k * 2];
                let b1 = pcm[base + k * 2 + 1];
                let sample = i16::from_le_bytes([b0, b1]) as f64 / 32768.0;
                sum_sq += sample * sample;
            }
            src_rms.push((sum_sq / SAMPLES_PER_HOP as f64).sqrt() as f32);
        }

        let start_bin = ((src.timeline_start_secs.max(0.0)) * HOP_HZ as f64).floor() as usize;
        let end_bin = ((src.timeline_end_secs.min(total_dur)) * HOP_HZ as f64).ceil() as usize;
        let vol = src.volume.clamp(0.0, 4.0);
        for bin in start_bin..end_bin.min(num_bins) {
            let rel_tl = (bin as f64 / HOP_HZ as f64) - src.timeline_start_secs;
            if rel_tl < 0.0 {
                continue;
            }
            let src_hop_f = rel_tl * spd * HOP_HZ as f64;
            let src_idx = if src.loop_audio {
                (src_hop_f.floor() as usize) % src_hops
            } else {
                let i = src_hop_f.floor() as usize;
                if i >= src_hops {
                    break;
                }
                i
            };
            energy[bin] += src_rms[src_idx] * vol;
        }
    }

    build_beat_envelope_from_rms(&energy, HOP_HZ as f32)
}

/// Convert a 50 Hz bass RMS curve into a punchy onset/beat envelope + discrete beat peak timestamps.
pub fn build_beat_envelope_from_rms(energy: &[f32], hop_hz: f32) -> BeatEnvelope {
    let n = energy.len();
    if n == 0 || hop_hz <= 0.0 {
        return BeatEnvelope::default();
    }
    let max_e = energy.iter().copied().fold(0.0_f32, f32::max);
    if max_e <= 1e-5 {
        return BeatEnvelope {
            sample_rate_hz: hop_hz,
            values: vec![0.0; n],
            rms: vec![0.0; n],
            beat_times: Vec::new(),
        };
    }
    let rms: Vec<f32> = energy.iter().map(|&e| (e / max_e).clamp(0.0, 1.0)).collect();

    // Compute bass onset flux relative to local moving average (~320 ms window)
    let mut flux = vec![0.0_f32; n];
    for i in 0..n {
        let lo = i.saturating_sub(12);
        let hi = (i + 4).min(n - 1);
        let count = (hi - lo + 1) as f32;
        let avg: f32 = energy[lo..=hi].iter().sum::<f32>() / count;
        let delta = (energy[i] - avg * 1.04).max(0.0);
        flux[i] = delta + 0.18 * energy[i];
    }

    let mut sorted = flux.clone();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let p98 = sorted[((n - 1) as f32 * 0.98).round() as usize].max(1e-5);
    let norm: Vec<f32> = flux.iter().map(|&v| (v / p98).clamp(0.0, 1.0)).collect();

    // Peak-pick strong beat hits with 180 ms refractory spacing (~330 BPM ceiling)
    let min_gap = ((0.18 * hop_hz).round() as usize).max(2);
    let mut beat_times = Vec::new();
    let mut last_peak: Option<usize> = None;
    for i in 0..n {
        let v = norm[i];
        if v < 0.30 {
            continue;
        }
        let prev = if i > 0 { norm[i - 1] } else { 0.0 };
        let next = if i + 1 < n { norm[i + 1] } else { 0.0 };
        if v >= prev && v >= next {
            if last_peak.is_none_or(|lp| i >= lp + min_gap) {
                beat_times.push(i as f64 / hop_hz as f64);
                last_peak = Some(i);
            }
        }
    }

    // Build punchy fast-attack / exponential-decay visual pump envelope
    let mut values = vec![0.0_f32; n];
    let decay = (-1.0_f32 / (0.14 * hop_hz)).exp(); // crisp ~140 ms punch decay
    let mut env = 0.0_f32;
    for i in 0..n {
        let hit = if norm[i] >= 0.25 {
            ((norm[i] - 0.18) / 0.82).clamp(0.0, 1.0).powf(0.75)
        } else {
            0.0
        };
        env = (env * decay).max(hit);
        values[i] = env.clamp(0.0, 1.0);
    }

    BeatEnvelope {
        sample_rate_hz: hop_hz,
        values,
        rms,
        beat_times,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EffectKind {
    Zoom,
    ZoomIn,
    ZoomOut,
    Flash,
    Shake,
    Bounce,
    FadeIn,
    FadeOut,
    Vignette,
    Grayscale,
    Invert,
    Blur,
    RgbSplit,
    ColorShift,
    Pixelate,
    FilmGrain,
    Nightmare,
    Heaven,
    LostMedia,
    Phonk,
    Tuff,
}

impl EffectKind {
    pub const ALL: [EffectKind; 19] = [
        EffectKind::Zoom,
        EffectKind::Flash,
        EffectKind::Shake,
        EffectKind::Bounce,
        EffectKind::FadeIn,
        EffectKind::FadeOut,
        EffectKind::Vignette,
        EffectKind::Grayscale,
        EffectKind::Invert,
        EffectKind::Blur,
        EffectKind::RgbSplit,
        EffectKind::ColorShift,
        EffectKind::Pixelate,
        EffectKind::FilmGrain,
        EffectKind::LostMedia,
        EffectKind::Nightmare,
        EffectKind::Heaven,
        EffectKind::Phonk,
        EffectKind::Tuff,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EffectKind::Zoom => "Zoom",
            EffectKind::ZoomIn => "Zoom In (legacy)",
            EffectKind::ZoomOut => "Zoom Out (legacy)",
            EffectKind::Flash => "Flash",
            EffectKind::Shake => "Camera Shake",
            EffectKind::Bounce => "Bounce",
            EffectKind::FadeIn => "Fade In",
            EffectKind::FadeOut => "Fade Out",
            EffectKind::Vignette => "Vignette",
            EffectKind::Grayscale => "Grayscale",
            EffectKind::Invert => "Invert Colors",
            EffectKind::Blur => "Blur",
            EffectKind::RgbSplit => "RGB Split",
            EffectKind::ColorShift => "Color Shift",
            EffectKind::Pixelate => "Pixelate",
            EffectKind::FilmGrain => "Film Grain",
            EffectKind::LostMedia => "Lost Media",
            EffectKind::Nightmare => "Nightmare Mode",
            EffectKind::Heaven => "Heaven Mode",
            EffectKind::Phonk => "Phonk",
            EffectKind::Tuff => "Tuff",
        }
    }

    pub fn default_duration(self) -> f64 {
        match self {
            EffectKind::Flash => 0.45,
            EffectKind::Shake | EffectKind::Bounce => 1.0,
            EffectKind::FadeIn | EffectKind::FadeOut => 1.0,
            EffectKind::Zoom | EffectKind::ZoomIn | EffectKind::ZoomOut => 2.0,
            _ => 2.0,
        }
    }

    pub fn default_color(self) -> [u8; 3] {
        match self {
            EffectKind::Flash => [255, 255, 255],
            EffectKind::FadeIn | EffectKind::FadeOut => [0, 0, 0],
            EffectKind::ColorShift => [255, 132, 0],
            EffectKind::Nightmare => [220, 0, 20],
            EffectKind::Heaven => [255, 242, 196],
            EffectKind::LostMedia => [210, 188, 150],
            EffectKind::Phonk => [196, 48, 255],
            EffectKind::Tuff => [140, 195, 255],
            _ => [255, 255, 255],
        }
    }

    pub fn uses_color(self) -> bool {
        matches!(
            self,
            EffectKind::Flash
                | EffectKind::FadeIn
                | EffectKind::FadeOut
                | EffectKind::ColorShift
                | EffectKind::Phonk
                | EffectKind::Tuff
        )
    }

    pub fn uses_focus_point(self) -> bool {
        matches!(self, EffectKind::Zoom | EffectKind::ZoomIn | EffectKind::ZoomOut)
    }

    /// Regional pixel FX support interactive Targeted Area (`X/Y/W/H`).
    /// Zoom intentionally uses ONLY Focus X/Y (no pointless W/H!).
    pub fn supports_region(self) -> bool {
        matches!(
            self,
            EffectKind::Grayscale
                | EffectKind::Invert
                | EffectKind::Blur
                | EffectKind::RgbSplit
                | EffectKind::ColorShift
                | EffectKind::Pixelate
                | EffectKind::FilmGrain
        )
    }

    /// Effects that also transform the audio track in both live preview and export (unless disabled via `audio_enabled`).
    pub fn affects_audio(self) -> bool {
        matches!(
            self,
            EffectKind::Nightmare
                | EffectKind::Heaven
                | EffectKind::LostMedia
                | EffectKind::Phonk
                | EffectKind::Tuff
        )
    }
}

fn default_zoom_ramp() -> f32 {
    0.35
}

fn default_true() -> bool {
    true
}

fn default_phonk_pulse_mode() -> PhonkPulseMode {
    PhonkPulseMode::Fixed130Bpm
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_phonk_bpm() -> f32 {
    130.0
}

fn default_tuff_color_shift_strength() -> f32 {
    0.75
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoEffect {
    pub id: u64,
    pub kind: EffectKind,
    pub enabled: bool,
    pub start_secs: f64,
    pub end_secs: f64,
    /// Effect strength (0.01..=100.0, default 1.0)
    pub intensity: f32,
    /// Normalized focus center for Zoom effects (0.0..=1.0)
    pub center_x: f32,
    pub center_y: f32,
    /// Color used by Flash / Fade In / Fade Out / Color Shift tint
    pub color: [u8; 3],
    /// For Fade In/Out: hold solid fade color outside `[start_secs, end_secs]`.
    #[serde(default)]
    pub hold_color_outside: bool,
    /// Optional targeted screen region `[x, y, w, h]` normalized 0..1.
    #[serde(default)]
    pub region: Option<[f32; 4]>,
    /// Unified Zoom: instant jump instead of smooth in/out ramp.
    #[serde(default)]
    pub instant_zoom: bool,
    /// Unified Zoom: ramp-in duration in seconds.
    #[serde(default = "default_zoom_ramp")]
    pub zoom_in_secs: f32,
    /// Unified Zoom: ramp-out duration in seconds.
    #[serde(default = "default_zoom_ramp")]
    pub zoom_out_secs: f32,
    /// Color Shift temperature (`-1.0` cool blue .. `+1.0` warm amber).
    #[serde(default)]
    pub color_temp: f32,
    /// Color Shift hue rotation in degrees (`-180.0..=180.0`).
    #[serde(default)]
    pub hue_deg: f32,
    /// Color Shift tint mix strength toward `color` (`0.0..=1.0`).
    #[serde(default)]
    pub tint_strength: f32,
    /// When `true`, apply this effect ONLY to the main clip (leaving overlays/sub-clips & text untouched).
    /// When `false` (default), apply post-composite over the main clip, overlays/sub-clips, and text.
    #[serde(default)]
    pub main_clip_only: bool,
    /// Lost Media: draw CRT/interlace horizontal scanlines (default `true`).
    #[serde(default = "default_true")]
    pub lost_media_scanlines: bool,
    /// Lost Media: rolling horizontal tracking bar/tear scrolling down the screen (default `true`).
    #[serde(default = "default_true")]
    pub lost_media_tracking_bar: bool,
    /// Lost Media: bottom VHS head-switching skew & static noise bar (default `true`).
    #[serde(default = "default_true")]
    pub lost_media_bottom_bar: bool,
    /// Lost Media: random flashing horizontal white/black glitch/dropout lines & tape flagging (default `true`).
    #[serde(alias = "lost_media_artifacts", default = "default_true")]
    pub lost_media_glitch_lines: bool,
    /// Lost Media: analog luminance + multicolored chroma tape noise/snow (default `true`).
    #[serde(default = "default_true")]
    pub lost_media_noise: bool,
    /// Apply the accompanying audio filter for audio-affecting video filters
    /// (`Nightmare`, `Heaven`, `Lost Media`, `Phonk`, `Tuff`). Set `false` for video-only.
    #[serde(default = "default_true")]
    pub audio_enabled: bool,
    /// Phonk: rhythmic beat-pump toggle (legacy bool kept in sync with `phonk_pulse_mode`).
    #[serde(default = "default_true")]
    pub phonk_pulse: bool,
    /// Phonk: Beat Pump mode (`Off`, `BPM`, or `Audio Beat Sync`).
    #[serde(default = "default_phonk_pulse_mode")]
    pub phonk_pulse_mode: PhonkPulseMode,
    /// Phonk: user-editable BPM for fixed-BPM Beat Pump mode (default `130.0`).
    #[serde(default = "default_phonk_bpm")]
    pub phonk_bpm: f32,
    /// Phonk: toggle RGB chromatic aberration split (default `true`).
    #[serde(default = "default_true")]
    pub phonk_rgb_split: bool,
    /// Phonk: gritty drift-phonk grain & moody edge vignette (default `true`).
    #[serde(default = "default_true")]
    pub phonk_grain: bool,
    /// Phonk: flash the tint color on every beat in both live preview and export (default `false`).
    #[serde(default)]
    pub phonk_color_flash: bool,
    /// Phonk: independent Color Flash strength multiplier (0.0..=10.0, default `1.0`).
    #[serde(default = "default_one_f32")]
    pub phonk_flash_strength: f32,
    /// Phonk: Color Flash timing source (`FollowBeat` or independent `Bpm`).
    #[serde(default)]
    pub phonk_flash_mode: PhonkFlashMode,
    /// Phonk: independent BPM for Color Flash when `phonk_flash_mode == PhonkFlashMode::Bpm` (default `130.0`).
    #[serde(default = "default_phonk_bpm")]
    pub phonk_flash_bpm: f32,
    /// Phonk: independent Beat Bump strength multiplier (0.0..=10.0, default `1.0`).
    /// Scales beat-pump zoom and beat RGB-split boost independently of overall Phonk strength.
    #[serde(default = "default_one_f32")]
    pub phonk_bump_strength: f32,
    /// Phonk: optional manually-edited beat bump timestamps (timeline seconds).
    /// When `Some`, overrides auto-detected beats / 130 BPM in both live preview and FFmpeg export.
    #[serde(default)]
    pub phonk_custom_beats: Option<Vec<f64>>,
    /// Tuff: optional dedicated Color Shifter wash/grade on top of the high-clarity Tuff look.
    #[serde(default)]
    pub tuff_color_shift: bool,
    /// Tuff: independent Color Shifter strength (0.0..=10.0, default `0.75`).
    #[serde(default = "default_tuff_color_shift_strength")]
    pub tuff_color_shift_strength: f32,
    /// Camera Shake oscillation speed multiplier (0.02..=20.0, default `1.0`).
    /// Values `< 1.0` slow down the shake (e.g. `0.2x` = slow sway); `> 1.0` speeds it up.
    #[serde(default = "default_one_f32")]
    pub shake_speed: f32,
}

impl VideoEffect {
    pub fn new(id: u64, kind: EffectKind, start_secs: f64, max_duration: f64) -> Self {
        let dur = max_duration.max(0.1);
        let s = start_secs.clamp(0.0, (dur - 0.05).max(0.0));
        let e = (s + kind.default_duration()).min(dur).max((s + 0.05).min(dur));
        Self {
            id,
            kind,
            enabled: true,
            start_secs: s,
            end_secs: e,
            intensity: 1.0,
            center_x: 0.5,
            center_y: 0.5,
            color: kind.default_color(),
            hold_color_outside: false,
            region: None,
            instant_zoom: false,
            zoom_in_secs: 0.35,
            zoom_out_secs: 0.35,
            color_temp: 0.0,
            hue_deg: 0.0,
            tint_strength: if kind == EffectKind::ColorShift { 0.30 } else { 0.0 },
            main_clip_only: false,
            lost_media_scanlines: true,
            lost_media_tracking_bar: true,
            lost_media_bottom_bar: true,
            lost_media_glitch_lines: true,
            lost_media_noise: true,
            audio_enabled: true,
            phonk_pulse: true,
            phonk_pulse_mode: PhonkPulseMode::Fixed130Bpm,
            phonk_bpm: 130.0,
            phonk_rgb_split: true,
            phonk_grain: true,
            phonk_color_flash: false,
            phonk_flash_strength: 1.0,
            phonk_flash_mode: PhonkFlashMode::FollowBeat,
            phonk_flash_bpm: 130.0,
            phonk_bump_strength: 1.0,
            phonk_custom_beats: None,
            tuff_color_shift: false,
            tuff_color_shift_strength: 0.75,
            shake_speed: 1.0,
        }
    }

    /// Deterministic hash covering every configurable field on `VideoEffect` so undo/redo,
    /// autosave, and caption/overlay preview caches never drift or omit fields.
    pub fn hash_into<H: std::hash::Hasher>(&self, h: &mut H) {
        use std::hash::Hash;
        self.id.hash(h);
        self.kind.hash(h);
        self.enabled.hash(h);
        self.start_secs.to_bits().hash(h);
        self.end_secs.to_bits().hash(h);
        self.intensity.to_bits().hash(h);
        self.center_x.to_bits().hash(h);
        self.center_y.to_bits().hash(h);
        self.color.hash(h);
        self.hold_color_outside.hash(h);
        if let Some(r) = self.region {
            1u8.hash(h);
            for v in r {
                v.to_bits().hash(h);
            }
        } else {
            0u8.hash(h);
        }
        self.instant_zoom.hash(h);
        self.zoom_in_secs.to_bits().hash(h);
        self.zoom_out_secs.to_bits().hash(h);
        self.color_temp.to_bits().hash(h);
        self.hue_deg.to_bits().hash(h);
        self.tint_strength.to_bits().hash(h);
        self.main_clip_only.hash(h);
        self.lost_media_scanlines.hash(h);
        self.lost_media_tracking_bar.hash(h);
        self.lost_media_bottom_bar.hash(h);
        self.lost_media_glitch_lines.hash(h);
        self.lost_media_noise.hash(h);
        self.audio_enabled.hash(h);
        self.phonk_pulse.hash(h);
        self.phonk_pulse_mode.hash(h);
        self.phonk_bpm.to_bits().hash(h);
        self.phonk_rgb_split.hash(h);
        self.phonk_grain.hash(h);
        self.phonk_color_flash.hash(h);
        self.phonk_flash_strength.to_bits().hash(h);
        self.phonk_flash_mode.hash(h);
        self.phonk_flash_bpm.to_bits().hash(h);
        self.phonk_bump_strength.to_bits().hash(h);
        if let Some(beats) = &self.phonk_custom_beats {
            1u8.hash(h);
            beats.len().hash(h);
            for &b in beats {
                b.to_bits().hash(h);
            }
        } else {
            0u8.hash(h);
        }
        self.tuff_color_shift.hash(h);
        self.tuff_color_shift_strength.to_bits().hash(h);
        self.shake_speed.to_bits().hash(h);
    }

    pub fn effective_phonk_pulse_mode(&self) -> PhonkPulseMode {
        if !self.phonk_pulse {
            PhonkPulseMode::Off
        } else {
            self.phonk_pulse_mode
        }
    }

    /// True when this effect is enabled, supports an audio filter, and has its audio filter turned on.
    pub fn has_active_audio_filter(&self) -> bool {
        self.enabled && self.audio_enabled && self.kind.affects_audio()
    }

    /// Progress in `0.0..=1.0` if active at `time_secs`, else `None`.
    pub fn progress_at(&self, time_secs: f64) -> Option<f32> {
        if !self.enabled || self.end_secs <= self.start_secs + 0.005 {
            return None;
        }
        if time_secs < self.start_secs - 1e-4 || time_secs > self.end_secs + 1e-4 {
            return None;
        }
        let span = (self.end_secs - self.start_secs).max(1e-4);
        Some(((time_secs - self.start_secs) / span).clamp(0.0, 1.0) as f32)
    }
}

/// One individual pixel-shader operation with its own independent optional region mask,
/// so a targeted Blur/Pixelate NEVER accidentally crops a full-screen ColorShift to a square!
#[derive(Debug, Clone)]
pub struct PixelEffectOp {
    pub kind: PixelEffectOpKind,
    pub region: Option<[f32; 4]>,
    pub post_composite: bool,
}

#[derive(Debug, Clone)]
pub enum PixelEffectOpKind {
    Grayscale(f32),
    Invert,
    RgbSplit(i32),
    Blur(u32),
    ColorShift {
        temp: f32,
        hue_deg: f32,
        tint_color: [u8; 3],
        tint_strength: f32,
    },
    Pixelate(u32),
    FilmGrain(f32),
    Nightmare(f32),
    Heaven(f32),
    LostMedia {
        strength: f32,
        scanlines: bool,
        tracking_bar: bool,
        bottom_bar: bool,
        glitch_lines: bool,
        noise: bool,
    },
    Phonk {
        strength: f32,
        bump_strength: f32,
        flash_strength: f32,
        tint_color: [u8; 3],
        beat_hit: f32,
        flash_hit: f32,
        pulse: bool,
        rgb_split: bool,
        grain: bool,
        color_flash: bool,
    },
    Tuff {
        strength: f32,
        tint_color: [u8; 3],
        impact: f32,
        color_shift: bool,
        color_shift_strength: f32,
    },
}

/// Live preview visual evaluation of all active effects at a given timestamp.
#[derive(Debug, Clone)]
pub struct EvaluatedEffectsPreview {
    pub zoom_factor: f32,
    pub focus_x: f32,
    pub focus_y: f32,
    pub shake_offset_norm: (f32, f32),
    /// Post-composite global transform (`!main_clip_only` Zoom / Shake / Bounce) that applies to
    /// overlays and Free Floating / On-Video text in addition to the main video.
    pub post_zoom_factor: f32,
    pub post_focus_x: f32,
    pub post_focus_y: f32,
    pub post_shake_offset_norm: (f32, f32),
    /// Optional color wash `(r, g, b, alpha_0_to_1)` for Flash / Fade In / Fade Out.
    pub color_wash: Option<([u8; 3], f32)>,
    /// True when the active color wash should be drawn AFTER overlays/text (`!main_clip_only`).
    pub color_wash_post_composite: bool,
    pub vignette_alpha: f32,
    /// True when the active vignette should be drawn AFTER overlays/text (`!main_clip_only`).
    pub vignette_post_composite: bool,
    /// Summary flags used by preview alpha-preservation and unit tests.
    pub invert: bool,
    pub blur_radius: u32,
    pub pixelate_block: u32,
    pub frame_seed: u32,
    /// Ordered per-effect pixel operations, each with its own independent region mask.
    pub pixel_ops: Vec<PixelEffectOp>,
    pub active_badges: Vec<&'static str>,
}

impl Default for EvaluatedEffectsPreview {
    fn default() -> Self {
        Self {
            zoom_factor: 1.0,
            focus_x: 0.5,
            focus_y: 0.5,
            shake_offset_norm: (0.0, 0.0),
            post_zoom_factor: 1.0,
            post_focus_x: 0.5,
            post_focus_y: 0.5,
            post_shake_offset_norm: (0.0, 0.0),
            color_wash: None,
            color_wash_post_composite: false,
            vignette_alpha: 0.0,
            vignette_post_composite: false,
            invert: false,
            blur_radius: 0,
            pixelate_block: 0,
            frame_seed: 0,
            pixel_ops: Vec::new(),
            active_badges: Vec::new(),
        }
    }
}

impl EvaluatedEffectsPreview {
    pub fn has_pixel_fx(&self) -> bool {
        !self.pixel_ops.is_empty()
    }

    fn subset_by_composite(&self, want_post: bool) -> Self {
        let mut sub = Self::default();
        sub.frame_seed = self.frame_seed;
        for op in self.pixel_ops.iter().filter(|op| op.post_composite == want_post) {
            match op.kind {
                PixelEffectOpKind::Invert => sub.invert = !sub.invert,
                PixelEffectOpKind::Blur(r) => sub.blur_radius = sub.blur_radius.max(r),
                PixelEffectOpKind::Pixelate(b) => sub.pixelate_block = sub.pixelate_block.max(b),
                _ => {}
            }
            sub.pixel_ops.push(op.clone());
        }
        sub
    }

    pub fn pre_composite_subset(&self) -> Self {
        self.subset_by_composite(false)
    }

    /// Return a lightweight subset containing ONLY post-composite pixel ops so overlays/sub-videos
    /// & text in live preview match export.
    pub fn post_composite_subset(&self) -> Self {
        self.subset_by_composite(true)
    }

    pub fn pixel_fx_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.pixel_ops.len().hash(&mut h);
        let mut time_dependent = false;
        for op in &self.pixel_ops {
            op.post_composite.hash(&mut h);
            if let Some(r) = op.region {
                1u8.hash(&mut h);
                for v in r {
                    ((v * 200.0).round() as i32).hash(&mut h);
                }
            } else {
                0u8.hash(&mut h);
            }
            match op.kind {
                PixelEffectOpKind::Grayscale(v) => {
                    1u8.hash(&mut h);
                    ((v * 100.0).round() as u32).hash(&mut h);
                }
                PixelEffectOpKind::Invert => {
                    2u8.hash(&mut h);
                }
                PixelEffectOpKind::RgbSplit(s) => {
                    3u8.hash(&mut h);
                    s.hash(&mut h);
                }
                PixelEffectOpKind::Blur(r) => {
                    4u8.hash(&mut h);
                    r.hash(&mut h);
                }
                PixelEffectOpKind::ColorShift {
                    temp,
                    hue_deg,
                    tint_color,
                    tint_strength,
                } => {
                    5u8.hash(&mut h);
                    ((temp * 100.0).round() as i32).hash(&mut h);
                    ((hue_deg * 2.0).round() as i32).hash(&mut h);
                    tint_color.hash(&mut h);
                    ((tint_strength * 100.0).round() as u32).hash(&mut h);
                }
                PixelEffectOpKind::Pixelate(b) => {
                    6u8.hash(&mut h);
                    b.hash(&mut h);
                }
                PixelEffectOpKind::FilmGrain(a) => {
                    7u8.hash(&mut h);
                    ((a * 100.0).round() as u32).hash(&mut h);
                    time_dependent = true;
                }
                PixelEffectOpKind::Nightmare(s) => {
                    8u8.hash(&mut h);
                    ((s * 100.0).round() as u32).hash(&mut h);
                    time_dependent = true;
                }
                PixelEffectOpKind::Heaven(s) => {
                    9u8.hash(&mut h);
                    ((s * 100.0).round() as u32).hash(&mut h);
                    time_dependent = true;
                }
                PixelEffectOpKind::LostMedia {
                    strength,
                    scanlines,
                    tracking_bar,
                    bottom_bar,
                    glitch_lines,
                    noise,
                } => {
                    10u8.hash(&mut h);
                    ((strength * 100.0).round() as u32).hash(&mut h);
                    scanlines.hash(&mut h);
                    tracking_bar.hash(&mut h);
                    bottom_bar.hash(&mut h);
                    glitch_lines.hash(&mut h);
                    noise.hash(&mut h);
                    if tracking_bar || bottom_bar || glitch_lines || noise {
                        time_dependent = true;
                    }
                }
                PixelEffectOpKind::Phonk {
                    strength,
                    bump_strength,
                    flash_strength,
                    tint_color,
                    beat_hit,
                    flash_hit,
                    pulse,
                    rgb_split,
                    grain,
                    color_flash,
                } => {
                    11u8.hash(&mut h);
                    ((strength * 100.0).round() as u32).hash(&mut h);
                    ((bump_strength * 100.0).round() as u32).hash(&mut h);
                    ((flash_strength * 100.0).round() as u32).hash(&mut h);
                    tint_color.hash(&mut h);
                    ((beat_hit * 100.0).round() as u32).hash(&mut h);
                    ((flash_hit * 100.0).round() as u32).hash(&mut h);
                    pulse.hash(&mut h);
                    rgb_split.hash(&mut h);
                    grain.hash(&mut h);
                    color_flash.hash(&mut h);
                    if pulse || grain || color_flash {
                        time_dependent = true;
                    }
                }
                PixelEffectOpKind::Tuff {
                    strength,
                    tint_color,
                    impact,
                    color_shift,
                    color_shift_strength,
                } => {
                    12u8.hash(&mut h);
                    ((strength * 100.0).round() as u32).hash(&mut h);
                    tint_color.hash(&mut h);
                    ((impact * 100.0).round() as u32).hash(&mut h);
                    color_shift.hash(&mut h);
                    ((color_shift_strength * 100.0).round() as u32).hash(&mut h);
                }
            }
        }
        if time_dependent {
            self.frame_seed.hash(&mut h);
        }
        h.finish()
    }
}

pub fn evaluate_effects_preview(effects: &[VideoEffect], time_secs: f64) -> EvaluatedEffectsPreview {
    evaluate_effects_preview_with_beats(effects, time_secs, None)
}

pub fn evaluate_effects_preview_with_beats(
    effects: &[VideoEffect],
    time_secs: f64,
    beats: Option<&BeatEnvelope>,
) -> EvaluatedEffectsPreview {
    let mut out = EvaluatedEffectsPreview::default();
    out.frame_seed = (time_secs * 60.0).floor() as u32;

    for fx in effects {
        if !fx.enabled || fx.end_secs <= fx.start_secs + 0.005 {
            continue;
        }
        let Some(p) = fx.progress_at(time_secs) else {
            if fx.hold_color_outside {
                match fx.kind {
                    EffectKind::FadeIn if time_secs < fx.start_secs - 1e-4 => {
                        out.color_wash = Some((fx.color, 1.0));
                        out.color_wash_post_composite = !fx.main_clip_only;
                    }
                    EffectKind::FadeOut if time_secs > fx.end_secs + 1e-4 => {
                        out.color_wash = Some((fx.color, 1.0));
                        out.color_wash_post_composite = !fx.main_clip_only;
                    }
                    _ => {}
                }
            }
            continue;
        };
        let inten = fx.intensity.clamp(0.01, 100.0);
        let badge = fx.kind.label();
        if !out.active_badges.contains(&badge) {
            out.active_badges.push(badge);
        }
        match fx.kind {
            EffectKind::Zoom => {
                let dur = (fx.end_secs - fx.start_secs).max(0.01) as f32;
                let elapsed = (time_secs - fx.start_secs).max(0.0) as f32;
                let remaining = (fx.end_secs - time_secs).max(0.0) as f32;
                let env = if fx.instant_zoom {
                    1.0
                } else {
                    let zi = fx.zoom_in_secs.clamp(0.0, dur);
                    let zo = fx.zoom_out_secs.clamp(0.0, dur);
                    let fin = if zi > 0.005 {
                        let u = (elapsed / zi).clamp(0.0, 1.0);
                        1.0 - (1.0 - u) * (1.0 - u)
                    } else {
                        1.0
                    };
                    let fout = if zo > 0.005 {
                        let u = (remaining / zo).clamp(0.0, 1.0);
                        1.0 - (1.0 - u) * (1.0 - u)
                    } else {
                        1.0
                    };
                    fin.min(fout)
                };
                let z_mul = 1.0 + 0.75 * inten * env;
                out.zoom_factor *= z_mul;
                out.focus_x = fx.center_x.clamp(0.0, 1.0);
                out.focus_y = fx.center_y.clamp(0.0, 1.0);
                if !fx.main_clip_only {
                    out.post_zoom_factor *= z_mul;
                    out.post_focus_x = out.focus_x;
                    out.post_focus_y = out.focus_y;
                }
            }
            EffectKind::ZoomIn => {
                let ease = 1.0 - (1.0 - p) * (1.0 - p);
                let z_mul = 1.0 + 0.75 * inten * ease;
                out.zoom_factor *= z_mul;
                out.focus_x = fx.center_x.clamp(0.0, 1.0);
                out.focus_y = fx.center_y.clamp(0.0, 1.0);
                if !fx.main_clip_only {
                    out.post_zoom_factor *= z_mul;
                    out.post_focus_x = out.focus_x;
                    out.post_focus_y = out.focus_y;
                }
            }
            EffectKind::ZoomOut => {
                let ease = 1.0 - p * p;
                let z_mul = 1.0 + 0.75 * inten * ease;
                out.zoom_factor *= z_mul;
                out.focus_x = fx.center_x.clamp(0.0, 1.0);
                out.focus_y = fx.center_y.clamp(0.0, 1.0);
                if !fx.main_clip_only {
                    out.post_zoom_factor *= z_mul;
                    out.post_focus_x = out.focus_x;
                    out.post_focus_y = out.focus_y;
                }
            }
            EffectKind::Flash => {
                let alpha = ((1.0 - p).powf(1.8) * 0.92 * inten).clamp(0.0, 1.0);
                if alpha > 0.01 {
                    out.color_wash = Some((fx.color, alpha));
                    out.color_wash_post_composite = !fx.main_clip_only;
                }
            }
            EffectKind::FadeIn => {
                let alpha = (1.0 - p).clamp(0.0, 1.0);
                if alpha > 0.01 {
                    out.color_wash = Some((fx.color, alpha));
                    out.color_wash_post_composite = !fx.main_clip_only;
                }
            }
            EffectKind::FadeOut => {
                let alpha = p.clamp(0.0, 1.0);
                if alpha > 0.01 {
                    out.color_wash = Some((fx.color, alpha));
                    out.color_wash_post_composite = !fx.main_clip_only;
                }
            }
            EffectKind::Shake => {
                let amp = (0.022 * inten).min(0.48);
                let spd_mul = fx.shake_speed.clamp(0.02, 20.0);
                let freq = (1.0 + 0.18 * (inten - 1.0).max(0.0)).min(5.0) * spd_mul;
                let sx = (time_secs as f32 * 53.0 * freq).sin() * amp;
                let sy = (time_secs as f32 * 67.0 * freq).cos() * amp;
                let z_mul = (1.08 + 0.045 * inten).clamp(1.08, 4.0);
                out.zoom_factor *= z_mul;
                out.shake_offset_norm.0 += sx;
                out.shake_offset_norm.1 += sy;
                if !fx.main_clip_only {
                    out.post_zoom_factor *= z_mul;
                    out.post_shake_offset_norm.0 += sx;
                    out.post_shake_offset_norm.1 += sy;
                }
            }
            EffectKind::Bounce => {
                let amp = (0.08 * inten).min(0.48);
                let freq = (1.0 + 0.22 * (inten - 1.0).max(0.0)).min(6.0);
                let by = -(time_secs as f32 * 8.0 * freq).sin().abs() * amp;
                let z_mul = (1.06 + 0.06 * inten).clamp(1.06, 3.5);
                out.zoom_factor *= z_mul;
                out.shake_offset_norm.1 += by;
                if !fx.main_clip_only {
                    out.post_zoom_factor *= z_mul;
                    out.post_shake_offset_norm.1 += by;
                }
            }
            EffectKind::Vignette => {
                out.vignette_alpha = (out.vignette_alpha + 0.45 * inten).clamp(0.0, 0.98);
                out.vignette_post_composite |= !fx.main_clip_only;
            }
            EffectKind::Grayscale => {
                let amt = inten.clamp(0.0, 100.0);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::Grayscale(amt),
                    region: fx.region,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::Invert => {
                out.invert = !out.invert;
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::Invert,
                    region: fx.region,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::Blur => {
                let r = (6.0 * inten).round().clamp(1.0, 1000.0) as u32;
                out.blur_radius = out.blur_radius.max(r);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::Blur(r),
                    region: fx.region,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::RgbSplit => {
                let s = (10.0 * inten).round().clamp(1.0, 4000.0) as i32;
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::RgbSplit(s),
                    region: fx.region,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::ColorShift => {
                let temp = (fx.color_temp * inten).clamp(-5.0, 5.0);
                let hue = fx.hue_deg * inten;
                let tint = (fx.tint_strength * inten).clamp(0.0, 1.0);
                if temp.abs() > 0.01 || hue.abs() > 0.5 || tint > 0.01 {
                    out.pixel_ops.push(PixelEffectOp {
                        kind: PixelEffectOpKind::ColorShift {
                            temp,
                            hue_deg: hue,
                            tint_color: fx.color,
                            tint_strength: tint,
                        },
                        region: fx.region,
                        post_composite: !fx.main_clip_only,
                    });
                }
            }
            EffectKind::Pixelate => {
                let blk = (12.0 * inten).round().clamp(2.0, 2048.0) as u32;
                out.pixelate_block = out.pixelate_block.max(blk);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::Pixelate(blk),
                    region: fx.region,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::FilmGrain => {
                let g = (0.28 * inten).clamp(0.01, 10.0);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::FilmGrain(g),
                    region: fx.region,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::Nightmare => {
                let ns = inten.clamp(0.01, 100.0);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::Nightmare(ns),
                    region: None,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::Heaven => {
                let hs = inten.clamp(0.01, 100.0);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::Heaven(hs),
                    region: None,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::LostMedia => {
                let ls = inten.clamp(0.01, 100.0);
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::LostMedia {
                        strength: ls,
                        scanlines: fx.lost_media_scanlines,
                        tracking_bar: fx.lost_media_tracking_bar,
                        bottom_bar: fx.lost_media_bottom_bar,
                        glitch_lines: fx.lost_media_glitch_lines,
                        noise: fx.lost_media_noise,
                    },
                    region: None,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::Phonk => {
                let ps = inten.clamp(0.01, 100.0);
                let bs = fx.phonk_bump_strength.clamp(0.0, 10.0);
                let fs = fx.phonk_flash_strength.clamp(0.0, 10.0);
                let bps = (fx.phonk_bpm.clamp(10.0, 1000.0) as f64) / 60.0;
                let elapsed = (time_secs - fx.start_secs).max(0.0);
                let pulse_mode = fx.effective_phonk_pulse_mode();
                let beat_hit = if pulse_mode == PhonkPulseMode::Off {
                    0.0
                } else if let Some(custom_beats) = &fx.phonk_custom_beats {
                    BeatEnvelope::sample_from_beat_times(custom_beats, time_secs)
                } else {
                    match pulse_mode {
                        PhonkPulseMode::Off => 0.0,
                        PhonkPulseMode::Fixed130Bpm => {
                            let beat_phase = ((elapsed * bps) % 1.0) as f32;
                            (-beat_phase * 7.5).exp()
                        }
                        PhonkPulseMode::AudioBeatSync => beats
                            .map(|b| b.sample_at(time_secs))
                            .unwrap_or_else(|| {
                                let beat_phase = ((elapsed * bps) % 1.0) as f32;
                                (-beat_phase * 7.5).exp()
                            }),
                    }
                };
                let pulse_on = pulse_mode != PhonkPulseMode::Off && bs > 0.001;
                let (flash_on, flash_hit) = if fx.phonk_color_flash && fs > 0.001 {
                    match fx.phonk_flash_mode {
                        PhonkFlashMode::FollowBeat => {
                            if pulse_mode != PhonkPulseMode::Off {
                                (true, beat_hit)
                            } else {
                                (false, 0.0)
                            }
                        }
                        PhonkFlashMode::Bpm => {
                            let f_bps = (fx.phonk_flash_bpm.clamp(10.0, 1000.0) as f64) / 60.0;
                            let f_phase = ((elapsed * f_bps) % 1.0) as f32;
                            (true, (-f_phase * 7.5).exp())
                        }
                    }
                } else {
                    (false, 0.0)
                };
                if pulse_on && beat_hit > 0.02 {
                    let punch_zoom = 1.0 + (0.075 * beat_hit * bs).clamp(0.0, 1.5);
                    out.zoom_factor = (out.zoom_factor * punch_zoom).clamp(1.0, 12.0);
                    if !fx.main_clip_only {
                        out.post_zoom_factor = (out.post_zoom_factor * punch_zoom).clamp(1.0, 12.0);
                    }
                }
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::Phonk {
                        strength: ps,
                        bump_strength: bs,
                        flash_strength: fs,
                        tint_color: fx.color,
                        beat_hit,
                        flash_hit,
                        pulse: pulse_on,
                        rgb_split: fx.phonk_rgb_split,
                        grain: fx.phonk_grain,
                        color_flash: flash_on,
                    },
                    region: None,
                    post_composite: !fx.main_clip_only,
                });
            }
            EffectKind::Tuff => {
                let ts = inten.clamp(0.01, 100.0);
                let elapsed = (time_secs - fx.start_secs).max(0.0) as f32;
                // Dramatic hard-edit entry impact punch (~0.24s crisp decay)
                let impact = (-elapsed * 13.5).exp();
                if impact > 0.03 {
                    let punch_zoom = 1.0 + 0.075 * impact * ts.sqrt().clamp(0.3, 2.5);
                    out.zoom_factor = (out.zoom_factor * punch_zoom).clamp(1.0, 12.0);
                    if !fx.main_clip_only {
                        out.post_zoom_factor = (out.post_zoom_factor * punch_zoom).clamp(1.0, 12.0);
                    }
                }
                out.pixel_ops.push(PixelEffectOp {
                    kind: PixelEffectOpKind::Tuff {
                        strength: ts,
                        tint_color: fx.color,
                        impact,
                        color_shift: fx.tuff_color_shift,
                        color_shift_strength: fx.tuff_color_shift_strength.clamp(0.0, 10.0),
                    },
                    region: None,
                    post_composite: !fx.main_clip_only,
                });
            }
        }
    }
    out
}

fn box_blur_rgba(src: &[u8], width: usize, height: usize, radius: i32, passes: usize) -> Vec<u8> {
    let expected = width * height * 4;
    let mut buf = src[..expected].to_vec();
    let max_safe = ((width.min(height) / 3).max(1)).min(160) as i32;
    let r = radius.clamp(1, max_safe);
    let win = (2 * r + 1) as u32;
    let mut tmp = vec![0u8; expected];
    let wi = width as i32;
    let hi = height as i32;

    for _ in 0..passes.max(1) {
        for y in 0..height {
            let row = y * width * 4;
            let (mut sr, mut sg, mut sb) = (0u32, 0u32, 0u32);
            for dx in -r..=r {
                let sx = dx.clamp(0, wi - 1) as usize;
                let o = row + sx * 4;
                sr += buf[o] as u32;
                sg += buf[o + 1] as u32;
                sb += buf[o + 2] as u32;
            }
            for x in 0..width {
                let o = row + x * 4;
                tmp[o] = (sr / win) as u8;
                tmp[o + 1] = (sg / win) as u8;
                tmp[o + 2] = (sb / win) as u8;
                tmp[o + 3] = buf[o + 3];
                let old_x = (x as i32 - r).clamp(0, wi - 1) as usize;
                let new_x = (x as i32 + r + 1).clamp(0, wi - 1) as usize;
                let oo = row + old_x * 4;
                let no = row + new_x * 4;
                sr = sr + buf[no] as u32 - buf[oo] as u32;
                sg = sg + buf[no + 1] as u32 - buf[oo + 1] as u32;
                sb = sb + buf[no + 2] as u32 - buf[oo + 2] as u32;
            }
        }
        // Cache-friendly row-major vertical box blur pass (sequential scanline access)
        let mut col_r = vec![0u32; width];
        let mut col_g = vec![0u32; width];
        let mut col_b = vec![0u32; width];
        for dy in -r..=r {
            let sy = dy.clamp(0, hi - 1) as usize;
            let row = sy * width * 4;
            for x in 0..width {
                let o = row + x * 4;
                col_r[x] += tmp[o] as u32;
                col_g[x] += tmp[o + 1] as u32;
                col_b[x] += tmp[o + 2] as u32;
            }
        }
        for y in 0..height {
            let row = y * width * 4;
            let old_row = (y as i32 - r).clamp(0, hi - 1) as usize * width * 4;
            let new_row = (y as i32 + r + 1).clamp(0, hi - 1) as usize * width * 4;
            for x in 0..width {
                let o = row + x * 4;
                buf[o] = (col_r[x] / win) as u8;
                buf[o + 1] = (col_g[x] / win) as u8;
                buf[o + 2] = (col_b[x] / win) as u8;
                buf[o + 3] = tmp[o + 3];
                let oo = old_row + x * 4;
                let no = new_row + x * 4;
                col_r[x] = col_r[x] + tmp[no] as u32 - tmp[oo] as u32;
                col_g[x] = col_g[x] + tmp[no + 1] as u32 - tmp[oo + 1] as u32;
                col_b[x] = col_b[x] + tmp[no + 2] as u32 - tmp[oo + 2] as u32;
            }
        }
    }
    buf
}

fn apply_single_pixel_op(
    buf: &mut [u8],
    width: usize,
    height: usize,
    op: &PixelEffectOp,
    frame_seed: u32,
) {
    let expected = width * height * 4;
    let before = op.region.map(|_| buf[..expected].to_vec());

    match op.kind {
        PixelEffectOpKind::Grayscale(raw_amt) => {
            let amt = raw_amt.clamp(0.0, 1.0);
            let inv = 1.0 - amt;
            let contrast = if raw_amt > 1.0 {
                (1.0 + (raw_amt - 1.0) * 0.55).min(25.0)
            } else {
                1.0
            };
            for px in buf.chunks_exact_mut(4) {
                let r = px[0] as f32;
                let g = px[1] as f32;
                let b = px[2] as f32;
                let mut luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                if contrast > 1.001 {
                    luma = ((luma - 127.5) * contrast + 127.5).clamp(0.0, 255.0);
                }
                px[0] = (r * inv + luma * amt).round().clamp(0.0, 255.0) as u8;
                px[1] = (g * inv + luma * amt).round().clamp(0.0, 255.0) as u8;
                px[2] = (b * inv + luma * amt).round().clamp(0.0, 255.0) as u8;
            }
        }
        PixelEffectOpKind::Invert => {
            for px in buf.chunks_exact_mut(4) {
                px[0] = 255 - px[0];
                px[1] = 255 - px[1];
                px[2] = 255 - px[2];
            }
        }
        PixelEffectOpKind::RgbSplit(px_shift) => {
            let width_scale = (width as f32 / 640.0).clamp(0.5, 4.0);
            let max_shift = ((width / 2).saturating_sub(1) as f32).max(2.0);
            let shift = ((px_shift as f32) * width_scale)
                .round()
                .clamp(2.0, max_shift) as i32;
            let vshift = (shift / 2).max(1);
            let src = buf.to_vec();
            let wi = width as i32;
            let hi = height as i32;
            for y in 0..height {
                let yi = y as i32;
                let ry = (yi - vshift).clamp(0, hi - 1) as usize;
                let by = (yi + vshift).clamp(0, hi - 1) as usize;
                let row_out = y * width * 4;
                let row_r = ry * width * 4;
                let row_b = by * width * 4;
                for x in 0..width {
                    let xi = x as i32;
                    let rx = (xi - shift).clamp(0, wi - 1) as usize;
                    let bx = (xi + shift).clamp(0, wi - 1) as usize;
                    let o = row_out + x * 4;
                    buf[o] = src[row_r + rx * 4];
                    buf[o + 2] = src[row_b + bx * 4 + 2];
                }
            }
        }
        PixelEffectOpKind::Blur(radius) => {
            let width_scale = (width as f32 / 640.0).clamp(0.5, 4.0);
            let raw_r = ((radius as f32) * width_scale).round().max(1.0) as i32;
            let max_safe = ((width.min(height) / 3).max(1)).min(160) as i32;
            let passes = if raw_r > max_safe {
                (2 + (raw_r / max_safe).min(6)) as usize
            } else {
                2
            };
            let blurred = box_blur_rgba(buf, width, height, raw_r, passes);
            buf.copy_from_slice(&blurred);
        }
        PixelEffectOpKind::ColorShift {
            temp,
            hue_deg,
            tint_color,
            tint_strength,
        } => {
            let temp = temp.clamp(-5.0, 5.0);
            let rad = hue_deg.to_radians();
            let cos_h = rad.cos();
            let sin_h = rad.sin();
            let use_hue = hue_deg.abs() > 0.5;
            let t_amt = tint_strength.clamp(0.0, 1.0);
            let t_inv = 1.0 - t_amt;
            let tr = tint_color[0] as f32;
            let tg = tint_color[1] as f32;
            let tb = tint_color[2] as f32;
            for px in buf.chunks_exact_mut(4) {
                let mut r = px[0] as f32;
                let mut g = px[1] as f32;
                let mut b = px[2] as f32;
                if temp.abs() > 0.01 {
                    r += temp * 42.0;
                    g += temp * 10.0;
                    b -= temp * 42.0;
                }
                if use_hue {
                    let nr = r * (0.213 + cos_h * 0.787 - sin_h * 0.213)
                        + g * (0.715 - cos_h * 0.715 - sin_h * 0.715)
                        + b * (0.072 - cos_h * 0.072 + sin_h * 0.928);
                    let ng = r * (0.213 - cos_h * 0.213 + sin_h * 0.143)
                        + g * (0.715 + cos_h * 0.285 + sin_h * 0.140)
                        + b * (0.072 - cos_h * 0.072 - sin_h * 0.283);
                    let nb = r * (0.213 - cos_h * 0.213 - sin_h * 0.787)
                        + g * (0.715 - cos_h * 0.715 + sin_h * 0.715)
                        + b * (0.072 + cos_h * 0.928 + sin_h * 0.072);
                    r = nr;
                    g = ng;
                    b = nb;
                }
                if t_amt > 0.01 {
                    r = r * t_inv + tr * t_amt;
                    g = g * t_inv + tg * t_amt;
                    b = b * t_inv + tb * t_amt;
                }
                px[0] = r.round().clamp(0.0, 255.0) as u8;
                px[1] = g.round().clamp(0.0, 255.0) as u8;
                px[2] = b.round().clamp(0.0, 255.0) as u8;
            }
        }
        PixelEffectOpKind::Pixelate(block) => {
            let blk = (block as usize).clamp(2, width.max(height).max(2));
            let mut by = 0;
            while by < height {
                let y_end = (by + blk).min(height);
                let mut bx = 0;
                while bx < width {
                    let x_end = (bx + blk).min(width);
                    let (mut sr, mut sg, mut sb, mut cnt) = (0u64, 0u64, 0u64, 0u64);
                    for y in by..y_end {
                        let row = y * width * 4;
                        for x in bx..x_end {
                            let o = row + x * 4;
                            sr += buf[o] as u64;
                            sg += buf[o + 1] as u64;
                            sb += buf[o + 2] as u64;
                            cnt += 1;
                        }
                    }
                    let ar = (sr / cnt.max(1)) as u8;
                    let ag = (sg / cnt.max(1)) as u8;
                    let ab = (sb / cnt.max(1)) as u8;
                    for y in by..y_end {
                        let row = y * width * 4;
                        for x in bx..x_end {
                            let o = row + x * 4;
                            buf[o] = ar;
                            buf[o + 1] = ag;
                            buf[o + 2] = ab;
                        }
                    }
                    bx += blk;
                }
                by += blk;
            }
        }
        PixelEffectOpKind::FilmGrain(amount) => {
            let amp = (amount * 70.0).clamp(1.0, 255.0);
            let mut rng = frame_seed.wrapping_mul(747796405).wrapping_add(2891336453);
            for px in buf.chunks_exact_mut(4) {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                let n = (((rng >> 24) as f32 / 127.5) - 1.0) * amp;
                px[0] = (px[0] as f32 + n).round().clamp(0.0, 255.0) as u8;
                px[1] = (px[1] as f32 + n).round().clamp(0.0, 255.0) as u8;
                px[2] = (px[2] as f32 + n).round().clamp(0.0, 255.0) as u8;
            }
        }
        PixelEffectOpKind::Nightmare(ns) => {
            // Unhinged cursed blood-red/black horror: violent tearing, inverted contrast crush,
            // heavy chromatic split, scanline burn, and jagged static (scales past 300% -> 10000%).
            let ns = ns.clamp(0.01, 100.0);
            let max_shift = ((width / 2).saturating_sub(1)).max(2) as f32;
            let shift = (16.0 * ns).round().clamp(2.0, max_shift) as i32;
            let src = buf.to_vec();
            let wi = width as i32;
            let mut rng = frame_seed.wrapping_mul(2246822519).wrapping_add(3266489917);
            let phase = (frame_seed % 11) as usize;
            let band_h = (11.0 / (1.0 + 0.12 * (ns - 1.0).max(0.0)))
                .round()
                .clamp(2.0, 11.0) as usize;
            let noise_scale = (30.0 * ns).min(255.0);
            let r_contrast = (2.35 + 0.85 * ns).min(40.0);
            let g_contrast = (1.85 + 0.65 * ns).min(30.0);
            let b_contrast = (1.95 + 0.65 * ns).min(30.0);
            let scan_dark = (0.68 - 0.05 * (ns - 1.0).max(0.0)).clamp(0.20, 0.88);
            for y in 0..height {
                let row = y * width * 4;
                let band = (y + phase * 7) / band_h;
                let tear = match band % 4 {
                    0 => shift,
                    1 => -shift,
                    2 => shift / 2,
                    _ => -(shift * 3 / 4),
                };
                let scan_mul = if y % 3 == 0 { scan_dark } else { 1.08 };
                for x in 0..width {
                    let o = row + x * 4;
                    let rx = (x as i32 - tear).clamp(0, wi - 1) as usize;
                    let gx = (x as i32 + tear / 3).clamp(0, wi - 1) as usize;
                    let bx = (x as i32 + tear).clamp(0, wi - 1) as usize;
                    let ir = (255 - src[row + rx * 4]) as f32;
                    let ig = (255 - src[row + gx * 4 + 1]) as f32;
                    let ib = (255 - src[row + bx * 4 + 2]) as f32;
                    rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                    let g = (((rng >> 24) as f32 / 127.5) - 1.0) * noise_scale;
                    let r_out = (((ir - 72.0) * r_contrast + 185.0 + g) * scan_mul)
                        .clamp(0.0, 255.0) as u8;
                    let g_out = (((ig - 148.0) * g_contrast + 28.0 + g * 0.35) * scan_mul)
                        .clamp(0.0, 255.0) as u8;
                    let b_out = (((ib - 152.0) * b_contrast + 24.0 + g * 0.4) * scan_mul)
                        .clamp(0.0, 255.0) as u8;
                    buf[o] = r_out;
                    buf[o + 1] = g_out;
                    buf[o + 2] = b_out;
                }
            }
        }
        PixelEffectOpKind::Heaven(hs) => {
            // Radiant angelic bloom: soft glowing blur screen-blended with warm gold/white lift
            // and gentle ethereal shimmer — scales smoothly past 300% all the way to blinding supernova!
            let hs = hs.clamp(0.01, 100.0);
            let width_scale = (width as f32 / 640.0).clamp(0.5, 4.0);
            let rad = ((7.0 * hs).clamp(2.0, 160.0) * width_scale).round() as i32;
            let passes = if hs > 6.0 { 4 } else if hs > 2.5 { 3 } else { 2 };
            let bloom = box_blur_rgba(buf, width, height, rad, passes);
            let shimmer = 1.0 + 0.04 * (frame_seed as f32 * 0.14).sin();
            let blend_amt = (0.58 * hs).clamp(0.05, 1.0);
            let glow_boost = (1.0 + 0.18 * (hs - 1.0).max(0.0)).min(4.0);
            let exposure_gain = (1.0 + 0.20 * (hs - 1.0).max(0.0)).min(8.0);
            let lift_r = (36.0 * hs * shimmer).min(255.0);
            let lift_g = (32.0 * hs * shimmer).min(252.0);
            let lift_b = (20.0 * hs * shimmer).min(242.0);
            for (px, bpx) in buf.chunks_exact_mut(4).zip(bloom.chunks_exact(4)) {
                let r = px[0] as f32 / 255.0;
                let g = px[1] as f32 / 255.0;
                let b = px[2] as f32 / 255.0;
                let br = (bpx[0] as f32 / 255.0 * 1.18 * glow_boost).min(1.0);
                let bg = (bpx[1] as f32 / 255.0 * 1.15 * glow_boost).min(1.0);
                let bb = (bpx[2] as f32 / 255.0 * 1.08 * glow_boost).min(1.0);
                // Screen blend with dreamy bloom + warm golden-white angelic radiance
                let sr = 1.0 - (1.0 - r) * (1.0 - br * blend_amt);
                let sg = 1.0 - (1.0 - g) * (1.0 - bg * blend_amt);
                let sb = 1.0 - (1.0 - b) * (1.0 - bb * blend_amt);
                px[0] = (sr * 255.0 * exposure_gain + lift_r).clamp(0.0, 255.0) as u8;
                px[1] = (sg * 255.0 * exposure_gain + lift_g).clamp(0.0, 255.0) as u8;
                px[2] = (sb * 255.0 * exposure_gain + lift_b).clamp(0.0, 255.0) as u8;
            }
        }
        PixelEffectOpKind::LostMedia {
            strength,
            scanlines,
            tracking_bar,
            bottom_bar,
            glitch_lines,
            noise,
        } => {
            // Authentic VHS / degraded archival tape with independently toggleable components:
            // - Base: color-under chroma bleed, soft horizontal smear, faded desaturated warm tint & lifted blacks
            // - `tracking_bar`: rolling horizontal tracking tear/line scrolling down the screen
            // - `bottom_bar`: bottom VHS head-switching skew & static noise bar
            // - `glitch_lines`: random flashing horizontal white/black tape dropout streaks + subtle top flagging/wobble
            // - `noise`: independent luminance snow + multicolored VHS chroma noise speckles
            // - `scanlines`: CRT / interlace horizontal scanlines
            let ls = strength.clamp(0.01, 100.0);
            let blur_r = (1.5 * ls).round().clamp(1.0, 60.0) as i32;
            let blurred = box_blur_rgba(buf, width, height, blur_r, 1);
            let wi = width as i32;
            let max_cshift = ((width / 2).saturating_sub(1)).max(2) as f32;
            let chroma_shift = (3.0 * ls).round().clamp(1.0, max_cshift) as i32;
            let tear_y = ((frame_seed as usize * 13) % height.max(1)) as isize;
            let tear_half = (5.0 + 2.0 * (ls - 1.0).max(0.0))
                .round()
                .clamp(5.0, (height / 3).max(5) as f32) as isize;
            let mut rng = frame_seed.wrapping_mul(1103515245).wrapping_add(12345);
            let snow_amp = (26.0 * ls).clamp(4.0, 255.0);
            let chroma_noise_amp = (34.0 * ls).clamp(6.0, 255.0);
            let scan_dark = (0.80 - 0.06 * (ls - 1.0).max(0.0)).clamp(0.25, 0.95);
            let jitter_mult = (3.0 * ls.sqrt()).round().clamp(2.0, 48.0) as i32;
            let head_switch_h = ((height as f32 * 0.045).round() as usize).clamp(3, (height / 4).max(3));
            let flag_h = ((height as f32 * 0.05).round() as usize).clamp(3, (height / 5).max(3));

            for y in 0..height {
                let row = y * width * 4;
                let mut line_shift: i32 = 0;
                let mut in_head_switch = false;
                let dist_tear = (y as isize - tear_y).abs();

                if bottom_bar && y + head_switch_h >= height {
                    // 1) Bottom head-switching skew & static bar (classic un-overscanned VHS capture)
                    in_head_switch = true;
                    let depth = (y + head_switch_h - height + 1) as i32;
                    line_shift += depth * (4 + (ls * 2.0).round() as i32).min(24)
                        * if (y + frame_seed as usize) % 2 == 0 { 1 } else { -1 };
                }
                if glitch_lines {
                    // 2) Top-edge VHS flagging pull + subtle timebase horizontal line wobble
                    if y < flag_h {
                        let t_flag = (flag_h - y) as f32 / flag_h as f32;
                        let flag_pull = (t_flag * t_flag * (6.0 * ls.sqrt()).min(36.0)).round() as i32;
                        line_shift += flag_pull;
                    }
                    let tb = ((y as f32 * 0.19 + frame_seed as f32 * 0.7).sin()
                        * (1.5 * ls.sqrt()).min(14.0))
                    .round() as i32;
                    line_shift += tb;
                }
                if tracking_bar && dist_tear < tear_half {
                    // 3) Rolling tracking error line/bar scrolling down the screen
                    line_shift += ((tear_half - dist_tear) as i32)
                        * (if y % 2 == 0 { jitter_mult } else { -jitter_mult });
                }

                let scan = if scanlines && y % 3 == 0 {
                    scan_dark
                } else {
                    1.0
                };

                for x in 0..width {
                    let o = row + x * 4;
                    let sx = (x as i32 + line_shift).clamp(0, wi - 1) as usize;
                    let rx = (sx as i32 - chroma_shift).clamp(0, wi - 1) as usize;
                    let bx = (sx as i32 + chroma_shift).clamp(0, wi - 1) as usize;
                    // Color-under chroma bleed
                    let r = blurred[row + rx * 4] as f32;
                    let g = blurred[row + sx * 4 + 1] as f32;
                    let b = blurred[row + bx * 4 + 2] as f32;
                    let luma = 0.299 * r + 0.587 * g + 0.114 * b;
                    let sat = (0.58 / ls.sqrt().max(0.5)).clamp(0.05, 0.85);
                    let mut nr = luma + (r - luma) * sat + 14.0;
                    let mut ng = luma + (g - luma) * sat + 10.0;
                    let mut nb = luma + (b - luma) * sat - 4.0;

                    rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                    if noise {
                        let luma_n = (((rng >> 24) as f32 / 127.5) - 1.0) * snow_amp;
                        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                        let cr_n = (((rng >> 24) as f32 / 127.5) - 1.0) * chroma_noise_amp * 0.45;
                        let cb_n = ((((rng >> 16) & 0xFF) as f32 / 127.5) - 1.0) * chroma_noise_amp * 0.45;
                        nr += luma_n + cr_n;
                        ng += luma_n - (cr_n + cb_n) * 0.25;
                        nb += luma_n + cb_n;
                    }
                    if in_head_switch {
                        let hs_n = ((((rng >> 16) & 0xFF) as f32 / 127.5) - 1.0) * (75.0 * ls.sqrt()).min(220.0);
                        nr += hs_n;
                        ng += hs_n;
                        nb += hs_n;
                    }
                    if tracking_bar && dist_tear < (tear_half / 2).max(2) && ((rng >> 16) & 7) == 0 {
                        let spark = (95.0 * ls.sqrt()).min(255.0);
                        nr += spark;
                        ng += spark;
                        nb += spark;
                    }
                    buf[o] = (nr * scan).clamp(0.0, 255.0) as u8;
                    buf[o + 1] = (ng * scan).clamp(0.0, 255.0) as u8;
                    buf[o + 2] = (nb * scan).clamp(0.0, 255.0) as u8;
                }
            }

            // 4) Random horizontal VHS tape dropout / glitch lines (bright white & dark black oxide flakes)
            if glitch_lines && width >= 16 && height >= 8 {
                let mut drng = frame_seed.wrapping_mul(2654435761).wrapping_add(97);
                let n_dropouts = (6.0 * ls.sqrt()).round().clamp(3.0, 64.0) as usize;
                for _ in 0..n_dropouts {
                    drng = drng.wrapping_mul(1664525).wrapping_add(1013904223);
                    let dy = ((drng >> 16) as usize) % height;
                    drng = drng.wrapping_mul(1664525).wrapping_add(1013904223);
                    let dx0 = ((drng >> 16) as usize) % width;
                    drng = drng.wrapping_mul(1664525).wrapping_add(1013904223);
                    let max_len = ((width as f32 * 0.28).max(10.0) * ls.sqrt().min(2.5)) as usize;
                    let dlen = (8 + ((drng >> 16) as usize) % max_len.max(8)).min(width - dx0);
                    let is_white = (drng & 3) != 0; // ~75% bright white dropouts, ~25% dark black dropouts
                    let thick = if (drng & 7) == 0 { 2 } else { 1 };
                    for ty in 0..thick {
                        let yy = (dy + ty).min(height - 1);
                        let row = yy * width * 4;
                        for k in 0..dlen {
                            // Comet tail fade along the dropout streak
                            let fade = 1.0 - (k as f32 / dlen.max(1) as f32) * 0.72;
                            let o = row + (dx0 + k) * 4;
                            let target = if is_white { 248.0 } else { 8.0 };
                            buf[o] = (buf[o] as f32 * (1.0 - fade) + target * fade).clamp(0.0, 255.0) as u8;
                            buf[o + 1] = (buf[o + 1] as f32 * (1.0 - fade) + target * fade).clamp(0.0, 255.0) as u8;
                            buf[o + 2] = (buf[o + 2] as f32 * (1.0 - fade) + target * fade).clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            }
        }
        PixelEffectOpKind::Phonk {
            strength,
            bump_strength,
            flash_strength,
            tint_color,
            beat_hit,
            flash_hit,
            pulse,
            rgb_split,
            grain,
            color_flash,
        } => {
            // Drift Phonk / Brazilian Phonk edit look:
            // - Optional pulsing RGB chromatic aberration split (widens on the beat!)
            // - Crushed deep shadows + aggressive high-contrast neon purple/magenta/custom grade
            // - Optional toggleable beat/BPM-synced Color Flash + smooth dark radial vignette + gritty grain
            let ps = strength.clamp(0.01, 100.0);
            let bs = bump_strength.clamp(0.0, 10.0);
            let fs = flash_strength.clamp(0.0, 10.0);
            let src = buf[..width * height * 4].to_vec();
            let wi = width as i32;
            let hi = height as i32;
            let max_shift = ((width / 2).saturating_sub(1)).max(2) as f32;
            let (shift, vshift) = if rgb_split {
                let base_shift = 4.0 * ps;
                let pulse_shift = if pulse { beat_hit * 10.0 * bs } else { 0.0 };
                let s = (base_shift + pulse_shift).round().clamp(1.0, max_shift) as i32;
                (s, (s / 3).max(1))
            } else {
                (0, 0)
            };
            let contrast = (1.42 + 0.36 * ps).clamp(1.05, 8.0);
            let flash_alpha = if color_flash && flash_hit > 0.005 {
                (0.24 * flash_hit * fs).clamp(0.0, 0.92)
            } else {
                0.0
            };
            let tr = tint_color[0] as f32 / 255.0;
            let tg = tint_color[1] as f32 / 255.0;
            let tb = tint_color[2] as f32 / 255.0;
            let tint_amt = (0.34 + 0.16 * (ps - 1.0).max(0.0)).clamp(0.10, 0.85);
            let grain_amp = if grain { (22.0 * ps.sqrt()).clamp(4.0, 95.0) } else { 0.0 };
            let vig_strength = if grain { (0.48 + 0.10 * (ps - 1.0).max(0.0)).clamp(0.15, 0.85) } else { 0.22 };
            let cx = (width as f32 - 1.0).max(1.0) * 0.5;
            let cy = (height as f32 - 1.0).max(1.0) * 0.5;
            let mut rng = frame_seed.wrapping_mul(2246822519).wrapping_add(3266489917);

            for y in 0..height {
                let row = y * width * 4;
                let ry = (y as i32 - vshift).clamp(0, hi - 1) as usize * width * 4;
                let by = (y as i32 + vshift).clamp(0, hi - 1) as usize * width * 4;
                let dy = (y as f32 - cy) / cy.max(1.0);
                for x in 0..width {
                    let o = row + x * 4;
                    let rx = (x as i32 - shift).clamp(0, wi - 1) as usize;
                    let bx = (x as i32 + shift).clamp(0, wi - 1) as usize;
                    let r0 = src[ry + rx * 4] as f32;
                    let g0 = src[row + x * 4 + 1] as f32;
                    let b0 = src[by + bx * 4 + 2] as f32;

                    // Crush blacks & punch highlights with S-curve contrast
                    let luma = (0.299 * r0 + 0.587 * g0 + 0.114 * b0) / 255.0;
                    let mut nr = (r0 - 118.0) * contrast + 110.0;
                    let mut ng = (g0 - 126.0) * (contrast * 0.96) + 98.0;
                    let mut nb = (b0 - 114.0) * contrast + 122.0;

                    // Drift-phonk tint: deep purple/custom shadow-midtone wash + neon highlight pop
                    let hi_w = (luma * luma * 0.75 + 0.25) * tint_amt;
                    nr = nr * (1.0 - hi_w) + (luma * 255.0 * tr * 1.45 + tr * 38.0) * hi_w;
                    ng = ng * (1.0 - hi_w) + (luma * 255.0 * tg * 1.15 + tg * 14.0) * hi_w;
                    nb = nb * (1.0 - hi_w) + (luma * 255.0 * tb * 1.50 + tb * 44.0) * hi_w;

                    // Smooth radial dark vignette
                    let dx = (x as f32 - cx) / cx.max(1.0);
                    let dist2 = (dx * dx + dy * dy).min(2.0);
                    let vig = (1.0 - vig_strength * (dist2 * 0.48)).clamp(0.18, 1.0);
                    nr *= vig;
                    ng *= vig;
                    nb *= vig;

                    if grain {
                        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                        let gn = (((rng >> 24) as f32 / 127.5) - 1.0) * grain_amp;
                        nr += gn;
                        ng += gn * 0.85;
                        nb += gn * 1.1;
                    }

                    // Optional beat-synced Color Flash matching FFmpeg export drawbox
                    if flash_alpha > 0.002 {
                        nr = nr * (1.0 - flash_alpha) + (tint_color[0] as f32) * flash_alpha;
                        ng = ng * (1.0 - flash_alpha) + (tint_color[1] as f32) * flash_alpha;
                        nb = nb * (1.0 - flash_alpha) + (tint_color[2] as f32) * flash_alpha;
                    }

                    buf[o] = nr.clamp(0.0, 255.0) as u8;
                    buf[o + 1] = ng.clamp(0.0, 255.0) as u8;
                    buf[o + 2] = nb.clamp(0.0, 255.0) as u8;
                }
            }
        }
        PixelEffectOpKind::Tuff {
            strength,
            tint_color,
            impact,
            color_shift,
            color_shift_strength,
        } => {
            // Ultra-hard "Tuff" / skull-edit look:
            // - Razor-sharp unsharp-mask local clarity pop
            // - Bleach-bypass desaturated cold steel-silver / crushed pitch-black contrast
            // - Optional dedicated Color Shifter with its own strength bar
            // - Dramatic cold impact flash on entry + crisp dark cinematic radial vignette
            let ts = strength.clamp(0.01, 100.0);
            let src = buf[..width * height * 4].to_vec();
            let blur_r = (2.0 * ts.sqrt()).round().clamp(1.0, 12.0) as i32;
            let blurred = box_blur_rgba(&src, width, height, blur_r, 1);
            let sharp_amt = (1.35 + 0.65 * (ts - 1.0).max(0.0)).clamp(0.25, 6.0);
            let contrast = (1.58 + 0.42 * (ts - 1.0).max(0.0)).clamp(1.08, 8.0);
            let sat = (0.34 / ts.sqrt().max(0.6)).clamp(0.04, 0.72);
            let tr = tint_color[0] as f32 / 255.0;
            let tg = tint_color[1] as f32 / 255.0;
            let tb = tint_color[2] as f32 / 255.0;
            let cs_str = if color_shift {
                color_shift_strength.clamp(0.0, 10.0)
            } else {
                0.0
            };
            let flash_add = impact * 68.0 * ts.sqrt().min(2.5);
            let vig_strength = (0.52 + 0.10 * (ts - 1.0).max(0.0)).clamp(0.18, 0.88);
            let cx = (width as f32 - 1.0).max(1.0) * 0.5;
            let cy = (height as f32 - 1.0).max(1.0) * 0.5;

            for y in 0..height {
                let row = y * width * 4;
                let dy = (y as f32 - cy) / cy.max(1.0);
                for x in 0..width {
                    let o = row + x * 4;
                    let r0 = src[o] as f32;
                    let g0 = src[o + 1] as f32;
                    let b0 = src[o + 2] as f32;

                    // Local unsharp clarity pop
                    let r_sh = r0 + (r0 - blurred[o] as f32) * sharp_amt;
                    let g_sh = g0 + (g0 - blurred[o + 1] as f32) * sharp_amt;
                    let b_sh = b0 + (b0 - blurred[o + 2] as f32) * sharp_amt;

                    // Bleach-bypass desaturation + pitch-crushed shadows + blazing metallic highlights
                    let luma = 0.299 * r_sh + 0.587 * g_sh + 0.114 * b_sh;
                    let dr = luma + (r_sh - luma) * sat;
                    let dg = luma + (g_sh - luma) * sat;
                    let db = luma + (b_sh - luma) * sat;

                    let mut nr = (dr - 122.0) * contrast + 114.0 + flash_add;
                    let mut ng = (dg - 122.0) * contrast + 116.0 + flash_add;
                    let mut nb = (db - 120.0) * contrast + 122.0 + flash_add * 1.08;

                    if color_shift && cs_str > 0.005 {
                        // Dedicated Tuff Color Shifter driven independently by `color_shift_strength`
                        let l_norm = (luma / 255.0).clamp(0.0, 1.0);
                        let mix = (cs_str * 0.52).clamp(0.0, 0.94);
                        let gain = (1.15 + 0.35 * (cs_str - 1.0).max(0.0)).clamp(1.0, 2.6);
                        let target_r = (l_norm * 255.0 * tr * gain + tr * 32.0 * cs_str.min(2.0)).clamp(0.0, 255.0);
                        let target_g = (l_norm * 255.0 * tg * gain + tg * 32.0 * cs_str.min(2.0)).clamp(0.0, 255.0);
                        let target_b = (l_norm * 255.0 * tb * gain + tb * 32.0 * cs_str.min(2.0)).clamp(0.0, 255.0);
                        nr = nr * (1.0 - mix) + target_r * mix;
                        ng = ng * (1.0 - mix) + target_g * mix;
                        nb = nb * (1.0 - mix) + target_b * mix;
                    }

                    // Smooth dark radial vignette
                    let dx = (x as f32 - cx) / cx.max(1.0);
                    let dist2 = (dx * dx + dy * dy).min(2.0);
                    let vig = (1.0 - vig_strength * (dist2 * 0.45)).clamp(0.14, 1.0);
                    buf[o] = (nr * vig).clamp(0.0, 255.0) as u8;
                    buf[o + 1] = (ng * vig).clamp(0.0, 255.0) as u8;
                    buf[o + 2] = (nb * vig).clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    if let (Some([rx, ry, rw, rh]), Some(orig)) = (op.region, before) {
        let x0 = (rx.clamp(0.0, 1.0) * width as f32).floor() as usize;
        let y0 = (ry.clamp(0.0, 1.0) * height as f32).floor() as usize;
        let x1 = ((rx + rw).clamp(0.0, 1.0) * width as f32).ceil() as usize;
        let y1 = ((ry + rh).clamp(0.0, 1.0) * height as f32).ceil() as usize;
        for y in 0..height {
            let row = y * width * 4;
            let in_y = y >= y0 && y < y1;
            for x in 0..width {
                if !in_y || x < x0 || x >= x1 {
                    let o = row + x * 4;
                    buf[o..o + 4].copy_from_slice(&orig[o..o + 4]);
                }
            }
        }
    }
}

/// Apply live pixel effects to an RGBA preview frame. Each effect respects its OWN optional region mask.
pub fn apply_pixel_effects_preview(
    src_rgba: &[u8],
    width: usize,
    height: usize,
    fx: &EvaluatedEffectsPreview,
) -> Vec<u8> {
    let expected = width.saturating_mul(height).saturating_mul(4);
    if width == 0 || height == 0 || src_rgba.len() < expected || fx.pixel_ops.is_empty() {
        return src_rgba.to_vec();
    }
    let mut buf = src_rgba[..expected].to_vec();
    for op in &fx.pixel_ops {
        apply_single_pixel_op(&mut buf, width, height, op, fx.frame_seed);
    }
    buf
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FxCompileStage {
    /// Only effects with `main_clip_only == true` (applied to main video BEFORE overlays/text).
    PreCompositeOnly,
    /// Only effects with `main_clip_only == false` (applied AFTER overlays/text).
    PostCompositeOnly,
    /// All enabled effects (used for per-overlay item timelines).
    All,
}

/// Compile pre-composite `VideoEffect`s (`main_clip_only == true`) overlapping `[clip_start, clip_end]`
/// into FFmpeg video filters applied strictly to the main clip before overlays & text.
pub fn compile_effects_ffmpeg_filters(
    effects: &[VideoEffect],
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    out_w: u32,
    out_h: u32,
) -> Vec<String> {
    compile_effects_ffmpeg_filters_with_beats(
        effects,
        clip_start,
        clip_end,
        speed,
        out_w,
        out_h,
        &[],
    )
}

pub fn compile_effects_ffmpeg_filters_with_beats(
    effects: &[VideoEffect],
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    out_w: u32,
    out_h: u32,
    beat_times: &[f64],
) -> Vec<String> {
    compile_effects_ffmpeg_filters_tagged(
        effects,
        clip_start,
        clip_end,
        speed,
        out_w,
        out_h,
        "fx",
        FxCompileStage::PreCompositeOnly,
        beat_times,
    )
}

/// Compile ALL effects for an individual overlay stream (using unique `tag_prefix` so filter labels
/// never collide with main video).
pub fn compile_item_effects_ffmpeg_filters(
    effects: &[VideoEffect],
    item_start: f64,
    item_end: f64,
    speed: f64,
    out_w: u32,
    out_h: u32,
    tag_prefix: &str,
) -> Vec<String> {
    compile_effects_ffmpeg_filters_tagged(
        effects,
        item_start,
        item_end,
        speed,
        out_w,
        out_h,
        tag_prefix,
        FxCompileStage::All,
        &[],
    )
}

/// Collect active timeline audio sources for beat-sync analysis (main clip segments + external audio tracks + video-overlay audio).
#[allow(clippy::too_many_arguments)]
pub fn collect_timeline_beat_sources(
    segments: &[crate::media::ClipSegment],
    external_audios: &[crate::export::ExternalAudioConfig],
    overlays: &[crate::overlay::ImageOverlay],
    images_enabled: bool,
    mute_video_audio: bool,
    source_audio_volume: f32,
    trim_start_secs: f64,
    trim_end_secs: f64,
    total_duration_secs: f64,
) -> Vec<BeatAudioSource> {
    let mut sources = Vec::new();
    let dur = total_duration_secs.max(0.1);

    if !mute_video_audio && source_audio_volume > 0.001 {
        let spans = crate::media::sequence_spans(segments);
        for (idx, seg) in segments.iter().enumerate() {
            if seg.is_static_duration() {
                continue;
            }
            if let Some(track_idx) = seg.audio_track {
                if track_idx < seg.media.audio_tracks.len() {
                    let (_, tl_s, tl_e) = spans
                        .get(idx)
                        .copied()
                        .unwrap_or((idx, 0.0, seg.duration_secs()));
                    let (src_s, src_e) = seg.resolved_trim_bounds();
                    sources.push(BeatAudioSource {
                        path: seg.media.path.clone(),
                        audio_track: Some(track_idx),
                        source_start_secs: src_s,
                        source_end_secs: Some(src_e),
                        timeline_start_secs: tl_s,
                        timeline_end_secs: tl_e,
                        playback_speed: seg.effective_speed(),
                        volume: source_audio_volume,
                        loop_audio: false,
                    });
                }
            }
        }
    }

    for ext in external_audios {
        if !ext.enabled || ext.volume <= 0.001 {
            continue;
        }
        let (tl_s, tl_e) = ext.resolved_timeline_span(trim_start_secs, trim_end_secs, dur);
        if tl_e <= tl_s + 0.02 {
            continue;
        }
        sources.push(BeatAudioSource {
            path: ext.path.clone(),
            audio_track: None,
            source_start_secs: ext.offset_secs.max(0.0),
            source_end_secs: ext.source_end_secs,
            timeline_start_secs: tl_s,
            timeline_end_secs: tl_e,
            playback_speed: ext.playback_speed.clamp(0.05, 100.0),
            volume: ext.volume,
            loop_audio: ext.loop_audio,
        });
    }

    if images_enabled {
        let clip_e = if trim_end_secs > trim_start_secs {
            trim_end_secs
        } else {
            dur
        };
        for ov in overlays {
            if !ov.enabled || !ov.is_video || !ov.has_audio || !ov.audio_enabled || ov.audio_volume <= 0.001 {
                continue;
            }
            let tl_s = ov.start_secs.unwrap_or(trim_start_secs);
            let tl_e = ov.end_secs.unwrap_or(clip_e);
            if tl_e <= tl_s + 0.02 {
                continue;
            }
            sources.push(BeatAudioSource {
                path: ov.path.clone(),
                audio_track: None,
                source_start_secs: ov.source_start_secs.max(0.0),
                source_end_secs: ov.source_end_secs,
                timeline_start_secs: tl_s,
                timeline_end_secs: tl_e,
                playback_speed: ov.playback_speed.clamp(0.05, 100.0),
                volume: ov.audio_volume,
                loop_audio: ov.loop_playback,
            });
        }
    }

    sources
}

#[allow(clippy::too_many_arguments)]
fn compile_effects_ffmpeg_filters_tagged(
    effects: &[VideoEffect],
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    out_w: u32,
    out_h: u32,
    tag_prefix: &str,
    stage: FxCompileStage,
    beat_times: &[f64],
) -> Vec<String> {
    let spd = speed.clamp(0.05, 100.0);
    let mut filters = Vec::new();
    let ow = out_w.max(2);
    let oh = out_h.max(2);

    for (fx_idx, fx) in effects.iter().enumerate() {
        if !fx.enabled || fx.end_secs <= fx.start_secs + 0.005 {
            continue;
        }
        match stage {
            FxCompileStage::PreCompositeOnly if !fx.main_clip_only => continue,
            FxCompileStage::PostCompositeOnly if fx.main_clip_only => continue,
            _ => {}
        }
        let s = fx.start_secs.max(clip_start);
        let e = fx.end_secs.min(clip_end);
        if e <= s + 0.005 {
            continue;
        }
        let rs = ((s - clip_start).max(0.0)) / spd;
        let re = ((e - clip_start).max(0.005)) / spd;
        let dur = (re - rs).max(0.01);
        let inten = fx.intensity.clamp(0.01, 100.0) as f64;
        let hex_color = format!(
            "0x{:02X}{:02X}{:02X}",
            fx.color[0], fx.color[1], fx.color[2]
        );

        match fx.kind {
            EffectKind::Zoom => {
                let extra = 0.75 * inten;
                let max_z = 1.0 + extra;
                let cx = fx.center_x.clamp(0.0, 1.0) as f64;
                let cy = fx.center_y.clamp(0.0, 1.0) as f64;
                let z = if fx.instant_zoom {
                    format!("(1+{extra:.4}*if(between(t\\,{rs:.4}\\,{re:.4})\\,1\\,0))")
                } else {
                    let zi = (fx.zoom_in_secs as f64 / spd).clamp(0.0, dur);
                    let zo = (fx.zoom_out_secs as f64 / spd).clamp(0.0, dur);
                    let fin = if zi > 0.005 {
                        format!("min(1\\,(t-{rs:.4})/{zi:.4})")
                    } else {
                        "1".to_string()
                    };
                    let fout = if zo > 0.005 {
                        format!("min(1\\,({re:.4}-t)/{zo:.4})")
                    } else {
                        "1".to_string()
                    };
                    let env = format!("min({fin}\\,{fout})");
                    format!("(1+{extra:.4}*if(between(t\\,{rs:.4}\\,{re:.4})\\,{env}\\,0))")
                };
                let stages = if max_z <= 3.0 {
                    1
                } else {
                    (max_z.ln() / 2.8_f64.ln()).ceil().clamp(2.0, 6.0) as usize
                };
                let z_stage = if stages == 1 {
                    z
                } else {
                    let inv_n = 1.0 / (stages as f64);
                    format!("pow({z}\\,{inv_n:.6})")
                };
                for _ in 0..stages {
                    filters.push(format!(
                        "scale=w='trunc({ow}*{z_stage}/2)*2':h='trunc({oh}*{z_stage}/2)*2':eval=frame:flags=bilinear,crop=w={ow}:h={oh}:x='(iw-{ow})*{cx:.4}':y='(ih-{oh})*{cy:.4}':exact=1,setsar=1"
                    ));
                }
            }
            EffectKind::Bounce => {
                let zoom_pad = (1.08 + 0.06 * inten).clamp(1.08, 3.5);
                let sw = ((((ow as f64) * zoom_pad).round() as u32).max(ow + 4) + 1) & !1;
                let sh = ((((oh as f64) * zoom_pad).round() as u32).max(oh + 4) + 1) & !1;
                let pad_x = (sw - ow) as f64;
                let pad_y = (sh - oh) as f64;
                let max_amp_y = (pad_y * 0.48).max(1.0);
                let amp_y = (oh as f64 * (0.08 * inten).min(0.48)).clamp(1.0, max_amp_y);
                let freq = (8.0 * (1.0 + 0.22 * (inten - 1.0).max(0.0)).min(6.0)).clamp(8.0, 48.0);
                let tag = format!("{tag_prefix}bnc{fx_idx}");
                filters.push(format!(
                    "split[{tag}bg][{tag}fg];[{tag}fg]scale=w={sw}:h={sh}:flags=bilinear,crop=w={ow}:h={oh}:x='{:.2}':y='max(0\\,min({pad_y:.2}\\,{:.2}-abs(sin(t*{freq:.2}))*{amp_y:.2}))':exact=1,setsar=1[{tag}p];[{tag}bg][{tag}p]overlay=x=0:y=0:format=auto:enable='between(t,{rs:.4},{re:.4})'",
                    pad_x * 0.5,
                    pad_y * 0.5,
                ));
            }
            EffectKind::ZoomIn | EffectKind::ZoomOut => {
                let extra = 0.75 * inten;
                let max_z = 1.0 + extra;
                let cx = fx.center_x.clamp(0.0, 1.0) as f64;
                let cy = fx.center_y.clamp(0.0, 1.0) as f64;
                let p_expr = format!("((t-{rs:.4})/{dur:.4})");
                let ease = if fx.kind == EffectKind::ZoomIn {
                    format!("(1-(1-{p_expr})*(1-{p_expr}))")
                } else {
                    format!("(1-{p_expr}*{p_expr})")
                };
                let z = format!("(1+{extra:.4}*if(between(t\\,{rs:.4}\\,{re:.4})\\,{ease}\\,0))");
                let stages = if max_z <= 3.0 {
                    1
                } else {
                    (max_z.ln() / 2.8_f64.ln()).ceil().clamp(2.0, 6.0) as usize
                };
                let z_stage = if stages == 1 {
                    z
                } else {
                    let inv_n = 1.0 / (stages as f64);
                    format!("pow({z}\\,{inv_n:.6})")
                };
                for _ in 0..stages {
                    filters.push(format!(
                        "scale=w='trunc({ow}*{z_stage}/2)*2':h='trunc({oh}*{z_stage}/2)*2':eval=frame:flags=bilinear,crop=w={ow}:h={oh}:x='(iw-{ow})*{cx:.4}':y='(ih-{oh})*{cy:.4}':exact=1,setsar=1"
                    ));
                }
            }
            EffectKind::Shake => {
                let zoom_pad = (1.08 + 0.045 * inten).clamp(1.08, 4.0);
                let sw = ((((ow as f64) * zoom_pad).round() as u32).max(ow + 4) + 1) & !1;
                let sh = ((((oh as f64) * zoom_pad).round() as u32).max(oh + 4) + 1) & !1;
                let pad_x = (sw - ow) as f64;
                let pad_y = (sh - oh) as f64;
                let max_amp_x = (pad_x * 0.48).max(1.0);
                let max_amp_y = (pad_y * 0.48).max(1.0);
                let amp_x = (ow as f64 * (0.022 * inten).min(0.48)).clamp(1.0, max_amp_x);
                let amp_y = (oh as f64 * (0.022 * inten).min(0.48)).clamp(1.0, max_amp_y);
                let spd_mul = (fx.shake_speed as f64).clamp(0.02, 20.0);
                let freq = (1.0 + 0.18 * (inten - 1.0).max(0.0)).min(5.0) * spd_mul;
                let fx_s = 53.0 * freq;
                let fy_s = 67.0 * freq;
                let tag = format!("{tag_prefix}shk{fx_idx}");
                // Use a constant-size split + fixed scale + crop + timed overlay instead of
                // `scale=eval=frame` so Shake NEVER changes frame dimensions or SAR mid-stream
                // (preventing filtergraph reconfig glitches in downstream Heaven/Tuff/speed-region concat).
                filters.push(format!(
                    "split[{tag}bg][{tag}fg];[{tag}fg]scale=w={sw}:h={sh}:flags=bilinear,crop=w={ow}:h={oh}:x='max(0\\,min({pad_x:.2}\\,{:.2}+sin(t*{fx_s:.2})*{amp_x:.2}))':y='max(0\\,min({pad_y:.2}\\,{:.2}+cos(t*{fy_s:.2})*{amp_y:.2}))':exact=1,setsar=1[{tag}p];[{tag}bg][{tag}p]overlay=x=0:y=0:format=auto:enable='between(t,{rs:.4},{re:.4})'",
                    pad_x * 0.5,
                    pad_y * 0.5,
                ));
            }
            EffectKind::Flash => {
                let steps = 10;
                let step_d = dur / steps as f64;
                for k in 0..steps {
                    let s0 = rs + k as f64 * step_d;
                    let s1 = rs + (k + 1) as f64 * step_d;
                    let p = (k as f64 + 0.25) / steps as f64;
                    let alpha = ((1.0 - p).max(0.0).powf(1.8) * 0.92 * inten).clamp(0.0, 1.0);
                    if alpha > 0.01 {
                        filters.push(format!(
                            "drawbox=x=0:y=0:w=iw:h=ih:color={hex_color}@{alpha:.3}:t=fill:enable='between(t,{s0:.4},{s1:.4})'"
                        ));
                    }
                }
            }
            EffectKind::FadeIn => {
                if fx.hold_color_outside {
                    filters.push(format!(
                        "fade=t=in:st={rs:.4}:d={dur:.4}:color={hex_color}"
                    ));
                } else {
                    filters.push(format!(
                        "split[{tag_prefix}fi{fx_idx}a][{tag_prefix}fi{fx_idx}b];[{tag_prefix}fi{fx_idx}b]fade=t=in:st={rs:.4}:d={dur:.4}:color={hex_color}[{tag_prefix}fi{fx_idx}c];[{tag_prefix}fi{fx_idx}a][{tag_prefix}fi{fx_idx}c]overlay=format=auto:enable='between(t,{rs:.4},{re:.4})'"
                    ));
                }
            }
            EffectKind::FadeOut => {
                if fx.hold_color_outside {
                    filters.push(format!(
                        "fade=t=out:st={rs:.4}:d={dur:.4}:color={hex_color}"
                    ));
                } else {
                    filters.push(format!(
                        "split[{tag_prefix}fo{fx_idx}a][{tag_prefix}fo{fx_idx}b];[{tag_prefix}fo{fx_idx}b]fade=t=out:st={rs:.4}:d={dur:.4}:color={hex_color}[{tag_prefix}fo{fx_idx}c];[{tag_prefix}fo{fx_idx}a][{tag_prefix}fo{fx_idx}c]overlay=format=auto:enable='between(t,{rs:.4},{re:.4})'"
                    ));
                }
            }
            EffectKind::Vignette => {
                let angle = (std::f64::consts::FRAC_PI_3 * inten).clamp(0.10, 1.55);
                filters.push(format!(
                    "vignette=angle={angle:.4}:enable='between(t,{rs:.4},{re:.4})'"
                ));
            }
            EffectKind::Grayscale => {
                let sat = (1.0 - inten).clamp(0.0, 1.0);
                let inner = if inten > 1.0 {
                    let c = (1.0 + (inten - 1.0) * 0.55).min(25.0);
                    format!("hue=s=0.000,eq=contrast={c:.2}")
                } else {
                    format!("hue=s={sat:.3}")
                };
                filters.push(wrap_with_optional_region(
                    &inner,
                    fx.region,
                    &format!("{tag_prefix}g{fx_idx}"),
                    ow,
                    oh,
                    rs,
                    re,
                ));
            }
            EffectKind::Invert => {
                filters.push(wrap_with_optional_region(
                    "format=rgba,negate=negate_alpha=0",
                    fx.region,
                    &format!("{tag_prefix}i{fx_idx}"),
                    ow,
                    oh,
                    rs,
                    re,
                ));
            }
            EffectKind::Blur => {
                let width_scale = (ow as f64 / 640.0).clamp(0.5, 4.0);
                let max_safe = ((ow.min(oh) / 2).saturating_sub(1)).max(1).min(240);
                let raw_r = ((6.0 * inten).round().clamp(1.0, 1000.0) * width_scale).round() as u32;
                let radius = raw_r.clamp(1, max_safe);
                let power = if raw_r > max_safe {
                    (2 + (raw_r / max_safe).min(8)).min(10)
                } else {
                    2
                };
                filters.push(wrap_with_optional_region(
                    &format!(
                        "format=rgba,boxblur=luma_radius={radius}:luma_power={power}:chroma_radius={radius}:chroma_power={power}"
                    ),
                    fx.region,
                    &format!("{tag_prefix}b{fx_idx}"),
                    ow,
                    oh,
                    rs,
                    re,
                ));
            }
            EffectKind::RgbSplit => {
                let width_scale = (ow as f64 / 640.0).clamp(0.5, 4.0);
                let max_shift = ((ow / 2).saturating_sub(1) as i32).max(2);
                let shift = (((10.0 * inten).round().clamp(1.0, 4000.0) * width_scale).round() as i32)
                    .clamp(1, max_shift);
                let vshift = (shift / 2).max(1);
                let rgbs = build_safe_rgbashift_chain(shift, vshift);
                filters.push(wrap_with_optional_region(
                    &format!("format=rgba,{rgbs}"),
                    fx.region,
                    &format!("{tag_prefix}r{fx_idx}"),
                    ow,
                    oh,
                    rs,
                    re,
                ));
            }
            EffectKind::Pixelate => {
                let blk = (12.0 * inten).round().clamp(2.0, 2048.0) as u32;
                let tag = format!("{tag_prefix}px{fx_idx}");
                if let Some([rx, ry, rw, rh]) = fx.region {
                    let x = ((rx.clamp(0.0, 0.99) * ow as f32).round() as u32).min(ow - 2);
                    let y = ((ry.clamp(0.0, 0.99) * oh as f32).round() as u32).min(oh - 2);
                    let w = ((rw.clamp(0.02, 1.0) * ow as f32).round() as u32).clamp(2, ow - x);
                    let h = ((rh.clamp(0.02, 1.0) * oh as f32).round() as u32).clamp(2, oh - y);
                    let sw = (w / blk).max(2);
                    let sh = (h / blk).max(2);
                    filters.push(format!(
                        "split[{tag}bg][{tag}fg];[{tag}fg]crop=w={w}:h={h}:x={x}:y={y},scale=w={sw}:h={sh}:flags=neighbor,scale=w={w}:h={h}:flags=neighbor[{tag}p];[{tag}bg][{tag}p]overlay=x={x}:y={y}:format=auto:enable='between(t,{rs:.4},{re:.4})'"
                    ));
                } else {
                    let sw = (ow / blk).max(2);
                    let sh = (oh / blk).max(2);
                    filters.push(format!(
                        "split[{tag}bg][{tag}fg];[{tag}fg]scale=w={sw}:h={sh}:flags=neighbor,scale=w={ow}:h={oh}:flags=neighbor[{tag}p];[{tag}bg][{tag}p]overlay=x=0:y=0:format=auto:enable='between(t,{rs:.4},{re:.4})'"
                    ));
                }
            }
            EffectKind::FilmGrain => {
                let raw_g = (24.0 * inten).round().max(2.0) as u32;
                let noise_chain = build_safe_noise_chain(raw_g);
                filters.push(wrap_with_optional_region(
                    &noise_chain,
                    fx.region,
                    &format!("{tag_prefix}fg{fx_idx}"),
                    ow,
                    oh,
                    rs,
                    re,
                ));
            }
            EffectKind::ColorShift
            | EffectKind::Nightmare
            | EffectKind::Heaven
            | EffectKind::LostMedia
            | EffectKind::Phonk
            | EffectKind::Tuff => {
                if let Some(f) = compile_single_post_composite_filter(
                    fx,
                    fx_idx,
                    tag_prefix,
                    ow,
                    oh,
                    rs,
                    re,
                    clip_start,
                    spd,
                    beat_times,
                ) {
                    filters.push(f);
                }
            }
        }
    }

    filters
}

fn wrap_with_optional_region(
    inner: &str,
    region: Option<[f32; 4]>,
    tag: &str,
    ow: u32,
    oh: u32,
    rs: f64,
    re: f64,
) -> String {
    if let Some([rx, ry, rw, rh]) = region {
        let x = ((rx.clamp(0.0, 0.99) * ow as f32).round() as u32).min(ow.saturating_sub(2));
        let y = ((ry.clamp(0.0, 0.99) * oh as f32).round() as u32).min(oh.saturating_sub(2));
        let w = ((rw.clamp(0.02, 1.0) * ow as f32).round() as u32)
            .clamp(2, ow.saturating_sub(x).max(2));
        let h = ((rh.clamp(0.02, 1.0) * oh as f32).round() as u32)
            .clamp(2, oh.saturating_sub(y).max(2));
        format!(
            "split[{tag}bg][{tag}fg];[{tag}fg]crop=w={w}:h={h}:x={x}:y={y},{inner}[{tag}p];[{tag}bg][{tag}p]overlay=x={x}:y={y}:format=auto:enable='between(t,{rs:.4},{re:.4})'"
        )
    } else if inner.contains(',') {
        format!(
            "split[{tag}bg][{tag}fg];[{tag}fg]{inner}[{tag}p];[{tag}bg][{tag}p]overlay=x=0:y=0:format=auto:enable='between(t,{rs:.4},{re:.4})'"
        )
    } else {
        format!("{inner}:enable='between(t,{rs:.4},{re:.4})'")
    }
}

/// Chain `rgbashift` passes safely within FFmpeg's strict `-255..=255` per-pass parameter range.
fn build_safe_rgbashift_chain(shift_h: i32, shift_v: i32) -> String {
    let sh = shift_h.abs().max(1);
    let sv = shift_v.abs().max(1);
    let max_dim = sh.max(sv);
    let passes = ((max_dim + 254) / 255).clamp(1, 6);
    let mut parts = Vec::with_capacity(passes as usize);
    let mut rem_h = sh;
    let mut rem_v = sv;
    for i in 0..passes {
        let left = passes - i;
        let ph = ((rem_h + left - 1) / left).clamp(0, 255);
        let pv = ((rem_v + left - 1) / left).clamp(0, 255);
        rem_h = (rem_h - ph).max(0);
        rem_v = (rem_v - pv).max(0);
        parts.push(format!("rgbashift=rh={ph}:bh=-{ph}:rv={pv}:bv=-{pv}"));
    }
    parts.join(",")
}

/// Chain `noise` passes safely within FFmpeg's `0..=100` per-pass parameter range while keeping
/// the alpha channel untouched (`gbrap` with `c3s=0`) so downstream `overlay=format=auto` never
/// leaks the un-effected background through noisy alpha pixels.
fn build_safe_noise_chain(total_strength: u32) -> String {
    let s = total_strength.clamp(1, 300);
    let mut parts = Vec::new();
    parts.push("format=gbrap".to_string());
    if s <= 100 {
        parts.push(format!(
            "noise=c0s={s}:c0f=t+u:c1s={s}:c1f=t+u:c2s={s}:c2f=t+u:c3s=0"
        ));
    } else {
        let passes = ((s + 99) / 100).clamp(2, 3);
        let mut rem = s;
        for _ in 0..passes {
            let p = rem.min(100);
            rem = rem.saturating_sub(p);
            if p > 0 {
                parts.push(format!(
                    "noise=c0s={p}:c0f=t+u:c1s={p}:c1f=t+u:c2s={p}:c2f=t+u:c3s=0"
                ));
            }
        }
    }
    parts.push("format=rgba".to_string());
    parts.join(",")
}

#[allow(clippy::too_many_arguments)]
/// Combine FFmpeg expression terms into a balanced binary sum tree `((a+b)+(c+d))` so
/// `libavutil/eval.c` AST recursion depth stays `O(log2 N)` instead of `O(N)` (which
/// overflows FFmpeg's ~100-frame expression stack with `ENOMEM / Cannot allocate memory`).
fn balanced_sum_expr(terms: &[String]) -> String {
    match terms.len() {
        0 => "0".to_string(),
        1 => terms[0].clone(),
        n => {
            let mid = n / 2;
            format!(
                "({}+{})",
                balanced_sum_expr(&terms[..mid]),
                balanced_sum_expr(&terms[mid..])
            )
        }
    }
}

fn compile_single_post_composite_filter(
    fx: &VideoEffect,
    fx_idx: usize,
    tag_prefix: &str,
    ow: u32,
    oh: u32,
    rs: f64,
    re: f64,
    clip_start: f64,
    spd: f64,
    beat_times: &[f64],
) -> Option<String> {
    let inten = fx.intensity.clamp(0.01, 100.0) as f64;
    let hex_color = format!(
        "0x{:02X}{:02X}{:02X}",
        fx.color[0], fx.color[1], fx.color[2]
    );

    match fx.kind {
        EffectKind::ColorShift => {
            let mut inner_parts = Vec::new();
            let temp = (fx.color_temp as f64 * inten).clamp(-5.0, 5.0);
            if temp.abs() > 0.01 {
                let dr = temp * 42.0;
                let dg = temp * 10.0;
                let db = -temp * 42.0;
                inner_parts.push(format!(
                    "format=gbrap,lutrgb=r='clip(val+({dr:.2}),0,255)':g='clip(val+({dg:.2}),0,255)':b='clip(val+({db:.2}),0,255)',format=rgba"
                ));
            }
            let hue = (fx.hue_deg as f64) * inten;
            if hue.abs() > 0.5 {
                inner_parts.push(format!("hue=h={hue:.2}"));
            }
            let tint_a = (fx.tint_strength as f64 * inten).clamp(0.0, 1.0);
            if tint_a > 0.01 {
                inner_parts.push(format!(
                    "drawbox=x=0:y=0:w=iw:h=ih:color={hex_color}@{tint_a:.3}:t=fill"
                ));
            }
            if inner_parts.is_empty() {
                None
            } else {
                Some(wrap_with_optional_region(
                    &inner_parts.join(","),
                    fx.region,
                    &format!("{tag_prefix}cs{fx_idx}"),
                    ow,
                    oh,
                    rs,
                    re,
                ))
            }
        }
        EffectKind::Nightmare => {
            let ns = inten.clamp(0.01, 100.0);
            let max_shift = ((ow / 2).saturating_sub(1) as f64).max(2.0);
            let shift = (16.0 * ns).round().clamp(2.0, max_shift) as i32;
            let vshift = (shift / 3).max(1);
            let rgbs = build_safe_rgbashift_chain(shift, vshift);
            let r_contrast = (2.35 + 0.85 * ns).clamp(1.1, 40.0);
            let g_contrast = (1.85 + 0.65 * ns).clamp(1.1, 30.0);
            let b_contrast = (1.95 + 0.65 * ns).clamp(1.1, 30.0);
            let noise_chain = build_safe_noise_chain((30.0 * ns).round().max(4.0) as u32);
            let scan_dark = (0.68 - 0.05 * (ns - 1.0).max(0.0)).clamp(0.20, 0.88);
            // Preview multiplies non-scanline rows by 1.08 and y%3==0 rows by `scan_dark`.
            // Scaling `lutrgb` by 1.08 and darkening y%3==0 by `(1 - scan_dark/1.08)` matches both!
            let scan_alpha = (1.0 - (scan_dark / 1.08)).clamp(0.15, 0.85);
            let tag = format!("{tag_prefix}nm{fx_idx}");
            // Exact per-channel contrast/offset in planar RGBA (`gbrap` + `lutrgb`) matching live preview's blood-red horror grade!
            let inner = format!(
                "format=gbrap,negate=negate_alpha=0,lutrgb=r='clip(((val-72)*{r_contrast:.3}+185)*1.08,0,255)':g='clip(((val-148)*{g_contrast:.3}+28)*1.08,0,255)':b='clip(((val-152)*{b_contrast:.3}+24)*1.08,0,255)',format=rgba,{rgbs},{noise_chain},drawgrid=w=0:h=3:t=1:c=black@{scan_alpha:.3}"
            );
            Some(format!(
                "split[{tag}bg][{tag}fg];[{tag}fg]{inner}[{tag}p];[{tag}bg][{tag}p]overlay=x=0:y=0:format=auto:enable='between(t,{rs:.4},{re:.4})'"
            ))
        }
        EffectKind::Heaven => {
            let hs = inten.clamp(0.01, 100.0);
            let width_scale = (ow as f64 / 640.0).clamp(0.5, 4.0);
            let max_safe = ((ow.min(oh) / 2).saturating_sub(1)).max(1).min(160);
            let rad = (((7.0 * hs).clamp(2.0, 160.0) * width_scale).round() as u32).clamp(1, max_safe);
            let power = if hs > 6.0 { 4 } else if hs > 2.5 { 3 } else { 2 };
            let blend_amt = (0.58 * hs).clamp(0.05, 1.0);
            let glow_boost = (1.0 + 0.18 * (hs - 1.0).max(0.0)).min(4.0);
            let bm_r = 1.18 * glow_boost;
            let bm_g = 1.15 * glow_boost;
            let bm_b = 1.08 * glow_boost;
            let exposure_gain = (1.0 + 0.20 * (hs - 1.0).max(0.0)).min(8.0);
            let lift_r = (36.0 * hs).min(255.0);
            let lift_g = (32.0 * hs).min(252.0);
            let lift_b = (20.0 * hs).min(242.0);
            let tag = format!("{tag_prefix}hv{fx_idx}");
            // Exact 1:1 planar RGB+Alpha (`format=gbrap`) bloom + screen blend + exposure/golden lift
            // matching live preview's `PixelEffectOpKind::Heaven` across all strengths (no YUV purple
            // tint, no double-brightness blowout, and alpha preserved for transparent overlays/text!).
            Some(format!(
                "split[{tag}bg][{tag}fg];[{tag}fg]format=gbrap,split[{tag}s1][{tag}s2];[{tag}s2]boxblur=luma_radius={rad}:luma_power={power}:chroma_radius={rad}:chroma_power={power}:alpha_radius=0:alpha_power=0,lutrgb=r='clip(val*{bm_r:.4},0,255)':g='clip(val*{bm_g:.4},0,255)':b='clip(val*{bm_b:.4},0,255)'[{tag}bl];[{tag}s1][{tag}bl]blend=c0_mode=screen:c1_mode=screen:c2_mode=screen:c3_mode=normal:c0_opacity={blend_amt:.3}:c1_opacity={blend_amt:.3}:c2_opacity={blend_amt:.3}:c3_opacity=0,lutrgb=r='clip(val*{exposure_gain:.4}+{lift_r:.2},0,255)':g='clip(val*{exposure_gain:.4}+{lift_g:.2},0,255)':b='clip(val*{exposure_gain:.4}+{lift_b:.2},0,255)',format=rgba[{tag}p];[{tag}bg][{tag}p]overlay=x=0:y=0:format=auto:enable='between(t,{rs:.4},{re:.4})'"
            ))
        }
        EffectKind::LostMedia => {
            let ls = inten.clamp(0.01, 100.0);
            let max_shift = ((ow / 2).saturating_sub(1) as f64).max(2.0);
            let shift = (3.5 * ls).round().clamp(1.0, max_shift) as i32;
            let vshift = (shift / 3).max(1);
            let rgbs = build_safe_rgbashift_chain(shift, vshift);
            let sat = (0.58 / ls.sqrt().max(0.5)).clamp(0.05, 0.85);
            let max_blur = ((ow.min(oh) / 4).max(1)).min(80) as f64;
            let blur_c = (3.0 * ls).round().clamp(1.0, max_blur) as u32;
            let blur_l = (1.5 * ls).round().clamp(1.0, (max_blur / 2.0).max(1.0)) as u32;
            let tag = format!("{tag_prefix}lm{fx_idx}");

            let mut chain_parts: Vec<String> = vec![format!(
                "format=rgba,boxblur=luma_radius={blur_l}:luma_power=1:chroma_radius={blur_c}:chroma_power=2,{rgbs},eq=saturation={sat:.3},format=gbrp,lutrgb=r='clip(val+14,0,255)':g='clip(val+10,0,255)':b='clip(val-4,0,255)',format=rgba"
            )];

            if fx.lost_media_noise {
                let luma_n = (26.0 * ls).round().clamp(4.0, 100.0) as u32;
                let chroma_n = (34.0 * ls).round().clamp(6.0, 100.0) as u32;
                chain_parts.push(format!(
                    "format=yuv420p,noise=c0s={luma_n}:c0f=t+u:c1s={chroma_n}:c1f=t+u:c2s={chroma_n}:c2f=t+u,format=rgba"
                ));
                if ls > 4.0 {
                    let extra_n = ((ls - 4.0) * 18.0).round().clamp(8.0, 100.0) as u32;
                    chain_parts.push(build_safe_noise_chain(extra_n));
                }
            }

            let base_inner = chain_parts.join(",");
            let mut post_stages: Vec<String> = Vec::new();
            let mut post_in = format!("[{tag}base]");

            // 1) Bottom VHS head-switching skew & static bar (independent toggle)
            if fx.lost_media_bottom_bar {
                let hs_h = (((oh as f64) * 0.045).round() as u32).clamp(4, (oh / 4).max(4));
                let hs_scroll = (0.025 * ls.sqrt()).clamp(0.01, 0.25);
                let hs_noise = (68.0 * ls.sqrt()).round().clamp(25.0, 100.0) as u32;
                let hs_noise_chain = build_safe_noise_chain(hs_noise);
                post_stages.push(format!(
                    "{post_in}split[{tag}hb][{tag}hf];[{tag}hf]crop=w=iw:h={hs_h}:x=0:y=ih-{hs_h},{hs_noise_chain},scroll=horizontal={hs_scroll:.4}[{tag}hs];[{tag}hb][{tag}hs]overlay=x=0:y=H-{hs_h}:format=auto[{tag}art0]"
                ));
                post_in = format!("[{tag}art0]");
            }

            // 2) Rolling tracking tear/line scrolling down the screen (independent toggle)
            if fx.lost_media_tracking_bar {
                let tb_h = (10.0 + 4.0 * (ls - 1.0).max(0.0)).round().clamp(6.0, (oh / 3).max(6) as f64) as u32;
                let tb_scroll = (0.035 * ls.sqrt()).clamp(0.012, 0.28);
                let tb_noise = (60.0 * ls.sqrt()).round().clamp(22.0, 100.0) as u32;
                let tb_noise_chain = build_safe_noise_chain(tb_noise);
                let tb_y_crop = (oh / 2).saturating_sub(tb_h / 2);
                post_stages.push(format!(
                    "{post_in}split[{tag}tb][{tag}tf];[{tag}tf]crop=w=iw:h={tb_h}:x=0:y={tb_y_crop},{tb_noise_chain},scroll=horizontal={tb_scroll:.4},eq=brightness=0.10[{tag}ts];[{tag}tb][{tag}ts]overlay=x=0:y='mod(n*13,H)':format=auto[{tag}trk]"
                ));
                post_in = format!("[{tag}trk]");
            }

            // 3) Random flashing white/black horizontal VHS glitch / dropout lines (independent toggle)
            if fx.lost_media_glitch_lines {
                let mut drop_filters: Vec<String> = Vec::new();
                let n_streaks = (8.0 * ls.sqrt()).round().clamp(4.0, 18.0) as usize;
                let mut seed: u32 = (fx.id as u32).wrapping_mul(2654435761).wrapping_add(17);
                let primes = [5u32, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71];
                for k in 0..n_streaks {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let dx = (seed >> 16) % ow.saturating_sub(24).max(1);
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let dy = (seed >> 16) % oh.saturating_sub(4).max(1);
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let dw = (14 + ((seed >> 16) % (ow / 3).max(16))).min(ow.saturating_sub(dx).max(2));
                    let dh = if k % 4 == 0 { 2 } else { 1 };
                    let p = primes[k % primes.len()];
                    let phase = k as u32 % p;
                    let col = if k % 4 == 3 { "black@0.82" } else { "white@0.86" };
                    drop_filters.push(format!(
                        "drawbox=x={dx}:y={dy}:w={dw}:h={dh}:color={col}:t=fill:enable='eq(mod(n+{phase},{p}),0)'"
                    ));
                }
                post_stages.push(format!("{post_in}{}[{tag}art1]", drop_filters.join(",")));
                post_in = format!("[{tag}art1]");
            }

            if fx.lost_media_scanlines {
                let scan_alpha = (0.28 + 0.06 * (ls - 1.0).max(0.0)).clamp(0.12, 0.85);
                post_stages.push(format!(
                    "{post_in}drawgrid=w=0:h=3:t=1:c=black@{scan_alpha:.2}[{tag}p]"
                ));
            } else {
                post_stages.push(format!("{post_in}null[{tag}p]"));
            }

            Some(format!(
                "split[{tag}bg][{tag}fg];[{tag}fg]{base_inner}[{tag}base];{};[{tag}bg][{tag}p]overlay=x=0:y=0:format=auto:enable='between(t,{rs:.4},{re:.4})'",
                post_stages.join(";")
            ))
        }
        EffectKind::Phonk => {
            // Drift Phonk / Brazilian Phonk edit FFmpeg video filter:
            // RGB chromatic split + crushed high-contrast neon tint + optional grain + dark vignette
            // + independent Beat Bump zoom pump (130 BPM, Audio Beat Sync, or Custom Manual Beats)
            // + optional toggleable beat Color Flash!
            let ps = inten.clamp(0.01, 100.0);
            let bs = (fx.phonk_bump_strength as f64).clamp(0.0, 10.0);
            let fs = (fx.phonk_flash_strength as f64).clamp(0.0, 10.0);
            let bpm = (fx.phonk_bpm as f64).clamp(10.0, 1000.0);
            let beat_period = (60.0 / bpm).max(0.06);
            let beat_decay_rate = 7.5 / beat_period;
            let beat_flash_dur = (beat_period * 0.20).clamp(0.03, 0.12);
            let pulse_mode = fx.effective_phonk_pulse_mode();
            let beat_active = pulse_mode != PhonkPulseMode::Off;
            let pulse_on = beat_active && bs > 0.001;
            let flash_on = fx.phonk_color_flash
                && fs > 0.001
                && (fx.phonk_flash_mode == PhonkFlashMode::Bpm || beat_active);
            let rgbs_part = if fx.phonk_rgb_split {
                let max_shift = ((ow / 2).saturating_sub(1) as f64).max(2.0);
                let shift = (5.5 * ps.sqrt() + if pulse_on { 3.5 * bs } else { 0.0 })
                    .round()
                    .clamp(1.0, max_shift) as i32;
                let vshift = (shift / 3).max(1);
                format!(",{}", build_safe_rgbashift_chain(shift, vshift))
            } else {
                String::new()
            };
            let contrast = (1.42 + 0.36 * ps).clamp(1.05, 8.0);
            let contrast_g = contrast * 0.96;
            let tint_amt = (0.34 + 0.16 * (ps - 1.0).max(0.0)).clamp(0.10, 0.85);
            let tr = fx.color[0] as f64 / 255.0;
            let tg = fx.color[1] as f64 / 255.0;
            let tb = fx.color[2] as f64 / 255.0;
            let tr_mul = tr * 1.45;
            let tg_mul = tg * 1.15;
            let tb_mul = tb * 1.50;
            let tr_off = tr * 38.0;
            let tg_off = tg * 14.0;
            let tb_off = tb * 44.0;
            let vig_angle = if fx.phonk_grain {
                (0.49 + 0.055 * (ps - 1.0).max(0.0)).clamp(0.28, 0.90)
            } else {
                0.33
            };
            let grain_part = if fx.phonk_grain {
                let g = (18.0 * ps.sqrt()).round().clamp(4.0, 72.0) as u32;
                format!(",{}", build_safe_noise_chain(g))
            } else {
                String::new()
            };
            // Beat-synced Zoom Pump matching live preview (Custom Beats, 130 BPM, or Audio Beat Sync!)
            // Chunk into <= 64 beats per balanced-tree `scale` expression so FFmpeg's `av_expr_parse`
            // never hits its AST recursion depth or node-count limit (`Cannot allocate memory`) on long clips!
            let zoom_amp = (0.075 * bs).clamp(0.0, 1.5);
            let explicit_beats: Option<&[f64]> = if !beat_active {
                None
            } else if let Some(custom) = &fx.phonk_custom_beats {
                Some(custom.as_slice())
            } else if pulse_mode == PhonkPulseMode::AudioBeatSync {
                Some(beat_times)
            } else {
                None
            };
            let zoom_pump_part = if !pulse_on || zoom_amp <= 0.001 {
                String::new()
            } else if let Some(active_beats) = explicit_beats {
                let mut hit_terms: Vec<String> = Vec::new();
                for &bt in active_beats {
                    let rt = (bt - clip_start) / spd.max(0.05);
                    if rt >= rs - 0.02 && rt <= re + 0.02 {
                        let b0 = rt.max(rs);
                        let b1 = (rt + 0.16).min(re);
                        if b1 > b0 + 0.005 {
                            hit_terms.push(format!(
                                "between(t\\,{b0:.3}\\,{b1:.3})*exp(-max(0\\,t-{b0:.3})*14.0)"
                            ));
                        }
                    }
                }
                if hit_terms.is_empty() {
                    String::new()
                } else {
                    let mut stages = String::new();
                    for chunk in hit_terms.chunks(48) {
                        let sum = balanced_sum_expr(chunk);
                        let z = format!("(1+{zoom_amp:.4}*min(1\\,{sum}))");
                        stages.push_str(&format!(
                            ",scale=w='trunc({ow}*{z}/2)*2':h='trunc({oh}*{z}/2)*2':eval=frame:flags=bilinear,crop=w={ow}:h={oh}:x='(iw-{ow})*0.5':y='(ih-{oh})*0.5':exact=1,setsar=1"
                        ));
                    }
                    stages
                }
            } else {
                let z = format!(
                    "(1+{zoom_amp:.4}*exp(-mod(max(0\\,t-{rs:.4})\\,{beat_period:.4})*{beat_decay_rate:.3}))"
                );
                format!(
                    ",scale=w='trunc({ow}*{z}/2)*2':h='trunc({oh}*{z}/2)*2':eval=frame:flags=bilinear,crop=w={ow}:h={oh}:x='(iw-{ow})*0.5':y='(ih-{oh})*0.5':exact=1,setsar=1"
                )
            };
            // Optional toggleable Color Flash with independent `phonk_flash_strength` and `FollowBeat | Bpm` timing (OFF by default!)
            // Chunk into <= 100 beats per balanced-tree `drawbox` enable expression to avoid FFmpeg eval ENOMEM.
            let pulse_flash_part = if flash_on {
                if fx.phonk_flash_mode == PhonkFlashMode::Bpm {
                    let f_bpm = (fx.phonk_flash_bpm as f64).clamp(10.0, 1000.0);
                    let f_period = (60.0 / f_bpm).max(0.06);
                    let f_dur = (f_period * 0.20).clamp(0.03, 0.12);
                    let fa = (0.18 * fs).clamp(0.01, 0.90);
                    format!(
                        ",drawbox=x=0:y=0:w=iw:h=ih:color=0x{:02X}{:02X}{:02X}@{fa:.3}:t=fill:enable='lt(mod(max(0,t-{rs:.4}),{f_period:.4}),{f_dur:.3})'",
                        fx.color[0], fx.color[1], fx.color[2]
                    )
                } else if let Some(active_beats) = explicit_beats {
                    let fa = (0.20 * fs).clamp(0.01, 0.90);
                    let mut terms: Vec<String> = Vec::new();
                    for &bt in active_beats {
                        let rt = (bt - clip_start) / spd.max(0.05);
                        if rt >= rs - 0.02 && rt <= re + 0.02 {
                            let b0 = rt.max(rs);
                            let b1 = (rt + 0.10).min(re);
                            if b1 > b0 + 0.005 {
                                terms.push(format!("between(t,{b0:.3},{b1:.3})"));
                            }
                        }
                    }
                    if terms.is_empty() {
                        String::new()
                    } else {
                        let mut stages = String::new();
                        for chunk in terms.chunks(100) {
                            let en = balanced_sum_expr(chunk);
                            stages.push_str(&format!(
                                ",drawbox=x=0:y=0:w=iw:h=ih:color=0x{:02X}{:02X}{:02X}@{fa:.3}:t=fill:enable='{en}'",
                                fx.color[0], fx.color[1], fx.color[2],
                            ));
                        }
                        stages
                    }
                } else {
                    let fa = (0.18 * fs).clamp(0.01, 0.90);
                    format!(
                        ",drawbox=x=0:y=0:w=iw:h=ih:color=0x{:02X}{:02X}{:02X}@{fa:.3}:t=fill:enable='lt(mod(max(0,t-{rs:.4}),{beat_period:.4}),{beat_flash_dur:.3})'",
                        fx.color[0], fx.color[1], fx.color[2]
                    )
                }
            } else {
                String::new()
            };
            let tag = format!("{tag_prefix}ph{fx_idx}");
            let hi_w = format!("(((val/255)*(val/255)*0.75+0.25)*{tint_amt:.4})");
            let lut_r = format!(
                "clip(((val-118)*{contrast:.3}+110)*(1-{hi_w})+(val*{tr_mul:.4}+{tr_off:.2})*{hi_w},0,255)"
            );
            let lut_g = format!(
                "clip(((val-126)*{contrast_g:.3}+98)*(1-{hi_w})+(val*{tg_mul:.4}+{tg_off:.2})*{hi_w},0,255)"
            );
            let lut_b = format!(
                "clip(((val-114)*{contrast:.3}+122)*(1-{hi_w})+(val*{tb_mul:.4}+{tb_off:.2})*{hi_w},0,255)"
            );
            Some(format!(
                "split[{tag}bg][{tag}fg];[{tag}fg]format=rgba{rgbs_part},format=gbrap,lutrgb=r='{lut_r}':g='{lut_g}':b='{lut_b}',format=rgba,vignette=angle={vig_angle:.3}{grain_part}{zoom_pump_part}{pulse_flash_part}[{tag}p];[{tag}bg][{tag}p]overlay=x=0:y=0:format=auto:enable='between(t,{rs:.4},{re:.4})'"
            ))
        }
        EffectKind::Tuff => {
            // Ultra-hard "Tuff" edit FFmpeg video filter calibrated to match live preview:
            // Unsharp-mask clarity pop + bleach-bypass desaturation + exact RGB contrast/offset
            // + optional dedicated Color Shifter + matched subtle vignette + entry impact flash.
            let ts = inten.clamp(0.01, 100.0);
            let luma_amount = (1.8 + 0.9 * (ts - 1.0).max(0.0)).clamp(0.4, 5.0);
            let contrast = (1.58 + 0.42 * (ts - 1.0).max(0.0)).clamp(1.08, 8.0);
            let sat = (0.34 / ts.sqrt().max(0.6)).clamp(0.04, 0.72);
            let lut_expr = if fx.tuff_color_shift && fx.tuff_color_shift_strength > 0.005 {
                let cs = (fx.tuff_color_shift_strength as f64).clamp(0.01, 10.0);
                let mix = (cs * 0.52).clamp(0.0, 0.94);
                let inv_mix = 1.0 - mix;
                let gain = (1.15 + 0.35 * (cs - 1.0).max(0.0)).clamp(1.0, 2.6);
                let tr = fx.color[0] as f64 / 255.0;
                let tg = fx.color[1] as f64 / 255.0;
                let tb = fx.color[2] as f64 / 255.0;
                let off_scale = 32.0 * cs.min(2.0);
                format!(
                    "lutrgb=r='clip(((val-122)*{contrast:.3}+114)*{inv_mix:.4}+clip(val*{:.4}+{:.2},0,255)*{mix:.4},0,255)':g='clip(((val-122)*{contrast:.3}+116)*{inv_mix:.4}+clip(val*{:.4}+{:.2},0,255)*{mix:.4},0,255)':b='clip(((val-120)*{contrast:.3}+122)*{inv_mix:.4}+clip(val*{:.4}+{:.2},0,255)*{mix:.4},0,255)'",
                    tr * gain,
                    tr * off_scale,
                    tg * gain,
                    tg * off_scale,
                    tb * gain,
                    tb * off_scale,
                )
            } else {
                format!(
                    "lutrgb=r='clip((val-122)*{contrast:.3}+114,0,255)':g='clip((val-122)*{contrast:.3}+116,0,255)':b='clip((val-120)*{contrast:.3}+122,0,255)'"
                )
            };
            let vig_angle = (0.49 + 0.055 * (ts - 1.0).max(0.0)).clamp(0.28, 0.90);
            let flash_end = (rs + 0.14).min(re);
            let flash_alpha = (0.27 * ts.sqrt()).clamp(0.08, 0.68);
            let tag = format!("{tag_prefix}tf{fx_idx}");
            Some(format!(
                "split[{tag}bg][{tag}fg];[{tag}fg]format=rgba,unsharp=5:5:{luma_amount:.2}:5:5:0.0,eq=saturation={sat:.3},format=gbrp,{lut_expr},format=rgba,vignette=angle={vig_angle:.3},drawbox=x=0:y=0:w=iw:h=ih:color=white@{flash_alpha:.3}:t=fill:enable='between(t,{rs:.4},{flash_end:.4})'[{tag}p];[{tag}bg][{tag}p]overlay=x=0:y=0:format=auto:enable='between(t,{rs:.4},{re:.4})'"
            ))
        }
        _ => None,
    }
}

/// Post-composite visual FX (`main_clip_only == false`) applied AFTER all overlays/sub-videos & text.
pub fn compile_post_composite_effects_ffmpeg_filters(
    effects: &[VideoEffect],
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    out_w: u32,
    out_h: u32,
) -> Vec<String> {
    compile_post_composite_effects_ffmpeg_filters_with_beats(
        effects,
        clip_start,
        clip_end,
        speed,
        out_w,
        out_h,
        &[],
    )
}

pub fn compile_post_composite_effects_ffmpeg_filters_with_beats(
    effects: &[VideoEffect],
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    out_w: u32,
    out_h: u32,
    beat_times: &[f64],
) -> Vec<String> {
    compile_effects_ffmpeg_filters_tagged(
        effects,
        clip_start,
        clip_end,
        speed,
        out_w,
        out_h,
        "fxp",
        FxCompileStage::PostCompositeOnly,
        beat_times,
    )
}

/// Compile audio FX filter chain for all audio-affecting VideoEffects (`Nightmare`, `Heaven`, `LostMedia`)
/// overlapping `[clip_start, clip_end]` — shared by BOTH live preview (`player.rs`) and export (`export.rs`)!
#[cfg(test)]
pub fn compile_effects_audio_filter(
    effects: &[VideoEffect],
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    in_label: &str,
    out_label: &str,
) -> Option<String> {
    compile_effects_audio_filter_scoped(
        effects,
        clip_start,
        clip_end,
        speed,
        in_label,
        out_label,
        None,
        "afx",
    )
}

/// Scoped variant: `only_main_clip = Some(true)` compiles ONLY effects with `main_clip_only == true`
/// (for `[abase]` before mixing), while `Some(false)` compiles effects with `main_clip_only == false`
/// (for mixed audio after mixing).
#[allow(clippy::too_many_arguments)]
pub fn compile_effects_audio_filter_scoped(
    effects: &[VideoEffect],
    clip_start: f64,
    clip_end: f64,
    speed: f64,
    in_label: &str,
    out_label: &str,
    only_main_clip: Option<bool>,
    tag_prefix: &str,
) -> Option<String> {
    let spd = speed.clamp(0.05, 100.0);
    let mut active_stages: Vec<(EffectKind, f64, String)> = Vec::new();

    for fx in effects {
        if !fx.has_active_audio_filter() || fx.end_secs <= fx.start_secs + 0.005 {
            continue;
        }
        if let Some(want_main) = only_main_clip {
            if fx.main_clip_only != want_main {
                continue;
            }
        }
        let s = fx.start_secs.max(clip_start);
        let e = fx.end_secs.min(clip_end);
        if e <= s + 0.005 {
            continue;
        }
        let rs = ((s - clip_start).max(0.0)) / spd;
        let re = ((e - clip_start).max(0.005)) / spd;
        let inten = (fx.intensity as f64).clamp(0.01, 100.0);
        active_stages.push((fx.kind, inten, format!("between(t,{rs:.4},{re:.4})")));
    }

    if active_stages.is_empty() {
        return None;
    }

    let mut parts = Vec::new();
    let mut cur_in = in_label.to_string();
    for (stage_i, (kind, inten, expr)) in active_stages.iter().enumerate() {
        let is_last = stage_i + 1 == active_stages.len();
        let stage_out = if is_last {
            out_label.to_string()
        } else {
            format!("[{tag_prefix}st{stage_i}]")
        };
        let tag = format!("{tag_prefix}{stage_i}");
        let s = *inten;
        let chain = match kind {
            EffectKind::Nightmare => {
                // Cursed demonic distortion scaled dynamically by `fx.intensity`:
                // deeper pitch drop, harsher bitcrush, heavier overdrive & sub-bass, faster vibrato & haunted echo!
                let pitch_ratio = (0.92 - 0.10 * s.min(4.2)).clamp(0.45, 0.96);
                let atempo_chain = crate::export::build_atempo_chain(1.0 / pitch_ratio);
                let overdrive = (1.0 + 0.85 * (s - 1.0).max(0.0)).clamp(1.0, 20.0);
                let bits = (10.0 - 6.0 * s.sqrt()).round().clamp(1.0, 12.0) as u32;
                let samples = (1.0 + 8.0 * (s - 0.5).max(0.0)).round().clamp(1.0, 64.0) as u32;
                let crush_mix = (0.55 + 0.30 * s).clamp(0.10, 1.0);
                let bass_g = (15.0 * s).clamp(2.0, 40.0);
                let vib_f = (13.0 * (0.7 + 0.3 * s)).clamp(2.0, 180.0);
                let vib_d = (0.45 + 0.20 * s).clamp(0.05, 1.0);
                let d1 = (0.55 + 0.08 * (s - 1.0).max(0.0)).clamp(0.15, 0.88);
                let d2 = (0.35 + 0.08 * (s - 1.0).max(0.0)).clamp(0.10, 0.78);
                format!(
                    "asetrate=48000*{pitch_ratio:.4},aresample=48000,{atempo_chain},volume={overdrive:.2},acrusher=bits={bits}:samples={samples}:mode=log:mix={crush_mix:.2},bass=g={bass_g:.1}:f=95,vibrato=f={vib_f:.2}:d={vib_d:.2},aecho=0.8:0.78:45|95:{d1:.2}|{d2:.2},alimiter=limit=0.92"
                )
            }
            EffectKind::Heaven => {
                // Ethereal angelic cathedral shimmer scaled dynamically by `fx.intensity`:
                // deeper cathedral reverb, brighter heavenly treble sheen, lusher chorus, and subtle upward angelic pitch shimmer!
                let pitch_prefix = if s > 1.3 {
                    let ratio = (1.0 + 0.04 * (s - 1.3).min(7.0)).clamp(1.0, 1.30);
                    let atempo_chain = crate::export::build_atempo_chain(1.0 / ratio);
                    format!("asetrate=48000*{ratio:.4},aresample=48000,{atempo_chain},")
                } else {
                    String::new()
                };
                let m1 = (0.48 + 0.09 * (s - 1.0).max(0.0)).clamp(0.12, 0.88);
                let m2 = (0.36 + 0.08 * (s - 1.0).max(0.0)).clamp(0.08, 0.78);
                let m3 = (0.24 + 0.07 * (s - 1.0).max(0.0)).clamp(0.05, 0.68);
                let del1 = (60.0 + 12.0 * (s - 1.0).max(0.0)).round().clamp(30.0, 200.0) as u32;
                let del2 = (120.0 + 24.0 * (s - 1.0).max(0.0)).round().clamp(60.0, 420.0) as u32;
                let del3 = (180.0 + 36.0 * (s - 1.0).max(0.0)).round().clamp(90.0, 680.0) as u32;
                let treble_g = (6.0 * s).clamp(1.0, 28.0);
                let ch_d1 = (0.42 + 0.10 * (s - 1.0).max(0.0)).clamp(0.10, 0.90);
                let ch_d2 = (0.35 + 0.10 * (s - 1.0).max(0.0)).clamp(0.10, 0.85);
                format!(
                    "{pitch_prefix}aecho=0.8:0.88:{del1}|{del2}|{del3}:{m1:.2}|{m2:.2}|{m3:.2},treble=g={treble_g:.1}:f=4200,chorus=0.7:0.9:45|65:{ch_d1:.2}|{ch_d2:.2}:0.25|0.3:2|2.3,alimiter=limit=0.94"
                )
            }
            EffectKind::LostMedia => {
                // Muffled degraded VHS/broadcast tape scaled dynamically by `fx.intensity`:
                // narrower telephone/VHS bandpass, wilder tape wow/flutter warble, and heavier lo-fi grit!
                let hp = (220.0 + 75.0 * (s - 1.0).max(0.0)).clamp(100.0, 720.0);
                let lp = (3400.0 / (1.0 + 0.32 * (s - 1.0).max(0.0))).clamp(hp + 350.0, 5600.0);
                let vib_f = (2.8 + 1.1 * (s - 1.0).max(0.0)).clamp(0.5, 24.0);
                let vib_d = (0.14 * s).clamp(0.02, 0.95);
                let bits = (12.0 - 2.0 * s.sqrt()).round().clamp(2.0, 14.0) as u32;
                let crush_mix = (0.22 * s).clamp(0.04, 0.95);
                format!(
                    "highpass=f={hp:.0},lowpass=f={lp:.0},vibrato=f={vib_f:.2}:d={vib_d:.2},acrusher=bits={bits}:mode=lin:mix={crush_mix:.2}"
                )
            }
            EffectKind::Phonk => {
                // Drift Phonk / Brazilian Phonk audio chain scaled dynamically by `fx.intensity`:
                // massive 808 sub-bass slam, crisp cowbell treble bite, gritty phonk overdrive/tape crush, and dark warehouse echo!
                let bass_g = (14.0 * s.sqrt()).clamp(3.0, 36.0);
                let treble_g = (5.5 * s.sqrt()).clamp(1.0, 22.0);
                let drive = (1.35 + 0.65 * (s - 1.0).max(0.0)).clamp(1.0, 12.0);
                let bits = (11.0 - 3.0 * s.sqrt()).round().clamp(2.0, 14.0) as u32;
                let crush_mix = (0.26 * s.sqrt()).clamp(0.06, 0.85);
                let e1 = (0.34 + 0.08 * (s - 1.0).max(0.0)).clamp(0.10, 0.78);
                let e2 = (0.20 + 0.07 * (s - 1.0).max(0.0)).clamp(0.06, 0.66);
                format!(
                    "bass=g={bass_g:.1}:f=75:w=0.6,treble=g={treble_g:.1}:f=3200,volume={drive:.2},acrusher=bits={bits}:mode=log:mix={crush_mix:.2},aecho=0.8:0.82:55|110:{e1:.2}|{e2:.2},alimiter=limit=0.92"
                )
            }
            EffectKind::Tuff => {
                // Hard "Tuff" edit audio chain scaled dynamically by `fx.intensity`:
                // deep sub-bass punch, crisp presence edge, hard limiting, and dark stadium reverb tail!
                let bass_g = (11.5 * s.sqrt()).clamp(2.5, 32.0);
                let treble_g = (4.5 * s.sqrt()).clamp(1.0, 18.0);
                let drive = (1.25 + 0.45 * (s - 1.0).max(0.0)).clamp(1.0, 10.0);
                let e1 = (0.38 + 0.09 * (s - 1.0).max(0.0)).clamp(0.12, 0.82);
                let e2 = (0.24 + 0.08 * (s - 1.0).max(0.0)).clamp(0.08, 0.72);
                format!(
                    "bass=g={bass_g:.1}:f=65:w=0.7,treble=g={treble_g:.1}:f=4500,volume={drive:.2},aecho=0.85:0.85:70|150:{e1:.2}|{e2:.2},alimiter=limit=0.95"
                )
            }
            _ => continue,
        };
        parts.push(format!(
            "{cur_in}asplit[{tag}a][{tag}b];[{tag}a]volume=enable='{expr}':volume=0[{tag}ac];[{tag}b]{chain},volume=enable='not({expr})':volume=0[{tag}bc];[{tag}ac][{tag}bc]amix=inputs=2:duration=first:normalize=0{stage_out}"
        ));
        cur_in = stage_out;
    }

    Some(parts.join(";"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_and_compiles_timed_video_effects() {
        let mut zoom = VideoEffect::new(1, EffectKind::ZoomIn, 1.0, 5.0);
        zoom.end_secs = 2.5;
        let flash = VideoEffect::new(2, EffectKind::Flash, 2.0, 5.0);

        let before = evaluate_effects_preview(&[zoom.clone(), flash.clone()], 0.2);
        assert!((before.zoom_factor - 1.0).abs() < 1e-4);
        assert!(before.color_wash.is_none());

        let during = evaluate_effects_preview(&[zoom.clone(), flash.clone()], 2.05);
        assert!(during.zoom_factor > 1.2);
        assert!(during.color_wash.is_some());

        let filters = compile_post_composite_effects_ffmpeg_filters(&[zoom.clone(), flash.clone()], 0.5, 4.0, 1.0, 640, 360);
        assert!(filters.len() >= 10);
        assert!(filters[0].contains("eval=frame") && filters[0].contains("crop="));
        assert!(filters[1].contains("drawbox="));

        // Toggling `main_clip_only = true` routes the effect into pre-composite (`compile_effects_ffmpeg_filters`)
        let mut main_zoom = zoom;
        main_zoom.main_clip_only = true;
        let pre_filters = compile_effects_ffmpeg_filters(&[main_zoom, flash], 0.5, 4.0, 1.0, 640, 360);
        assert_eq!(pre_filters.len(), 1);
        assert!(pre_filters[0].contains("crop="));

        // Invert Colors live preview pixel shader + FFmpeg filter
        let mut inv = VideoEffect::new(3, EffectKind::Invert, 0.5, 4.0);
        inv.end_secs = 2.0;
        let eval_inv = evaluate_effects_preview(&[inv.clone()], 1.0);
        assert!(eval_inv.invert);
        assert!(eval_inv.has_pixel_fx());
        let src = vec![240u8, 20, 10, 255, 0, 255, 128, 255];
        let dst = apply_pixel_effects_preview(&src, 2, 1, &eval_inv);
        assert_eq!(&dst[0..4], &[15, 235, 245, 255]);
        assert_eq!(&dst[4..8], &[255, 0, 127, 255]);
        let inv_filters = compile_post_composite_effects_ffmpeg_filters(&[inv], 0.0, 4.0, 1.0, 640, 360);
        assert_eq!(inv_filters.len(), 1);
        assert!(
            inv_filters[0].contains("negate=negate_alpha=0")
                && inv_filters[0].contains("enable='between(t,")
        );

        // Verify ALL 4 live pixel preview FX (Invert, Grayscale, Blur, RGB Split) on a sharp colorful frame
        let (w, h) = (64usize, 32usize);
        let mut pattern = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                if x < w / 2 {
                    pattern[o..o + 4].copy_from_slice(&[240, 20, 10, 255]);
                } else {
                    pattern[o..o + 4].copy_from_slice(&[10, 40, 245, 255]);
                }
            }
        }

        // Grayscale collapses saturation to 0
        let mut gs = VideoEffect::new(4, EffectKind::Grayscale, 0.0, 4.0);
        gs.end_secs = 2.0;
        let eval_gs = evaluate_effects_preview(&[gs], 1.0);
        assert!(eval_gs.has_pixel_fx());
        let out_gs = apply_pixel_effects_preview(&pattern, w, h, &eval_gs);
        assert_eq!(out_gs[0], out_gs[1]);
        assert_eq!(out_gs[1], out_gs[2]);

        // Blur softens the sharp red/blue edge at x = w/2
        let mut bl = VideoEffect::new(5, EffectKind::Blur, 0.0, 4.0);
        bl.end_secs = 2.0;
        let eval_bl = evaluate_effects_preview(&[bl], 1.0);
        assert!(eval_bl.has_pixel_fx());
        let out_bl = apply_pixel_effects_preview(&pattern, w, h, &eval_bl);
        let seam_o = ((h / 2) * w + (w / 2)) * 4;
        assert!(
            out_bl[seam_o] > 60 && out_bl[seam_o + 2] > 60,
            "blur should blend red and blue across seam, got {:?}",
            &out_bl[seam_o..seam_o + 4]
        );

        // RGB Split shifts red right and blue left across the seam
        let mut rgb = VideoEffect::new(6, EffectKind::RgbSplit, 0.0, 4.0);
        rgb.end_secs = 2.0;
        let eval_rgb = evaluate_effects_preview(&[rgb], 1.0);
        assert!(eval_rgb.has_pixel_fx());
        let out_rgb = apply_pixel_effects_preview(&pattern, w, h, &eval_rgb);
        let left_near_seam = ((h / 2) * w + (w / 2 - 2)) * 4;
        assert!(
            out_rgb[left_near_seam] > 200 && out_rgb[left_near_seam + 2] > 200,
            "rgb split should bring blue channel into red side near seam, got {:?}",
            &out_rgb[left_near_seam..left_near_seam + 4]
        );
    }

    #[test]
    fn v2_targeted_region_color_shift_heaven_lost_media_and_nightmare() {
        // Zoom must NOT expose Targeted Area W/H (only Focus X/Y)
        assert!(!EffectKind::Zoom.supports_region());
        assert!(EffectKind::Zoom.uses_focus_point());

        // ColorShift with region=None must affect ALL pixels even when another targeted effect is active!
        let (w, h) = (32usize, 32usize);
        let img = vec![100u8; w * h * 4];
        let mut cs = VideoEffect::new(1, EffectKind::ColorShift, 0.0, 4.0);
        cs.color = [255, 0, 0];
        cs.tint_strength = 0.6;
        cs.region = None;
        let mut targeted_inv = VideoEffect::new(2, EffectKind::Invert, 0.0, 4.0);
        targeted_inv.region = Some([0.25, 0.25, 0.5, 0.5]);

        let ev = evaluate_effects_preview(&[cs.clone(), targeted_inv], 1.0);
        assert!(ev.post_composite_subset().has_pixel_fx());
        let out = apply_pixel_effects_preview(&img, w, h, &ev);
        // Corner pixel (0,0) is OUTSIDE targeted_inv, so it MUST still be red-tinted by full-screen ColorShift!
        assert!(
            out[0] > 160 && out[1] < 80,
            "ColorShift with region=None must tint corners too, got {:?}",
            &out[0..4]
        );

        // Post-composite filter compiles ColorShift, Nightmare, Heaven, and LostMedia
        let nm = VideoEffect::new(3, EffectKind::Nightmare, 0.0, 4.0);
        let hv = VideoEffect::new(4, EffectKind::Heaven, 0.0, 4.0);
        let lm = VideoEffect::new(5, EffectKind::LostMedia, 0.0, 4.0);
        let post = compile_post_composite_effects_ffmpeg_filters(
            &[cs, nm.clone(), hv.clone(), lm.clone()],
            0.0,
            4.0,
            1.0,
            640,
            360,
        );
        assert_eq!(post.len(), 4);

        // Heaven brightens a mid-gray frame; LostMedia introduces scanlines/warmth; Nightmare crushes/inverts
        // None of Nightmare/Heaven/LostMedia draw center-box vignette overlays or shake the screen!
        let ev_nm = evaluate_effects_preview(&[nm.clone()], 1.0);
        assert_eq!(ev_nm.shake_offset_norm, (0.0, 0.0), "Nightmare must not shake the screen");
        assert!((ev_nm.zoom_factor - 1.0).abs() < 1e-5, "Nightmare must not zoom the screen");
        assert_eq!(ev_nm.vignette_alpha, 0.0, "Nightmare must not draw square vignette border");

        let ev_hv = evaluate_effects_preview(&[hv.clone()], 1.0);
        assert_eq!(ev_hv.vignette_alpha, 0.0, "Heaven must not draw square vignette border");
        let out_hv = apply_pixel_effects_preview(&img, w, h, &ev_hv);
        assert!(out_hv[0] > 140, "Heaven should brighten frame, got {}", out_hv[0]);

        let ev_lm = evaluate_effects_preview(&[lm.clone()], 1.0);
        assert_eq!(ev_lm.vignette_alpha, 0.0, "LostMedia must not draw square vignette border");
        let out_lm = apply_pixel_effects_preview(&img, w, h, &ev_lm);
        assert_ne!(out_lm, img, "LostMedia must transform frame");

        // Audio filter compiles for Nightmare, Heaven, and LostMedia
        let afx = compile_effects_audio_filter(
            &[nm.clone(), hv.clone(), lm.clone()],
            0.0,
            4.0,
            1.0,
            "[ain]",
            "[aout]",
        )
        .expect("audio FX must compile");
        assert!(afx.contains("acrusher"));
        assert!(afx.contains("aecho"));
        assert!(afx.contains("lowpass=f="));

        // 1) Extreme strength scaling (> 300%): Heaven gets strictly brighter at 600% than at 300%,
        //    and Nightmare/Heaven/LostMedia audio chains scale dynamically with intensity!
        let dark_img: Vec<u8> = [22u8, 22, 22, 255].repeat(w * h);
        let mut hv3 = hv.clone();
        hv3.intensity = 3.0;
        let mut hv8 = hv.clone();
        hv8.intensity = 8.0;
        let out_hv3 = apply_pixel_effects_preview(&dark_img, w, h, &evaluate_effects_preview(&[hv3.clone()], 1.0));
        let out_hv8 = apply_pixel_effects_preview(&dark_img, w, h, &evaluate_effects_preview(&[hv8.clone()], 1.0));
        assert!(
            out_hv8[0] > out_hv3[0] + 30,
            "Heaven at 800% ({}) must be noticeably brighter than at 300% ({})",
            out_hv8[0],
            out_hv3[0]
        );

        // High-strength audio filter scaling check for Nightmare, Heaven, and LostMedia
        let mut nm_hi = nm.clone();
        nm_hi.intensity = 6.0;
        let afx_nm_1 = compile_effects_audio_filter(&[nm], 0.0, 4.0, 1.0, "[a]", "[b]").unwrap();
        let afx_nm_6 = compile_effects_audio_filter(&[nm_hi], 0.0, 4.0, 1.0, "[a]", "[b]").unwrap();
        assert_ne!(afx_nm_1, afx_nm_6, "Nightmare audio FX must scale with strength");

        let afx_hv_1 = compile_effects_audio_filter(&[hv], 0.0, 4.0, 1.0, "[a]", "[b]").unwrap();
        let afx_hv_8 = compile_effects_audio_filter(&[hv8], 0.0, 4.0, 1.0, "[a]", "[b]").unwrap();
        assert_ne!(afx_hv_1, afx_hv_8, "Heaven audio FX must scale with strength");

        let mut lm_hi = lm.clone();
        lm_hi.intensity = 5.0;
        let afx_lm_1 = compile_effects_audio_filter(&[lm.clone()], 0.0, 4.0, 1.0, "[a]", "[b]").unwrap();
        let afx_lm_5 = compile_effects_audio_filter(&[lm_hi], 0.0, 4.0, 1.0, "[a]", "[b]").unwrap();
        assert_ne!(afx_lm_1, afx_lm_5, "Lost Media audio FX must scale with strength");

        // 2) Lost Media toggles (Scanlines, Rolling Line, Bottom Noise Bar, Glitch Lines, Random Noise)
        //    each independently toggle distinct behavior in both preview and FFmpeg export!
        let mut lm_clean = lm.clone();
        lm_clean.lost_media_scanlines = false;
        lm_clean.lost_media_tracking_bar = false;
        lm_clean.lost_media_bottom_bar = false;
        lm_clean.lost_media_glitch_lines = false;
        lm_clean.lost_media_noise = false;
        let out_lm_clean = apply_pixel_effects_preview(&img, w, h, &evaluate_effects_preview(&[lm_clean.clone()], 1.0));
        let out_lm_full = apply_pixel_effects_preview(&img, w, h, &evaluate_effects_preview(&[lm.clone()], 1.0));
        assert_ne!(out_lm_clean, out_lm_full, "Disabling Lost Media toggles must change output");
        let f_clean = compile_post_composite_effects_ffmpeg_filters(&[lm_clean.clone()], 0.0, 4.0, 1.0, 320, 180);
        let f_full = compile_post_composite_effects_ffmpeg_filters(&[lm], 0.0, 4.0, 1.0, 320, 180);
        assert!(!f_clean[0].contains("drawgrid="), "scanlines=false must omit drawgrid");
        assert!(!f_clean[0].contains("drawbox="), "glitch_lines=false must omit dropout drawboxes");
        assert!(!f_clean[0].contains("noise="), "all noise/bars=false must omit noise filters");
        assert!(!f_clean[0].contains("mod(n*13,H)"), "tracking_bar=false must omit rolling tracking bar");
        assert!(!f_clean[0].contains("y=H-"), "bottom_bar=false must omit bottom noise bar");
        assert!(
            f_full[0].contains("drawgrid=")
                && f_full[0].contains("drawbox=")
                && f_full[0].contains("mod(n*13,H)")
                && f_full[0].contains("y=H-")
                && f_full[0].contains("noise=")
        );

        // Verify each individual artifact toggle works standalone
        let mut lm_trk = lm_clean.clone();
        lm_trk.lost_media_tracking_bar = true;
        let f_trk = compile_post_composite_effects_ffmpeg_filters(&[lm_trk], 0.0, 4.0, 1.0, 320, 180);
        assert!(f_trk[0].contains("mod(n*13,H)") && !f_trk[0].contains("y=H-") && !f_trk[0].contains("drawbox="));

        let mut lm_bot = lm_clean.clone();
        lm_bot.lost_media_bottom_bar = true;
        let f_bot = compile_post_composite_effects_ffmpeg_filters(&[lm_bot], 0.0, 4.0, 1.0, 320, 180);
        assert!(f_bot[0].contains("y=H-") && !f_bot[0].contains("mod(n*13,H)") && !f_bot[0].contains("drawbox="));

        let mut lm_gl = lm_clean.clone();
        lm_gl.lost_media_glitch_lines = true;
        let f_gl = compile_post_composite_effects_ffmpeg_filters(&[lm_gl], 0.0, 4.0, 1.0, 320, 180);
        assert!(f_gl[0].contains("drawbox=") && !f_gl[0].contains("mod(n*13,H)") && !f_gl[0].contains("y=H-"));
    }

    #[test]
    fn phonk_and_tuff_filters_and_audio_disable_toggle_work_in_preview_and_ffmpeg() {
        let (w, h) = (32, 32);
        let mut img = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let o = (y * w + x) * 4;
                img[o] = ((x * 8) as u8).clamp(20, 220);
                img[o + 1] = ((y * 8) as u8).clamp(20, 220);
                img[o + 2] = 128;
                img[o + 3] = 255;
            }
        }

        let ph = VideoEffect::new(10, EffectKind::Phonk, 0.0, 2.0);
        let tf = VideoEffect::new(11, EffectKind::Tuff, 0.0, 2.0);

        // Live preview pixel transforms & beat/impact zoom
        let ev_ph = evaluate_effects_preview(&[ph.clone()], 0.02);
        assert!(ev_ph.post_zoom_factor > 1.01, "Phonk beat pump must punch zoom on beat");
        let out_ph = apply_pixel_effects_preview(&img, w, h, &ev_ph);
        assert_ne!(out_ph, img, "Phonk must transform frame");

        let ev_tf = evaluate_effects_preview(&[tf.clone()], 0.02);
        assert!(ev_tf.post_zoom_factor > 1.01, "Tuff entry impact must punch zoom");
        let out_tf = apply_pixel_effects_preview(&img, w, h, &ev_tf);
        assert_ne!(out_tf, img, "Tuff must transform frame");
        assert_ne!(out_ph, out_tf, "Phonk and Tuff must produce distinct visual looks");

        // Audio disable toggle works for ALL 5 audio-affecting video filters
        for kind in [
            EffectKind::Nightmare,
            EffectKind::Heaven,
            EffectKind::LostMedia,
            EffectKind::Phonk,
            EffectKind::Tuff,
        ] {
            let mut fx = VideoEffect::new(20, kind, 0.0, 2.0);
            assert!(fx.audio_enabled, "{kind:?} should enable audio filter by default");
            assert!(
                compile_effects_audio_filter(&[fx.clone()], 0.0, 2.0, 1.0, "[0:a]", "[aout]").is_some(),
                "{kind:?} must compile audio filter when audio_enabled=true"
            );
            fx.audio_enabled = false;
            assert!(!fx.has_active_audio_filter());
            assert!(
                compile_effects_audio_filter(&[fx.clone()], 0.0, 2.0, 1.0, "[0:a]", "[aout]").is_none(),
                "{kind:?} must skip audio filter when audio_enabled=false"
            );
            // Video filter still compiles when audio is disabled
            let vf = compile_post_composite_effects_ffmpeg_filters(&[fx], 0.0, 2.0, 1.0, 160, 120);
            assert!(!vf.is_empty(), "{kind:?} video filter must remain active when audio_enabled=false");
        }

        // End-to-end FFmpeg validation of Phonk and Tuff video + audio filtergraphs
        for (name, fx) in [("phonk", ph), ("tuff", tf)] {
            let vf = compile_post_composite_effects_ffmpeg_filters(&[fx.clone()], 0.0, 1.0, 1.0, 160, 120);
            let af = compile_effects_audio_filter(&[fx], 0.0, 1.0, 1.0, "[1:a]", "[aout]")
                .expect("audio filter");
            let filter_complex = format!("[0:v]{}[vout];{af}", vf.join(","));
            let out = crate::platform::tool_command("ffmpeg")
                .args([
                    "-v", "error", "-y",
                    "-f", "lavfi", "-i", "testsrc=size=160x120:rate=24:duration=1",
                    "-f", "lavfi", "-i", "sine=frequency=220:sample_rate=48000:duration=1",
                    "-filter_complex", &filter_complex,
                    "-map", "[vout]", "-map", "[aout]",
                    "-f", "null", "-",
                ])
                .output()
                .expect("run ffmpeg filter validation");
            assert!(
                out.status.success(),
                "{name} FFmpeg filtergraph failed: {}\nfilter_complex={filter_complex}",
                String::from_utf8_lossy(&out.stderr)
            );
        }

        // Real Audio Beat-Sync Phonk analysis + Tuff Color Shifter strength check
        // Build a synthetic 2.0s audio file with sharp 60Hz bass kicks at t=0.5s and t=1.2s
        let dir = tempfile::tempdir().expect("tempdir");
        let kick_wav = dir.path().join("kicks.wav");
        let kick_gen = crate::platform::tool_command("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "aevalsrc='sin(2*PI*65*t)*(between(t,0.48,0.58)+between(t,1.18,1.28))':s=48000:d=2.0",
                "-c:a",
                "pcm_s16le",
            ])
            .arg(&kick_wav)
            .output()
            .expect("generate kick wav");
        assert!(
            kick_gen.status.success(),
            "kick wav gen failed: {}",
            String::from_utf8_lossy(&kick_gen.stderr)
        );
        let beat_env = analyze_timeline_beat_envelope(
            &[BeatAudioSource {
                path: kick_wav,
                audio_track: None,
                source_start_secs: 0.0,
                source_end_secs: Some(2.0),
                timeline_start_secs: 0.0,
                timeline_end_secs: 2.0,
                playback_speed: 1.0,
                volume: 1.0,
                loop_audio: false,
            }],
            2.0,
        );
        assert!(
            beat_env.beat_times.len() >= 2,
            "expected >=2 detected bass beats, got {:?}",
            beat_env.beat_times
        );
        assert!(
            beat_env.sample_at(0.52) > 0.5 && beat_env.sample_at(0.15) < 0.15,
            "beat envelope must spike on bass kick (0.52s={}) and stay quiet in silence (0.15s={})",
            beat_env.sample_at(0.52),
            beat_env.sample_at(0.15)
        );

        let mut ph_sync = VideoEffect::new(30, EffectKind::Phonk, 0.0, 2.0);
        ph_sync.phonk_pulse_mode = PhonkPulseMode::AudioBeatSync;
        let ev_kick = evaluate_effects_preview_with_beats(&[ph_sync.clone()], 0.52, Some(&beat_env));
        let ev_quiet = evaluate_effects_preview_with_beats(&[ph_sync.clone()], 0.15, Some(&beat_env));
        assert!(
            ev_kick.post_zoom_factor > ev_quiet.post_zoom_factor + 0.03,
            "Audio Beat Sync Phonk must zoom-pump harder on the kick ({}) than in silence ({})",
            ev_kick.post_zoom_factor,
            ev_quiet.post_zoom_factor
        );
        let vf_sync = compile_post_composite_effects_ffmpeg_filters_with_beats(
            &[ph_sync.clone()],
            0.0,
            2.0,
            1.0,
            160,
            120,
            &beat_env.beat_times,
        );
        assert!(
            vf_sync[0].contains("between(t\\,") && !vf_sync[0].contains("drawbox="),
            "Audio Beat Sync Phonk (color_flash=false) must beat-zoom without color flash drawbox: {}",
            vf_sync[0]
        );
        let mut ph_flash = ph_sync;
        ph_flash.phonk_color_flash = true;
        let vf_flash = compile_post_composite_effects_ffmpeg_filters_with_beats(
            &[ph_flash.clone()],
            0.0,
            2.0,
            1.0,
            160,
            120,
            &beat_env.beat_times,
        );
        assert!(
            vf_flash[0].contains("drawbox="),
            "Audio Beat Sync Phonk (color_flash=true) must include color flash drawbox: {}",
            vf_flash[0]
        );
        // Validate Audio Beat Sync zoom + flash filtergraph executes cleanly in FFmpeg
        let sync_fc = format!("[0:v]{}[vout]", vf_flash.join(","));
        let sync_out = crate::platform::tool_command("ffmpeg")
            .args([
                "-v", "error", "-y",
                "-f", "lavfi", "-i", "testsrc=size=160x120:rate=24:duration=2",
                "-filter_complex", &sync_fc,
                "-map", "[vout]",
                "-f", "null", "-",
            ])
            .output()
            .expect("validate phonk audio beat sync ffmpeg graph");
        assert!(
            sync_out.status.success(),
            "Phonk Audio Beat Sync FFmpeg filtergraph failed: {}\nfc={sync_fc}",
            String::from_utf8_lossy(&sync_out.stderr)
        );

        // Tuff Color Shifter toggle + independent strength bar
        let mut tf_no_cs = VideoEffect::new(31, EffectKind::Tuff, 0.0, 2.0);
        tf_no_cs.tuff_color_shift = false;
        let mut tf_cs = tf_no_cs.clone();
        tf_cs.tuff_color_shift = true;
        tf_cs.color = [235, 32, 64];
        tf_cs.tuff_color_shift_strength = 1.6;
        let out_tf_no_cs = apply_pixel_effects_preview(
            &img,
            w,
            h,
            &evaluate_effects_preview(&[tf_no_cs.clone()], 1.0),
        );
        let out_tf_cs =
            apply_pixel_effects_preview(&img, w, h, &evaluate_effects_preview(&[tf_cs.clone()], 1.0));
        assert_ne!(
            out_tf_no_cs, out_tf_cs,
            "Enabling Tuff Color Shifter must visibly tint the frame"
        );
        let vf_tf_no_cs = compile_post_composite_effects_ffmpeg_filters(
            &[tf_no_cs.clone()],
            0.0,
            2.0,
            1.0,
            160,
            120,
        );
        let vf_tf_cs =
            compile_post_composite_effects_ffmpeg_filters(&[tf_cs], 0.0, 2.0, 1.0, 160, 120);
        assert_ne!(
            vf_tf_no_cs[0], vf_tf_cs[0],
            "Tuff Color Shifter export filter must differ from neutral Tuff"
        );
        assert!(
            vf_tf_cs[0].contains("lutrgb=") && vf_tf_cs[0].contains("*0.8320"),
            "Tuff Color Shifter export filter must apply the calibrated color-shift mix LUT: {}",
            vf_tf_cs[0]
        );

        // Phonk independent Beat Bump strength + Custom Manual Beat Timestamps (preview & FFmpeg export)
        let mut ph_custom = VideoEffect::new(32, EffectKind::Phonk, 0.0, 2.0);
        ph_custom.phonk_pulse_mode = PhonkPulseMode::AudioBeatSync;
        ph_custom.phonk_custom_beats = Some(vec![0.35, 1.15]);
        ph_custom.phonk_bump_strength = 0.0;
        let ev_zero_bump = evaluate_effects_preview_with_beats(&[ph_custom.clone()], 0.36, None);
        assert!(
            (ev_zero_bump.post_zoom_factor - 1.0).abs() < 0.001,
            "Phonk with bump_strength=0 must not zoom-pump (got {})",
            ev_zero_bump.post_zoom_factor
        );
        ph_custom.phonk_bump_strength = 2.5;
        let ev_big_bump = evaluate_effects_preview_with_beats(&[ph_custom.clone()], 0.36, None);
        let ev_between = evaluate_effects_preview_with_beats(&[ph_custom.clone()], 0.90, None);
        assert!(
            ev_big_bump.post_zoom_factor > 1.14 && ev_between.post_zoom_factor < 1.01,
            "Phonk custom beat at 0.35s with bump=2.5 must zoom hard at 0.36s ({}) and relax at 0.90s ({})",
            ev_big_bump.post_zoom_factor,
            ev_between.post_zoom_factor
        );
        let vf_custom = compile_post_composite_effects_ffmpeg_filters_with_beats(
            &[ph_custom],
            0.0,
            2.0,
            1.0,
            160,
            120,
            &[],
        );
        assert!(
            vf_custom[0].contains("between(t\\,0.350\\,") && vf_custom[0].contains("between(t\\,1.150\\,"),
            "Phonk custom beats must compile directly into FFmpeg zoom pump even with empty auto beats: {}",
            vf_custom[0]
        );

        // Regression test: 220 beats spanning 0.25s..61.85s (past the 50.7s exp(+710)=inf threshold!)
        // must NOT overflow FFmpeg's `av_expr_parse` stack/node limit OR evaluate `0 * inf = NaN`!
        let many_beats: Vec<f64> = (0..220).map(|i| 0.25 + i as f64 * 0.28).collect();
        let mut ph_long = VideoEffect::new(33, EffectKind::Phonk, 0.0, 65.0);
        ph_long.end_secs = 65.0;
        ph_long.phonk_pulse_mode = PhonkPulseMode::AudioBeatSync;
        ph_long.phonk_color_flash = true;
        let vf_long = compile_post_composite_effects_ffmpeg_filters_with_beats(
            &[ph_long],
            0.0,
            65.0,
            1.0,
            320,
            240,
            &many_beats,
        );
        assert!(
            vf_long[0].contains("58.770") || vf_long[0].contains("61.570"),
            "Long Phonk filter must include beats past 50.7s: {}",
            &vf_long[0][vf_long[0].len().saturating_sub(200)..]
        );
        let long_fc = format!("[0:v]{}[vout]", vf_long.join(","));
        let long_out = crate::platform::tool_command("ffmpeg")
            .args([
                "-v", "error", "-y",
                "-f", "lavfi", "-i", "testsrc=size=320x240:rate=24:duration=1",
                "-filter_complex", &long_fc,
                "-map", "[vout]",
                "-f", "null", "-",
            ])
            .output()
            .expect("validate 220-beat phonk ffmpeg graph");
        assert!(
            long_out.status.success(),
            "220-beat Phonk FFmpeg filtergraph (0..62s) must not hit eval ENOMEM or NaN: {}",
            String::from_utf8_lossy(&long_out.stderr)
        );

        // Independent Phonk Flash strength meter: works even with bump_strength = 0.0 and scales export alpha
        let mut ph_fl = VideoEffect::new(34, EffectKind::Phonk, 0.0, 2.0);
        ph_fl.phonk_pulse_mode = PhonkPulseMode::AudioBeatSync;
        ph_fl.phonk_custom_beats = Some(vec![0.5]);
        ph_fl.phonk_bump_strength = 0.0;
        ph_fl.phonk_color_flash = true;
        ph_fl.phonk_flash_strength = 2.0;
        let vf_fl = compile_post_composite_effects_ffmpeg_filters_with_beats(
            &[ph_fl.clone()],
            0.0,
            2.0,
            1.0,
            160,
            120,
            &[],
        );
        assert!(
            vf_fl[0].contains("@0.400:") && !vf_fl[0].contains("eval=frame"),
            "Phonk flash_strength=2.0 with bump_strength=0.0 must emit @0.400 drawbox without scale zoom: {}",
            vf_fl[0]
        );
        let ev_fl = evaluate_effects_preview_with_beats(&[ph_fl.clone()], 0.51, None);
        assert!((ev_fl.post_zoom_factor - 1.0).abs() < 0.001);
        let out_fl_hi = apply_pixel_effects_preview(&img, w, h, &ev_fl);
        ph_fl.phonk_flash_strength = 0.0;
        let ev_fl0 = evaluate_effects_preview_with_beats(&[ph_fl], 0.51, None);
        let out_fl_lo = apply_pixel_effects_preview(&img, w, h, &ev_fl0);
        assert_ne!(
            out_fl_hi, out_fl_lo,
            "Phonk flash_strength must visibly change live preview flash intensity independently of bump_strength"
        );

        // Custom BPM & optional RGB Split toggle in Phonk mode (preview + FFmpeg export)
        let mut ph_bpm = VideoEffect::new(35, EffectKind::Phonk, 0.0, 3.0);
        ph_bpm.phonk_pulse_mode = PhonkPulseMode::Fixed130Bpm;
        ph_bpm.phonk_bpm = 60.0; // 1.0s period
        ph_bpm.phonk_rgb_split = false;
        let ev_at_1s = evaluate_effects_preview_with_beats(&[ph_bpm.clone()], 1.01, None);
        let ev_at_half = evaluate_effects_preview_with_beats(&[ph_bpm.clone()], 0.50, None);
        assert!(
            ev_at_1s.post_zoom_factor > ev_at_half.post_zoom_factor + 0.04,
            "Custom 60 BPM Phonk must pump at 1.01s ({}) and relax at 0.50s ({})",
            ev_at_1s.post_zoom_factor,
            ev_at_half.post_zoom_factor
        );
        let vf_bpm = compile_post_composite_effects_ffmpeg_filters(&[ph_bpm], 0.0, 3.0, 1.0, 160, 120);
        assert!(
            vf_bpm[0].contains("1.0000") && !vf_bpm[0].contains("rgbashift"),
            "60 BPM Phonk with rgb_split=false must use 1.0000s period and omit rgbashift: {}",
            vf_bpm[0]
        );

        // Independent BPM Color Flash works even when Beat Pump is Off (both preview & FFmpeg export)
        let mut ph_fl_bpm = VideoEffect::new(36, EffectKind::Phonk, 0.0, 3.0);
        ph_fl_bpm.phonk_pulse = false;
        ph_fl_bpm.phonk_pulse_mode = PhonkPulseMode::Off;
        ph_fl_bpm.phonk_color_flash = true;
        ph_fl_bpm.phonk_flash_mode = PhonkFlashMode::Bpm;
        ph_fl_bpm.phonk_flash_bpm = 120.0; // 0.5000s period
        ph_fl_bpm.phonk_flash_strength = 1.5;
        let out_on_beat = apply_pixel_effects_preview(
            &img,
            w,
            h,
            &evaluate_effects_preview_with_beats(&[ph_fl_bpm.clone()], 0.505, None),
        );
        let out_off_beat = apply_pixel_effects_preview(
            &img,
            w,
            h,
            &evaluate_effects_preview_with_beats(&[ph_fl_bpm.clone()], 0.85, None),
        );
        assert_ne!(
            out_on_beat, out_off_beat,
            "Independent 120 BPM Color Flash must visibly flash at 0.505s even when Beat Pump is Off"
        );
        let vf_fl_bpm =
            compile_post_composite_effects_ffmpeg_filters(&[ph_fl_bpm], 0.0, 3.0, 1.0, 160, 120);
        assert!(
            vf_fl_bpm[0].contains("drawbox=") && vf_fl_bpm[0].contains("0.5000"),
            "Independent 120 BPM Color Flash must emit 0.5000s drawbox expression: {}",
            vf_fl_bpm[0]
        );
    }

    #[test]
    fn shake_speed_scales_oscillation_frequency_in_preview_and_export() {
        let mut fast = VideoEffect::new(40, EffectKind::Shake, 0.0, 4.0);
        fast.intensity = 1.0;
        fast.shake_speed = 1.0;

        let mut slow = fast.clone();
        slow.shake_speed = 0.2;

        let vf_fast =
            compile_post_composite_effects_ffmpeg_filters(&[fast.clone()], 0.0, 4.0, 1.0, 320, 180);
        let vf_slow =
            compile_post_composite_effects_ffmpeg_filters(&[slow.clone()], 0.0, 4.0, 1.0, 320, 180);
        assert!(
            vf_fast.iter().any(|f| f.contains("53.00")),
            "1.0x shake should emit 53.00 rad/s freq: {vf_fast:?}"
        );
        assert!(
            vf_slow.iter().any(|f| f.contains("10.60")),
            "0.2x shake should emit 10.60 rad/s freq: {vf_slow:?}"
        );

        // Preview parity: at t=0.03s, slow shake (0.2x) should move smoothly in the same direction
        // as 1.0x shake at t=0.006s (exact 5x time-scale invariance!)
        let ev_slow = evaluate_effects_preview(&[slow], 0.03);
        let ev_fast_equiv = evaluate_effects_preview(&[fast], 0.006);
        assert!(
            (ev_slow.shake_offset_norm.0 - ev_fast_equiv.shake_offset_norm.0).abs() < 1e-4
                && (ev_slow.shake_offset_norm.1 - ev_fast_equiv.shake_offset_norm.1).abs() < 1e-4,
            "Preview shake at 0.2x speed @ 0.03s ({:?}) must match 1.0x speed @ 0.006s ({:?})",
            ev_slow.shake_offset_norm,
            ev_fast_equiv.shake_offset_norm
        );
    }

    #[test]
    fn heaven_mode_ffmpeg_export_blends_in_rgb_not_purple_yuv() {
        let fx = VideoEffect::new(50, EffectKind::Heaven, 0.0, 2.0);
        let filters = compile_post_composite_effects_ffmpeg_filters(&[fx], 0.0, 2.0, 1.0, 160, 160);
        assert_eq!(filters.len(), 1);
        assert!(
            filters[0].contains("format=gbrap") || filters[0].contains("format=gbrp"),
            "Heaven blend must force planar RGB (format=gbrap/gbrp): {}",
            filters[0]
        );

        let dir = tempfile::tempdir().expect("tempdir");
        let out_png = dir.path().join("heaven_gray.png");
        let st = crate::platform::tool_command("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=0x303030:s=160x160:d=0.5",
                "-filter_complex",
                &format!("[0:v]{}[v]", filters[0]),
                "-map",
                "[v]",
                "-frames:v",
                "1",
            ])
            .arg(&out_png)
            .status()
            .expect("run ffmpeg heaven");
        assert!(st.success(), "Heaven FFmpeg filter must succeed");
        let img = image::open(&out_png).expect("open heaven png").to_rgb8();
        let px = img.get_pixel(80, 80);
        // Warm golden-white glow on neutral dark gray: R >= G > B (never purple/magenta where B > G!)
        assert!(
            px[0] >= px[1] && px[1] > px[2],
            "Heaven Mode on neutral gray must produce warm golden-white (R>=G>B), not purple/magenta! Got RGB=({}, {}, {})",
            px[0],
            px[1],
            px[2]
        );
    }

    #[test]
    fn preview_and_ffmpeg_export_match_brightness_and_color_across_modes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let w = 160usize;
        let h = 160usize;
        // Build a 4-quadrant test image covering dark, mid, warm, cool tones
        let mut base = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let (r, g, b) = match (x < w / 2, y < h / 2) {
                    (true, true) => (48u8, 48u8, 48u8),     // dark gray
                    (false, true) => (128u8, 128u8, 128u8), // mid gray
                    (true, false) => (190u8, 130u8, 95u8),  // warm skin/orange
                    (false, false) => (70u8, 130u8, 180u8), // cool blue
                };
                let o = (y * w + x) * 4;
                base[o] = r;
                base[o + 1] = g;
                base[o + 2] = b;
                base[o + 3] = 255;
            }
        }
        let in_png = dir.path().join("in.png");
        image::RgbaImage::from_raw(w as u32, h as u32, base.clone())
            .unwrap()
            .save(&in_png)
            .unwrap();

        let make_fx = |kind: EffectKind, inten: f32, extra: &str| {
            let mut fx = VideoEffect::new(1, kind, 0.0, 2.0);
            fx.intensity = inten;
            if kind == EffectKind::LostMedia {
                fx.lost_media_tracking_bar = false;
                fx.lost_media_bottom_bar = false;
                fx.lost_media_glitch_lines = false;
                fx.lost_media_scanlines = false;
                fx.lost_media_noise = false;
            }
            if kind == EffectKind::Phonk {
                fx.phonk_pulse = false;
                fx.phonk_pulse_mode = PhonkPulseMode::Off;
                fx.phonk_grain = extra == "grain";
                fx.phonk_rgb_split = false;
            }
            if kind == EffectKind::Tuff && extra == "cshift" {
                fx.tuff_color_shift = true;
                fx.tuff_color_shift_strength = 1.0;
                fx.color = [220, 60, 180];
            }
            if kind == EffectKind::ColorShift {
                fx.color_temp = if extra == "warm" { 0.8 } else { 0.0 };
                fx.hue_deg = if extra == "hue" { 90.0 } else { 0.0 };
                fx.tint_strength = if extra == "tint" { 0.4 } else { 0.0 };
                fx.color = [220, 80, 160];
            }
            fx
        };

        // (label, kind, intensity, extra, max_abs_dL, max_patch_mae)
        let cases: &[(&str, EffectKind, f32, &str, f64, f64)] = &[
            ("Heaven 0.5", EffectKind::Heaven, 0.5, "", 3.5, 4.0),
            ("Heaven 1.0", EffectKind::Heaven, 1.0, "", 3.5, 4.0),
            ("Heaven 2.0", EffectKind::Heaven, 2.0, "", 3.5, 4.0),
            ("Nightmare 0.5", EffectKind::Nightmare, 0.5, "", 10.0, 14.0),
            ("Nightmare 1.0", EffectKind::Nightmare, 1.0, "", 10.0, 15.0),
            ("Nightmare 2.0", EffectKind::Nightmare, 2.0, "", 12.0, 20.0),
            ("LostMedia 0.5", EffectKind::LostMedia, 0.5, "", 3.0, 4.0),
            ("LostMedia 1.0", EffectKind::LostMedia, 1.0, "", 3.0, 4.0),
            ("LostMedia 2.0", EffectKind::LostMedia, 2.0, "", 3.0, 4.0),
            ("Tuff 1.0", EffectKind::Tuff, 1.0, "", 4.0, 5.0),
            ("Tuff 2.0", EffectKind::Tuff, 2.0, "", 4.0, 5.0),
            ("Tuff+CShift", EffectKind::Tuff, 1.0, "cshift", 4.0, 6.0),
            ("Phonk 1.0", EffectKind::Phonk, 1.0, "", 4.0, 8.0),
            ("Phonk 2.0", EffectKind::Phonk, 2.0, "", 4.0, 8.0),
            ("Phonk+Grain", EffectKind::Phonk, 1.0, "grain", 4.0, 8.0),
            ("ColorShift warm", EffectKind::ColorShift, 1.0, "warm", 2.0, 2.5),
            ("ColorShift tint", EffectKind::ColorShift, 1.0, "tint", 2.0, 2.5),
            ("ColorShift hue", EffectKind::ColorShift, 1.0, "hue", 3.0, 9.0),
            ("Grayscale 1.0", EffectKind::Grayscale, 1.0, "", 2.0, 3.0),
            ("Invert 1.0", EffectKind::Invert, 1.0, "", 1.0, 1.0),
            ("Blur 1.0", EffectKind::Blur, 1.0, "", 1.0, 1.0),
            ("FilmGrain 1.0", EffectKind::FilmGrain, 1.0, "", 3.0, 4.0),
        ];

        for &(label, kind, inten, extra, max_dl, max_mae) in cases {
            let fx = make_fx(kind, inten, extra);
            let ev = evaluate_effects_preview(&[fx.clone()], 0.5);
            let prev = apply_pixel_effects_preview(&base, w, h, &ev);

            let filters = compile_post_composite_effects_ffmpeg_filters(
                &[fx],
                0.0,
                2.0,
                1.0,
                w as u32,
                h as u32,
            );
            let out_png = dir.path().join(format!("{}.png", label.replace([' ', '+'], "_")));
            let st = crate::platform::tool_command("ffmpeg")
                .args(["-y", "-v", "error", "-loop", "1", "-t", "1.0", "-r", "10", "-i"])
                .arg(&in_png)
                .args([
                    "-filter_complex",
                    &format!("[0:v]{}[v]", filters.join(",")),
                    "-map",
                    "[v]",
                    "-ss",
                    "0.5",
                    "-frames:v",
                    "1",
                ])
                .arg(&out_png)
                .status()
                .expect("ffmpeg");
            assert!(st.success(), "ffmpeg failed for {label}");
            let exp_img = image::open(&out_png).unwrap().to_rgba8();
            let exp = exp_img.as_raw();

            let mut p_rgb = [0.0f64; 3];
            let mut e_rgb = [0.0f64; 3];
            let mut q_mae = 0.0f64;
            let mut cnt = 0.0f64;
            for &(cx, cy) in &[(40usize, 40usize), (120, 40), (40, 120), (120, 120)] {
                let mut qp = [0.0f64; 3];
                let mut qe = [0.0f64; 3];
                let mut qn = 0.0f64;
                for y in (cy - 10)..=(cy + 10) {
                    for x in (cx - 10)..=(cx + 10) {
                        let o = (y * w + x) * 4;
                        for c in 0..3 {
                            qp[c] += prev[o + c] as f64;
                            qe[c] += exp[o + c] as f64;
                            p_rgb[c] += prev[o + c] as f64;
                            e_rgb[c] += exp[o + c] as f64;
                        }
                        qn += 1.0;
                        cnt += 1.0;
                    }
                }
                for c in 0..3 {
                    q_mae += ((qp[c] - qe[c]) / qn).abs();
                }
            }
            for c in 0..3 {
                p_rgb[c] /= cnt;
                e_rgb[c] /= cnt;
            }
            let patch_mae = q_mae / 12.0;
            let p_luma = 0.299 * p_rgb[0] + 0.587 * p_rgb[1] + 0.114 * p_rgb[2];
            let e_luma = 0.299 * e_rgb[0] + 0.587 * e_rgb[1] + 0.114 * e_rgb[2];
            let dl = (e_luma - p_luma).abs();
            assert!(
                dl <= max_dl && patch_mae <= max_mae,
                "{label} preview/export mismatch: Prev RGB=({:.1},{:.1},{:.1}) L={:.1} vs Exp RGB=({:.1},{:.1},{:.1}) L={:.1} (|dL|={:.1} > {max_dl} or PatchMAE={:.1} > {max_mae})",
                p_rgb[0], p_rgb[1], p_rgb[2], p_luma,
                e_rgb[0], e_rgb[1], e_rgb[2], e_luma,
                dl, patch_mae
            );
        }
    }
}
