//! Shared export pipeline infrastructure used across Video (`export.rs`),
//! Animated Image (`anim_export.rs`), Still Image (`image_export.rs`),
//! Combine Studio (`combine.rs`), and Batch Editor (`batch.rs`).
//!
//! Centralizing temp-directory RAII cleanup, Gifski & FFmpeg animated encoders,
//! drained subprocess pipes, and byte-budget helpers eliminates cross-pipeline
//! parity drift and prevents pipe deadlocks or leaked temp artifacts.

use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

use gifski::progress::ProgressReporter;
use image::RgbaImage;
use imgref::ImgVec;
use rgb::RGBA8;

use crate::anim_export::{AnimAdvancedSettings, AnimFormat, LoopMode};
use crate::export::{
    extract_meaningful_ffmpeg_error, format_file_size, split_extra_args, AvailableEncoders,
    ExportError, ExportEvent,
};

/// RAII guard that removes a per-job temporary working directory on drop
/// (whether the export succeeds, fails, or is cancelled).
pub(crate) struct ScopedWorkDir {
    path: PathBuf,
}

impl ScopedWorkDir {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl Drop for ScopedWorkDir {
    fn drop(&mut self) {
        if !self.path.as_os_str().is_empty() {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

/// Convert a decimal megabyte target (e.g. Discord / web 8 MB / 15 MB upload caps)
/// consistently to bytes across every exporter.
#[inline]
pub(crate) fn mb_to_bytes(mb: f64) -> u64 {
    (mb * 1_000_000.0).round().max(5_000.0) as u64
}

/// Shared Gifski progress reporter with live byte-size feedback and cancellation support.
pub(crate) struct SharedGifskiProgress<'a, F: Fn(ExportEvent) + Sync> {
    pub written: usize,
    pub total: usize,
    pub bytes: u64,
    pub base_progress: f32,
    pub progress_span: f32,
    pub label: &'a str,
    pub cancel_flag: &'a AtomicBool,
    pub send: &'a F,
}

impl<F: Fn(ExportEvent) + Sync> ProgressReporter for SharedGifskiProgress<'_, F> {
    fn increase(&mut self) -> bool {
        if self.cancel_flag.load(Ordering::Relaxed) {
            return false;
        }
        self.written += 1;
        let ratio = (self.written as f32 / self.total.max(1) as f32).clamp(0.0, 0.99);
        (self.send)(ExportEvent::Progress(
            self.base_progress + self.progress_span * ratio,
        ));
        let size_note = if self.bytes > 0 {
            format!(" ({})", format_file_size(self.bytes))
        } else {
            String::new()
        };
        (self.send)(ExportEvent::Status(format!(
            "{}... {:.0}%{size_note}",
            self.label,
            ratio * 100.0
        )));
        true
    }

    fn written_bytes(&mut self, current_file_size_in_bytes: u64) {
        self.bytes = current_file_size_in_bytes;
    }
}

/// Configure and create a `gifski::Collector` + `gifski::Writer` from `AnimAdvancedSettings`
/// in one single place (isolating the upstream `gifski` 1.34 `#[allow(deprecated)]` setters).
pub(crate) fn create_gifski_encoder(
    width: u32,
    height: u32,
    adv: &AnimAdvancedSettings,
) -> Result<(gifski::Collector, gifski::Writer), ExportError> {
    let repeat = match adv.loop_mode {
        LoopMode::Infinite => gifski::Repeat::Infinite,
        LoopMode::Once => gifski::Repeat::Finite(0),
        LoopMode::Count(n) => gifski::Repeat::Finite(n.saturating_sub(1)),
    };
    let settings = gifski::Settings {
        width: Some(width),
        height: Some(height),
        quality: adv.gif_quality.clamp(1, 100),
        fast: adv.gif_fast,
        repeat,
    };
    let (collector, mut writer) = gifski::new(settings)
        .map_err(|e| ExportError::Message(format!("Failed initializing gifski: {e}")))?;
    #[allow(deprecated)]
    {
        writer.set_extra_effort(adv.gif_extra_effort);
        writer.set_motion_quality(adv.gif_motion_quality.clamp(1, 100));
        writer.set_lossy_quality(adv.gif_lossy_quality.clamp(1, 100));
    }
    Ok((collector, writer))
}

/// Encode an indexed sequence of `RgbaImage` frames (supporting lazy ping-pong indexing
/// without cloning frames in RAM!) into GIF (via `gifski`) or animated WebP / AVIF / APNG
/// (via FFmpeg rawvideo stdin pipe with a background stderr drain thread to prevent pipe deadlocks).
#[allow(clippy::too_many_arguments)]
pub(crate) fn encode_indexed_rgba_frames_to_anim(
    frames: &[RgbaImage],
    frame_indices: &[usize],
    width: u32,
    height: u32,
    fps: f64,
    format: AnimFormat,
    adv: &AnimAdvancedSettings,
    output_path: &Path,
    avail: &AvailableEncoders,
    cancel_flag: &Arc<AtomicBool>,
    send: &(impl Fn(ExportEvent) + Sync),
) -> Result<u64, ExportError> {
    if frames.is_empty() || frame_indices.is_empty() {
        return Err(ExportError::Message(
            "No frames to encode for animated export.".to_string(),
        ));
    }

    match format {
        AnimFormat::Gif => {
            let (collector, writer) = create_gifski_encoder(width, height, adv)?;
            let out_file = File::create(output_path)
                .map_err(|e| ExportError::Message(format!("Could not create output GIF: {e}")))?;
            let buf_writer = BufWriter::new(out_file);
            let fw = width as usize;
            let fh = height as usize;

            let mut feed_err: Option<ExportError> = None;
            let mut write_err: Option<ExportError> = None;

            thread::scope(|scope| {
                let feeder = scope.spawn(move || -> Result<(), ExportError> {
                    for (out_idx, &src_idx) in frame_indices.iter().enumerate() {
                        if cancel_flag.load(Ordering::Relaxed) {
                            drop(collector);
                            return Err(ExportError::Cancelled);
                        }
                        let frame = &frames[src_idx];
                        let pixels: Vec<RGBA8> = frame
                            .as_raw()
                            .chunks_exact(4)
                            .map(|c| RGBA8::new(c[0], c[1], c[2], c[3]))
                            .collect();
                        let img = ImgVec::new(pixels, fw, fh);
                        let pts = (out_idx as f64) / fps;
                        collector
                            .add_frame_rgba(out_idx, img, pts)
                            .map_err(|e| ExportError::Message(format!("gifski frame error: {e}")))?;
                    }
                    drop(collector);
                    Ok(())
                });

                let mut reporter = SharedGifskiProgress {
                    written: 0,
                    total: frame_indices.len(),
                    bytes: 0,
                    base_progress: 0.45,
                    progress_span: 0.54,
                    label: "Encoding combined GIF (gifski)",
                    cancel_flag,
                    send,
                };
                if let Err(err) = writer.write(buf_writer, &mut reporter) {
                    if cancel_flag.load(Ordering::Relaxed) {
                        write_err = Some(ExportError::Cancelled);
                    } else {
                        write_err = Some(ExportError::Message(format!("gifski write error: {err}")));
                    }
                }
                match feeder.join() {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => feed_err = Some(e),
                    Err(_) => {
                        feed_err = Some(ExportError::Message("GIF feeder panicked.".to_string()))
                    }
                }
            });

            if cancel_flag.load(Ordering::Relaxed) {
                return Err(ExportError::Cancelled);
            }
            if let Some(e) = feed_err.or(write_err) {
                return Err(e);
            }
        }
        AnimFormat::WebP | AnimFormat::Avif | AnimFormat::Apng => {
            send(ExportEvent::Status(format!(
                "Encoding combined {}...",
                format.short_name()
            )));
            let mut cmd = crate::platform::tool_command("ffmpeg");
            cmd.args([
                "-y",
                "-v",
                "error",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-s",
                &format!("{width}x{height}"),
                "-r",
                &format!("{fps:.4}"),
                "-i",
                "pipe:0",
                "-an",
            ]);

            match format {
                AnimFormat::WebP => {
                    if adv.webp_lossless {
                        cmd.args(["-pix_fmt", "bgra"]);
                    }
                    let q_str = if adv.webp_lossless {
                        "100".to_string()
                    } else {
                        adv.webp_quality.min(100).to_string()
                    };
                    cmd.args([
                        "-c:v",
                        "libwebp_anim",
                        "-lossless",
                        if adv.webp_lossless { "1" } else { "0" },
                        "-quality",
                        &q_str,
                        "-compression_level",
                        &adv.webp_compression_level.min(6).to_string(),
                    ]);
                    if !adv.webp_preset.trim().is_empty() && adv.webp_preset != "default" {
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
                    cmd.args(["-f", "webp"]).arg(output_path);
                }
                AnimFormat::Avif => {
                    // Prefer libaom-av1 for true lossless RGB (`-lossless 1 -pix_fmt gbrp`) so lossless
                    // AVIF matches `anim_export.rs` instead of subsampling to lossy yuv420p.
                    let enc = if adv.avif_lossless && avail.has("libaom-av1") {
                        "libaom-av1"
                    } else if avail.has("libsvtav1") {
                        "libsvtav1"
                    } else if avail.has("libaom-av1") {
                        "libaom-av1"
                    } else {
                        return Err(ExportError::Message(
                            "No AV1 encoder available for AVIF.".to_string(),
                        ));
                    };
                    cmd.args(["-c:v", enc]);
                    let preset = if adv.avif_preset.trim().is_empty() {
                        "6"
                    } else {
                        adv.avif_preset.trim()
                    };
                    if enc == "libsvtav1" {
                        if adv.avif_lossless {
                            cmd.args(["-svtav1-params", "lossless=1"]);
                        } else {
                            cmd.args(["-crf", &adv.avif_crf.min(63).to_string()]);
                        }
                        cmd.args(["-preset", preset]);
                        let pix_fmt = if adv.avif_pix_fmt.trim().is_empty() {
                            "yuv420p"
                        } else {
                            adv.avif_pix_fmt.trim()
                        };
                        cmd.args(["-pix_fmt", pix_fmt]);
                    } else if adv.avif_lossless {
                        cmd.args([
                            "-lossless",
                            "1",
                            "-crf",
                            "0",
                            "-b:v",
                            "0",
                            "-cpu-used",
                            preset,
                            "-row-mt",
                            "1",
                            "-pix_fmt",
                            "gbrp",
                        ]);
                    } else {
                        cmd.args([
                            "-crf",
                            &adv.avif_crf.min(63).to_string(),
                            "-b:v",
                            "0",
                            "-cpu-used",
                            preset,
                            "-row-mt",
                            "1",
                        ]);
                        let pix_fmt = if adv.avif_pix_fmt.trim().is_empty() {
                            "yuv420p"
                        } else {
                            adv.avif_pix_fmt.trim()
                        };
                        cmd.args(["-pix_fmt", pix_fmt]);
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
                    cmd.args(["-f", "avif"]).arg(output_path);
                }
                AnimFormat::Apng => {
                    if adv.apng_lossless_rgb24 {
                        cmd.args(["-pix_fmt", "rgba"]);
                    } else {
                        let colors = adv.apng_palette_colors.clamp(16, 256);
                        let dither = if adv.apng_dither.trim().is_empty() {
                            "sierra2_4a"
                        } else {
                            adv.apng_dither.trim()
                        };
                        cmd.args([
                            "-filter_complex",
                            &format!(
                                "[0:v]split[p0][p1];[p0]palettegen=max_colors={colors}:stats_mode=diff[pal];[p1][pal]paletteuse=dither={dither}:diff_mode=rectangle[vout]"
                            ),
                            "-map",
                            "[vout]",
                        ]);
                    }
                    let plays: u16 = match adv.loop_mode {
                        LoopMode::Infinite => 0,
                        LoopMode::Once => 1,
                        LoopMode::Count(n) => n.max(1),
                    };
                    cmd.args([
                        "-c:v",
                        "apng",
                        "-compression_level",
                        &adv.apng_compression_level.min(9).to_string(),
                        "-plays",
                        &plays.to_string(),
                    ]);
                    if !adv.apng_pred.trim().is_empty() && adv.apng_pred != "mixed" {
                        cmd.args(["-pred", adv.apng_pred.trim()]);
                    }
                    for tok in split_extra_args(&adv.extra_args) {
                        cmd.arg(tok);
                    }
                    cmd.args(["-f", "apng"]).arg(output_path);
                }
                AnimFormat::Gif => unreachable!(),
            }

            cmd.stdin(Stdio::piped()).stderr(Stdio::piped());
            let mut child = cmd
                .spawn()
                .map_err(|e| ExportError::Message(format!("Failed spawning ffmpeg: {e}")))?;

            // Drain stderr concurrently on a background thread so verbose encoder logs
            // (e.g. libsvtav1 banners) can NEVER fill the OS pipe buffer and deadlock stdin writes.
            let stderr_handle = child.stderr.take().map(|mut err_pipe| {
                thread::spawn(move || {
                    let mut buf = String::new();
                    let _ = err_pipe.read_to_string(&mut buf);
                    buf
                })
            });

            if let Some(mut stdin) = child.stdin.take() {
                for (i, &src_idx) in frame_indices.iter().enumerate() {
                    if cancel_flag.load(Ordering::Relaxed) {
                        let _ = child.kill();
                        let _ = child.wait();
                        if let Some(h) = stderr_handle {
                            let _ = h.join();
                        }
                        return Err(ExportError::Cancelled);
                    }
                    if stdin.write_all(frames[src_idx].as_raw()).is_err() {
                        break;
                    }
                    let ratio = (i + 1) as f32 / frame_indices.len() as f32;
                    send(ExportEvent::Progress(0.45 + 0.50 * ratio));
                }
            }

            let status = child
                .wait()
                .map_err(|e| ExportError::Message(format!("ffmpeg wait error: {e}")))?;
            let stderr = stderr_handle
                .and_then(|h| h.join().ok())
                .unwrap_or_default();
            if !status.success() {
                return Err(ExportError::Message(extract_meaningful_ffmpeg_error(&stderr)));
            }
        }
    }

    fs::metadata(output_path)
        .map(|m| m.len())
        .map_err(|e| ExportError::Message(format!("Output missing after animated export: {e}")))
}
