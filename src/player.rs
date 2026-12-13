use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use rodio::{OutputStream, OutputStreamHandle, Sink, Source};

use crate::media::MediaInfo;

const MAX_PREVIEW_WIDTH: u32 = 1280;
const MAX_PREVIEW_HEIGHT: u32 = 720;
const AUDIO_SAMPLE_RATE: u32 = 48_000;
const AUDIO_CHANNELS: u16 = 2;

pub struct DecodedFrame {
    pub pts_secs: f64,
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

struct PcmStreamSource {
    rx: mpsc::Receiver<Vec<f32>>,
    current: Vec<f32>,
    index: usize,
}

impl PcmStreamSource {
    fn new(rx: mpsc::Receiver<Vec<f32>>) -> Self {
        Self {
            rx,
            current: Vec::new(),
            index: 0,
        }
    }
}

impl Iterator for PcmStreamSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        loop {
            if self.index < self.current.len() {
                let sample = self.current[self.index];
                self.index += 1;
                return Some(sample);
            }
            match self.rx.recv() {
                Ok(chunk) if !chunk.is_empty() => {
                    self.current = chunk;
                    self.index = 0;
                }
                Ok(_) => continue,
                Err(_) => return None,
            }
        }
    }
}

impl Source for PcmStreamSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        AUDIO_CHANNELS
    }

    fn sample_rate(&self) -> u32 {
        AUDIO_SAMPLE_RATE
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

struct PlaybackSession {
    video_rx: Option<mpsc::Receiver<DecodedFrame>>,
    pending_frame: Option<DecodedFrame>,
    video_eof: bool,
    sink: Option<Sink>,
    stop_flag: Arc<AtomicBool>,
    video_child: Arc<Mutex<Option<Child>>>,
    audio_child: Arc<Mutex<Option<Child>>>,
    video_thread: Option<JoinHandle<()>>,
    audio_thread: Option<JoinHandle<()>>,
}

impl PlaybackSession {
    #[allow(clippy::too_many_arguments)]
    fn start(
        info: &MediaInfo,
        preview_w: u32,
        preview_h: u32,
        start_secs: f64,
        audio_track: Option<usize>,
        subtitle_track: Option<usize>,
        stream_handle: Option<&OutputStreamHandle>,
        effective_volume: f32,
    ) -> Result<Self, String> {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let video_child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
        let audio_child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));

        let fps = effective_fps(info.fps);
        let (video_tx, video_rx) = mpsc::sync_channel::<DecodedFrame>(4);

        let mut v_cmd = Command::new("ffmpeg");
        v_cmd
            .args(["-v", "error", "-nostdin"])
            .args(["-ss", &format!("{start_secs:.6}")])
            .arg("-i")
            .arg(&info.path);
        append_video_filter_args(
            &mut v_cmd,
            info,
            subtitle_track,
            start_secs,
            preview_w,
            preview_h,
            Some(fps),
        );
        v_cmd
            .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        let mut v_child = v_cmd
            .spawn()
            .map_err(|err| format!("Failed to launch ffmpeg video decoder: {err}"))?;
        let mut v_stdout = v_child
            .stdout
            .take()
            .ok_or_else(|| "Failed to attach ffmpeg video pipe.".to_string())?;
        if let Ok(mut guard) = video_child.lock() {
            *guard = Some(v_child);
        }

        let v_stop = Arc::clone(&stop_flag);
        let v_child_ref = Arc::clone(&video_child);
        let frame_bytes = (preview_w as usize) * (preview_h as usize) * 4;
        let video_thread = thread::spawn(move || {
            let mut frame_idx: u64 = 0;
            loop {
                if v_stop.load(Ordering::Relaxed) {
                    break;
                }
                let mut buf = vec![0u8; frame_bytes];
                if read_exact_or_eof(&mut v_stdout, &mut buf).is_err() {
                    break;
                }
                let pts_secs = start_secs + (frame_idx as f64) / fps;
                frame_idx += 1;
                let frame = DecodedFrame {
                    pts_secs,
                    width: preview_w as usize,
                    height: preview_h as usize,
                    rgba: buf,
                };
                if video_tx.send(frame).is_err() {
                    break;
                }
            }
            if let Ok(mut guard) = v_child_ref.lock() {
                if let Some(mut c) = guard.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
        });

        // Optional audio stream when a valid audio track is selected and an output device exists
        let mut sink_opt = None;
        let mut audio_thread = None;

        if let Some(track_idx) = audio_track.filter(|&i| i < info.audio_tracks.len()) {
            if let Some(handle) = stream_handle {
                if let Ok(sink) = Sink::try_new(handle) {
                    sink.set_volume(effective_volume);
                    let mut a_cmd = Command::new("ffmpeg");
                    a_cmd
                        .args(["-v", "error", "-nostdin"])
                        .args(["-ss", &format!("{start_secs:.6}")])
                        .arg("-i")
                        .arg(&info.path)
                        .args([
                            "-map",
                            &format!("0:a:{track_idx}"),
                            "-vn",
                            "-sn",
                            "-f",
                            "f32le",
                            "-ac",
                            &AUDIO_CHANNELS.to_string(),
                            "-ar",
                            &AUDIO_SAMPLE_RATE.to_string(),
                            "pipe:1",
                        ])
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null());

                    if let Ok(mut a_child) = a_cmd.spawn() {
                        if let Some(mut a_stdout) = a_child.stdout.take() {
                            if let Ok(mut guard) = audio_child.lock() {
                                *guard = Some(a_child);
                            }
                            let (audio_tx, audio_rx) = mpsc::sync_channel::<Vec<f32>>(12);
                            sink.append(PcmStreamSource::new(audio_rx));
                            sink_opt = Some(sink);

                            let a_stop = Arc::clone(&stop_flag);
                            let a_child_ref = Arc::clone(&audio_child);
                            audio_thread = Some(thread::spawn(move || {
                                let mut raw = vec![0u8; 4096 * 4];
                                loop {
                                    if a_stop.load(Ordering::Relaxed) {
                                        break;
                                    }
                                    match a_stdout.read(&mut raw) {
                                        Ok(0) | Err(_) => break,
                                        Ok(n) => {
                                            let aligned = n - (n % 4);
                                            if aligned == 0 {
                                                continue;
                                            }
                                            let mut samples = Vec::with_capacity(aligned / 4);
                                            for chunk in raw[..aligned].chunks_exact(4) {
                                                samples.push(f32::from_le_bytes([
                                                    chunk[0], chunk[1], chunk[2], chunk[3],
                                                ]));
                                            }
                                            if audio_tx.send(samples).is_err() {
                                                break;
                                            }
                                        }
                                    }
                                }
                                if let Ok(mut guard) = a_child_ref.lock() {
                                    if let Some(mut c) = guard.take() {
                                        let _ = c.kill();
                                        let _ = c.wait();
                                    }
                                }
                            }));
                        }
                    }
                }
            }
        }

        Ok(Self {
            video_rx: Some(video_rx),
            pending_frame: None,
            video_eof: false,
            sink: sink_opt,
            stop_flag,
            video_child,
            audio_child,
            video_thread: Some(video_thread),
            audio_thread,
        })
    }

    fn set_paused(&self, paused: bool) {
        if let Some(sink) = &self.sink {
            if paused {
                sink.pause();
            } else {
                sink.play();
            }
        }
    }

    fn set_volume(&self, volume: f32) {
        if let Some(sink) = &self.sink {
            sink.set_volume(volume);
        }
    }
}

