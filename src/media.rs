use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use image::{AnimationDecoder, ImageDecoder};
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct TrackInfo {
    pub track_index: usize,
    pub codec: String,
    pub language: String,
    pub title: String,
}

impl TrackInfo {
    pub fn label(&self) -> String {
        let mut parts = vec![format!("#{}", self.track_index)];
        if !self.language.is_empty() {
            parts.push(self.language.clone());
        }
        if !self.title.is_empty() {
            parts.push(self.title.clone());
        }
        if !self.codec.is_empty() {
            parts.push(format!("({})", self.codec));
        }
        parts.join(" ")
    }

    pub fn is_bitmap_subtitle(&self) -> bool {
        matches!(
            self.codec.to_ascii_lowercase().as_str(),
            "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle" | "xsub" | "pgssub" | "vobsub"
        )
    }
}

#[derive(Debug, Clone)]
pub struct MediaInfo {
    pub path: PathBuf,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration_secs: f64,
    pub video_codec: String,
    pub audio_tracks: Vec<TrackInfo>,
    pub subtitle_tracks: Vec<TrackInfo>,
    pub is_remote: bool,
}

impl MediaInfo {
    pub fn resolution_str(&self) -> String {
        format!("{}x{}", self.width, self.height)
    }

    pub fn summary(&self) -> String {
        let fps_part = if self.fps > 0.0 {
            format!("{:.2} fps", self.fps)
        } else {
            "? fps".to_string()
        };
        let codec_part = if self.video_codec.is_empty() {
            "UNKNOWN".to_string()
        } else {
            self.video_codec.to_uppercase()
        };
        format!(
            "{}  •  {}  •  {}  •  {}  •  {} audio  •  {} subs",
            self.resolution_str(),
            fps_part,
            codec_part,
            format_timestamp(self.duration_secs, true),
            self.audio_tracks.len(),
            self.subtitle_tracks.len()
        )
    }
}

pub fn format_timestamp(seconds: f64, include_ms: bool) -> String {
    let clamped = if seconds.is_finite() && seconds > 0.0 {
        seconds
    } else {
        0.0
    };
    let total_ms = (clamped * 1000.0).round() as u64;
    let hours = total_ms / 3_600_000;
    let rem = total_ms % 3_600_000;
    let minutes = rem / 60_000;
    let rem = rem % 60_000;
    let secs = rem / 1_000;
    let ms = rem % 1_000;

    let base = if hours > 0 {
        format!("{hours:02}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    };

    if include_ms {
        format!("{base}.{ms:03}")
    } else {
        base
    }
}

/// Parse a user-entered or pasted timestamp (`HH:MM:SS.mmm`, `MM:SS.mmm`, `MM:SS`, or seconds).
pub fn parse_timestamp(raw: &str) -> Result<f64, String> {
    let cleaned = raw.trim().replace(',', ".");
    if cleaned.is_empty() {
        return Err("Timestamp is empty.".to_string());
    }

    let parts: Vec<&str> = cleaned.split(':').collect();
    let secs = match parts.len() {
        1 => parts[0]
            .trim()
            .parse::<f64>()
            .map_err(|_| format!("Invalid timestamp '{raw}'"))?,
        2 => {
            let mins = parts[0]
                .trim()
                .parse::<f64>()
                .map_err(|_| format!("Invalid minutes in '{raw}'"))?;
            let s = parts[1]
                .trim()
                .parse::<f64>()
                .map_err(|_| format!("Invalid seconds in '{raw}'"))?;
            if mins < 0.0 || s < 0.0 {
                return Err("Timestamp cannot be negative.".to_string());
            }
            mins * 60.0 + s
        }
        3 => {
            let hrs = parts[0]
                .trim()
                .parse::<f64>()
                .map_err(|_| format!("Invalid hours in '{raw}'"))?;
            let mins = parts[1]
                .trim()
                .parse::<f64>()
                .map_err(|_| format!("Invalid minutes in '{raw}'"))?;
            let s = parts[2]
                .trim()
                .parse::<f64>()
                .map_err(|_| format!("Invalid seconds in '{raw}'"))?;
            if hrs < 0.0 || mins < 0.0 || s < 0.0 {
                return Err("Timestamp cannot be negative.".to_string());
            }
            hrs * 3600.0 + mins * 60.0 + s
        }
        _ => return Err(format!("Unrecognized timestamp format '{raw}'")),
    };

    if !secs.is_finite() || secs < 0.0 {
        return Err("Timestamp must be a non-negative number.".to_string());
    }
    Ok(secs)
}

#[derive(Deserialize)]
struct FfprobeOutput {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
    #[serde(default)]
    format: Option<FfprobeFormat>,
}

#[derive(Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
}

#[derive(Deserialize)]
struct FfprobeSideData {
    rotation: Option<f64>,
}

#[derive(Deserialize)]
struct FfprobeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    avg_frame_rate: Option<String>,
    r_frame_rate: Option<String>,
    duration: Option<String>,
    disposition: Option<FfprobeDisposition>,
    tags: Option<FfprobeTags>,
    #[serde(default)]
    side_data_list: Vec<FfprobeSideData>,
}

