use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use rodio::{OutputStream, OutputStreamHandle, Sink, Source};

use crate::export::{
    build_atempo_chain, build_pitch_and_speed_audio_filter, build_source_audio_filters,
    build_speed_segments, map_output_elapsed_to_src_time, ExternalAudioConfig, ExternalAudioMode,
    SourceAudioSettings, SpeedRegion,
};
use crate::media::{
    is_still_image_codec, locate_in_sequence, sequence_spans, sequence_total_duration, ClipSegment,
    MediaInfo,
};

const MAX_PREVIEW_WIDTH: u32 = 1280;
const MAX_PREVIEW_HEIGHT: u32 = 720;
const MAX_THUMB_WIDTH: u32 = 240;
const MAX_THUMB_HEIGHT: u32 = 136;
const THUMB_CACHE_LIMIT: usize = 120;
const AUDIO_SAMPLE_RATE: u32 = 48_000;
const AUDIO_CHANNELS: u16 = 2;
const FRAME_HISTORY_LIMIT: usize = 45;

#[derive(Clone)]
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
    video_only: bool,
}

impl PlaybackSession {
    #[allow(clippy::too_many_arguments)]
    fn start(
        segments: &[ClipSegment],
        preview_w: u32,
        preview_h: u32,
        start_secs: f64,
        source_audio: &SourceAudioSettings,
        external_audios: &[ExternalAudioConfig],
        clip_bounds: Option<(f64, f64)>,
        playback_base_speed: f64,
        speed_regions: &[SpeedRegion],
        audio_effects: &[crate::effects::VideoEffect],
        audio_effect_regions: &[crate::export::AudioEffectRegion],
        stream_handle: Option<&OutputStreamHandle>,
        effective_volume: f32,
        video_only: bool,
    ) -> Result<Self, String> {
        if segments.is_empty() {
            return Err("No clips loaded.".to_string());
        }
        let stop_flag = Arc::new(AtomicBool::new(false));
        let video_child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));
        let audio_child: Arc<Mutex<Option<Child>>> = Arc::new(Mutex::new(None));

        let (video_tx, video_rx) = mpsc::sync_channel::<DecodedFrame>(12);

        let v_stop = Arc::clone(&stop_flag);
        let v_child_ref = Arc::clone(&video_child);
        let segs_for_video: Vec<ClipSegment> = segments.to_vec();
        let frame_bytes = (preview_w as usize) * (preview_h as usize) * 4;
        let video_thread = thread::spawn(move || {
            let Some((first_idx, first_local_t, _)) =
                locate_in_sequence(&segs_for_video, start_secs)
            else {
                return;
            };
            let spans = sequence_spans(&segs_for_video);

            for seg_idx in first_idx..segs_for_video.len() {
                if v_stop.load(Ordering::Relaxed) {
                    break;
                }
                let seg = &segs_for_video[seg_idx];
                let (_, seg_global_start, _) = spans[seg_idx];
                let trimmed_offset = if seg_idx == first_idx {
                    first_local_t
                } else {
                    0.0
                };
                let (seg_trim_start, _) = seg.resolved_trim_bounds();
                let seg_dur = seg.duration_secs();
                let seg_spd = seg.effective_speed();
                let rem_dur = (seg_dur - trimmed_offset).max(0.05);
                let raw_rem_dur = (rem_dur * seg_spd).max(0.05);
                let src_start = seg_trim_start + trimmed_offset * seg_spd;

                if seg.is_still_image || seg.freeze_frame_secs.is_some() {
                    let fps = 30.0_f64;
                    let Ok(still_frame) = (if let Some(ft) = seg.freeze_frame_secs {
                        extract_single_frame(
                            &seg.media,
                            ft.clamp(0.0, seg.media.duration_secs.max(0.0)),
                            preview_w,
                            preview_h,
                            seg.subtitle_track,
                        )
                    } else {
                        decode_still_image_frame(&seg.media.path, preview_w, preview_h, 0.0)
                    }) else {
                        continue;
                    };
                    let mut local_t = trimmed_offset;
                    while local_t < seg_dur - 1e-4 {
                        if v_stop.load(Ordering::Relaxed) {
                            break;
                        }
                        let frame = DecodedFrame {
                            pts_secs: seg_global_start + local_t,
                            width: still_frame.width,
                            height: still_frame.height,
                            rgba: still_frame.rgba.clone(),
                        };
                        if video_tx.send(frame).is_err() {
                            return;
                        }
                        local_t += 1.0 / fps;
                    }
                    continue;
                }

                let fps = effective_fps(seg.media.fps);
                let mut v_cmd = crate::platform::tool_command("ffmpeg");
                v_cmd.args(["-v", "error", "-nostdin"]);
                if crate::media::is_animated_image_codec(&seg.media.video_codec) {
                    v_cmd.arg("-i").arg(&seg.media.path);
                    if src_start > 0.001 {
                        v_cmd.args(["-ss", &format!("{src_start:.6}")]);
                    }
                    v_cmd.args(["-t", &format!("{raw_rem_dur:.6}")]);
                } else {
                    v_cmd
                        .args(["-ss", &format!("{src_start:.6}")])
                        .args(["-t", &format!("{raw_rem_dur:.6}")])
                        .arg("-i")
                        .arg(&seg.media.path);
                }
                append_video_filter_args(
                    &mut v_cmd,
                    &seg.media,
                    seg.subtitle_track,
                    src_start,
                    preview_w,
                    preview_h,
                    Some(fps),
                );
                v_cmd
                    .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null());

                let Ok(mut v_child) = v_cmd.spawn() else {
                    continue;
                };
                let Some(mut v_stdout) = v_child.stdout.take() else {
                    let _ = v_child.kill();
                    let _ = v_child.wait();
                    continue;
                };
                if let Ok(mut guard) = v_child_ref.lock() {
                    *guard = Some(v_child);
                }

                let mut frame_idx: u64 = 0;
                loop {
                    if v_stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let mut buf = vec![0u8; frame_bytes];
                    if read_exact_or_eof(&mut v_stdout, &mut buf).is_err() {
                        break;
                    }
                    let local_pts = trimmed_offset + (frame_idx as f64) / (fps * seg_spd);
                    frame_idx += 1;
                    let frame = DecodedFrame {
                        pts_secs: seg_global_start + local_pts,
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
            }
        });

        let mut sink_opt = None;
        let mut audio_thread = None;

        let total_dur = sequence_total_duration(segments).max(0.05);
        let spans = sequence_spans(segments);
        let enabled_exts: Vec<&ExternalAudioConfig> =
            external_audios.iter().filter(|e| e.enabled).collect();
        let mute_video_audio = enabled_exts
            .iter()
            .any(|e| e.mode == ExternalAudioMode::Replace);

        // Collect all sequence slices remaining from `start_secs .. total_dur`
        struct AudioSegSlice<'a> {
            seg: &'a ClipSegment,
            local_start: f64,
            rem_dur: f64,
            seg_spd: f64,
            valid_track: Option<usize>,
        }
        let mut audio_slices: Vec<AudioSegSlice<'_>> = Vec::new();
        for (idx, g_start, g_end) in &spans {
            if *g_end <= start_secs + 0.005 {
                continue;
            }
            let seg = &segments[*idx];
            let seg_spd = seg.effective_speed();
            let (seg_trim_start, _) = seg.resolved_trim_bounds();
            let local_start = seg_trim_start + (start_secs - *g_start).max(0.0) * seg_spd;
            let rem_dur = (*g_end - start_secs.max(*g_start)).max(0.05);
            let valid_track = if mute_video_audio || seg.is_static_duration() {
                None
            } else {
                seg.audio_track
                    .filter(|&i| i < seg.media.audio_tracks.len())
            };
            audio_slices.push(AudioSegSlice {
                seg,
                local_start,
                rem_dur,
                seg_spd,
                valid_track,
            });
        }
        let any_seg_audio = audio_slices.iter().any(|s| s.valid_track.is_some());
        let any_seg_speed = audio_slices.iter().any(|s| (s.seg_spd - 1.0).abs() > 0.001);

        let remaining_dur = (total_dur - start_secs).max(0.05);
        struct LiveExtAudio<'a> {
            ext: &'a ExternalAudioConfig,
            ext_ts: f64,
            ext_dur: Option<f64>,
            delay_ms: u64,
            speed: f64,
            needs_loop: bool,
        }
        let (default_clip_start, default_clip_end) = clip_bounds.unwrap_or((0.0, total_dur));
        let mut live_exts: Vec<LiveExtAudio<'_>> = Vec::new();
        for ext in &enabled_exts {
            let (track_start, track_end) =
                ext.resolved_timeline_span(default_clip_start, default_clip_end, total_dur);
            if track_end <= start_secs + 0.005 || track_end <= track_start + 0.005 {
                continue;
            }
            let spd = if ext.playback_speed.is_finite() && ext.playback_speed > 0.01 {
                ext.playback_speed.clamp(0.05, 100.0)
            } else {
                1.0
            };
            let ov_start = track_start.max(start_secs);
            let (src_start, src_end) = ext.resolved_source_window();
            let pre_elapsed = (ov_start - track_start).max(0.0) * spd;
            let raw_ts = (src_start + pre_elapsed).max(0.0);
            let mut ext_dur = Some((track_end - ov_start).max(0.05) * spd);
            let media_dur = ext.audio_duration_secs.unwrap_or(0.0);
            let needs_loop = ext.loop_audio
                && media_dur > 0.05
                && ext_dur.is_none_or(|d| raw_ts + d > media_dur + 0.02);
            let ext_ts = if ext.loop_audio && media_dur > 0.05 {
                raw_ts.rem_euclid(media_dur)
            } else {
                raw_ts
            };
            if !ext.loop_audio {
                if let Some(se) = src_end {
                    if ext_ts >= se - 0.01 {
                        continue;
                    }
                    ext_dur = ext_dur.map(|d| d.min((se - ext_ts).max(0.05)));
                } else if media_dur > 0.05 && ext_ts >= media_dur {
                    continue;
                }
            }
            let delay_ms = ((ov_start - start_secs).max(0.0) * 1000.0).round() as u64;
            live_exts.push(LiveExtAudio {
                ext,
                ext_ts,
                ext_dur,
                delay_ms,
                speed: spd,
                needs_loop,
            });
        }

        let wants_audio = !video_only && (any_seg_audio || !live_exts.is_empty());
        let src_audio_filters = build_source_audio_filters(
            source_audio,
            1.0,
            start_secs,
            total_dur,
            AUDIO_SAMPLE_RATE,
        );
        let speed_segs = build_speed_segments(
            start_secs,
            total_dur.max(start_secs + 0.05),
            playback_base_speed,
            speed_regions,
        );
        let has_audio_speed = speed_segs.len() > 1
            || (speed_segs.len() == 1 && (speed_segs[0].2 - 1.0).abs() > 0.001);

        let has_audio_fx = audio_effects
            .iter()
            .any(|f| f.enabled && f.kind.affects_audio() && f.end_secs > start_secs + 0.005);
        let has_timed_audio_fx = audio_effect_regions
            .iter()
            .any(|r| r.is_active() && r.end_secs > start_secs + 0.005);

        if wants_audio {
            if let Some(handle) = stream_handle {
                if let Ok(sink) = Sink::try_new(handle) {
                    sink.set_volume(effective_volume);
                    let mut a_cmd = crate::platform::tool_command("ffmpeg");
                    a_cmd.args(["-v", "error", "-nostdin"]);

                    if live_exts.is_empty()
                        && audio_slices.len() == 1
                        && src_audio_filters.is_empty()
                        && !has_audio_speed
                        && !any_seg_speed
                        && !has_audio_fx
                        && !has_timed_audio_fx
                    {
                        if let Some(track_idx) = audio_slices[0].valid_track {
                            a_cmd
                                .args(["-ss", &format!("{:.6}", audio_slices[0].local_start)])
                                .args(["-t", &format!("{:.6}", audio_slices[0].rem_dur)])
                                .arg("-i")
                                .arg(&audio_slices[0].seg.media.path)
                                .args(["-map", &format!("0:a:{track_idx}"), "-vn", "-sn"]);
                        }
                    } else {
                        let mut next_in: usize = 0;
                        let mut fc_parts: Vec<String> = Vec::new();
                        let mut mix_labels: Vec<String> = Vec::new();

                        // Build concatenated sequence audio bed -> [abase]
                        if any_seg_audio && !audio_slices.is_empty() {
                            let mut seg_labels = Vec::with_capacity(audio_slices.len());
                            for (si, sl) in audio_slices.iter().enumerate() {
                                let lbl = format!("[sa{si}]");
                                if let Some(track_idx) = sl.valid_track {
                                    let raw_dur = (sl.rem_dur * sl.seg_spd).max(0.05);
                                    a_cmd
                                        .args(["-ss", &format!("{:.6}", sl.local_start)])
                                        .args(["-t", &format!("{raw_dur:.6}")])
                                        .arg("-i")
                                        .arg(&sl.seg.media.path);
                                    let spd_f = if (sl.seg_spd - 1.0).abs() > 0.001 {
                                        format!(",{}", build_atempo_chain(sl.seg_spd))
                                    } else {
                                        String::new()
                                    };
                                    fc_parts.push(format!(
                                        "[{next_in}:a:{track_idx}]aformat=sample_rates={AUDIO_SAMPLE_RATE}:channel_layouts=stereo{spd_f},atrim=duration={:.6},asetpts=PTS-STARTPTS{lbl}",
                                        sl.rem_dur
                                    ));
                                    next_in += 1;
                                } else {
                                    fc_parts.push(format!(
                                        "anullsrc=r={AUDIO_SAMPLE_RATE}:cl=stereo:d={:.6}{lbl}",
                                        sl.rem_dur
                                    ));
                                }
                                seg_labels.push(lbl);
                            }
                            let mut base_chain = if seg_labels.len() == 1 {
                                format!("{}anull", seg_labels[0])
                            } else {
                                format!(
                                    "{}concat=n={}:v=0:a=1",
                                    seg_labels.join(""),
                                    seg_labels.len()
                                )
                            };
                            for f in &src_audio_filters {
                                base_chain.push(',');
                                base_chain.push_str(f);
                            }
                            base_chain.push_str("[abase_raw]");
                            fc_parts.push(base_chain);
                            let mut base_lbl = "[abase_raw]".to_string();
                            let fx_end = total_dur.max(start_secs + 0.05);
                            if let Some(mfx) = crate::export::compile_timed_audio_fx_regions(
                                audio_effect_regions,
                                crate::export::AudioEffectTarget::MainClipOnly,
                                start_secs,
                                fx_end,
                                1.0,
                                &base_lbl,
                                "[abase_tfx]",
                                "pmain",
                            ) {
                                fc_parts.push(mfx);
                                base_lbl = "[abase_tfx]".to_string();
                            }
                            if let Some(mfx_v) = crate::effects::compile_effects_audio_filter_scoped(
                                audio_effects,
                                start_secs,
                                fx_end,
                                1.0,
                                &base_lbl,
                                "[abase_vfx]",
                                Some(true),
                                "pafxmain",
                            ) {
                                fc_parts.push(mfx_v);
                                base_lbl = "[abase_vfx]".to_string();
                            }
                            mix_labels.push(base_lbl);
                        } else {
                            fc_parts.push(format!(
                                "anullsrc=r={AUDIO_SAMPLE_RATE}:cl=stereo:d={remaining_dur:.6}[abase]"
                            ));
                            mix_labels.push("[abase]".to_string());
                        }

                        for (k, le) in live_exts.iter().enumerate() {
                            if le.needs_loop {
                                a_cmd.args(["-stream_loop", "-1"]);
                                if le.ext_ts > 0.005 {
                                    a_cmd.args(["-ss", &format!("{:.6}", le.ext_ts)]);
                                }
                                a_cmd.arg("-i").arg(&le.ext.path);
                            } else {
                                if le.ext_ts > 0.005 {
                                    a_cmd.args(["-ss", &format!("{:.6}", le.ext_ts)]);
                                }
                                if let Some(d) = le.ext_dur {
                                    a_cmd.args(["-t", &format!("{d:.6}")]);
                                }
                                a_cmd.arg("-i").arg(&le.ext.path);
                            }

                            let vol = le.ext.volume.clamp(0.0, 100.0);
                            let mut chain = format!(
                                "[{next_in}:a:0]aformat=sample_rates={AUDIO_SAMPLE_RATE}:channel_layouts=stereo"
                            );
                            if le.needs_loop {
                                if let Some(d) = le.ext_dur {
                                    chain.push_str(&format!(
                                        ",atrim=duration={d:.6},asetpts=PTS-STARTPTS"
                                    ));
                                }
                            }
                            chain.push_str(&format!(",volume={vol:.3}"));
                            if let Some(ps) = build_pitch_and_speed_audio_filter(
                                le.speed,
                                le.ext.pitch_semitones,
                                AUDIO_SAMPLE_RATE,
                            ) {
                                chain.push(',');
                                chain.push_str(&ps);
                            }
                            for fx_f in crate::export::build_audio_fx_filters(&le.ext.audio_fx) {
                                chain.push(',');
                                chain.push_str(&fx_f);
                            }
                            if le.delay_ms > 0 {
                                chain.push_str(&format!(",adelay={0}|{0}", le.delay_ms));
                            }
                            let mut lbl = format!("[ae{k}]");
                            chain.push_str(&lbl);
                            fc_parts.push(chain);
                            let sub_target = if le.ext.id >= 1_000_000 {
                                crate::export::AudioEffectTarget::OverlayAudio(le.ext.id - 1_000_000)
                            } else {
                                crate::export::AudioEffectTarget::ExternalAudio(le.ext.id)
                            };
                            if let Some(sub_fx) = crate::export::compile_timed_audio_fx_regions(
                                audio_effect_regions,
                                sub_target,
                                start_secs,
                                total_dur.max(start_secs + 0.05),
                                1.0,
                                &lbl,
                                &format!("[aefx{k}]"),
                                &format!("psub{k}"),
                            ) {
                                fc_parts.push(sub_fx);
                                lbl = format!("[aefx{k}]");
                            }
                            mix_labels.push(lbl);
                            next_in += 1;
                        }

                        let apply_speed_chain =
                            |fc: &mut Vec<String>, in_lbl: &str, out_lbl: &str, segs: &[(f64, f64, f64)], tag: &str| {
                                if segs.len() == 1 {
                                    let at = build_atempo_chain(segs[0].2);
                                    fc.push(format!("{in_lbl}{at}{out_lbl}"));
                                } else {
                                    let n_sp = segs.len();
                                    let split_labels: Vec<String> =
                                        (0..n_sp).map(|k| format!("[{tag}s{k}]")).collect();
                                    fc.push(format!("{in_lbl}asplit={n_sp}{}", split_labels.join("")));
                                    let mut concat_in = Vec::with_capacity(n_sp);
                                    for (k, &(sa, sb, spd)) in segs.iter().enumerate() {
                                        let rel_a = (sa - start_secs).max(0.0);
                                        let rel_b = (sb - start_secs).max(rel_a + 0.005);
                                        let mut seg_f = format!(
                                            "[{tag}s{k}]atrim=start={rel_a:.6}:end={rel_b:.6},asetpts=PTS-STARTPTS"
                                        );
                                        if (spd - 1.0).abs() > 0.001 {
                                            seg_f.push(',');
                                            seg_f.push_str(&build_atempo_chain(spd));
                                        }
                                        let ol = format!("[{tag}o{k}]");
                                        seg_f.push_str(&ol);
                                        fc.push(seg_f);
                                        concat_in.push(ol);
                                    }
                                    fc.push(format!(
                                        "{}concat=n={n_sp}:v=0:a=1{out_lbl}",
                                        concat_in.join("")
                                    ));
                                }
                            };

                        let n_inputs = mix_labels.len();
                        let pre_speed_label = if n_inputs == 1 {
                            mix_labels[0].clone()
                        } else {
                            fc_parts.push(format!(
                                "{}amix=inputs={n_inputs}:duration=first:dropout_transition=0:normalize=0[amixed]",
                                mix_labels.join("")
                            ));
                            "[amixed]".to_string()
                        };
                        let mut final_audio_label = if !has_audio_speed {
                            pre_speed_label
                        } else {
                            apply_speed_chain(&mut fc_parts, &pre_speed_label, "[aout]", &speed_segs, "asp");
                            "[aout]".to_string()
                        };

                        let avg_spd = playback_base_speed.clamp(0.05, 100.0);
                        let fx_end = total_dur.max(start_secs + 0.05);
                        if let Some(all_fx) = crate::export::compile_timed_audio_fx_regions(
                            audio_effect_regions,
                            crate::export::AudioEffectTarget::AllAudio,
                            start_secs,
                            fx_end,
                            avg_spd,
                            &final_audio_label,
                            "[atallout]",
                            "pall",
                        ) {
                            fc_parts.push(all_fx);
                            final_audio_label = "[atallout]".to_string();
                        }
                        if has_audio_fx {
                            if let Some(afx) = crate::effects::compile_effects_audio_filter_scoped(
                                audio_effects,
                                start_secs,
                                fx_end,
                                avg_spd,
                                &final_audio_label,
                                "[afxout]",
                                Some(false),
                                "pafxall",
                            ) {
                                fc_parts.push(afx);
                                final_audio_label = "[afxout]".to_string();
                            }
                        }

                        a_cmd.args([
                            "-filter_complex",
                            &fc_parts.join(";"),
                            "-map",
                            &final_audio_label,
                        ]);
                    }

                    a_cmd
                        .args([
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
            video_only,
        })
    }

    fn pull_next_frame(&mut self, timeout: Duration) -> Option<DecodedFrame> {
        if let Some(frame) = self.pending_frame.take() {
            return Some(frame);
        }
        let rx = self.video_rx.as_ref()?;
        match rx.recv_timeout(timeout) {
            Ok(frame) => Some(frame),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.video_eof = true;
                None
            }
            Err(mpsc::RecvTimeoutError::Timeout) => None,
        }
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

struct ScrubRequest {
    generation: u64,
    info: MediaInfo,
    ts_secs: f64,
    global_pts_secs: f64,
    preview_w: u32,
    preview_h: u32,
    subtitle_track: Option<usize>,
    fast_scrub: bool,
    ctx: egui::Context,
}

struct ScrubResult {
    generation: u64,
    fast_scrub: bool,
    result: Result<DecodedFrame, String>,
}

struct ScrubSlot {
    pending: Option<ScrubRequest>,
    shutdown: bool,
}

/// Single-flight background frame decoder that coalesces rapid scrub drags so only
/// the latest requested timestamp is decoded without spawning competing FFmpeg jobs.
struct ScrubWorker {
    slot: Arc<(Mutex<ScrubSlot>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl ScrubWorker {
    fn new(tx: mpsc::Sender<ScrubResult>) -> Self {
        let slot = Arc::new((
            Mutex::new(ScrubSlot {
                pending: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let worker_slot = Arc::clone(&slot);
        let thread = thread::spawn(move || {
            let (lock, cvar) = &*worker_slot;
            loop {
                let req = {
                    let mut guard = match lock.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    while guard.pending.is_none() && !guard.shutdown {
                        guard = match cvar.wait(guard) {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                    }
                    if guard.shutdown {
                        break;
                    }
                    guard.pending.take()
                };

                if let Some(req) = req {
                    // During fast live scrubbing, skip heavy libass subtitle burn-in so
                    // dragging stays ultra-responsive; full subtitles render on release.
                    let sub = if req.fast_scrub {
                        None
                    } else {
                        req.subtitle_track
                    };
                    let mut result = extract_single_frame(
                        &req.info,
                        req.ts_secs,
                        req.preview_w,
                        req.preview_h,
                        sub,
                    );
                    if let Ok(frame) = &mut result {
                        frame.pts_secs = req.global_pts_secs;
                    }
                    let _ = tx.send(ScrubResult {
                        generation: req.generation,
                        fast_scrub: req.fast_scrub,
                        result,
                    });
                    req.ctx.request_repaint();
                }
            }
        });

        Self {
            slot,
            thread: Some(thread),
        }
    }

    fn submit(&self, req: ScrubRequest) {
        let (lock, cvar) = &*self.slot;
        if let Ok(mut guard) = lock.lock() {
            guard.pending = Some(req);
            cvar.notify_one();
        }
    }

    fn clear_pending(&self) {
        let (lock, _) = &*self.slot;
        if let Ok(mut guard) = lock.lock() {
            guard.pending = None;
        }
    }
}

impl Drop for ScrubWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.slot;
        if let Ok(mut guard) = lock.lock() {
            guard.shutdown = true;
            guard.pending = None;
            cvar.notify_all();
        }
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

struct ThumbRequest {
    media_gen: u64,
    bucket: u32,
    info: MediaInfo,
    ts_secs: f64,
    thumb_w: u32,
    thumb_h: u32,
    ctx: egui::Context,
}

struct ThumbResult {
    media_gen: u64,
    bucket: u32,
    frame: DecodedFrame,
}

struct ThumbSlot {
    pending: Option<ThumbRequest>,
    shutdown: bool,
}

/// Dedicated single-flight thumbnail decoder for hover-over-seekbar previews.
struct HoverThumbWorker {
    slot: Arc<(Mutex<ThumbSlot>, Condvar)>,
    thread: Option<JoinHandle<()>>,
}

impl HoverThumbWorker {
    fn new(tx: mpsc::Sender<ThumbResult>) -> Self {
        let slot = Arc::new((
            Mutex::new(ThumbSlot {
                pending: None,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let worker_slot = Arc::clone(&slot);
        let thread = thread::spawn(move || {
            let (lock, cvar) = &*worker_slot;
            loop {
                let req = {
                    let mut guard = match lock.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    while guard.pending.is_none() && !guard.shutdown {
                        guard = match cvar.wait(guard) {
                            Ok(g) => g,
                            Err(_) => return,
                        };
                    }
                    if guard.shutdown {
                        break;
                    }
                    guard.pending.take()
                };

                if let Some(req) = req {
                    if let Ok(frame) = extract_fast_thumb(
                        &req.info,
                        req.ts_secs,
                        req.thumb_w,
                        req.thumb_h,
                    ) {
                        let _ = tx.send(ThumbResult {
                            media_gen: req.media_gen,
                            bucket: req.bucket,
                            frame,
                        });
                        req.ctx.request_repaint();
                    }
                }
            }
        });

        Self {
            slot,
            thread: Some(thread),
        }
    }

    fn submit(&self, req: ThumbRequest) {
        let (lock, cvar) = &*self.slot;
        if let Ok(mut guard) = lock.lock() {
            guard.pending = Some(req);
            cvar.notify_one();
        }
    }

    fn clear_pending(&self) {
        let (lock, _) = &*self.slot;
        if let Ok(mut guard) = lock.lock() {
            guard.pending = None;
        }
    }
}

impl Drop for HoverThumbWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.slot;
        if let Ok(mut guard) = lock.lock() {
            guard.shutdown = true;
            guard.pending = None;
            cvar.notify_all();
        }
        if let Some(h) = self.thread.take() {
            let _ = h.join();
        }
    }
}

pub struct VideoPlayer {
    info: Option<MediaInfo>,
    segments: Vec<ClipSegment>,
    media_gen: u64,
    preview_w: u32,
    preview_h: u32,
    thumb_w: u32,
    thumb_h: u32,

    selected_audio_track: Option<usize>,
    source_audio: SourceAudioSettings,
    external_audios: Vec<ExternalAudioConfig>,
    clip_bounds: Option<(f64, f64)>,
    playback_base_speed: f64,
    speed_regions: Vec<SpeedRegion>,
    audio_effects: Vec<crate::effects::VideoEffect>,
    audio_effect_regions: Vec<crate::export::AudioEffectRegion>,
    selected_subtitle_track: Option<usize>,

    texture: Option<TextureHandle>,
    displayed_frame: Option<DecodedFrame>,
    displayed_frame_seq: u64,
    session: Option<PlaybackSession>,
    session_desynced_by_step: bool,

    frame_history: VecDeque<DecodedFrame>,
    history_cursor: Option<usize>,

    _audio_stream: Option<OutputStream>,
    audio_handle: Option<OutputStreamHandle>,

    playing: bool,
    clock_origin: Option<Instant>,
    clock_base_secs: f64,
    current_pos_secs: f64,

    volume: f32,
    muted: bool,

    scrub_generation: u64,
    last_scrub_ts: Option<f64>,
    scrub_rx: mpsc::Receiver<ScrubResult>,
    scrub_worker: ScrubWorker,

    hover_texture: Option<TextureHandle>,
    hover_last_bucket: Option<u32>,
    hover_cache: HashMap<u32, DecodedFrame>,
    hover_cache_order: VecDeque<u32>,
    hover_rx: mpsc::Receiver<ThumbResult>,
    hover_worker: HoverThumbWorker,

    last_error: Option<String>,
}

impl VideoPlayer {
    pub fn new() -> Self {
        let (audio_stream, audio_handle) = match OutputStream::try_default() {
            Ok((stream, handle)) => (Some(stream), Some(handle)),
            Err(_) => (None, None),
        };
        let (scrub_tx, scrub_rx) = mpsc::channel();
        let scrub_worker = ScrubWorker::new(scrub_tx);
        let (hover_tx, hover_rx) = mpsc::channel();
        let hover_worker = HoverThumbWorker::new(hover_tx);

        Self {
            info: None,
            segments: Vec::new(),
            media_gen: 0,
            preview_w: 0,
            preview_h: 0,
            thumb_w: 240,
            thumb_h: 136,
            selected_audio_track: None,
            source_audio: SourceAudioSettings::default(),
            external_audios: Vec::new(),
            clip_bounds: None,
            playback_base_speed: 1.0,
            speed_regions: Vec::new(),
            audio_effects: Vec::new(),
            audio_effect_regions: Vec::new(),
            selected_subtitle_track: None,
            texture: None,
            displayed_frame: None,
            displayed_frame_seq: 0,
            session: None,
            session_desynced_by_step: false,
            frame_history: VecDeque::with_capacity(FRAME_HISTORY_LIMIT + 1),
            history_cursor: None,
            _audio_stream: audio_stream,
            audio_handle,
            playing: false,
            clock_origin: None,
            clock_base_secs: 0.0,
            current_pos_secs: 0.0,
            volume: 0.8,
            muted: false,
            scrub_generation: 0,
            last_scrub_ts: None,
            scrub_rx,
            scrub_worker,
            hover_texture: None,
            hover_last_bucket: None,
            hover_cache: HashMap::new(),
            hover_cache_order: VecDeque::new(),
            hover_rx,
            hover_worker,
            last_error: None,
        }
    }

    pub fn media_info(&self) -> Option<&MediaInfo> {
        self.info.as_ref()
    }

    pub fn has_media(&self) -> bool {
        !self.segments.is_empty()
    }

    #[allow(dead_code)]
    pub fn segments(&self) -> &[ClipSegment] {
        &self.segments
    }

    pub fn active_segment_index(&self) -> usize {
        locate_in_sequence(&self.segments, self.current_pos_secs)
            .map(|(i, _, _)| i)
            .unwrap_or(0)
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn fps(&self) -> f64 {
        if let Some((idx, _, _)) = locate_in_sequence(&self.segments, self.current_pos_secs) {
            return effective_fps(self.segments[idx].media.fps);
        }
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
        if !self.segments.is_empty() {
            sequence_total_duration(&self.segments)
        } else {
            self.info.as_ref().map(|m| m.duration_secs).unwrap_or(0.0)
        }
    }

    pub fn selected_audio_track(&self) -> Option<usize> {
        self.segments
            .first()
            .map(|s| s.audio_track)
            .unwrap_or(self.selected_audio_track)
    }

    pub fn selected_subtitle_track(&self) -> Option<usize> {
        self.segments
            .first()
            .map(|s| s.subtitle_track)
            .unwrap_or(self.selected_subtitle_track)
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

    pub fn displayed_frame(&self) -> Option<(&DecodedFrame, u64)> {
        self.displayed_frame
            .as_ref()
            .map(|f| (f, self.displayed_frame_seq))
    }

    pub fn hover_texture(&self) -> Option<&TextureHandle> {
        self.hover_texture.as_ref()
    }

    pub fn thumb_size(&self) -> (u32, u32) {
        (self.thumb_w, self.thumb_h)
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

    fn clear_history(&mut self) {
        self.frame_history.clear();
        self.history_cursor = None;
    }

    fn push_history(&mut self, frame: DecodedFrame) {
        if self.frame_history.len() >= FRAME_HISTORY_LIMIT {
            self.frame_history.pop_front();
        }
        self.frame_history.push_back(frame);
        self.history_cursor = Some(self.frame_history.len() - 1);
    }

    #[allow(dead_code)]
    pub fn load(&mut self, info: MediaInfo, ctx: &egui::Context) {
        self.load_segments(vec![ClipSegment::from_media(1, info)], ctx);
    }

    pub fn load_segments(&mut self, segments: Vec<ClipSegment>, ctx: &egui::Context) {
        self.unload();
        let Some(first) = segments.first() else {
            return;
        };
        let (pw, ph) = compute_preview_size(first.media.width, first.media.height);
        let (tw, th) = compute_thumb_size(first.media.width, first.media.height);
        self.media_gen = self.media_gen.wrapping_add(1);
        self.preview_w = pw;
        self.preview_h = ph;
        self.thumb_w = tw;
        self.thumb_h = th;
        self.selected_audio_track = first.audio_track;
        self.selected_subtitle_track = first.subtitle_track;
        self.info = Some(first.media.clone());
        self.segments = segments;
        self.current_pos_secs = 0.0;
        self.clock_base_secs = 0.0;
        self.playing = false;
        self.clock_origin = None;
        self.session = None;
        self.session_desynced_by_step = false;
        // Load paused on frame 0 (never autoplay on load).
        self.request_preview_frame(0.0, ctx);
    }

    /// Update the active multi-clip sequence (when adding/removing/reordering clips or changing per-clip tracks/durations)
    /// while preserving the current playhead cleanly.
    pub fn set_segments(&mut self, segments: Vec<ClipSegment>, ctx: &egui::Context) {
        if segments.is_empty() {
            self.unload();
            return;
        }
        let was_empty = self.segments.is_empty();
        if was_empty {
            self.load_segments(segments, ctx);
            return;
        }

        let first = &segments[0];
        let (pw, ph) = compute_preview_size(first.media.width, first.media.height);
        let (tw, th) = compute_thumb_size(first.media.width, first.media.height);
        self.preview_w = pw;
        self.preview_h = ph;
        self.thumb_w = tw;
        self.thumb_h = th;
        self.selected_audio_track = first.audio_track;
        self.selected_subtitle_track = first.subtitle_track;
        self.info = Some(first.media.clone());
        self.segments = segments;

        let new_dur = sequence_total_duration(&self.segments);
        self.current_pos_secs = self.current_pos_secs.clamp(0.0, new_dur);
        self.clock_base_secs = self.current_pos_secs;
        self.media_gen = self.media_gen.wrapping_add(1);
        self.hover_last_bucket = None;
        self.hover_cache.clear();
        self.hover_cache_order.clear();
        self.hover_worker.clear_pending();
        self.clear_history();

        let pos = self.current_pos_secs;
        if self.playing {
            self.start_playback_at(pos, ctx);
        } else {
            self.session = None;
            self.session_desynced_by_step = true;
            let decode_ts = pos.min((new_dur - 0.01).max(0.0));
            self.request_preview_frame(decode_ts, ctx);
        }
    }

    pub fn unload(&mut self) {
        self.session = None;
        self.session_desynced_by_step = false;
        self.clear_history();
        self.info = None;
        self.segments.clear();
        self.media_gen = self.media_gen.wrapping_add(1);
        self.selected_audio_track = None;
        self.selected_subtitle_track = None;
        self.texture = None;
        self.displayed_frame = None;
        self.displayed_frame_seq = self.displayed_frame_seq.wrapping_add(1);
        self.hover_texture = None;
        self.hover_last_bucket = None;
        self.hover_cache.clear();
        self.hover_cache_order.clear();
        self.hover_worker.clear_pending();
        self.playing = false;
        self.clock_origin = None;
        self.clock_base_secs = 0.0;
        self.current_pos_secs = 0.0;
        self.last_scrub_ts = None;
        self.scrub_generation = self.scrub_generation.wrapping_add(1);
        self.scrub_worker.clear_pending();
    }

    /// Request an on-the-fly seekbar hover thumbnail at `ts_secs` (uses RAM cache + single-flight worker).
    pub fn request_hover_thumb(&mut self, ts_secs: f64, ctx: &egui::Context) {
        if self.segments.is_empty() {
            return;
        }
        let duration = self.duration_secs().max(0.0);
        if duration <= 0.0 {
            return;
        }
        let clamped = ts_secs.clamp(0.0, (duration - 0.02).max(0.0));
        // Quantize into ~160–240 clean buckets across the timeline so hovering back & forth hits cache instantly
        let step = (duration / 200.0).clamp(0.2, 2.0);
        let bucket = (clamped / step).round().max(0.0) as u32;

        if self.hover_last_bucket == Some(bucket) {
            return;
        }
        self.hover_last_bucket = Some(bucket);

        if let Some(cached) = self.hover_cache.get(&bucket).cloned() {
            self.upload_hover_thumb(ctx, &cached);
            return;
        }

        let decode_global_ts = (bucket as f64 * step).clamp(0.0, (duration - 0.02).max(0.0));
        let Some((seg_idx, local_ts, _)) = locate_in_sequence(&self.segments, decode_global_ts)
        else {
            return;
        };
        let seg = &self.segments[seg_idx];
        let src_ts = seg.source_timestamp_for_offset(local_ts);
        let info = seg.media.clone();
        self.hover_worker.submit(ThumbRequest {
            media_gen: self.media_gen,
            bucket,
            info,
            ts_secs: src_ts,
            thumb_w: self.thumb_w,
            thumb_h: self.thumb_h,
            ctx: ctx.clone(),
        });
    }

    pub fn set_segment_audio_track(
        &mut self,
        seg_idx: usize,
        track: Option<usize>,
        ctx: &egui::Context,
    ) {
        let Some(seg) = self.segments.get_mut(seg_idx) else {
            return;
        };
        if seg.audio_track == track {
            return;
        }
        seg.audio_track = track;
        if seg_idx == 0 {
            self.selected_audio_track = track;
        }
        if self.playing {
            let pos = self.current_pos_secs;
            self.start_playback_at(pos, ctx);
        } else {
            self.session_desynced_by_step = true;
        }
    }

    #[allow(dead_code)]
    pub fn set_audio_track(&mut self, track: Option<usize>, ctx: &egui::Context) {
        self.set_segment_audio_track(0, track, ctx);
    }

    pub fn set_clip_bounds(&mut self, start_secs: f64, end_secs: f64) {
        let next = Some((start_secs, end_secs));
        if self.clip_bounds != next {
            self.clip_bounds = next;
            if !self.external_audios.is_empty() && !self.playing {
                self.session_desynced_by_step = true;
            }
        }
    }

    pub fn set_source_audio(
        &mut self,
        settings: SourceAudioSettings,
        ctx: &egui::Context,
    ) {
        if self.source_audio == settings {
            return;
        }
        self.source_audio = settings;
        if !self.has_media() {
            return;
        }
        if self.playing {
            let pos = self.current_pos_secs;
            self.start_playback_at(pos, ctx);
        } else {
            self.session_desynced_by_step = true;
        }
    }

    pub fn set_external_audios(
        &mut self,
        exts: Vec<ExternalAudioConfig>,
        ctx: &egui::Context,
    ) {
        if self.external_audios == exts {
            return;
        }
        self.external_audios = exts;
        if !self.has_media() {
            return;
        }
        if self.playing {
            let pos = self.current_pos_secs;
            self.start_playback_at(pos, ctx);
        } else {
            self.session_desynced_by_step = true;
        }
    }

    pub fn set_playback_speed_profile(
        &mut self,
        base_speed: f64,
        regions: &[SpeedRegion],
        ctx: &egui::Context,
    ) {
        let clamped = if base_speed.is_finite() {
            base_speed.clamp(0.05, 100.0)
        } else {
            1.0
        };
        let same_speed = (self.playback_base_speed - clamped).abs() < 1e-4;
        let same_regions = self.speed_regions == regions;
        if same_speed && same_regions {
            return;
        }
        self.playback_base_speed = clamped;
        self.speed_regions = regions.to_vec();
        if !self.has_media() {
            return;
        }
        if self.playing {
            let pos = self.current_pos_secs;
            self.start_playback_at(pos, ctx);
        } else {
            self.session_desynced_by_step = true;
        }
    }

    pub fn set_playback_audio_effects(
        &mut self,
        effects: &[crate::effects::VideoEffect],
        ctx: &egui::Context,
    ) {
        let relevant: Vec<crate::effects::VideoEffect> = effects
            .iter()
            .filter(|f| f.enabled && f.kind.affects_audio())
            .cloned()
            .collect();
        if self.audio_effects == relevant {
            return;
        }
        self.audio_effects = relevant;
        if !self.has_media() {
            return;
        }
        if self.playing {
            let pos = self.current_pos_secs;
            self.start_playback_at(pos, ctx);
        } else {
            self.session_desynced_by_step = true;
        }
    }

    pub fn set_playback_audio_effect_regions(
        &mut self,
        regions: &[crate::export::AudioEffectRegion],
        ctx: &egui::Context,
    ) {
        let relevant: Vec<crate::export::AudioEffectRegion> = regions
            .iter()
            .filter(|r| r.is_active())
            .cloned()
            .collect();
        if self.audio_effect_regions == relevant {
            return;
        }
        self.audio_effect_regions = relevant;
        if !self.has_media() {
            return;
        }
        if self.playing {
            let pos = self.current_pos_secs;
            self.start_playback_at(pos, ctx);
        } else {
            self.session_desynced_by_step = true;
        }
    }

    pub fn set_segment_subtitle_track(
        &mut self,
        seg_idx: usize,
        track: Option<usize>,
        ctx: &egui::Context,
    ) {
        let Some(seg) = self.segments.get_mut(seg_idx) else {
            return;
        };
        if seg.subtitle_track == track {
            return;
        }
        seg.subtitle_track = track;
        if seg_idx == 0 {
            self.selected_subtitle_track = track;
        }
        let pos = self.current_pos_secs;
        self.clear_history();
        if self.playing {
            self.start_playback_at(pos, ctx);
        } else {
            self.session = None;
            self.request_preview_frame(pos, ctx);
        }
    }

    #[allow(dead_code)]
    pub fn set_subtitle_track(&mut self, track: Option<usize>, ctx: &egui::Context) {
        self.set_segment_subtitle_track(0, track, ctx);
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
            self.clear_history();
        }

        let can_resume_existing = self
            .session
            .as_ref()
            .is_some_and(|s| !s.video_only && !s.video_eof)
            && !self.session_desynced_by_step;

        if can_resume_existing {
            if let Some(session) = &self.session {
                session.set_paused(false);
                session.set_volume(self.effective_volume());
            }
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
        // Align current position with the exact last displayed frame PTS if available
        if let Some(last) = self.frame_history.back() {
            self.current_pos_secs = last.pts_secs;
        }
        self.playing = false;
        if let Some(session) = &self.session {
            session.set_paused(true);
        }
    }

    /// Pause cleanly at a specific timeline timestamp (e.g. Clip Finish) while keeping the
    /// already-displayed final frame on screen without firing a redundant EOF seek.
    pub fn pause_at(&mut self, pos_secs: f64) {
        let dur = self.duration_secs();
        let clamped = if dur > 0.0 {
            pos_secs.clamp(0.0, dur)
        } else {
            pos_secs.max(0.0)
        };
        if let Some(session) = &self.session {
            session.set_paused(true);
        }
        self.playing = false;
        self.clock_origin = None;
        self.current_pos_secs = clamped;
        self.clock_base_secs = clamped;
        self.session_desynced_by_step = true;
    }

    pub fn step_frames(&mut self, delta_frames: i64, ctx: &egui::Context) {
        if !self.has_media() || delta_frames == 0 {
            return;
        }
        if self.playing {
            self.pause();
        }

        let fps = self.fps();
        let duration = self.duration_secs();

        // 1) Fast path: stepping backward or forward within our in-memory decoded frame ring buffer
        if let Some(cursor) = self.history_cursor {
            let target_cursor = cursor as i64 + delta_frames;
            if target_cursor >= 0 && (target_cursor as usize) < self.frame_history.len() {
                let idx = target_cursor as usize;
                self.history_cursor = Some(idx);
                self.session_desynced_by_step = true;
                if let Some(frame) = self.frame_history.get(idx).cloned() {
                    self.current_pos_secs = frame.pts_secs;
                    self.clock_base_secs = frame.pts_secs;
                    self.upload_frame(ctx, &frame);
                    ctx.request_repaint();
                    return;
                }
            }
        }

        // 2) Fast path for stepping FORWARD (+1f): pull the exact next decoded frame directly
        //    from the active FFmpeg video stream (or start a lightweight video-only stepper stream).
        if delta_frames > 0 {
            // Ensure we have a live video stream positioned right after our current frame
            if self.session.is_none() && !self.segments.is_empty() {
                let start_ts = (self.current_pos_secs + 1.0 / fps)
                    .min((duration - 0.001).max(0.0));
                let default_src = SourceAudioSettings::default();
                match PlaybackSession::start(
                    &self.segments,
                    self.preview_w,
                    self.preview_h,
                    start_ts,
                    &default_src,
                    &[],
                    None,
                    1.0,
                    &[],
                    &[],
                    &[],
                    None,
                    0.0,
                    true,
                ) {
                    Ok(session) => {
                        self.session = Some(session);
                    }
                    Err(err) => {
                        self.last_error = Some(err);
                        return;
                    }
                }
            }

            let mut pulled: Option<DecodedFrame> = None;
            let mut hit_eof = false;
            if let Some(session) = &mut self.session {
                for _ in 0..delta_frames {
                    match session.pull_next_frame(Duration::from_millis(1500)) {
                        Some(frame) => {
                            pulled = Some(frame);
                        }
                        None => {
                            hit_eof = session.video_eof;
                            break;
                        }
                    }
                }
            }

            if let Some(frame) = pulled {
                self.session_desynced_by_step = true;
                self.current_pos_secs = frame.pts_secs;
                self.clock_base_secs = frame.pts_secs;
                self.upload_frame(ctx, &frame);
                self.push_history(frame);
                ctx.request_repaint();
                return;
            } else if hit_eof {
                return;
            }
        }

        // 3) Fallback path (stepping backward past cached history): exact FFmpeg seek + frame decode
        let current_idx = (self.current_pos_secs * fps).round() as i64;
        let max_idx = if duration > 0.0 {
            ((duration * fps).floor() as i64 - 1).max(0)
        } else {
            i64::MAX / 2
        };
        let target_idx = (current_idx + delta_frames).clamp(0, max_idx);
        let frame_ts = (target_idx as f64) / fps;
        let decode_ts = if duration > 0.0 {
            (frame_ts + 0.05 / fps).min((duration - 0.001).max(0.0))
        } else {
            frame_ts + 0.05 / fps
        };

        self.current_pos_secs = frame_ts;
        self.clock_base_secs = frame_ts;
        self.session = None;
        self.session_desynced_by_step = true;
        self.clear_history();
        self.request_preview_frame(decode_ts, ctx);
    }

    /// Request a live video frame preview while actively dragging the timeline scrubber.
    /// Coalesces rapid drags onto a single background worker so the viewport stays smooth.
    pub fn preview_scrub(&mut self, target_secs: f64, ctx: &egui::Context) {
        if !self.has_media() {
            return;
        }
        let duration = self.duration_secs();
        let clamped = if duration > 0.0 {
            target_secs.clamp(0.0, (duration - 0.01).max(0.0))
        } else {
            target_secs.max(0.0)
        };
        if let Some(prev) = self.last_scrub_ts {
            if (clamped - prev).abs() < 0.02 {
                return;
            }
        }
        self.last_scrub_ts = Some(clamped);
        self.current_pos_secs = clamped;
        self.clock_base_secs = clamped;
        self.session = None;
        self.session_desynced_by_step = true;
        self.clear_history();
        self.request_preview_frame_mode(clamped, true, ctx);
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
        self.last_scrub_ts = None;
        self.current_pos_secs = clamped;
        self.clock_base_secs = clamped;
        self.clear_history();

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
        if self.segments.is_empty() {
            return;
        }
        self.session = None;
        self.session_desynced_by_step = false;
        self.clear_history();
        self.last_scrub_ts = None;
        self.scrub_generation = self.scrub_generation.wrapping_add(1);
        self.scrub_worker.clear_pending();

        match PlaybackSession::start(
            &self.segments,
            self.preview_w,
            self.preview_h,
            start_secs,
            &self.source_audio,
            &self.external_audios,
            self.clip_bounds,
            self.playback_base_speed,
            &self.speed_regions,
            &self.audio_effects,
            &self.audio_effect_regions,
            self.audio_handle.as_ref(),
            self.effective_volume(),
            false,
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
        self.request_preview_frame_mode(ts_secs, false, ctx);
    }

    fn request_preview_frame_mode(
        &mut self,
        ts_secs: f64,
        fast_scrub: bool,
        ctx: &egui::Context,
    ) {
        let Some((seg_idx, local_ts, _)) = locate_in_sequence(&self.segments, ts_secs) else {
            return;
        };
        let seg = &self.segments[seg_idx];
        let src_ts = seg.source_timestamp_for_offset(local_ts);
        // Fast live scrubbing shares the current generation so every decoded frame renders
        // immediately as you drag, while explicit seeks/plays bump generation to discard stale frames.
        if !fast_scrub {
            self.scrub_generation = self.scrub_generation.wrapping_add(1);
        }
        let generation = self.scrub_generation;
        self.scrub_worker.submit(ScrubRequest {
            generation,
            info: seg.media.clone(),
            ts_secs: src_ts,
            global_pts_secs: ts_secs,
            preview_w: self.preview_w,
            preview_h: self.preview_h,
            subtitle_track: seg.subtitle_track,
            fast_scrub,
            ctx: ctx.clone(),
        });
    }

    pub fn tick(&mut self, ctx: &egui::Context) {
        // Apply any newly decoded hover-over-seekbar thumbnails
        let mut latest_hover: Option<ThumbResult> = None;
        while let Ok(res) = self.hover_rx.try_recv() {
            if res.media_gen == self.media_gen {
                if !self.hover_cache.contains_key(&res.bucket) {
                    if self.hover_cache_order.len() >= THUMB_CACHE_LIMIT {
                        if let Some(oldest) = self.hover_cache_order.pop_front() {
                            self.hover_cache.remove(&oldest);
                        }
                    }
                    self.hover_cache_order.push_back(res.bucket);
                    self.hover_cache.insert(res.bucket, res.frame.clone());
                }
                latest_hover = Some(res);
            }
        }
        if let Some(res) = latest_hover {
            if self.hover_last_bucket.is_none() || self.hover_last_bucket == Some(res.bucket) || self.hover_texture.is_none() {
                self.upload_hover_thumb(ctx, &res.frame);
            }
        }

        // Apply any finished single-frame scrub or backward-step previews
        let mut latest_scrub: Option<(bool, Result<DecodedFrame, String>)> = None;
        while let Ok(res) = self.scrub_rx.try_recv() {
            if res.generation == self.scrub_generation {
                latest_scrub = Some((res.fast_scrub, res.result));
            }
        }
        if let Some((fast_scrub, outcome)) = latest_scrub {
            match outcome {
                Ok(frame) => {
                    self.upload_frame(ctx, &frame);
                    if !fast_scrub {
                        self.push_history(frame);
                    }
                }
                Err(err) => {
                    if !fast_scrub {
                        self.last_error = Some(err);
                    }
                }
            }
        }

        if !self.playing {
            return;
        }

        let Some(origin) = self.clock_origin else {
            return;
        };
        let duration = self.duration_secs();
        let wall_elapsed = origin.elapsed().as_secs_f64();
        let has_speed_mod = (self.playback_base_speed - 1.0).abs() > 1e-4
            || self
                .speed_regions
                .iter()
                .any(|r| r.enabled && r.end_secs > r.start_secs + 0.005);
        let target_pos = if has_speed_mod {
            map_output_elapsed_to_src_time(
                wall_elapsed,
                self.clock_base_secs,
                duration.max(self.clock_base_secs + 0.05),
                self.playback_base_speed,
                &self.speed_regions,
            )
        } else {
            self.clock_base_secs + wall_elapsed
        };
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
            self.push_history(frame);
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
        self.displayed_frame = Some(frame.clone());
        self.displayed_frame_seq = self.displayed_frame_seq.wrapping_add(1);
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

    fn upload_hover_thumb(&mut self, ctx: &egui::Context, frame: &DecodedFrame) {
        let image = ColorImage::from_rgba_unmultiplied([frame.width, frame.height], &frame.rgba);
        match &mut self.hover_texture {
            Some(tex) => tex.set(image, TextureOptions::LINEAR),
            None => {
                self.hover_texture = Some(ctx.load_texture(
                    "seekbar_hover_thumb",
                    image,
                    TextureOptions::LINEAR,
                ));
            }
        }
    }
}

/// 2-level unquoted FFmpeg filtergraph escaping (safe for paths with ', :, [, ], ,, ;, \).
pub fn escape_ffmpeg_filter_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    // Level 1 (inside subtitles option value): escape \, :, '
    let mut level1 = String::with_capacity(raw.len() + 8);
    for ch in raw.chars() {
        match ch {
            '\\' => level1.push_str("\\\\"),
            ':' => level1.push_str("\\:"),
            '\'' => level1.push_str("\\'"),
            _ => level1.push(ch),
        }
    }
    // Level 2 (filtergraph parsing): escape \, ', [, ], ,, ;
    let mut level2 = String::with_capacity(level1.len() + 8);
    for ch in level1.chars() {
        match ch {
            '\\' => level2.push_str("\\\\"),
            '\'' => level2.push_str("\\'"),
            '[' => level2.push_str("\\["),
            ']' => level2.push_str("\\]"),
            ',' => level2.push_str("\\,"),
            ';' => level2.push_str("\\;"),
            _ => level2.push(ch),
        }
    }
    level2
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
    let scale = format!(
        "scale={preview_w}:{preview_h}:force_original_aspect_ratio=decrease,pad={preview_w}:{preview_h}:(ow-iw)/2:(oh-ih)/2:color=black"
    );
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
            let sub_filter = format!("subtitles=filename={escaped}:si={}", track.track_index);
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
    fit_even_box(width, height, MAX_PREVIEW_WIDTH, MAX_PREVIEW_HEIGHT, (640, 360))
}

pub fn compute_thumb_size(width: u32, height: u32) -> (u32, u32) {
    fit_even_box(width, height, MAX_THUMB_WIDTH, MAX_THUMB_HEIGHT, (240, 136))
}

fn fit_even_box(
    width: u32,
    height: u32,
    max_w: u32,
    max_h: u32,
    fallback: (u32, u32),
) -> (u32, u32) {
    if width == 0 || height == 0 {
        return fallback;
    }
    let scale_w = max_w as f64 / width as f64;
    let scale_h = max_h as f64 / height as f64;
    let scale = scale_w.min(scale_h).min(1.0);

    let mut out_w = (width as f64 * scale).round() as u32;
    let mut out_h = (height as f64 * scale).round() as u32;
    out_w = (out_w.max(2)) & !1;
    out_h = (out_h.max(2)) & !1;
    (out_w, out_h)
}

fn decode_still_image_frame(
    path: &Path,
    out_w: u32,
    out_h: u32,
    pts_secs: f64,
) -> Result<DecodedFrame, String> {
    let img = image::open(path)
        .map_err(|e| format!("Failed opening image '{}': {e}", path.display()))?
        .to_rgba8();
    let sw = img.width().max(1) as f64;
    let sh = img.height().max(1) as f64;
    let scale = (out_w as f64 / sw).min(out_h as f64 / sh);
    let rw = (sw * scale).round().max(1.0) as u32;
    let rh = (sh * scale).round().max(1.0) as u32;
    let resized = if rw == img.width() && rh == img.height() {
        img
    } else {
        image::imageops::resize(&img, rw, rh, image::imageops::FilterType::Triangle)
    };
    let mut canvas = image::RgbaImage::from_pixel(out_w, out_h, image::Rgba([0, 0, 0, 255]));
    let ox = ((out_w.saturating_sub(rw)) / 2) as i32;
    let oy = ((out_h.saturating_sub(rh)) / 2) as i32;
    crate::overlay::blend_rgba_over(&mut canvas, &resized, ox, oy, 1.0);
    Ok(DecodedFrame {
        pts_secs,
        width: out_w as usize,
        height: out_h as usize,
        rgba: canvas.into_raw(),
    })
}

fn extract_fast_thumb(
    info: &MediaInfo,
    ts_secs: f64,
    thumb_w: u32,
    thumb_h: u32,
) -> Result<DecodedFrame, String> {
    if is_still_image_codec(&info.video_codec) {
        return decode_still_image_frame(&info.path, thumb_w, thumb_h, ts_secs);
    }
    let scale = format!(
        "scale={thumb_w}:{thumb_h}:force_original_aspect_ratio=decrease:flags=fast_bilinear,pad={thumb_w}:{thumb_h}:(ow-iw)/2:(oh-ih)/2:color=black"
    );
    let mut cmd = crate::platform::tool_command("ffmpeg");
    cmd.args(["-v", "error", "-nostdin"]);
    if crate::media::is_animated_image_codec(&info.video_codec) {
        cmd.arg("-i").arg(&info.path);
        if ts_secs > 0.001 {
            cmd.args(["-ss", &format!("{ts_secs:.4}")]);
        }
    } else {
        cmd.args(["-ss", &format!("{ts_secs:.4}")])
            .arg("-i")
            .arg(&info.path);
    }
    let output = cmd
        .args([
            "-an",
            "-sn",
            "-vf",
            &scale,
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .output()
        .map_err(|err| format!("Thumbnail decode failed: {err}"))?;

    let expected = (thumb_w as usize) * (thumb_h as usize) * 4;
    if output.status.success() && output.stdout.len() >= expected {
        let mut rgba = output.stdout;
        rgba.truncate(expected);
        Ok(DecodedFrame {
            pts_secs: ts_secs,
            width: thumb_w as usize,
            height: thumb_h as usize,
            rgba,
        })
    } else {
        Err("Thumbnail decode returned no frame".to_string())
    }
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

fn run_ffmpeg_single_frame_attempt(
    info: &MediaInfo,
    ts_secs: f64,
    sseof_secs: Option<f64>,
    preview_w: u32,
    preview_h: u32,
    subtitle_track: Option<usize>,
) -> Result<Option<DecodedFrame>, String> {
    let mut cmd = crate::platform::tool_command("ffmpeg");
    cmd.args(["-v", "error", "-nostdin"]);
    if let Some(eof_back) = sseof_secs {
        cmd.args(["-sseof", &format!("-{:.3}", eof_back.abs().max(0.1))])
            .arg("-i")
            .arg(&info.path);
    } else if crate::media::is_animated_image_codec(&info.video_codec) {
        cmd.arg("-i").arg(&info.path);
        if ts_secs > 0.001 {
            cmd.args(["-ss", &format!("{ts_secs:.6}")]);
        }
    } else {
        cmd.args(["-ss", &format!("{ts_secs:.6}")])
            .arg("-i")
            .arg(&info.path);
    }
    append_video_filter_args(
        &mut cmd,
        info,
        subtitle_track,
        ts_secs,
        preview_w,
        preview_h,
        None,
    );
    if sseof_secs.is_none() {
        cmd.args(["-frames:v", "1"]);
    }
    let output = cmd
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
        .output()
        .map_err(|err| format!("Failed to launch ffmpeg for frame decode: {err}"))?;

    let expected = (preview_w as usize) * (preview_h as usize) * 4;
    if output.status.success() && output.stdout.len() >= expected {
        // When using `-sseof`, take the LAST complete RGBA frame decoded near EOF.
        let frame_count = output.stdout.len() / expected;
        let offset = if sseof_secs.is_some() && frame_count > 1 {
            (frame_count - 1) * expected
        } else {
            0
        };
        let rgba = output.stdout[offset..offset + expected].to_vec();
        Ok(Some(DecodedFrame {
            pts_secs: ts_secs,
            width: preview_w as usize,
            height: preview_h as usize,
            rgba,
        }))
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !output.status.success() && !stderr.is_empty() {
            Err(format!("Frame decode error: {stderr}"))
        } else {
            Ok(None)
        }
    }
}

fn extract_single_frame(
    info: &MediaInfo,
    ts_secs: f64,
    preview_w: u32,
    preview_h: u32,
    subtitle_track: Option<usize>,
) -> Result<DecodedFrame, String> {
    if is_still_image_codec(&info.video_codec) {
        return decode_still_image_frame(&info.path, preview_w, preview_h, ts_secs);
    }
    let fps = effective_fps(info.fps);
    let safe_margin = (1.0 / fps).max(0.035);
    let req_ts = if info.duration_secs > 0.0 {
        ts_secs.clamp(0.0, (info.duration_secs - safe_margin).max(0.0))
    } else {
        ts_secs.max(0.0)
    };

    if let Some(frame) =
        run_ffmpeg_single_frame_attempt(info, req_ts, None, preview_w, preview_h, subtitle_track)?
    {
        return Ok(frame);
    }

    // Near-EOF fallback: containers whose audio outlasts the final video packet return 0 frames
    // right near `duration`. Step back cleanly and grab the true final decodable video frame.
    if req_ts > 0.05 {
        let stepped_back = (req_ts - 0.25).max(0.0);
        if let Some(frame) = run_ffmpeg_single_frame_attempt(
            info,
            stepped_back,
            None,
            preview_w,
            preview_h,
            subtitle_track,
        )? {
            return Ok(frame);
        }
    }
    if !crate::media::is_animated_image_codec(&info.video_codec) {
        if let Some(frame) = run_ffmpeg_single_frame_attempt(
            info,
            req_ts,
            Some(1.5),
            preview_w,
            preview_h,
            subtitle_track,
        )? {
            return Ok(frame);
        }
    }
    if req_ts > 0.0 {
        if let Some(frame) =
            run_ffmpeg_single_frame_attempt(info, 0.0, None, preview_w, preview_h, subtitle_track)?
        {
            return Ok(frame);
        }
    }

    Err("Could not decode frame at this timestamp.".to_string())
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
    fn probes_steps_frames_and_renders_subtitles_on_special_filenames() {
        let dir = tempfile::tempdir().expect("tempdir");
        let srt_path = dir.path().join("subs.srt");
        fs::write(
            &srt_path,
            "1\n00:00:00,000 --> 00:00:02,000\nCLIPATRON SUBTITLE TEST\n",
        )
        .expect("write srt");

        // Deliberately include spaces, brackets, single quotes, and comma in filename
        let sample = dir.path().join("my [test] 'clip', 1080p.mkv");
        let status = crate::platform::tool_command("ffmpeg")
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
            return;
        };
        assert!(st.success(), "ffmpeg multi-track mkv generation failed");

        let info = probe_media(&sample, None, None, false).expect("probe_media");
        assert_eq!(info.audio_tracks.len(), 2);
        assert_eq!(info.subtitle_tracks.len(), 1);

        let (pw, ph) = compute_preview_size(info.width, info.height);
        let (tw, th) = compute_thumb_size(info.width, info.height);
        assert!(tw <= MAX_THUMB_WIDTH && th <= MAX_THUMB_HEIGHT);
        assert_eq!(tw % 2, 0);
        assert_eq!(th % 2, 0);

        let thumb = extract_fast_thumb(&info, 0.5, tw, th).expect("hover thumb decode");
        assert_eq!(thumb.width, tw as usize);
        assert_eq!(thumb.height, th as usize);
        assert_eq!(thumb.rgba.len(), (tw as usize) * (th as usize) * 4);

        // Live streaming session forward step check (verifies pull_next_frame advances frame-by-frame)
        let segs = vec![ClipSegment::from_media(1, info.clone())];
        let default_src = SourceAudioSettings::default();
        let mut session =
            PlaybackSession::start(
                &segs,
                pw,
                ph,
                0.5,
                &default_src,
                &[],
                None,
                1.0,
                &[],
                &[],
                &[],
                None,
                0.0,
                true,
            )
                .expect("start stepper session");
        let f1 = session
            .pull_next_frame(Duration::from_secs(2))
            .expect("first pulled frame");
        let f2 = session
            .pull_next_frame(Duration::from_secs(2))
            .expect("second pulled frame");
        assert_ne!(f1.rgba, f2.rgba, "sequential stepped frames must differ");
        assert!(f2.pts_secs > f1.pts_secs);

        // Subtitle burn-in check on special-character filename at t = 1.0s
        let f_no_sub =
            extract_single_frame(&info, 1.0, pw, ph, None).expect("frame without sub");
        let f_with_sub =
            extract_single_frame(&info, 1.0, pw, ph, Some(0)).expect("frame with sub");
        assert_ne!(
            f_no_sub.rgba, f_with_sub.rgba,
            "enabling subtitle track should render visible subtitle pixels even with quotes/brackets in filename"
        );

        // Seeking right to exact EOF duration (or slightly past) must decode the final frame cleanly
        let f_at_end = extract_single_frame(&info, info.duration_secs, pw, ph, None)
            .expect("frame at exact clip duration must succeed without EOF decode error");
        assert_eq!(f_at_end.rgba.len(), (pw as usize) * (ph as usize) * 4);
        let f_past_end = extract_single_frame(&info, info.duration_secs + 0.5, pw, ph, None)
            .expect("frame slightly past duration must fall back cleanly to final frame");
        assert_eq!(f_past_end.rgba.len(), (pw as usize) * (ph as usize) * 4);
    }
}