impl Drop for PlaybackSession {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(sink) = self.sink.take() {
            sink.stop();
        }
        self.video_rx.take();

        if let Ok(mut guard) = self.video_child.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        if let Ok(mut guard) = self.audio_child.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        if let Some(h) = self.video_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.audio_thread.take() {
            let _ = h.join();
        }
    }
}

struct ScrubResult {
    generation: u64,
    frame: DecodedFrame,
}

pub struct VideoPlayer {
    info: Option<MediaInfo>,
    preview_w: u32,
    preview_h: u32,

    selected_audio_track: Option<usize>,
    selected_subtitle_track: Option<usize>,

    texture: Option<TextureHandle>,
    session: Option<PlaybackSession>,

    _audio_stream: Option<OutputStream>,
    audio_handle: Option<OutputStreamHandle>,

    playing: bool,
    clock_origin: Option<Instant>,
    clock_base_secs: f64,
    current_pos_secs: f64,

    volume: f32,
    muted: bool,

    scrub_generation: u64,
    scrub_rx: mpsc::Receiver<ScrubResult>,
    scrub_tx: mpsc::Sender<ScrubResult>,

    last_error: Option<String>,
}

impl VideoPlayer {
    pub fn new() -> Self {
        let (audio_stream, audio_handle) = match OutputStream::try_default() {
            Ok((stream, handle)) => (Some(stream), Some(handle)),
            Err(_) => (None, None),
        };
        let (scrub_tx, scrub_rx) = mpsc::channel();

        Self {
            info: None,
            preview_w: 0,
            preview_h: 0,
            selected_audio_track: None,
            selected_subtitle_track: None,
            texture: None,
            session: None,
            _audio_stream: audio_stream,
            audio_handle,
            playing: false,
            clock_origin: None,
            clock_base_secs: 0.0,
            current_pos_secs: 0.0,
            volume: 0.8,
            muted: false,
            scrub_generation: 0,
            scrub_rx,
            scrub_tx,
            last_error: None,
        }
    }