#[derive(Deserialize)]
struct FfprobeDisposition {
    attached_pic: Option<u8>,
}

#[derive(Deserialize)]
struct FfprobeTags {
    language: Option<String>,
    title: Option<String>,
    rotate: Option<String>,
}

fn parse_fps(raw: Option<&str>) -> f64 {
    let Some(text) = raw else {
        return 0.0;
    };
    let text = text.trim();
    if text.is_empty() || text == "0/0" || text == "N/A" {
        return 0.0;
    }
    if let Some((num, den)) = text.split_once('/') {
        let n = num.trim().parse::<f64>().unwrap_or(0.0);
        let d = den.trim().parse::<f64>().unwrap_or(0.0);
        if d > 0.0 && n > 0.0 {
            return n / d;
        }
        return 0.0;
    }
    text.parse::<f64>().ok().filter(|v| *v > 0.0).unwrap_or(0.0)
}

fn parse_positive_f64(raw: Option<&str>) -> f64 {
    raw.and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(0.0)
}

pub fn probe_media(
    path: &Path,
    _source: Option<String>,
    title: Option<String>,
    is_remote: bool,
) -> Result<MediaInfo, String> {
    if !path.is_file() {
        return Err(format!("File not found: {}", path.display()));
    }

    // Handle static still images (PNG without APNG, JPG/JPEG, BMP, static WebP) directly
    // so images can be loaded as first-class timed clips in the sequence timeline.
    if let Some(still_info) = try_probe_still_image(path, title.clone(), is_remote) {
        return Ok(still_info);
    }

    let output = crate::platform::tool_command("ffprobe")
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()
        .map_err(|err| format!("Could not run ffprobe (is FFmpeg installed?): {err}"))?;

    let webp_fallback = || probe_webp_media_fallback(path, title.clone(), is_remote);

    if !output.status.success() {
        // Older FFmpeg builds (e.g. 6.x) cannot demux animated WebP; fall back to pure-Rust WebP decoder.
        if let Some(info) = webp_fallback() {
            return Ok(info);
        }
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let detail = if stderr.is_empty() {
            "Unrecognized or unreadable media file.".to_string()
        } else {
            stderr
        };
        return Err(format!("ffprobe failed: {detail}"));
    }

    let parsed: FfprobeOutput = serde_json::from_slice(&output.stdout)
        .map_err(|err| format!("Failed to parse ffprobe output: {err}"))?;

    let Some(video_stream) = parsed.streams.iter().find(|s| {
        s.codec_type.as_deref() == Some("video")
            && s.disposition.as_ref().and_then(|d| d.attached_pic).unwrap_or(0) == 0
    }) else {
        if let Some(info) = webp_fallback() {
            return Ok(info);
        }
        return Err("No video stream found in this file.".to_string());
    };

    let raw_width = video_stream.width.unwrap_or(0);
    let raw_height = video_stream.height.unwrap_or(0);
    // Respect phone/camera display rotation metadata (displaymatrix side_data or tags.rotate)
    // because FFmpeg auto-rotates decoded frames by default; otherwise portrait phone videos
    // report swapped landscape dimensions!
    let rotation_deg = video_stream
        .side_data_list
        .iter()
        .find_map(|sd| sd.rotation)
        .or_else(|| {
            video_stream
                .tags
                .as_ref()
                .and_then(|t| t.rotate.as_deref())
                .and_then(|r| r.trim().parse::<f64>().ok())
        })
        .unwrap_or(0.0);
    let swap_dims = (rotation_deg.round().abs() as i32) % 180 == 90;
    let (width, height) = if swap_dims {
        (raw_height, raw_width)
    } else {
        (raw_width, raw_height)
    };
    if width == 0 || height == 0 {
        if let Some(info) = webp_fallback() {
            return Ok(info);
        }
        return Err("Video stream has invalid dimensions.".to_string());
    }

    let fps_avg = parse_fps(video_stream.avg_frame_rate.as_deref());
    let fps_r = parse_fps(video_stream.r_frame_rate.as_deref());
    let mut fps = if fps_avg > 0.0 { fps_avg } else { fps_r };

    let format_duration = parsed
        .format
        .as_ref()
        .map(|f| parse_positive_f64(f.duration.as_deref()))
        .unwrap_or(0.0);
    let mut duration_secs = if format_duration > 0.0 {
        format_duration
    } else {
        parse_positive_f64(video_stream.duration.as_deref())
    };

    let video_codec = video_stream.codec_name.clone().unwrap_or_default();

    // Animated GIFs & WebPs often report missing duration or odd timebase in ffprobe;
    // inspect exact frame delays directly in pure Rust when needed.
    if video_codec == "gif" && (duration_secs <= 0.0 || fps <= 0.0 || fps > 60.0) {
        if let Some((gif_dur, gif_fps)) = probe_gif_timing(path) {
            if duration_secs <= 0.0 && gif_dur > 0.0 {
                duration_secs = gif_dur;
            }
            if (fps <= 0.0 || fps > 60.0) && gif_fps > 0.0 {
                fps = gif_fps;
            }
        }
    } else if video_codec == "webp" && (duration_secs <= 0.0 || fps <= 0.0 || fps > 60.0) {
        if let Some((webp_dur, webp_fps)) = probe_webp_timing(path) {
            if duration_secs <= 0.0 && webp_dur > 0.0 {
                duration_secs = webp_dur;
            }
            if (fps <= 0.0 || fps > 60.0) && webp_fps > 0.0 {
                fps = webp_fps;
            }
        }
    }

    // Fallback for animated WebP / APNG / streams missing container duration metadata
    if duration_secs <= 0.0 {
        if let Some(pkt_dur) = probe_packet_duration_fallback(path, fps) {
            duration_secs = pkt_dur;
        }
    }

    let mut audio_tracks = Vec::new();
    let mut subtitle_tracks = Vec::new();

    for stream in &parsed.streams {
        let tags = stream.tags.as_ref();
        let language = tags.and_then(|t| t.language.clone()).unwrap_or_default();
        let track_title = tags.and_then(|t| t.title.clone()).unwrap_or_default();
        let codec = stream.codec_name.clone().unwrap_or_default();

        match stream.codec_type.as_deref() {
            Some("audio") => {
                let idx = audio_tracks.len();
                audio_tracks.push(TrackInfo {
                    track_index: idx,
                    codec,
                    language,
                    title: track_title,
                });
            }
            Some("subtitle") => {
                let idx = subtitle_tracks.len();
                subtitle_tracks.push(TrackInfo {
                    track_index: idx,
                    codec,
                    language,
                    title: track_title,
                });
            }
            _ => {}
        }
    }

    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let default_title = canonical
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Untitled Video".to_string());

    Ok(MediaInfo {
        path: canonical,
        title: title.filter(|t| !t.trim().is_empty()).unwrap_or(default_title),
        width,
        height,
        fps,
        duration_secs,
        video_codec,
        audio_tracks,
        subtitle_tracks,
        is_remote,
    })
}

