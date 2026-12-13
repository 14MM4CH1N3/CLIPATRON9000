use std::fs::{self, File};
use std::io::{BufWriter, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

use eframe::egui;
use gifski::progress::ProgressReporter;
use imgref::ImgVec;
use rgb::RGBA8;

use crate::caption::CaptionConfig;
use crate::export::{
    build_resize_filter, compute_target_video_size, extract_meaningful_ffmpeg_error,
    format_file_size, prepare_visual_layers, run_ffmpeg_with_progress, split_extra_args,
    AspectFitMode, AspectRatioMode, AvailableEncoders, ExportError, ExportEvent, ExportHandle,
    PreparedVisualLayers, QualityPreset, ResolutionPreset,
};
use crate::media::MediaInfo;
use crate::overlay::ImageOverlay;
use crate::player::escape_ffmpeg_filter_path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimFormat {
    Gif,
    WebP,
    Avif,
    Apng,
}

impl AnimFormat {
    pub const ALL: [AnimFormat; 4] = [
        AnimFormat::Gif,
        AnimFormat::WebP,
        AnimFormat::Avif,
        AnimFormat::Apng,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AnimFormat::Gif => "GIF (gifski)",
            AnimFormat::WebP => "Animated WebP",
            AnimFormat::Avif => "Animated AVIF",
            AnimFormat::Apng => "Animated PNG (APNG)",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            AnimFormat::Gif => "GIF",
            AnimFormat::WebP => "WebP",
            AnimFormat::Avif => "AVIF",
            AnimFormat::Apng => "APNG",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            AnimFormat::Gif => "gif",
            AnimFormat::WebP => "webp",
            AnimFormat::Avif => "avif",
            AnimFormat::Apng => "apng",
        }
    }

    pub fn max_fps(self) -> f64 {
        match self {
            AnimFormat::Gif => 50.0,
            AnimFormat::WebP | AnimFormat::Avif | AnimFormat::Apng => 60.0,
        }
    }

    pub fn is_available(self, avail: &AvailableEncoders) -> bool {
        match self {
            AnimFormat::Gif => true, // Built-in native Rust gifski crate!
            AnimFormat::WebP => avail.has("libwebp_anim"),
            AnimFormat::Avif => avail.has("libsvtav1") || avail.has("libaom-av1"),
            AnimFormat::Apng => avail.has("apng"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopMode {
    Infinite,
    Once,
    Count(u16),
}

impl LoopMode {
    pub fn label(self) -> String {
        match self {
            LoopMode::Infinite => "Infinite".to_string(),
            LoopMode::Once => "Play Once".to_string(),
            LoopMode::Count(n) => format!("{n}× Loop"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnimAdvancedSettings {
    pub fps: f64,
    pub loop_mode: LoopMode,
    pub ping_pong: bool,

    // GIF (gifski)
    pub gif_quality: u8,
    pub gif_motion_quality: u8,
    pub gif_lossy_quality: u8,
    pub gif_fast: bool,
    pub gif_extra_effort: bool,

    // Animated WebP (libwebp_anim)
    pub webp_lossless: bool,
    pub webp_quality: u32,
    pub webp_compression_level: u32,
    pub webp_preset: String,

    // Animated AVIF (libsvtav1 / libaom-av1)
    pub avif_lossless: bool,
    pub avif_crf: u32,
    pub avif_preset: String,
    pub avif_pix_fmt: String,

    // APNG
    pub apng_lossless_rgb24: bool,
    pub apng_palette_colors: u32,
    pub apng_dither: String,
    pub apng_pred: String,
    pub apng_compression_level: u32,

    // Extra FFmpeg args (WebP / AVIF / APNG)
    pub extra_args: String,
}

impl AnimAdvancedSettings {
    pub fn from_preset(format: AnimFormat, quality: QualityPreset, default_fps: f64) -> Self {
        let clamped_fps = default_fps.clamp(1.0, format.max_fps());
        let (gif_q, gif_mq, gif_lq, gif_fast, gif_extra) = match quality {
            QualityPreset::Lossless => (100, 100, 100, false, true),
            QualityPreset::High => (90, 90, 90, false, false),
            QualityPreset::Medium => (75, 75, 75, false, false),
            QualityPreset::Low => (55, 50, 55, true, false),
        };
        let (webp_ll, webp_q, webp_comp) = match quality {
            QualityPreset::Lossless => (true, 85, 5),
            QualityPreset::High => (false, 88, 4),
            QualityPreset::Medium => (false, 75, 4),
            QualityPreset::Low => (false, 55, 3),
        };
        let (avif_ll, avif_crf, avif_preset) = match quality {
            QualityPreset::Lossless => (true, 0, "6"),
            QualityPreset::High => (false, 24, "6"),
            QualityPreset::Medium => (false, 34, "7"),
            QualityPreset::Low => (false, 44, "8"),
        };
        let (apng_ll, apng_colors, apng_pred, apng_comp) = match quality {
            QualityPreset::Lossless => (true, 256, "mixed", 9),
            QualityPreset::High => (false, 256, "mixed", 6),
            QualityPreset::Medium => (false, 128, "mixed", 6),
            QualityPreset::Low => (false, 64, "paeth", 5),
        };

        Self {
            fps: clamped_fps,
            loop_mode: LoopMode::Infinite,
            ping_pong: false,
            gif_quality: gif_q,
            gif_motion_quality: gif_mq,
            gif_lossy_quality: gif_lq,
            gif_fast,
            gif_extra_effort: gif_extra,
            webp_lossless: webp_ll,
            webp_quality: webp_q,
            webp_compression_level: webp_comp,
            webp_preset: "default".to_string(),
            avif_lossless: avif_ll,
            avif_crf,
            avif_preset: avif_preset.to_string(),
            avif_pix_fmt: "yuv420p".to_string(),
            apng_lossless_rgb24: apng_ll,
            apng_palette_colors: apng_colors,
            apng_dither: "sierra2_4a".to_string(),
            apng_pred: apng_pred.to_string(),
            apng_compression_level: apng_comp,
            extra_args: String::new(),
        }
    }

    pub fn summary(&self, format: AnimFormat, avail: &AvailableEncoders) -> String {
        let mut parts = Vec::new();
        match format {
            AnimFormat::Gif => {
                parts.push("gifski (native)".to_string());
                parts.push(format!("Q {}", self.gif_quality));
                if self.gif_motion_quality != self.gif_quality {
                    parts.push(format!("motion {}", self.gif_motion_quality));
                }
                if self.gif_extra_effort {
                    parts.push("extra effort".to_string());
                } else if self.gif_fast {
                    parts.push("fast".to_string());
                }
            }
            AnimFormat::WebP => {
                parts.push("libwebp_anim".to_string());
                if self.webp_lossless {
                    parts.push("lossless".to_string());
                } else {
                    parts.push(format!("Q {}", self.webp_quality));
                }
                parts.push(format!("comp {}", self.webp_compression_level));
            }
            AnimFormat::Avif => {
                let enc = if avail.has("libsvtav1") {
                    "libsvtav1"
                } else if avail.has("libaom-av1") {
                    "libaom-av1"
                } else {
                    "unavailable"
                };
                parts.push(enc.to_string());
                if self.avif_lossless {
                    parts.push("lossless".to_string());
                } else {
                    parts.push(format!("CRF {}", self.avif_crf));
                }
                parts.push(format!("preset {}", self.avif_preset));
                parts.push(self.avif_pix_fmt.clone());
            }
            AnimFormat::Apng => {
                parts.push("apng".to_string());
                if self.apng_lossless_rgb24 {
                    parts.push("24-bit lossless".to_string());
                } else {
                    parts.push(format!("{} colors", self.apng_palette_colors));
                }
                parts.push(format!("pred {}", self.apng_pred));
            }
        }
        parts.push(format!("{:.0} fps", self.fps));
        if self.ping_pong {
            parts.push("ping-pong".to_string());
        }
        parts.join(" • ")
    }
}

#[derive(Debug, Clone)]
pub struct AnimExportRequest {
    pub media: MediaInfo,
    pub output_path: PathBuf,
    pub start_secs: f64,
    pub end_secs: f64,
    pub speed: f64,
    pub format: AnimFormat,
    pub advanced: AnimAdvancedSettings,
    pub resolution: ResolutionPreset,
    pub aspect_ratio: AspectRatioMode,
    pub custom_aspect: Option<f64>,
    pub aspect_fit: AspectFitMode,
    pub custom_width: Option<u32>,
    pub custom_height: Option<u32>,
    pub subtitle_track: Option<usize>,
    pub caption: CaptionConfig,
    pub overlays: Vec<ImageOverlay>,
}

pub fn start_anim_export(
    request: AnimExportRequest,
    avail: AvailableEncoders,
    work_dir: PathBuf,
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

        match run_anim_export_sync(&request, &avail, &work_dir, &worker_cancel, &send) {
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

pub(crate) fn run_anim_export_sync(
    req: &AnimExportRequest,
    avail: &AvailableEncoders,
    work_dir: &Path,
    cancel_flag: &Arc<AtomicBool>,
    send: &(impl Fn(ExportEvent) + Sync),
) -> Result<(PathBuf, u64), ExportError> {
    let is_image_seq = req.media.video_codec == "image_sequence";
    let clip_duration = req.end_secs - req.start_secs;
    if !clip_duration.is_finite() || clip_duration <= 0.01 {
        return Err(ExportError::Message(
            "Finish timestamp must be greater than Start timestamp.".to_string(),
        ));
    }

    if !req.format.is_available(avail) {
        return Err(ExportError::Message(format!(
            "{} encoder is not available in this FFmpeg build.",
            req.format.label()
        )));
    }

    let speed = req.speed.clamp(0.25, 16.0);
    let fps = if is_image_seq {
        (req.advanced.fps * speed).clamp(1.0, req.format.max_fps())
    } else {
        req.advanced.fps.clamp(1.0, req.format.max_fps())
    };
    let base_out_duration = if is_image_seq {
        clip_duration
    } else {
        clip_duration / speed
    };
    let total_out_duration = if req.advanced.ping_pong {
        base_out_duration * 2.0
    } else {
        base_out_duration
    };

    let (out_w, out_h) = compute_target_video_size(
        req.media.width,
        req.media.height,
        req.resolution,
        req.aspect_ratio,
        req.custom_aspect,
        req.custom_width,
        req.custom_height,
    );

    let layers = prepare_visual_layers(&req.caption, &req.overlays, out_w, out_h, work_dir)?;

    match req.format {
        AnimFormat::Gif => run_gifski_export(
            req,
            clip_duration,
            speed,
            fps,
            total_out_duration,
            &layers,
            cancel_flag,
            send,
        )?,
        AnimFormat::WebP | AnimFormat::Avif | AnimFormat::Apng => {
            let mut cmd = build_ffmpeg_anim_command(
                req,
                avail,
                clip_duration,
                speed,
                fps,
                &layers,
            )?;
            let label = format!("Encoding {}", req.format.short_name());
            send(ExportEvent::Status(format!("{label}...")));
            run_ffmpeg_with_progress(
                &mut cmd,
                total_out_duration,
                0.0,
                1.0,
                &label,
                cancel_flag,
                send,
            )?;
        }
    }

    let size_bytes = fs::metadata(&req.output_path)
        .map(|m| m.len())
        .map_err(|err| ExportError::Message(format!("Output file missing after export: {err}")))?;
    send(ExportEvent::Progress(1.0));
    Ok((req.output_path.clone(), size_bytes))
}

/// Build the shared video filter_complex that handles subtitles, speed, fps, exact scale/aspect,
/// optional image/text overlays, optional top banner, and optional ping-pong bounce -> `[vpre]`.
fn build_anim_video_graph(
    req: &AnimExportRequest,
    speed: f64,
    fps: f64,
    layers: &PreparedVisualLayers,
    banner_idx: Option<usize>,
    overlay_idx: Option<usize>,
) -> String {
    let speed_changed = (speed - 1.0).abs() > 0.001;
    let resize_filter = build_resize_filter(
        layers.out_w,
        layers.out_h,
        req.aspect_ratio,
        req.aspect_fit,
        true,
    );
    let selected_sub = req
        .subtitle_track
        .and_then(|idx| req.media.subtitle_tracks.get(idx));

    let base_chain = match selected_sub {
        Some(track) if track.is_bitmap_subtitle() => {
            let mut c = format!("[0:v:0][0:s:{}]overlay=eof_action=pass", track.track_index);
            if speed_changed {
                c.push_str(&format!(",setpts=(PTS-STARTPTS)/{speed:.6}"));
            }
            c.push_str(&format!(",fps={fps:.4},{resize_filter}[vbase]"));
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
            f.push(format!("fps={fps:.4}"));
            f.push(resize_filter);
            format!("[0:v:0]{}[vbase]", f.join(","))
        }
        None => {
            let mut f = Vec::new();
            let is_image_seq = req.media.video_codec == "image_sequence";
            if !is_image_seq && crate::media::is_animated_image_codec(&req.media.video_codec) {
                let clip_duration = (req.end_secs - req.start_secs).max(0.05);
                f.push(format!(
                    "trim=start={:.6}:duration={clip_duration:.6},setpts=PTS-STARTPTS",
                    req.start_secs
                ));
            }
            if !is_image_seq && speed_changed {
                f.push(format!("setpts=(PTS-STARTPTS)/{speed:.6}"));
            }
            f.push(format!("fps={fps:.4}"));
            f.push(resize_filter);
            format!("[0:v:0]{}[vbase]", f.join(","))
        }
    };

    let mut parts = vec![base_chain];
    let mut cur = "[vbase]".to_string();

    if let Some(ov_idx) = overlay_idx {
        parts.push(format!("{cur}[{ov_idx}:v]overlay=0:0:format=auto[vov]"));
        cur = "[vov]".to_string();
    }
    if let Some(ban_idx) = banner_idx {
        parts.push(format!(
            "[{ban_idx}:v]format=rgba[cap];{cur}format=rgba[vb];[cap][vb]vstack=inputs=2:shortest=1[vcap]"
        ));
        cur = "[vcap]".to_string();
    }

    if req.advanced.ping_pong {
        parts.push(format!(
            "{cur}split[vfwd][vrevsrc];[vrevsrc]reverse,trim=start_frame=1,setpts=PTS-STARTPTS[vrev];[vfwd][vrev]concat=n=2:v=1:a=0[vpre]"
        ));
    } else {
        parts.push(format!("{cur}null[vpre]"));
    }

    parts.join(";")
}

fn attach_visual_layer_inputs(
    cmd: &mut Command,
    layers: &PreparedVisualLayers,
) -> (Option<usize>, Option<usize>) {
    let mut next_input: usize = 1;
    let banner_idx = if let Some(banner_path) = &layers.banner_png {
        cmd.args(["-loop", "1"]).arg("-i").arg(banner_path);
        let idx = next_input;
        next_input += 1;
        Some(idx)
    } else {
        None
    };
    let overlay_idx = if let Some(overlay_path) = &layers.overlay_png {
        cmd.arg("-i").arg(overlay_path);
        let idx = next_input;
        Some(idx)
    } else {
        None
    };
    (banner_idx, overlay_idx)
}

struct GifskiProgress<'a, F: Fn(ExportEvent) + Sync> {
    written_frames: usize,
    estimated_total_frames: usize,
    written_bytes: u64,
    cancel_flag: &'a AtomicBool,
    send: &'a F,
}

impl<F: Fn(ExportEvent) + Sync> ProgressReporter for GifskiProgress<'_, F> {
    fn increase(&mut self) -> bool {
        if self.cancel_flag.load(Ordering::Relaxed) {
            return false;
        }
        self.written_frames += 1;
        let ratio = if self.estimated_total_frames > 0 {
            (self.written_frames as f32 / self.estimated_total_frames as f32).clamp(0.0, 0.99)
        } else {
            0.0
        };
        (self.send)(ExportEvent::Progress(ratio));
        let size_note = if self.written_bytes > 0 {
            format!("  •  {}", format_file_size(self.written_bytes))
        } else {
            String::new()
        };
        (self.send)(ExportEvent::Status(format!(
            "Encoding GIF (gifski)... {:.0}%{size_note}",
            ratio * 100.0
        )));
        true
    }

    fn written_bytes(&mut self, current_file_size_in_bytes: u64) {
        self.written_bytes = current_file_size_in_bytes;
    }
}

#[allow(clippy::too_many_arguments)]
fn run_gifski_export(
    req: &AnimExportRequest,
    clip_duration: f64,
    speed: f64,
    fps: f64,
    total_out_duration: f64,
    layers: &PreparedVisualLayers,
    cancel_flag: &Arc<AtomicBool>,
    send: &(impl Fn(ExportEvent) + Sync),
) -> Result<(), ExportError> {
    send(ExportEvent::Status("Encoding GIF (gifski)...".to_string()));

    let repeat = match req.advanced.loop_mode {
        LoopMode::Infinite => gifski::Repeat::Infinite,
        LoopMode::Once => gifski::Repeat::Finite(0),
        LoopMode::Count(n) => gifski::Repeat::Finite(n.saturating_sub(1)),
    };

    let settings = gifski::Settings {
        width: Some(layers.out_w),
        height: Some(layers.final_h),
        quality: req.advanced.gif_quality.clamp(1, 100),
        fast: req.advanced.gif_fast,
        repeat,
    };

    let (collector, mut writer) = gifski::new(settings)
        .map_err(|err| ExportError::Message(format!("Failed to initialize gifski: {err}")))?;
    #[allow(deprecated)]
    {
        writer.set_extra_effort(req.advanced.gif_extra_effort);
        writer.set_motion_quality(req.advanced.gif_motion_quality.clamp(1, 100));
        writer.set_lossy_quality(req.advanced.gif_lossy_quality.clamp(1, 100));
    }

    // Spawn FFmpeg frame decoder piping raw RGBA directly into memory (zero temp PNGs!)
    let mut cmd = crate::platform::tool_command("ffmpeg");
    cmd.args(["-v", "error", "-nostdin"]);
    if req.media.video_codec == "image_sequence" {
        cmd.args(["-f", "concat", "-safe", "0"]);
    } else if !crate::media::is_animated_image_codec(&req.media.video_codec) {
        cmd.args(["-ss", &format!("{:.6}", req.start_secs)])
            .args(["-t", &format!("{clip_duration:.6}")]);
    }
    cmd.arg("-i").arg(&req.media.path);

    let (banner_idx, overlay_idx) = attach_visual_layer_inputs(&mut cmd, layers);
    let graph = build_anim_video_graph(req, speed, fps, layers, banner_idx, overlay_idx);
    cmd.args([
        "-filter_complex",
        &graph,
        "-map",
        "[vpre]",
        "-an",
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "pipe:1",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let mut child = cmd
        .spawn()
        .map_err(|err| ExportError::Message(format!("Failed to start ffmpeg for GIF: {err}")))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| ExportError::Message("Failed to open ffmpeg RGBA pipe.".to_string()))?;
    let stderr = child.stderr.take();

    let captured_stderr = Arc::new(Mutex::new(String::new()));
    let stderr_thread = {
        let captured = Arc::clone(&captured_stderr);
        thread::spawn(move || {
            if let Some(mut s) = stderr {
                let mut buf = String::new();
                let _ = s.read_to_string(&mut buf);
                if let Ok(mut g) = captured.lock() {
                    *g = buf;
                }
            }
        })
    };

    let out_file = File::create(&req.output_path)
        .map_err(|err| ExportError::Message(format!("Could not create output GIF: {err}")))?;
    let buf_writer = BufWriter::new(out_file);

    let frame_w = layers.out_w as usize;
    let frame_h = layers.final_h as usize;
    let frame_bytes = frame_w * frame_h * 4;
    let est_frames = (total_out_duration * fps).round().max(1.0) as usize;

    let mut feed_error: Option<ExportError> = None;
    let mut write_error: Option<ExportError> = None;

    thread::scope(|scope| {
        let cancel_ref = Arc::clone(cancel_flag);
        let feeder = scope.spawn(move || -> Result<usize, ExportError> {
            let mut frame_idx: usize = 0;
            loop {
                if cancel_ref.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    let _ = child.wait();
                    drop(collector);
                    return Err(ExportError::Cancelled);
                }

                let mut raw = vec![0u8; frame_bytes];
                if !read_full_frame(&mut stdout, &mut raw) {
                    break;
                }

                let pixels: Vec<RGBA8> = raw
                    .chunks_exact(4)
                    .map(|c| RGBA8::new(c[0], c[1], c[2], c[3]))
                    .collect();
                let img = ImgVec::new(pixels, frame_w, frame_h);
                let pts = (frame_idx as f64) / fps;

                if let Err(err) = collector.add_frame_rgba(frame_idx, img, pts) {
                    let _ = child.kill();
                    let _ = child.wait();
                    if cancel_ref.load(Ordering::Relaxed) {
                        return Err(ExportError::Cancelled);
                    }
                    return Err(ExportError::Message(format!("gifski frame error: {err}")));
                }
                frame_idx += 1;
            }

            let status = child
                .wait()
                .map_err(|err| ExportError::Message(format!("ffmpeg wait error: {err}")))?;
            drop(collector);

            if cancel_ref.load(Ordering::Relaxed) {
                return Err(ExportError::Cancelled);
            }
            if !status.success() && frame_idx == 0 {
                return Err(ExportError::Message("ffmpeg failed decoding GIF frames.".to_string()));
            }
            if frame_idx == 0 {
                return Err(ExportError::Message(
                    "No video frames were decoded for GIF export.".to_string(),
                ));
            }
            Ok(frame_idx)
        });

        let mut reporter = GifskiProgress {
            written_frames: 0,
            estimated_total_frames: est_frames,
            written_bytes: 0,
            cancel_flag,
            send,
        };
        if let Err(err) = writer.write(buf_writer, &mut reporter) {
            if cancel_flag.load(Ordering::Relaxed) {
                write_error = Some(ExportError::Cancelled);
            } else {
                write_error = Some(ExportError::Message(format!("gifski write error: {err}")));
            }
        }

        match feeder.join() {
            Ok(Ok(_)) => {}
            Ok(Err(err)) => feed_error = Some(err),
            Err(_) => {
                feed_error = Some(ExportError::Message(
                    "GIF frame feeder thread panicked.".to_string(),
                ))
            }
        }
    });

    let _ = stderr_thread.join();

    if cancel_flag.load(Ordering::Relaxed) {
        return Err(ExportError::Cancelled);
    }
    if let Some(err) = feed_error {
        if let Ok(stderr_text) = captured_stderr.lock() {
            let detail = extract_meaningful_ffmpeg_error(&stderr_text);
            if detail != "FFmpeg export failed." {
                return Err(ExportError::Message(detail));
            }
        }
        return Err(err);
    }
    if let Some(err) = write_error {
        return Err(err);
    }

    Ok(())
}

fn read_full_frame(reader: &mut impl Read, buf: &mut [u8]) -> bool {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) | Err(_) => return false,
            Ok(n) => filled += n,
        }
    }
    true
}

fn build_ffmpeg_anim_command(
    req: &AnimExportRequest,
    avail: &AvailableEncoders,
    clip_duration: f64,
    speed: f64,
    fps: f64,
    layers: &PreparedVisualLayers,
) -> Result<Command, ExportError> {
    let mut cmd = crate::platform::tool_command("ffmpeg");
    cmd.args(["-y", "-v", "error", "-nostdin", "-nostats", "-progress", "pipe:1"]);
    if req.media.video_codec == "image_sequence" {
        cmd.args(["-f", "concat", "-safe", "0"]);
    } else if !crate::media::is_animated_image_codec(&req.media.video_codec) {
        cmd.args(["-ss", &format!("{:.6}", req.start_secs)])
            .args(["-t", &format!("{clip_duration:.6}")]);
    }
    cmd.arg("-i").arg(&req.media.path);

    let (banner_idx, overlay_idx) = attach_visual_layer_inputs(&mut cmd, layers);
    let base_graph = build_anim_video_graph(req, speed, fps, layers, banner_idx, overlay_idx);
    let adv = &req.advanced;

    match req.format {
        AnimFormat::WebP => {
            cmd.args(["-filter_complex", &base_graph, "-map", "[vpre]", "-an"]);
            cmd.args(["-c:v", "libwebp_anim"]);
            cmd.args(["-lossless", if adv.webp_lossless { "1" } else { "0" }]);
            cmd.args(["-quality", &adv.webp_quality.min(100).to_string()]);
            cmd.args([
                "-compression_level",
                &adv.webp_compression_level.min(6).to_string(),
            ]);
            if !adv.webp_preset.trim().is_empty() {
                cmd.args(["-preset", adv.webp_preset.trim()]);
            }
            let loop_val: u16 = match adv.loop_mode {
                LoopMode::Infinite => 0,
                LoopMode::Once => 1,
                LoopMode::Count(n) => n.max(1),
            };
            cmd.args(["-loop", &loop_val.to_string()]);
            for tok in split_extra_args(&adv.extra_args) {
                cmd.arg(tok);
            }
            cmd.args(["-f", "webp"]).arg(&req.output_path);
        }
        AnimFormat::Avif => {
            cmd.args(["-filter_complex", &base_graph, "-map", "[vpre]", "-an"]);
            let encoder = if avail.has("libsvtav1") {
                "libsvtav1"
            } else if avail.has("libaom-av1") {
                "libaom-av1"
            } else {
                return Err(ExportError::Message(
                    "No AV1 encoder (libsvtav1 / libaom-av1) available for AVIF.".to_string(),
                ));
            };
            cmd.args(["-c:v", encoder]);
            if encoder == "libsvtav1" {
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
            cmd.args(["-f", "avif"]).arg(&req.output_path);
        }
        AnimFormat::Apng => {
            if adv.apng_lossless_rgb24 {
                cmd.args(["-filter_complex", &base_graph, "-map", "[vpre]", "-an"]);
                cmd.args(["-pix_fmt", "rgb24"]);
            } else {
                let colors = adv.apng_palette_colors.clamp(16, 256);
                let dither = if adv.apng_dither.trim().is_empty() {
                    "sierra2_4a"
                } else {
                    adv.apng_dither.trim()
                };
                let pal_graph = format!(
                    "{base_graph};[vpre]split[p0][p1];[p0]palettegen=max_colors={colors}:stats_mode=diff[pal];[p1][pal]paletteuse=dither={dither}:diff_mode=rectangle[vout]"
                );
                cmd.args(["-filter_complex", &pal_graph, "-map", "[vout]", "-an"]);
            }
            cmd.args(["-c:v", "apng"]);
            let pred = if adv.apng_pred.trim().is_empty() {
                "mixed"
            } else {
                adv.apng_pred.trim()
            };
            cmd.args(["-pred", pred]);
            cmd.args([
                "-compression_level",
                &adv.apng_compression_level.min(9).to_string(),
            ]);
            let plays: u16 = match adv.loop_mode {
                LoopMode::Infinite => 0,
                LoopMode::Once => 1,
                LoopMode::Count(n) => n.max(1),
            };
            cmd.args(["-plays", &plays.to_string()]);
            for tok in split_extra_args(&adv.extra_args) {
                cmd.arg(tok);
            }
            cmd.args(["-f", "apng"]).arg(&req.output_path);
        }
        AnimFormat::Gif => unreachable!("GIF is encoded natively via gifski"),
    }

    Ok(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caption::CaptionMode;
    use crate::media::probe_media;

    #[test]
    fn exports_all_four_animated_formats_gif_webp_avif_apng() {
        let avail = AvailableEncoders::detect();
        let dir = tempfile::tempdir().expect("tempdir");
        let source = dir.path().join("src.mp4");

        let st = crate::platform::tool_command("ffmpeg")
            .args([
                "-y", "-v", "error",
                "-f", "lavfi", "-i", "testsrc=duration=1.5:size=320x180:rate=24",
                "-c:v", "mpeg4", "-pix_fmt", "yuv420p",
            ])
            .arg(&source)
            .status();
        let Ok(st) = st else { return };
        assert!(st.success());

        let info = probe_media(&source, None, None, false).expect("probe source");
        let cancel = Arc::new(AtomicBool::new(false));
        let noop = |_ev: ExportEvent| {};

        // 1) Native Rust gifski GIF with AboveContent text banner + 1.5x speed
        let gif_out = dir.path().join("out.gif");
        let mut cap_above = CaptionConfig::default();
        cap_above.switch_mode(CaptionMode::AboveContent);
        cap_above.caption_text = "NATIVE GIFSKI TEST".to_string();
        let req_gif = AnimExportRequest {
            media: info.clone(),
            output_path: gif_out.clone(),
            start_secs: 0.0,
            end_secs: 1.0,
            speed: 1.5,
            format: AnimFormat::Gif,
            advanced: AnimAdvancedSettings::from_preset(AnimFormat::Gif, QualityPreset::High, 15.0),
            resolution: ResolutionPreset::Original,
            aspect_ratio: AspectRatioMode::Original,
            custom_aspect: None,
            aspect_fit: AspectFitMode::Crop,
            custom_width: None,
            custom_height: None,
            subtitle_track: None,
            caption: cap_above,
            overlays: Vec::new(),
        };
        let (p_gif, sz_gif) =
            run_anim_export_sync(&req_gif, &avail, &dir.path().join("gif"), &cancel, &noop)
                .expect("gifski export");
        assert!(sz_gif > 100);
        let gif_bytes = fs::read(&p_gif).expect("read gif");
        assert!(gif_bytes.starts_with(b"GIF89a") || gif_bytes.starts_with(b"GIF87a"));

        // 2) Animated WebP with OnContent outlined text + ping-pong bounce
        if AnimFormat::WebP.is_available(&avail) {
            let webp_out = dir.path().join("out.webp");
            let mut cap_on = CaptionConfig::default();
            cap_on.switch_mode(CaptionMode::OnContent);
            cap_on.top_text = "WEBP TEST".to_string();
            let mut adv =
                AnimAdvancedSettings::from_preset(AnimFormat::WebP, QualityPreset::Medium, 15.0);
            adv.ping_pong = true;
            let req_webp = AnimExportRequest {
                media: info.clone(),
                output_path: webp_out,
                start_secs: 0.0,
                end_secs: 0.8,
                speed: 1.0,
                format: AnimFormat::WebP,
                advanced: adv,
                resolution: ResolutionPreset::Original,
                aspect_ratio: AspectRatioMode::Original,
                custom_aspect: None,
                aspect_fit: AspectFitMode::Crop,
                custom_width: None,
                custom_height: None,
                subtitle_track: None,
                caption: cap_on,
                overlays: Vec::new(),
            };
            let (p_webp, sz_webp) =
                run_anim_export_sync(&req_webp, &avail, &dir.path().join("webp"), &cancel, &noop)
                    .expect("webp export");
            assert!(sz_webp > 100);
            let wb = fs::read(&p_webp).expect("read webp");
            assert!(wb.starts_with(b"RIFF") && &wb[8..12] == b"WEBP");
        }

        // 3) Animated AVIF
        if AnimFormat::Avif.is_available(&avail) {
            let avif_out = dir.path().join("out.avif");
            let req_avif = AnimExportRequest {
                media: info.clone(),
                output_path: avif_out,
                start_secs: 0.0,
                end_secs: 0.8,
                speed: 1.0,
                format: AnimFormat::Avif,
                advanced: AnimAdvancedSettings::from_preset(
                    AnimFormat::Avif,
                    QualityPreset::Medium,
                    15.0,
                ),
                resolution: ResolutionPreset::Original,
                aspect_ratio: AspectRatioMode::Original,
                custom_aspect: None,
                aspect_fit: AspectFitMode::Crop,
                custom_width: None,
                custom_height: None,
                subtitle_track: None,
                caption: CaptionConfig::default(),
                overlays: Vec::new(),
            };
            let (p_avif, sz_avif) =
                run_anim_export_sync(&req_avif, &avail, &dir.path().join("avif"), &cancel, &noop)
                    .expect("avif export");
            assert!(sz_avif > 100);
            let ab = fs::read(&p_avif).expect("read avif");
            assert!(&ab[4..8] == b"ftyp");
        }

        // 4) APNG (quantized palette + lossless)
        if AnimFormat::Apng.is_available(&avail) {
            for q in [QualityPreset::Medium, QualityPreset::Lossless] {
                let apng_out = dir.path().join(format!("out_{}.apng", q.label()));
                let req_apng = AnimExportRequest {
                    media: info.clone(),
                    output_path: apng_out,
                    start_secs: 0.0,
                    end_secs: 0.6,
                    speed: 1.0,
                    format: AnimFormat::Apng,
                    advanced: AnimAdvancedSettings::from_preset(AnimFormat::Apng, q, 12.0),
                    resolution: ResolutionPreset::Original,
                    aspect_ratio: AspectRatioMode::Original,
                    custom_aspect: None,
                    aspect_fit: AspectFitMode::Crop,
                    custom_width: None,
                    custom_height: None,
                    subtitle_track: None,
                    caption: CaptionConfig::default(),
                    overlays: Vec::new(),
                };
                let (p_apng, sz_apng) = run_anim_export_sync(
                    &req_apng,
                    &avail,
                    &dir.path().join(format!("apng_{}", q.label())),
                    &cancel,
                    &noop,
                )
                .expect("apng export");
                assert!(sz_apng > 100);
                let pb = fs::read(&p_apng).expect("read apng");
                assert!(pb.starts_with(b"\x89PNG\r\n\x1a\n"));
            }
        }
    }
}