    pub fn media_info(&self) -> Option<&MediaInfo> {
        self.info.as_ref()
    }

    pub fn has_media(&self) -> bool {
        self.info.is_some()
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn fps(&self) -> f64 {
        self.info
            .as_ref()
            .map(|m| effective_fps(m.fps))
            .unwrap_or(30.0)
    }

    pub fn position_secs(&self) -> f64 {
        self.current_pos_secs
    }

    pub fn current_frame(&self) -> u64 {
        (self.current_pos_secs * self.fps()).round().max(0.0) as u64
    }

    pub fn duration_secs(&self) -> f64 {
        self.info.as_ref().map(|m| m.duration_secs).unwrap_or(0.0)
    }

    pub fn selected_audio_track(&self) -> Option<usize> {
        self.selected_audio_track
    }

    pub fn selected_subtitle_track(&self) -> Option<usize> {
        self.selected_subtitle_track
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }

    pub fn texture(&self) -> Option<&TextureHandle> {
        self.texture.as_ref()
    }

    pub fn take_error(&mut self) -> Option<String> {
        self.last_error.take()
    }

    fn effective_volume(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            self.volume.clamp(0.0, 1.0)
        }
    }

    pub fn load(&mut self, info: MediaInfo, ctx: &egui::Context) {
        self.unload();
        let (pw, ph) = compute_preview_size(info.width, info.height);
        self.preview_w = pw;
        self.preview_h = ph;
        self.selected_audio_track = if info.audio_tracks.is_empty() {
            None
        } else {
            Some(0)
        };
        self.selected_subtitle_track = None;
        self.info = Some(info);
        self.current_pos_secs = 0.0;
        self.clock_base_secs = 0.0;

        self.start_playback_at(0.0, ctx);
    }

    pub fn unload(&mut self) {
        self.session = None;
        self.info = None;
        self.selected_audio_track = None;
        self.selected_subtitle_track = None;
        self.texture = None;
        self.playing = false;
        self.clock_origin = None;
        self.clock_base_secs = 0.0;
        self.current_pos_secs = 0.0;
        self.scrub_generation = self.scrub_generation.wrapping_add(1);
    }

    pub fn set_audio_track(&mut self, track: Option<usize>, ctx: &egui::Context) {
        if self.selected_audio_track == track {
            return;
        }
        self.selected_audio_track = track;
        if !self.has_media() {
            return;
        }
        if self.playing {
            let pos = self.current_pos_secs;
            self.start_playback_at(pos, ctx);
        } else {
            self.session = None;
        }
    }