pub fn is_animated_image_codec(codec: &str) -> bool {
    matches!(codec, "gif" | "webp" | "apng")
}

/// Returns true for static still images loaded as timed clips into the timeline.
pub fn is_still_image_codec(codec: &str) -> bool {
    codec == "still_image"
}

/// One clip (video, animated GIF/WebP/APNG, or static still image) in a multi-clip sequence.
#[derive(Debug, Clone)]
pub struct ClipSegment {
    pub id: u64,
    pub media: MediaInfo,
    pub is_still_image: bool,
    pub still_duration_secs: f64,
    /// When `Some(src_ts)`, freezes that exact frame from `media` for `still_duration_secs` (with silence).
    pub freeze_frame_secs: Option<f64>,
    /// Per-segment playback speed multiplier (default `1.0`, applies only to this main-clip segment
    /// without altering the speed of overlays, text, or external audio running at the same time).
    pub playback_speed: f64,
    /// Per-clip trim start inside `media` (seconds, default `0.0`).
    pub trim_start_secs: f64,
    /// Optional per-clip trim end inside `media` (seconds, `None` = full clip end).
    pub trim_end_secs: Option<f64>,
    pub audio_track: Option<usize>,
    pub subtitle_track: Option<usize>,
}

impl ClipSegment {
    pub fn from_media(id: u64, media: MediaInfo) -> Self {
        let is_still = is_still_image_codec(&media.video_codec);
        let default_audio = if media.audio_tracks.is_empty() {
            None
        } else {
            Some(0)
        };
        let still_dur = if is_still {
            media.duration_secs.clamp(0.2, 3600.0)
        } else {
            3.0
        };
        Self {
            id,
            media,
            is_still_image: is_still,
            still_duration_secs: still_dur,
            freeze_frame_secs: None,
            playback_speed: 1.0,
            trim_start_secs: 0.0,
            trim_end_secs: None,
            audio_track: default_audio,
            subtitle_track: None,
        }
    }