    pub fn set_subtitle_track(&mut self, track: Option<usize>, ctx: &egui::Context) {
        if self.selected_subtitle_track == track {
            return;
        }
        self.selected_subtitle_track = track;
        if !self.has_media() {
            return;
        }
        let pos = self.current_pos_secs;
        if self.playing {
            self.start_playback_at(pos, ctx);
        } else {
            self.session = None;
            self.request_preview_frame(pos, ctx);
        }
    }

    pub fn toggle_play_pause(&mut self, ctx: &egui::Context) {
        if !self.has_media() {
            return;
        }
        if self.playing {
            self.pause();
        } else {
            self.play(ctx);
        }
    }

    pub fn play(&mut self, ctx: &egui::Context) {
        if !self.has_media() || self.playing {
            return;
        }

        let duration = self.duration_secs();
        if duration > 0.0 && self.current_pos_secs >= (duration - 0.05).max(0.0) {
            self.current_pos_secs = 0.0;
            self.session = None;
        }

        if let Some(session) = &self.session {
            session.set_paused(false);
            session.set_volume(self.effective_volume());
            self.playing = true;
            self.clock_base_secs = self.current_pos_secs;
            self.clock_origin = Some(Instant::now());
            ctx.request_repaint();
        } else {
            let start = self.current_pos_secs;
            self.start_playback_at(start, ctx);
        }
    }

    pub fn pause(&mut self) {
        if !self.playing {
            return;
        }
        if let Some(origin) = self.clock_origin.take() {
            self.current_pos_secs = self.clock_base_secs + origin.elapsed().as_secs_f64();
        }
        self.playing = false;
        if let Some(session) = &self.session {
            session.set_paused(true);
        }
    }

    pub fn step_frames(&mut self, delta_frames: i64, ctx: &egui::Context) {
        if !self.has_media() {
            return;
        }
        if self.playing {
            self.pause();
        }
        let fps = self.fps();
        let duration = self.duration_secs();
        let current_idx = (self.current_pos_secs * fps).round() as i64;
        let max_idx = if duration > 0.0 {
            ((duration * fps).floor() as i64 - 1).max(0)
        } else {
            i64::MAX / 2
        };
        let target_idx = (current_idx + delta_frames).clamp(0, max_idx);
        // Aim slightly past the frame boundary (5% of frame duration) so FFmpeg
        // deterministically selects frame `target_idx` without rounding backward.
        let frame_ts = (target_idx as f64) / fps;
        let decode_ts = if duration > 0.0 {
            (frame_ts + 0.05 / fps).min((duration - 0.001).max(0.0))
        } else {
            frame_ts + 0.05 / fps
        };

        self.current_pos_secs = frame_ts;
        self.clock_base_secs = frame_ts;
        self.session = None;
        self.request_preview_frame(decode_ts, ctx);
    }

    pub fn seek_to(&mut self, target_secs: f64, ctx: &egui::Context) {
        if !self.has_media() {
            return;
        }
        let duration = self.duration_secs();
        let clamped = if duration > 0.0 {
            target_secs.clamp(0.0, duration)
        } else {
            target_secs.max(0.0)
        };
        self.current_pos_secs = clamped;
        self.clock_base_secs = clamped;

        if self.playing {
            self.start_playback_at(clamped, ctx);
        } else {
            self.session = None;
            let decode_ts = if duration > 0.0 {
                clamped.min((duration - 0.01).max(0.0))
            } else {
                clamped
            };
            self.request_preview_frame(decode_ts, ctx);
        }
    }

    pub fn seek_relative(&mut self, delta_secs: f64, ctx: &egui::Context) {
        if !self.has_media() {
            return;
        }
        self.seek_to(self.current_pos_secs + delta_secs, ctx);
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        if self.volume > 0.0 && self.muted {
            self.muted = false;
        }
        if let Some(session) = &self.session {
            session.set_volume(self.effective_volume());
        }
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        if let Some(session) = &self.session {
            session.set_volume(self.effective_volume());
        }
    }

    fn start_playback_at(&mut self, start_secs: f64, ctx: &egui::Context) {
        let Some(info) = self.info.clone() else {
            return;
        };
        self.session = None;
        self.scrub_generation = self.scrub_generation.wrapping_add(1);

        match PlaybackSession::start(
            &info,
            self.preview_w,
            self.preview_h,
            start_secs,
            self.selected_audio_track,
            self.selected_subtitle_track,
            self.audio_handle.as_ref(),
            self.effective_volume(),
        ) {
            Ok(session) => {
                self.session = Some(session);
                self.playing = true;
                self.current_pos_secs = start_secs;
                self.clock_base_secs = start_secs;
                self.clock_origin = Some(Instant::now());
                ctx.request_repaint();
            }
            Err(err) => {
                self.playing = false;
                self.last_error = Some(err);
            }
        }
    }

    fn request_preview_frame(&mut self, ts_secs: f64, ctx: &egui::Context) {
        let Some(info) = self.info.clone() else {
            return;
        };
        self.scrub_generation = self.scrub_generation.wrapping_add(1);
        let generation = self.scrub_generation;
        let pw = self.preview_w;
        let ph = self.preview_h;
        let subtitle_track = self.selected_subtitle_track;
        let tx = self.scrub_tx.clone();
        let ctx_clone = ctx.clone();

        thread::spawn(move || {
            if let Some(frame) = extract_single_frame(&info, ts_secs, pw, ph, subtitle_track) {
                let _ = tx.send(ScrubResult { generation, frame });
                ctx_clone.request_repaint();
            }
        });
    }

    pub fn tick(&mut self, ctx: &egui::Context) {
        // Apply any finished single-frame scrub or frame-step previews
        let mut latest_scrub: Option<DecodedFrame> = None;
        while let Ok(res) = self.scrub_rx.try_recv() {
            if res.generation == self.scrub_generation {
                latest_scrub = Some(res.frame);
            }
        }
        if let Some(frame) = latest_scrub {
            self.upload_frame(ctx, &frame);
        }

        if !self.playing {
            return;
        }

        let Some(origin) = self.clock_origin else {
            return;
        };
        let target_pos = self.clock_base_secs + origin.elapsed().as_secs_f64();
        let duration = self.duration_secs();
        self.current_pos_secs = if duration > 0.0 {
            target_pos.min(duration)
        } else {
            target_pos
        };

        let mut frame_to_display: Option<DecodedFrame> = None;
        let mut hit_eof = false;

        if let Some(session) = &mut self.session {
            if let Some(pending) = session.pending_frame.take() {
                if pending.pts_secs <= target_pos + 0.004 {
                    frame_to_display = Some(pending);
                } else {
                    session.pending_frame = Some(pending);
                }
            }

            if session.pending_frame.is_none() {
                if let Some(rx) = &session.video_rx {
                    loop {
                        match rx.try_recv() {
                            Ok(frame) => {
                                if frame.pts_secs <= target_pos + 0.004
                                    || (frame_to_display.is_none() && self.texture.is_none())
                                {
                                    frame_to_display = Some(frame);
                                } else {
                                    session.pending_frame = Some(frame);
                                    break;
                                }
                            }
                            Err(mpsc::TryRecvError::Empty) => break,
                            Err(mpsc::TryRecvError::Disconnected) => {
                                session.video_eof = true;
                                break;
                            }
                        }
                    }
                }
            }

            if session.video_eof && session.pending_frame.is_none() {
                let audio_done = session.sink.as_ref().map(|s| s.empty()).unwrap_or(true);
                if audio_done || (duration > 0.0 && target_pos >= duration) {
                    hit_eof = true;
                }
            }
        }

        if let Some(frame) = frame_to_display {
            self.upload_frame(ctx, &frame);
        }

        if hit_eof {
            self.playing = false;
            self.clock_origin = None;
            if duration > 0.0 {
                self.current_pos_secs = duration;
            }
            self.session = None;
        } else {
            ctx.request_repaint_after(Duration::from_millis(8));
        }
    }