    pub fn is_freeze_frame(&self) -> bool {
        self.freeze_frame_secs.is_some()
    }

    pub fn is_static_duration(&self) -> bool {
        self.is_still_image || self.freeze_frame_secs.is_some()
    }

    pub fn effective_speed(&self) -> f64 {
        if self.playback_speed.is_finite() {
            self.playback_speed.clamp(0.05, 100.0)
        } else {
            1.0
        }
    }

    /// Resolved `[start, end]` bounds inside this segment's own source media file.
    pub fn resolved_trim_bounds(&self) -> (f64, f64) {
        if let Some(ft) = self.freeze_frame_secs {
            let clamped_ft = ft.clamp(0.0, self.media.duration_secs.max(0.0));
            (clamped_ft, clamped_ft + self.still_duration_secs.max(0.05))
        } else if self.is_still_image {
            (0.0, self.still_duration_secs.max(0.1))
        } else {
            let raw = self.media.duration_secs.max(0.05);
            let s = self.trim_start_secs.clamp(0.0, (raw - 0.05).max(0.0));
            let e = self
                .trim_end_secs
                .unwrap_or(raw)
                .clamp((s + 0.05).min(raw), raw);
            (s, e)
        }
    }

    /// Map an offset inside this segment's active timeline range `[0 .. duration_secs()]`
    /// to the exact source media timestamp inside `self.media.path`.
    pub fn source_timestamp_for_offset(&self, trimmed_offset_secs: f64) -> f64 {
        if let Some(ft) = self.freeze_frame_secs {
            return ft.clamp(0.0, self.media.duration_secs.max(0.0));
        }
        if self.is_still_image {
            return 0.0;
        }
        let (s, e) = self.resolved_trim_bounds();
        let spd = self.effective_speed();
        (s + trimmed_offset_secs.max(0.0) * spd).min((e - 0.001).max(s))
    }

    pub fn is_trimmed(&self) -> bool {
        if self.is_static_duration() {
            return false;
        }
        let raw = self.media.duration_secs.max(0.05);
        let (s, e) = self.resolved_trim_bounds();
        s > 0.005 || e < raw - 0.005
    }

    pub fn duration_secs(&self) -> f64 {
        if self.is_static_duration() {
            return self.still_duration_secs.max(0.05);
        }
        let (s, e) = self.resolved_trim_bounds();
        ((e - s).max(0.05) / self.effective_speed()).max(0.05)
    }