    fn upload_frame(&mut self, ctx: &egui::Context, frame: &DecodedFrame) {
        let image = ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.rgba);
        match &mut self.texture {
            Some(tex) => tex.set(image, TextureOptions::LINEAR),
            None => {
                self.texture = Some(ctx.load_texture(
                    "video_preview_frame",
                    image,
                    TextureOptions::LINEAR,
                ));
            }
        }
    }
}

pub fn escape_ffmpeg_filter_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut out = String::with_capacity(raw.len() + 8);
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ':' => out.push_str("\\:"),
            '\'' => out.push_str("\\'"),
            '[' => out.push_str("\\["),
            ']' => out.push_str("\\]"),
            ',' => out.push_str("\\,"),
            ';' => out.push_str("\\;"),
            _ => out.push(ch),
        }
    }
    out
}

fn append_video_filter_args(
    cmd: &mut Command,
    info: &MediaInfo,
    subtitle_track: Option<usize>,
    start_secs: f64,
    preview_w: u32,
    preview_h: u32,
    fps: Option<f64>,
) {
    let scale = format!("scale={preview_w}:{preview_h}");
    let selected_sub = subtitle_track.and_then(|idx| info.subtitle_tracks.get(idx));

    match selected_sub {
        Some(track) if track.is_bitmap_subtitle() => {
            let mut chain = format!(
                "[0:v:0][0:s:{}]overlay=eof_action=pass",
                track.track_index
            );
            if let Some(f) = fps {
                chain.push_str(&format!(",fps={f:.4}"));
            }
            chain.push_str(&format!(",{scale}[vout]"));
            cmd.args(["-filter_complex", &chain, "-map", "[vout]", "-an"]);
        }
        Some(track) => {
            let escaped = escape_ffmpeg_filter_path(&info.path);
            let sub_filter = format!("subtitles=filename='{escaped}':si={}", track.track_index);
            let mut filters = Vec::new();
            if start_secs > 0.0001 {
                filters.push(format!("setpts=PTS+{start_secs:.6}/TB"));
            }
            filters.push(sub_filter);
            if start_secs > 0.0001 && fps.is_some() {
                filters.push("setpts=PTS-STARTPTS".to_string());
            }
            if let Some(f) = fps {
                filters.push(format!("fps={f:.4}"));
            }
            filters.push(scale);
            cmd.args(["-an", "-sn", "-vf", &filters.join(",")]);
        }
        None => {
            let vf = match fps {
                Some(f) => format!("fps={f:.4},{scale}"),
                None => scale,
            };
            cmd.args(["-an", "-sn", "-vf", &vf]);
        }
    }
}

fn effective_fps(raw_fps: f64) -> f64 {
    if raw_fps.is_finite() && raw_fps >= 1.0 && raw_fps <= 120.0 {
        raw_fps
    } else if raw_fps > 120.0 {
        60.0
    } else {
        30.0
    }
}

pub fn compute_preview_size(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (640, 360);
    }
    let scale_w = MAX_PREVIEW_WIDTH as f64 / width as f64;
    let scale_h = MAX_PREVIEW_HEIGHT as f64 / height as f64;
    let scale = scale_w.min(scale_h).min(1.0);

    let mut out_w = (width as f64 * scale).round() as u32;
    let mut out_h = (height as f64 * scale).round() as u32;
    out_w = (out_w.max(2)) & !1;
    out_h = (out_h.max(2)) & !1;
    (out_w, out_h)
}

fn read_exact_or_eof(reader: &mut impl Read, buf: &mut [u8]) -> Result<(), ()> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) | Err(_) => return Err(()),
            Ok(n) => filled += n,
        }
    }
    Ok(())
}

fn extract_single_frame(
    info: &MediaInfo,
    ts_secs: f64,
    preview_w: u32,
    preview_h: u32,
    subtitle_track: Option<usize>,
) -> Option<DecodedFrame> {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-nostdin"])
        .args(["-ss", &format!("{ts_secs:.6}")])
        .arg("-i")
        .arg(&info.path);
    append_video_filter_args(
        &mut cmd,
        info,
        subtitle_track,
        ts_secs,
        preview_w,
        preview_h,
        None,
    );
    let output = cmd
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
        .output()
        .ok()?;

    let expected = (preview_w as usize) * (preview_h as usize) * 4;
    if output.status.success() && output.stdout.len() >= expected {
        let mut rgba = output.stdout;
        rgba.truncate(expected);
        Some(DecodedFrame {
            pts_secs: ts_secs,
            width: preview_w as usize,
            height: preview_h as usize,
            rgba,
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::probe_media;
    use std::fs;

    #[test]
    fn computes_even_aspect_preserving_preview_sizes() {
        assert_eq!(compute_preview_size(1920, 1080), (1280, 720));
        assert_eq!(compute_preview_size(640, 360), (640, 360));
        let (w, h) = compute_preview_size(1080, 1920);
        assert_eq!(h, 720);
        assert_eq!(w % 2, 0);
        assert!((w as f64 / h as f64 - 1080.0 / 1920.0).abs() < 0.01);
    }

    #[test]
    fn escapes_special_chars_for_ffmpeg_subtitles_filter() {
        let escaped = escape_ffmpeg_filter_path(Path::new("/tmp/a'b:c[1],d.mkv"));
        assert_eq!(escaped, "/tmp/a\\'b\\:c\\[1\\]\\,d.mkv");
    }

    #[test]
    fn probes_steps_frames_and_renders_subtitles_and_multi_audio() {
        let dir = tempfile::tempdir().expect("tempdir");
        let srt_path = dir.path().join("subs.srt");
        fs::write(
            &srt_path,
            "1\n00:00:00,000 --> 00:00:02,000\nCLIPATRON SUBTITLE TEST\n",
        )
        .expect("write srt");

        let sample = dir.path().join("multi.mkv");
        let status = Command::new("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=2:size=320x180:rate=30",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=880:duration=2",
                "-i",
            ])
            .arg(&srt_path)
            .args([
                "-map",
                "0:v:0",
                "-map",
                "1:a:0",
                "-map",
                "2:a:0",
                "-map",
                "3:s:0",
                "-metadata:s:a:0",
                "language=jpn",
                "-metadata:s:a:1",
                "language=eng",
                "-metadata:s:s:0",
                "language=eng",
                "-c:v",
                "mpeg4",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-c:s",
                "srt",
            ])
            .arg(&sample)
            .status();

        let Ok(st) = status else {
            return; // ffmpeg unavailable
        };
        assert!(st.success(), "ffmpeg multi-track mkv generation failed");

        let info = probe_media(&sample, None, None, false).expect("probe_media");
        assert_eq!(info.width, 320);
        assert_eq!(info.height, 180);
        assert_eq!(info.audio_tracks.len(), 2);
        assert_eq!(info.subtitle_tracks.len(), 1);
        assert_eq!(info.audio_tracks[0].language, "jpn");
        assert_eq!(info.audio_tracks[1].language, "eng");

        let (pw, ph) = compute_preview_size(info.width, info.height);
        let fps = effective_fps(info.fps);

        // Frame-by-frame step check: frames 10 and 11 should decode distinct frames
        let ts10 = 10.0 / fps + 0.05 / fps;
        let ts11 = 11.0 / fps + 0.05 / fps;
        let f10 = extract_single_frame(&info, ts10, pw, ph, None).expect("frame 10");
        let f11 = extract_single_frame(&info, ts11, pw, ph, None).expect("frame 11");
        assert_ne!(
            f10.rgba, f11.rgba,
            "consecutive frames should produce distinct RGBA output"
        );

        // Subtitle burn-in check at t = 1.0s (tests seek PTS offset + subtitles filter)
        let f_no_sub = extract_single_frame(&info, 1.0, pw, ph, None).expect("frame without sub");
        let f_with_sub =
            extract_single_frame(&info, 1.0, pw, ph, Some(0)).expect("frame with sub");
        assert_ne!(
            f_no_sub.rgba, f_with_sub.rgba,
            "enabling subtitle track should render visible subtitle pixels onto the frame"
        );
    }
}