    pub fn display_name(&self) -> &str {
        if !self.media.title.trim().is_empty() {
            &self.media.title
        } else {
            self.media
                .path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Clip")
        }
    }
}

/// Total duration across all clips played back-to-back.
pub fn sequence_total_duration(segments: &[ClipSegment]) -> f64 {
    segments.iter().map(|s| s.duration_secs()).sum()
}

/// Return `(index, global_start, global_end)` for each segment in order.
pub fn sequence_spans(segments: &[ClipSegment]) -> Vec<(usize, f64, f64)> {
    let mut out = Vec::with_capacity(segments.len());
    let mut cursor = 0.0;
    for (idx, seg) in segments.iter().enumerate() {
        let dur = seg.duration_secs();
        out.push((idx, cursor, cursor + dur));
        cursor += dur;
    }
    out
}

/// Map a global timeline timestamp `global_t` to `(segment_index, local_t_secs, segment_global_start)`.
pub fn locate_in_sequence(segments: &[ClipSegment], global_t: f64) -> Option<(usize, f64, f64)> {
    if segments.is_empty() {
        return None;
    }
    let t = global_t.max(0.0);
    let mut cursor = 0.0;
    for (idx, seg) in segments.iter().enumerate() {
        let dur = seg.duration_secs();
        let end = cursor + dur;
        if t < end || idx + 1 == segments.len() {
            let local_t = (t - cursor).clamp(0.0, (dur - 0.001).max(0.0));
            return Some((idx, local_t, cursor));
        }
        cursor = end;
    }
    None
}

/// Quickly probe the duration of an audio (or media) file in seconds using bundled `ffprobe`.
pub fn probe_audio_duration(path: &Path) -> Option<f64> {
    let output = crate::platform::tool_command("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=nw=1:nk=1",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
}

/// Pure-Rust GIF timing inspector: reads frame delays to get exact total duration and average FPS.
fn probe_gif_timing(path: &Path) -> Option<(f64, f64)> {
    let file = File::open(path).ok()?;
    let decoder = image::codecs::gif::GifDecoder::new(BufReader::new(file)).ok()?;
    sum_animated_frames(decoder.into_frames())
}

/// Pure-Rust WebP timing inspector: works even on older FFmpeg 6.x builds without animated WebP demuxing.
fn probe_webp_timing(path: &Path) -> Option<(f64, f64)> {
    let file = File::open(path).ok()?;
    let decoder = image::codecs::webp::WebPDecoder::new(BufReader::new(file)).ok()?;
    if !decoder.has_animation() {
        return None;
    }
    sum_animated_frames(decoder.into_frames())
}

fn probe_webp_media_fallback(
    path: &Path,
    title: Option<String>,
    is_remote: bool,
) -> Option<MediaInfo> {
    let file = File::open(path).ok()?;
    let decoder = image::codecs::webp::WebPDecoder::new(BufReader::new(file)).ok()?;
    if !decoder.has_animation() {
        return None;
    }
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    let (duration_secs, fps) = sum_animated_frames(decoder.into_frames())?;
    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let resolved_title = title
        .filter(|t| !t.trim().is_empty())
        .or_else(|| {
            canonical
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
        })
        .unwrap_or_else(|| "Animated WebP".to_string());
    Some(MediaInfo {
        path: canonical,
        title: resolved_title,
        width,
        height,
        duration_secs,
        fps,
        video_codec: "webp".to_string(),
        audio_tracks: Vec::new(),
        subtitle_tracks: Vec::new(),
        is_remote,
    })
}

fn sum_animated_frames(frames_iter: image::Frames<'_>) -> Option<(f64, f64)> {
    let mut total_ms: f64 = 0.0;
    let mut frames: u64 = 0;
    for frame in frames_iter {
        let frame = frame.ok()?;
        let (num, den) = frame.delay().numer_denom_ms();
        let ms = if den > 0 && num > 0 {
            num as f64 / den as f64
        } else {
            // Standard browser/FFmpeg fallback for 0-delay frames (100ms = 10fps)
            100.0
        };
        total_ms += ms.max(10.0);
        frames += 1;
    }
    if frames == 0 || total_ms <= 0.0 {
        return None;
    }
    let dur_secs = total_ms / 1000.0;
    let avg_fps = (frames as f64 / dur_secs).clamp(1.0, 60.0);
    Some((dur_secs, avg_fps))
}

/// Fallback duration probe via ffprobe packet inspection for animated WebP / APNG / headerless streams.
fn probe_packet_duration_fallback(path: &Path, fallback_fps: f64) -> Option<f64> {
    let output = crate::platform::tool_command("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "packet=pts_time,duration_time",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut max_end: f64 = 0.0;
    let mut sum_dur: f64 = 0.0;
    let mut count: u64 = 0;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        count += 1;
        let mut parts = line.split(',');
        let pts = parts
            .next()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0);
        let dur = parts
            .next()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0);
        if let Some(d) = dur {
            sum_dur += d;
        }
        if let Some(p) = pts {
            let end = p + dur.unwrap_or(0.0);
            if end > max_end {
                max_end = end;
            }
        }
    }
    if max_end > 0.0 {
        Some(max_end)
    } else if sum_dur > 0.0 {
        Some(sum_dur)
    } else if count > 1 {
        let fps = if fallback_fps > 0.0 { fallback_fps } else { 15.0 };
        Some(count as f64 / fps)
    } else {
        None
    }
}

fn try_probe_still_image(
    path: &Path,
    title: Option<String>,
    is_remote: bool,
) -> Option<MediaInfo> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp") {
        return None;
    }

    if ext == "png" {
        if let Ok(file) = std::fs::File::open(path) {
            if let Ok(dec) = image::codecs::png::PngDecoder::new(std::io::BufReader::new(file)) {
                if dec.is_apng().unwrap_or(false) {
                    return None; // Animated APNG -> probe normally
                }
            }
        }
    } else if ext == "webp" {
        if let Ok(file) = std::fs::File::open(path) {
            if let Ok(dec) = image::codecs::webp::WebPDecoder::new(std::io::BufReader::new(file)) {
                if dec.has_animation() {
                    return None; // Animated WebP -> probe normally
                }
            }
        }
    }

    let (w, h) = image::image_dimensions(path).ok().or_else(|| {
        image::open(path).ok().map(|img| (img.width(), img.height()))
    })?;
    if w == 0 || h == 0 {
        return None;
    }

    let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let fallback_title = canonical
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Image".to_string());

    Some(MediaInfo {
        path: canonical,
        title: title
            .filter(|t| !t.trim().is_empty())
            .unwrap_or(fallback_title),
        duration_secs: 3.0,
        width: w,
        height: h,
        fps: 30.0,
        video_codec: "still_image".to_string(),
        audio_tracks: Vec::new(),
        subtitle_tracks: Vec::new(),
        is_remote,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_timestamps_cleanly() {
        assert_eq!(format_timestamp(0.0, true), "00:00.000");
        assert_eq!(format_timestamp(65.25, true), "01:05.250");
        assert_eq!(format_timestamp(3661.5, false), "01:01:01");
        assert_eq!(format_timestamp(-5.0, true), "00:00.000");
    }

    #[test]
    fn parses_fractional_fps() {
        assert!((parse_fps(Some("30000/1001")) - 29.97002997).abs() < 1e-4);
        assert_eq!(parse_fps(Some("60/1")), 60.0);
        assert_eq!(parse_fps(Some("0/0")), 0.0);
    }

    #[test]
    fn parses_various_timestamp_formats() {
        assert!((parse_timestamp("12.5").unwrap() - 12.5).abs() < 1e-6);
        assert!((parse_timestamp("01:05.250").unwrap() - 65.25).abs() < 1e-6);
        assert!((parse_timestamp("01:02:03,500").unwrap() - 3723.5).abs() < 1e-6);
        assert!((parse_timestamp("2:30").unwrap() - 150.0).abs() < 1e-6);
        assert!(parse_timestamp("-5").is_err());
        assert!(parse_timestamp("not-a-time").is_err());
    }
}
