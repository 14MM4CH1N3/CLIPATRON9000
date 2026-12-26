use super::*;

impl ClipatronApp {
    pub(in crate::app) fn is_loading(&self) -> bool {
        self.active_load.is_some()
    }

    pub(in crate::app) fn is_exporting(&self) -> bool {
        self.active_export.is_some() || self.active_batch.is_some()
    }

    pub(in crate::app) fn is_batch_running(&self) -> bool {
        self.active_batch.is_some()
    }

    pub(in crate::app) fn next_job_dir(&mut self, prefix: &str) -> PathBuf {
        self.job_counter += 1;
        if let Some(root) = &self.temp_dir {
            root.path().join(format!("{prefix}_{:03}", self.job_counter))
        } else {
            std::env::temp_dir().join(format!("clipatron9000_{prefix}_{:03}", self.job_counter))
        }
    }

    pub(in crate::app) fn parsed_speed(&self) -> Option<f64> {
        self.export_speed_input
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.05 && *v <= 100.0)
    }

    pub(in crate::app) fn parsed_target_mb(&self) -> Option<f64> {
        self.export_target_mb_input
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.25 && *v <= 10_000.0)
    }

    pub(in crate::app) fn parsed_custom_aspect(&self) -> Result<f64, String> {
        parse_aspect_ratio(&self.export_custom_aspect_input)
    }

    pub(in crate::app) fn resolved_custom_aspect(&self) -> Option<f64> {
        if self.export_aspect_ratio == AspectRatioMode::Custom {
            self.parsed_custom_aspect().ok()
        } else {
            None
        }
    }

    pub(in crate::app) fn custom_aspect_is_valid(&self) -> bool {
        self.export_aspect_ratio != AspectRatioMode::Custom
            || self.parsed_custom_aspect().is_ok()
    }

    pub(in crate::app) fn has_export_audio(&self) -> bool {
        self.external_audios.iter().any(|e| e.enabled)
            || (!self.mute_video_audio && self.player.selected_audio_track().is_some())
    }

    pub(in crate::app) fn sync_external_audios_to_player(&mut self, ctx: &egui::Context) {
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
                        offset_secs: ov.source_start_secs.max(0.0),
                        source_end_secs: ov.source_end_secs,
                        play_at_secs: ov.start_secs,
                        end_at_secs: ov.end_secs,
                        audio_duration_secs: Some(ov.anim_duration_secs),
                        playback_speed: ov.playback_speed,
                        pitch_semitones: ov.audio_pitch_semitones,
                        audio_fx: ov.audio_fx.clone(),
                        loop_audio: ov.loop_playback,
                    });
                }
            }
        }
        self.player.set_external_audios(combined, ctx);
    }

    pub(in crate::app) fn sync_source_audio_to_player(&mut self, ctx: &egui::Context) {
        self.player.set_source_audio(self.source_audio.clone(), ctx);
    }

    pub(in crate::app) fn add_mute_region_at_playhead(&mut self, ctx: &egui::Context) {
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

    pub(in crate::app) fn remove_mute_region_by_id(&mut self, id: u64, ctx: &egui::Context) {
        self.source_audio.mute_regions.retain(|m| m.id != id);
        if self.selected_mute_region_id == Some(id) {
            self.selected_mute_region_id = self.source_audio.mute_regions.first().map(|m| m.id);
        }
        if self.timeline_paint_target == Some(TimelinePaintTarget::MuteRegion(id)) {
            self.timeline_paint_target = None;
        }
        self.sync_source_audio_to_player(ctx);
    }

    pub(in crate::app) fn refresh_selected_audio_inputs(&mut self, force: bool) {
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

    pub(in crate::app) fn add_external_audio_paths(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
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
                audio_fx: AudioFxSettings::default(),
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

    pub(in crate::app) fn sync_ext_audio_offset_from_text(&mut self, reformat: bool, ctx: &egui::Context) {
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

    pub(in crate::app) fn sync_ext_audio_source_end_from_text(&mut self, reformat: bool, ctx: &egui::Context) {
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

    pub(in crate::app) fn set_selected_audio_start(&mut self, secs: f64, ctx: &egui::Context) {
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

    pub(in crate::app) fn set_selected_audio_end(&mut self, secs: Option<f64>, ctx: &egui::Context) {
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

    pub(in crate::app) fn sync_ext_audio_start_from_text(&mut self, reformat: bool, ctx: &egui::Context) {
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

    pub(in crate::app) fn sync_ext_audio_end_from_text(&mut self, reformat: bool, ctx: &egui::Context) {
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

    pub(in crate::app) fn refresh_selected_overlay_time_inputs(&mut self, force: bool) {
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

    pub(in crate::app) fn timeline_view_window(&self, duration: f64) -> (f64, f64) {
        if duration <= 0.0 {
            return (0.0, 1.0);
        }
        let zoom = self.timeline_zoom.clamp(1.0, 64.0);
        let view_dur = (duration / zoom).max(0.1_f64.min(duration));
        let max_start = (duration - view_dur).max(0.0);
        let start = self.timeline_view_start.clamp(0.0, max_start);
        (start, (start + view_dur).min(duration))
    }

    pub(in crate::app) fn zoom_timeline_around(&mut self, new_zoom: f64, anchor_secs: f64, duration: f64) {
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

    pub(in crate::app) fn remove_selected_overlay(&mut self, ctx: &egui::Context) {
        if self.app_mode == AppMode::BatchCrawler && self.batch_edit_per_item {
            if let (Some(item_id), Some(sel_id)) =
                (self.batch_inspected_id, self.batch_selected_overlay_id)
            {
                if let Some(item) = self.batch_items.iter_mut().find(|i| i.id == item_id) {
                    if let Some((_, ovs)) = &mut item.custom_overlays {
                        if let Some(pos) = ovs.iter().position(|o| o.id == sel_id) {
                            let removed = ovs.remove(pos);
                            self.overlay_textures.remove(&removed.id);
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

    pub(in crate::app) fn open_external_audio_picker(&mut self, ctx: &egui::Context) {
        if self.is_exporting() || self.audio_dialog_rx.is_some() {
            return;
        }
        let initial_dir = self.last_browse_dir.clone();
        self.audio_dialog_rx = Some(run_file_dialog(ctx, move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Add External Audio Track(s) (or Video for Audio)")
                .add_filter("Audio & Video Files", AUDIO_EXTENSIONS)
                .add_filter("All Files", &["*"]);
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            dialog.pick_files()
        }));
    }

    pub(in crate::app) fn open_image_overlay_picker(&mut self, ctx: &egui::Context) {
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

    pub(in crate::app) fn add_shape_overlay(&mut self, kind: ShapeKind, ctx: &egui::Context) {
        self.push_undo_now();
        let id = self.next_overlay_id;
        self.next_overlay_id += 1;
        let mut ov = ImageOverlay::from_shape(id, kind.default_config());
        let existing_len = self.overlays.len();
        let offset = ((existing_len % 6) as f32) * 0.03;
        ov.pos_x = (0.5 + offset).clamp(0.15, 0.85);
        ov.pos_y = (0.5 + offset).clamp(0.15, 0.85);
        let cimg = ColorImage::from_rgba_unmultiplied(
            [ov.image.width() as usize, ov.image.height() as usize],
            ov.image.as_raw(),
        );
        let tex = ctx.load_texture(format!("image_overlay_{id}"), cimg, TextureOptions::LINEAR);
        self.overlay_textures.insert(id, tex);
        self.overlay_fx_keys.remove(&id);
        self.overlays.push(ov);
        self.images_enabled = true;
        self.selected_overlay_id = Some(id);
        self.refresh_selected_overlay_time_inputs(true);
    }

    pub(in crate::app) fn add_image_overlay_paths(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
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

                    // Newly added videos / animated GIFs default to their own actual clip length
                    // (clamped to clip finish) instead of stretching across the entire main video!
                    if target_batch_item_idx.is_none()
                        && (ov.is_video || ov.is_animated_image())
                        && ov.anim_duration_secs > 0.05
                    {
                        let dur_max = self.player.duration_secs();
                        let clip_s = self.trim_start_secs.clamp(0.0, dur_max.max(0.0));
                        let clip_e = if self.trim_end_secs > clip_s + 0.05 {
                            self.trim_end_secs.min(dur_max.max(self.trim_end_secs))
                        } else {
                            dur_max
                        };
                        if clip_e > 0.05 {
                            let play_pos = self.player.position_secs().clamp(0.0, clip_e);
                            let s = if play_pos >= clip_e - 0.15 {
                                clip_s
                            } else {
                                play_pos
                            };
                            let natural_e = s + ov.anim_duration_secs;
                            ov.start_secs = Some(s);
                            ov.end_secs = Some(natural_e.min(clip_e).max((s + 0.05).min(clip_e)));
                        }
                    }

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

    pub(in crate::app) fn set_trim_start(&mut self, secs: f64) {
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

    pub(in crate::app) fn set_trim_end(&mut self, secs: f64) {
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

    pub(in crate::app) fn reset_trim(&mut self) {
        let duration = self.player.duration_secs().max(0.0);
        self.set_trim_start(0.0);
        self.set_trim_end(duration);
    }

    pub(in crate::app) fn sync_trim_start_from_text(&mut self, reformat: bool) {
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

    pub(in crate::app) fn sync_trim_end_from_text(&mut self, reformat: bool) {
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

    pub(in crate::app) fn trigger_load(&mut self, source: String, ctx: &egui::Context) {
        self.trigger_load_with_mode(source, false, ctx);
    }

    pub(in crate::app) fn trigger_append_load(&mut self, source: String, ctx: &egui::Context) {
        let append = !self.segments.is_empty();
        self.trigger_load_with_mode(source, append, ctx);
    }

    pub(in crate::app) fn trigger_load_with_mode(&mut self, source: String, append: bool, ctx: &egui::Context) {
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

    pub(in crate::app) fn refresh_selected_segment_trim_inputs(&mut self, force: bool) {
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

    pub(in crate::app) fn set_selected_segment_trim_start(&mut self, start_secs: f64, reformat: bool, ctx: &egui::Context) {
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

    pub(in crate::app) fn set_selected_segment_trim_end(&mut self, end_secs: Option<f64>, reformat: bool, ctx: &egui::Context) {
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

    pub(in crate::app) fn sync_segments_after_edit(&mut self, old_total: f64, ctx: &egui::Context) {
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

    pub(in crate::app) fn remove_segment_at(&mut self, idx: usize, ctx: &egui::Context) {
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

    pub(in crate::app) fn move_segment(&mut self, idx: usize, delta: isize, ctx: &egui::Context) {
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

    /// Split whichever segment spans `global_t` into two back-to-back segments.
    /// Returns the index of the RIGHT half when a split actually occurred.
    pub(in crate::app) fn split_segment_at_global_time(&mut self, global_t: f64) -> Option<usize> {
        let mut cursor = 0.0_f64;
        for idx in 0..self.segments.len() {
            let dur = self.segments[idx].duration_secs();
            let seg_start = cursor;
            let seg_end = cursor + dur;
            if global_t > seg_start + 0.03 && global_t < seg_end - 0.03 {
                let offset = global_t - seg_start;
                let left_orig = self.segments[idx].clone();
                let new_id = self.next_segment_id;
                self.next_segment_id += 1;
                if left_orig.is_static_duration() {
                    let left_dur = offset.max(0.05);
                    let right_dur = (dur - offset).max(0.05);
                    let mut right = left_orig.clone();
                    right.id = new_id;
                    self.segments[idx].still_duration_secs = left_dur;
                    right.still_duration_secs = right_dur;
                    self.segments.insert(idx + 1, right);
                } else {
                    let (t_start, t_end) = left_orig.resolved_trim_bounds();
                    let spd = left_orig.effective_speed();
                    let split_src = (t_start + offset * spd).clamp(t_start + 0.01, t_end - 0.01);
                    let mut right = left_orig.clone();
                    right.id = new_id;
                    self.segments[idx].trim_start_secs = t_start;
                    self.segments[idx].trim_end_secs = Some(split_src);
                    right.trim_start_secs = split_src;
                    right.trim_end_secs = Some(t_end);
                    self.segments.insert(idx + 1, right);
                }
                self.selected_segment_idx = idx + 1;
                return Some(idx + 1);
            }
            cursor = seg_end;
        }
        None
    }

    pub(in crate::app) fn split_segment_at_playhead(&mut self, ctx: &egui::Context) {
        if self.segments.is_empty() {
            return;
        }
        let old_total = sequence_total_duration(&self.segments);
        let t = self.player.position_secs();
        if self.split_segment_at_global_time(t).is_some() {
            self.sync_segments_after_edit(old_total, ctx);
        }
    }

    /// Insert a freeze-frame segment at `global_t` holding that exact frame for `duration_secs`.
    pub(in crate::app) fn insert_freeze_frame_at_playhead(&mut self, duration_secs: f64, ctx: &egui::Context) {
        if self.segments.is_empty() {
            return;
        }
        let old_total = sequence_total_duration(&self.segments);
        let dur_hold = duration_secs.clamp(0.05, 3600.0);
        let global_t = self.player.position_secs().clamp(0.0, old_total);

        // Locate segment and exact source timestamp before splitting
        let mut cursor = 0.0_f64;
        let mut found = None;
        for (idx, seg) in self.segments.iter().enumerate() {
            let d = seg.duration_secs();
            if global_t <= cursor + d + 1e-4 || idx + 1 == self.segments.len() {
                let offset = (global_t - cursor).clamp(0.0, d);
                let src_t = seg.source_timestamp_for_offset(offset);
                found = Some((idx, src_t));
                break;
            }
            cursor += d;
        }
        let Some((seg_idx, src_t)) = found else {
            return;
        };
        let template = self.segments[seg_idx].clone();
        let insert_idx = if let Some(right_idx) = self.split_segment_at_global_time(global_t) {
            right_idx
        } else {
            // If right at start/end edge, insert before or after segment
            let mut c = 0.0;
            for i in 0..seg_idx {
                c += self.segments[i].duration_secs();
            }
            if (global_t - c).abs() < 0.04 {
                seg_idx
            } else {
                seg_idx + 1
            }
        };
        let freeze_id = self.next_segment_id;
        self.next_segment_id += 1;
        let freeze_seg = ClipSegment {
            id: freeze_id,
            media: template.media,
            audio_track: None,
            subtitle_track: template.subtitle_track,
            is_still_image: false,
            still_duration_secs: dur_hold,
            trim_start_secs: 0.0,
            trim_end_secs: None,
            freeze_frame_secs: Some(src_t),
            playback_speed: 1.0,
        };
        self.segments.insert(insert_idx, freeze_seg);
        self.selected_segment_idx = insert_idx;
        self.sync_segments_after_edit(old_total, ctx);
    }

    /// Pure helper: cut out `[cut_s, cut_e]` from `segments` in place, returning the number of
    /// seconds removed if a valid jump cut was performed.
    pub(in crate::app) fn cut_out_range(&mut self, start_secs: f64, end_secs: f64, ctx: &egui::Context) -> bool {
        if self.segments.is_empty() {
            return false;
        }
        let old_total = sequence_total_duration(&self.segments);
        let cut_s = start_secs.min(end_secs).clamp(0.0, old_total);
        let cut_e = start_secs.max(end_secs).clamp(0.0, old_total);
        if cut_e <= cut_s + 0.05 {
            self.banner = BannerState::Error(
                "Cut Out selection is too short (drag at least 0.05s to remove).".to_string(),
            );
            return false;
        }
        // Avoid deleting the entire timeline
        if cut_s <= 0.03 && cut_e >= old_total - 0.03 {
            self.banner = BannerState::Error(
                "Cannot cut out the entire timeline — select or drag over just the section to remove."
                    .to_string(),
            );
            return false;
        }

        self.push_undo_now();
        let backup = self.segments.clone();

        let _ = self.split_segment_at_global_time(cut_e);
        let _ = self.split_segment_at_global_time(cut_s);

        let mut cursor = 0.0_f64;
        let mut kept: Vec<ClipSegment> = Vec::with_capacity(self.segments.len());
        for seg in self.segments.drain(..) {
            let d = seg.duration_secs();
            let mid = cursor + d * 0.5;
            if mid > cut_s + 0.005 && mid < cut_e - 0.005 {
                // dropped (cut out)
            } else {
                kept.push(seg);
            }
            cursor += d;
        }
        if kept.is_empty() {
            self.segments = backup;
            self.banner = BannerState::Error(
                "Cannot cut out the entire timeline — leave at least part of a clip.".to_string(),
            );
            return false;
        }
        self.segments = kept;
        self.selected_segment_idx = self.selected_segment_idx.min(self.segments.len() - 1);
        let new_total = sequence_total_duration(&self.segments);
        self.sync_segments_after_edit(old_total, ctx);
        self.set_trim_start(0.0);
        self.set_trim_end(new_total);
        let seek_t = cut_s.clamp(0.0, (new_total - 0.01).max(0.0));
        self.player.seek_to(seek_t, ctx);
        let removed = (old_total - new_total).max(0.0);
        self.banner = BannerState::Success(format!(
            "Cut out {} – {} (removed {:.2}s; timeline now {})",
            format_timestamp(cut_s, false),
            format_timestamp(cut_e, false),
            removed,
            format_timestamp(new_total, false),
        ));
        true
    }

    /// Cut out the current `[trim_start_secs, trim_end_secs]` selection when narrowed,
    /// or toggle interactive drag-to-cut-out mode on the timeline when the full clip is selected.
    pub(in crate::app) fn cut_out_selection(&mut self, ctx: &egui::Context) {
        if self.segments.is_empty() {
            return;
        }
        let old_total = sequence_total_duration(&self.segments);
        let cut_s = self.trim_start_secs.clamp(0.0, old_total);
        let cut_e = self.trim_end_secs.clamp(0.0, old_total);
        let has_sub_selection =
            cut_e > cut_s + 0.05 && !(cut_s <= 0.03 && cut_e >= old_total - 0.03);
        if has_sub_selection {
            self.timeline_paint_target = None;
            self.cut_out_range(cut_s, cut_e, ctx);
        } else if self.timeline_paint_target == Some(TimelinePaintTarget::CutOut) {
            self.timeline_paint_target = None;
            self.banner = BannerState::Hidden;
        } else {
            self.timeline_paint_target = Some(TimelinePaintTarget::CutOut);
            self.banner = BannerState::Success(
                "Cut Out mode active: drag across the video timeline to remove a section (or drag Start/Finish trim handles first)."
                    .to_string(),
            );
        }
    }

    /// Extract a segment's active audio track to an editable timeline `ExternalAudioConfig` track
    /// and detach (mute) the embedded audio on that segment so it can be freely moved, trimmed,
    /// pitched, sped up, or deleted on the timeline.
    pub(in crate::app) fn decouple_segment_audio(&mut self, seg_idx: usize, ctx: &egui::Context) {
        if seg_idx >= self.segments.len() {
            return;
        }
        let seg = self.segments[seg_idx].clone();
        if seg.is_static_duration() || seg.media.audio_tracks.is_empty() {
            self.banner = BannerState::Error(format!(
                "'{}' has no embedded audio track to decouple.",
                seg.display_name()
            ));
            return;
        }
        let Some(track_idx) = seg.audio_track else {
            self.banner = BannerState::Error(format!(
                "Audio on '{}' is already decoupled / detached.",
                seg.display_name()
            ));
            return;
        };
        let spans = sequence_spans(&self.segments);
        let (_, seg_start, seg_end) = spans
            .get(seg_idx)
            .copied()
            .unwrap_or((seg_idx, 0.0, seg.duration_secs()));
        let (src_trim_s, src_trim_e) = seg.resolved_trim_bounds();

        let out_dir = crate::platform::app_config_dir().join("decoupled_audio");
        if let Err(e) = std::fs::create_dir_all(&out_dir) {
            self.banner = BannerState::Error(format!(
                "Could not create decoupled audio folder: {e}"
            ));
            return;
        }
        let stamp_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let safe_stem: String = seg
            .display_name()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(28)
            .collect();
        let dest_wav = out_dir.join(format!("decoupled_{stamp_ms}_{}_{safe_stem}.wav", seg.id));

        if let Err(err) = extract_segment_audio_to_wav(&seg.media.path, track_idx, &dest_wav) {
            self.banner = BannerState::Error(err);
            return;
        }

        self.push_undo_now();

        let audio_dur = probe_audio_duration(&dest_wav).or(Some(seg.media.duration_secs));
        let single_seg = self.segments.len() == 1;
        let carry_vol = if single_seg {
            self.source_audio.volume.clamp(0.0, 5.0)
        } else {
            1.0
        };
        let id = self.next_audio_id;
        self.next_audio_id += 1;
        self.external_audios.push(ExternalAudioConfig {
            id,
            path: dest_wav,
            name: format!("{} [Audio]", seg.display_name()),
            enabled: true,
            mode: ExternalAudioMode::Mix,
            volume: carry_vol,
            offset_secs: src_trim_s,
            source_end_secs: Some(src_trim_e),
            play_at_secs: Some(seg_start),
            end_at_secs: Some(seg_end),
            audio_duration_secs: audio_dur,
            playback_speed: seg.effective_speed(),
            pitch_semitones: 0.0,
            audio_fx: AudioFxSettings::default(),
            loop_audio: false,
        });

        self.segments[seg_idx].audio_track = None;
        self.mute_video_audio = false;
        self.selected_audio_id = Some(id);
        self.refresh_selected_audio_inputs(true);
        self.player.set_segments(self.segments.clone(), ctx);
        self.sync_external_audios_to_player(ctx);
        self.banner = BannerState::Success(format!(
            "Decoupled audio from '{}' onto the timeline (draggable, trimmable, pitchable & undoable with Ctrl+Z).",
            seg.display_name()
        ));
    }

    /// Split an external audio track at `split_t` into two back-to-back editable audio tracks.
    pub(in crate::app) fn split_external_audio_at(&mut self, id: u64, split_t: f64, ctx: &egui::Context) -> bool {
        let Some(idx) = self.external_audios.iter().position(|a| a.id == id) else {
            return false;
        };
        let duration = self.player.duration_secs().max(0.0);
        let (cur_s, cur_e) = self.external_audios[idx].resolved_timeline_span(
            self.trim_start_secs,
            self.trim_end_secs,
            duration,
        );
        if split_t <= cur_s + 0.03 || split_t >= cur_e - 0.03 {
            self.banner = BannerState::Error(
                "Move the playhead (or right-click) inside the audio clip to split it.".to_string(),
            );
            return false;
        }
        self.push_undo_now();
        let new_id = self.next_audio_id;
        self.next_audio_id += 1;
        let Some(right) =
            split_external_audio_config(&mut self.external_audios[idx], new_id, cur_s, cur_e, split_t)
        else {
            return false;
        };
        let name = self.external_audios[idx].name.clone();
        self.external_audios.insert(idx + 1, right);
        self.selected_audio_id = Some(new_id);
        self.refresh_selected_audio_inputs(true);
        self.sync_external_audios_to_player(ctx);
        self.banner = BannerState::Success(format!(
            "Split audio '{}' at {}",
            name,
            format_timestamp(split_t, true)
        ));
        true
    }

    /// Split an overlay (image, animated GIF/WebP/APNG/AVIF, or video overlay) at `split_t`
    /// into two back-to-back editable overlay clips.
    pub(in crate::app) fn split_overlay_at(&mut self, id: u64, split_t: f64, ctx: &egui::Context) -> bool {
        let Some(idx) = self.overlays.iter().position(|o| o.id == id) else {
            return false;
        };
        let duration = self.player.duration_secs().max(0.0);
        let clip_e = if self.trim_end_secs > self.trim_start_secs {
            self.trim_end_secs
        } else {
            duration
        };
        let cur_s = self.overlays[idx]
            .start_secs
            .unwrap_or(self.trim_start_secs);
        let cur_e = self.overlays[idx]
            .end_secs
            .unwrap_or(clip_e)
            .max(cur_s + 0.05);
        if split_t <= cur_s + 0.03 || split_t >= cur_e - 0.03 {
            self.banner = BannerState::Error(
                "Move the playhead (or right-click) inside the overlay clip to split it."
                    .to_string(),
            );
            return false;
        }
        self.push_undo_now();
        let new_id = self.next_overlay_id;
        self.next_overlay_id += 1;
        let Some(right) =
            split_image_overlay_item(&mut self.overlays[idx], new_id, cur_s, cur_e, split_t)
        else {
            return false;
        };
        let name = self.overlays[idx].name.clone();
        let cimg = ColorImage::from_rgba_unmultiplied(
            [right.image.width() as usize, right.image.height() as usize],
            right.image.as_raw(),
        );
        let tex = ctx.load_texture(
            format!("image_overlay_{new_id}"),
            cimg,
            TextureOptions::LINEAR,
        );
        self.overlay_textures.insert(new_id, tex);
        self.overlays.insert(idx + 1, right);
        self.images_enabled = true;
        self.selected_overlay_id = Some(new_id);
        self.refresh_selected_overlay_time_inputs(true);
        self.sync_external_audios_to_player(ctx);
        self.banner = BannerState::Success(format!(
            "Split overlay '{}' at {}",
            name,
            format_timestamp(split_t, true)
        ));
        true
    }

    pub(in crate::app) fn set_ui_layout_mode(&mut self, mode: theme::UiLayoutMode, ctx: &egui::Context) {
        if self.app_settings.ui_layout == mode && theme::ui_layout() == mode {
            return;
        }
        self.app_settings.ui_layout = mode;
        match mode {
            theme::UiLayoutMode::Kdenlive => {
                if self.app_settings.theme_colors == theme::ThemeColors::garfield_orange() {
                    self.app_settings.theme_colors = theme::ThemeColors::kdenlive_breeze_dark();
                }
            }
            theme::UiLayoutMode::Standard => {
                if self.app_settings.theme_colors == theme::ThemeColors::kdenlive_breeze_dark() {
                    self.app_settings.theme_colors = theme::ThemeColors::garfield_orange();
                }
                self.kdenlive_tool = KdenliveTimelineTool::Select;
            }
        }
        theme::set_ui_layout(mode);
        theme::set_colors(self.app_settings.theme_colors);
        theme::apply_theme_visuals(ctx);
        self.persist_global_settings();
    }

    /// Insert one or more local videos, GIFs, or images at the current playhead (splitting the
    /// active segment once and inserting all clips in order).
    pub(in crate::app) fn insert_local_clip_paths_at_playhead(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        let mut probed = Vec::new();
        let mut errors = Vec::new();
        for path in paths {
            if let Some(parent) = path.parent() {
                self.last_browse_dir = Some(parent.to_path_buf());
            }
            match probe_media(&path, None, None, false) {
                Ok(info) => probed.push(info),
                Err(err) => errors.push(err),
            }
        }
        if probed.is_empty() {
            if !errors.is_empty() {
                self.banner = BannerState::Error(errors.join(" | "));
            }
            return;
        }
        if self.segments.is_empty() {
            let paths_only: Vec<PathBuf> = probed.into_iter().map(|i| i.path).collect();
            self.append_local_clip_paths(paths_only, ctx);
            return;
        }

        self.push_undo_now();
        let old_total = sequence_total_duration(&self.segments);
        let global_t = self.player.position_secs().clamp(0.0, old_total);
        let base_insert_idx = if let Some(right_idx) = self.split_segment_at_global_time(global_t) {
            right_idx
        } else {
            let mut cursor = 0.0;
            let mut idx_out = self.segments.len();
            for (i, seg) in self.segments.iter().enumerate() {
                let d = seg.duration_secs();
                if global_t <= cursor + 0.04 {
                    idx_out = i;
                    break;
                }
                if global_t < cursor + d {
                    idx_out = i + 1;
                    break;
                }
                cursor += d;
            }
            idx_out
        };

        let inserted_count = probed.len();
        for (offset, info) in probed.into_iter().enumerate() {
            let id = self.next_segment_id;
            self.next_segment_id += 1;
            let seg = ClipSegment::from_media(id, info);
            self.segments.insert(base_insert_idx + offset, seg);
        }
        self.selected_segment_idx = base_insert_idx;
        self.sync_segments_after_edit(old_total, ctx);

        if !errors.is_empty() {
            self.banner = BannerState::Error(errors.join(" | "));
        } else {
            self.banner = BannerState::Success(format!(
                "Inserted {inserted_count} clip(s) at playhead ({}).",
                format_timestamp(global_t, true)
            ));
        }
    }

    /// Bake a speed region directly into the main clip by splitting at `[start, end]`, applying its
    /// speed onto the resulting segment(s) as a separate sped-up/slowed-down clip, and REMOVING the
    /// speed region from the timeline.
    pub(in crate::app) fn apply_speed_region_to_main_clip(&mut self, region_id: u64, ctx: &egui::Context) {
        let Some(sr) = self.speed_regions.iter().find(|r| r.id == region_id).cloned() else {
            return;
        };
        if self.segments.is_empty() || sr.end_secs <= sr.start_secs + 0.05 {
            return;
        }
        let old_total = sequence_total_duration(&self.segments);
        let s = sr.start_secs.clamp(0.0, old_total);
        let e = sr.end_secs.clamp(0.0, old_total);
        if e <= s + 0.05 {
            return;
        }
        self.push_undo_now();
        let _ = self.split_segment_at_global_time(e);
        let _ = self.split_segment_at_global_time(s);

        let mut cursor = 0.0_f64;
        for seg in &mut self.segments {
            let d = seg.duration_secs();
            let mid = cursor + d * 0.5;
            if mid > s + 0.005 && mid < e - 0.005 {
                seg.playback_speed = sr.speed.clamp(0.05, 100.0);
            }
            cursor += d;
        }
        // Remove the baked speed region from the timeline now that it's a separate sped-up segment
        self.speed_regions.retain(|r| r.id != region_id);
        if self.selected_speed_region_id == Some(region_id) {
            self.selected_speed_region_id = self.speed_regions.first().map(|r| r.id);
        }
        if self.timeline_paint_target == Some(TimelinePaintTarget::SpeedRegion(region_id)) {
            self.timeline_paint_target = None;
        }
        self.sync_segments_after_edit(old_total, ctx);
        self.banner = BannerState::Success(format!(
            "Baked {:.2}× speed zone into a separate clip segment.",
            sr.speed
        ));
    }

    /// Deselect all active overlays, audio tracks, effects, speed/mute/audio-FX regions, text items,
    /// interactive viewport pickers, and any focused text field (triggered by clicking VIDEO in the timeline).
    pub(in crate::app) fn deselect_all_timeline_items(&mut self, ctx: &egui::Context) {
        self.selected_overlay_id = None;
        self.selected_audio_id = None;
        self.selected_effect_id = None;
        self.selected_mute_region_id = None;
        self.selected_speed_region_id = None;
        self.selected_audio_effect_id = None;
        self.selected_free_text_id = FREE_TEXT_NONE;
        self.dragging_overlay_id = None;
        self.dragging_free_text_id = None;
        self.group_selection.clear();
        self.timeline_paint_target = None;
        self.viewport_zone_select_effect_id = None;
        self.viewport_zone_drag_start = None;
        self.viewport_focus_pick_effect_id = None;
        self.item_timeline_target = None;
        ctx.memory_mut(|m| {
            if let Some(fid) = m.focused() {
                m.surrender_focus(fid);
            }
        });
    }

    /// Create a new timed Audio FX region at the playhead (never auto-enters Paint mode).
    pub(in crate::app) fn add_audio_effect_region(
        &mut self,
        target: AudioEffectTarget,
        pitch_semitones: f32,
        fx: AudioFxSettings,
        _start_painting: bool,
    ) {
        self.push_undo_now();
        let dur = self.player.duration_secs().max(0.1);
        let cur = if self.scrubbing {
            self.scrub_value
        } else {
            self.player.position_secs()
        };
        let s = cur.clamp(0.0, (dur - 0.1).max(0.0));
        let e = (s + 2.5).min(dur).max((s + 0.1).min(dur));
        let id = self.next_audio_effect_id;
        self.next_audio_effect_id += 1;
        self.audio_effect_regions.push(AudioEffectRegion {
            id,
            enabled: true,
            start_secs: s,
            end_secs: e,
            target,
            pitch_semitones,
            fx,
        });
        self.selected_audio_effect_id = Some(id);
        self.side_tab = SideTab::Effects;
    }

    pub(in crate::app) fn audio_effect_target_label(&self, target: AudioEffectTarget) -> String {
        match target {
            AudioEffectTarget::MainClipOnly => "Main Clip Only".to_string(),
            AudioEffectTarget::AllAudio => "All Audio".to_string(),
            AudioEffectTarget::ExternalAudio(id) => self
                .external_audios
                .iter()
                .find(|a| a.id == id)
                .map(|a| format!("Audio: {}", truncate_middle(&a.name, 16)))
                .unwrap_or_else(|| format!("Audio #{id}")),
            AudioEffectTarget::OverlayAudio(id) => self
                .overlays
                .iter()
                .find(|o| o.id == id)
                .map(|o| format!("Sub-clip: {}", truncate_middle(&o.name, 14)))
                .unwrap_or_else(|| format!("Sub-clip #{id}")),
        }
    }

    pub(in crate::app) fn toggle_timeline_marker_at(&mut self, time_secs: f64) {
        let t = time_secs.max(0.0);
        if let Some(idx) = self
            .timeline_markers
            .iter()
            .position(|&m| (m - t).abs() < 0.05)
        {
            self.timeline_markers.remove(idx);
        } else {
            self.timeline_markers.push(t);
            self.timeline_markers
                .sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        }
    }

    pub(in crate::app) fn snap_timeline_secs(&self, candidate: f64, px_per_sec: f64, ctrl_held: bool) -> f64 {
        if ctrl_held || px_per_sec <= 1e-3 {
            return candidate;
        }
        let tol = (12.0 / px_per_sec).clamp(0.015, 0.45);
        let playhead = self.player.position_secs();
        let mut best = candidate;
        let mut best_dist = tol;

        let mut try_target = |target: f64| {
            let d = (candidate - target).abs();
            if d < best_dist {
                best_dist = d;
                best = target;
            }
        };

        try_target(playhead);
        try_target(self.trim_start_secs);
        if self.trim_end_secs > self.trim_start_secs + 0.05 {
            try_target(self.trim_end_secs);
        }
        for &m in &self.timeline_markers {
            try_target(m);
        }
        let mut seg_cursor = 0.0_f64;
        for seg in &self.segments {
            try_target(seg_cursor);
            seg_cursor += seg.duration_secs();
            try_target(seg_cursor);
        }
        best
    }

    /// Snap a dragged timeline bar `[raw_start, raw_start + span]` so EITHER its start edge OR its
    /// end edge magnetically snaps to the playhead, markers, clip start/end, or segment cuts!
    pub(in crate::app) fn snap_timeline_span(
        &self,
        raw_start: f64,
        span: f64,
        duration: f64,
        px_per_sec: f64,
        ctrl_held: bool,
    ) -> (f64, f64) {
        let max_s = (duration - span).max(0.0);
        let clamped_s = raw_start.clamp(0.0, max_s);
        if ctrl_held || px_per_sec <= 1e-3 {
            return (clamped_s, (clamped_s + span).min(duration));
        }
        let snapped_s = self.snap_timeline_secs(clamped_s, px_per_sec, false);
        let raw_e = clamped_s + span;
        let snapped_e = self.snap_timeline_secs(raw_e, px_per_sec, false);
        let ds = (snapped_s - clamped_s).abs();
        let de = (snapped_e - raw_e).abs();
        let chosen_s = if ds > 1e-9 && (de <= 1e-9 || ds <= de) {
            snapped_s
        } else if de > 1e-9 {
            snapped_e - span
        } else {
            clamped_s
        };
        let ns = chosen_s.clamp(0.0, max_s);
        let ne = (ns + span).min(duration);
        (ns, ne)
    }

    pub(in crate::app) fn append_media_segment(&mut self, info: MediaInfo, ctx: &egui::Context) {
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

    pub(in crate::app) fn append_local_clip_paths(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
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

    pub(in crate::app) fn update_window_title_for_sequence(&self, ctx: &egui::Context) {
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

    pub(in crate::app) fn cancel_load(&mut self) {
        if let Some(handle) = &self.active_load {
            handle.cancel();
            self.banner = BannerState::Loading {
                message: "Cancelling...".to_string(),
                progress: None,
            };
        }
    }

    pub(in crate::app) fn open_file_picker(&mut self, ctx: &egui::Context) {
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

    pub(in crate::app) fn open_add_clips_picker(&mut self, ctx: &egui::Context) {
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

    pub(in crate::app) fn open_export_save_dialog(&mut self, ctx: &egui::Context) {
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
                || self.export_kind == ExportKind::StillImage
                || self.export_codec != CodecPreset::Ffv1)
            && self.parsed_target_mb().is_none()
        {
            self.banner = BannerState::Error(
                "Target file size must be a valid number in MB (e.g. 8.0).".to_string(),
            );
            return;
        }
        if self.export_kind == ExportKind::StillImage && !self.still_use_current_time && !self.still_time_valid {
            self.banner = BannerState::Error(
                "Image frame timestamp must be a valid time (MM:SS.mmm or seconds).".to_string(),
            );
            return;
        }

        let (ext, title, filter_label): (String, String, String) = match self.export_kind {
            ExportKind::Video if !self.export_include_video => {
                let e = self.export_audio_only_ext.trim().to_ascii_lowercase();
                let ext = if e.is_empty() { "mp3".to_string() } else { e };
                (
                    ext.clone(),
                    "Export Audio Only".to_string(),
                    format!("{} Audio", ext.to_uppercase()),
                )
            }
            ExportKind::Video => {
                let ext = self.export_codec.extension().to_string();
                (
                    ext.clone(),
                    "Export Clipped Video".to_string(),
                    format!("{} Video", ext.to_uppercase()),
                )
            }
            ExportKind::AnimatedImage => {
                let ext = self.anim_format.extension().to_string();
                (
                    ext,
                    format!("Export {}", self.anim_format.label()),
                    format!("{} Image", self.anim_format.short_name()),
                )
            }
            ExportKind::StillImage => {
                let ext = self.still_format.extension().to_string();
                (
                    ext,
                    format!("Export {} Image", self.still_format.label()),
                    format!("{} Image", self.still_format.label()),
                )
            }
        };
        let default_name = self.build_default_export_filename(&ext);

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
                .add_filter(&filter_label, &[&*ext])
                .add_filter("All Files", &["*"]);
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            dialog.save_file()
        }));
    }

    pub(in crate::app) fn build_default_export_filename(&self, ext: &str) -> String {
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
        if self.export_kind == ExportKind::StillImage {
            let t = if self.still_use_current_time {
                self.player.position_secs()
            } else {
                self.still_time_secs
            };
            let t_tag = format_timestamp(t, false).replace(':', "-");
            return format!("{safe_stem}_frame_{t_tag}.{ext}");
        }
        let start_tag = format_timestamp(self.trim_start_secs, false).replace(':', "-");
        let end_tag = format_timestamp(self.trim_end_secs, false).replace(':', "-");
        format!("{safe_stem}_[{start_tag}_{end_tag}].{ext}")
    }

    pub(in crate::app) fn begin_export_to_path(&mut self, mut output_path: PathBuf, ctx: &egui::Context) {
        let Some(media) = self.player.media_info().cloned() else {
            return;
        };

        let expected_ext = match self.export_kind {
            ExportKind::Video if !self.export_include_video => self.export_audio_only_ext.as_str(),
            ExportKind::Video => self.export_codec.extension(),
            ExportKind::AnimatedImage => self.anim_format.extension(),
            ExportKind::StillImage => self.still_format.extension(),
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
                    speed_regions: self.speed_regions.clone(),
                    audio_effect_regions: self.audio_effect_regions.clone(),
                    include_video: self.export_include_video,
                    web_optimize: self.export_web_optimize,
                    target_size_mb,
                    allow_resolution_resize: self.export_allow_resize,
                    output_fps: self.output_fps,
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
                    speed_regions: self.speed_regions.clone(),
                    target_size_mb: if self.export_web_optimize {
                        self.parsed_target_mb()
                    } else {
                        None
                    },
                    allow_resolution_resize: self.export_allow_resize,
                };
                self.active_export = Some(start_anim_export(
                    request,
                    self.available_encoders.clone(),
                    work_dir,
                    ctx.clone(),
                ));
            }
            ExportKind::StillImage => {
                let target_t = if self.still_use_current_time {
                    if self.scrubbing {
                        self.scrub_value
                    } else {
                        self.player.position_secs()
                    }
                } else {
                    let dur = self.player.duration_secs().max(0.0);
                    let clamped = self.still_time_secs.clamp(0.0, dur);
                    self.player.seek_to(clamped, ctx);
                    clamped
                };
                let request = StillImageExportRequest {
                    media,
                    segments: self.segments.clone(),
                    timestamp_secs: target_t,
                    trim_start_secs: self.trim_start_secs,
                    trim_end_secs: self.trim_end_secs,
                    output_path,
                    format: self.still_format,
                    resolution: self.export_resolution,
                    aspect_ratio: self.export_aspect_ratio,
                    custom_aspect,
                    aspect_fit: self.export_aspect_fit,
                    custom_width,
                    custom_height,
                    advanced: self.still_advanced.clone(),
                    web_optimize: self.export_web_optimize,
                    target_size_mb: self.parsed_target_mb().unwrap_or(8.0),
                    target_size_allow_resize: self.export_allow_resize,
                    subtitle_track_index: self.player.selected_subtitle_track(),
                    caption: self.caption.clone(),
                    overlays: if self.images_enabled {
                        self.overlays.clone()
                    } else {
                        Vec::new()
                    },
                    effects: self.effects.clone(),
                    work_dir,
                };
                self.active_export = Some(start_still_image_export(
                    request,
                    self.available_encoders.clone(),
                    ctx.clone(),
                ));
            }
        }
    }

    pub(in crate::app) fn cancel_export(&mut self) {
        if let Some(handle) = &self.active_export {
            handle.cancel();
            if let Some(st) = &mut self.export_status {
                st.message = "Cancelling export...".to_string();
            }
        }
    }

    pub(in crate::app) fn open_custom_font_picker(&mut self, ctx: &egui::Context) {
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

    pub(in crate::app) fn open_batch_root_picker(&mut self, ctx: &egui::Context) {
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

    pub(in crate::app) fn open_batch_output_picker(&mut self, ctx: &egui::Context) {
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

    pub(in crate::app) fn trigger_batch_scan(&mut self) {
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

    pub(in crate::app) fn build_batch_settings(&self) -> Result<BatchExportSettings, String> {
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
            allow_resolution_resize: self.export_allow_resize,
        })
    }

    pub(in crate::app) fn apply_global_output_dir(&mut self, dir: Option<PathBuf>) {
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
        self.app_settings.global_output_dir = self.global_output_dir.clone();
        self.app_settings.quick_save_to_output_dir = self.quick_save_to_output_dir;
        save_app_settings(&self.app_settings);
    }

    pub(in crate::app) fn persist_global_settings(&mut self) {
        self.app_settings.global_output_dir = self.global_output_dir.clone();
        self.app_settings.quick_save_to_output_dir = self.quick_save_to_output_dir;
        save_app_settings(&self.app_settings);
    }

    pub(in crate::app) fn apply_export_defaults_to_session(&mut self) {
        let s = &self.app_settings;
        self.export_kind = match s.default_export_kind.as_str() {
            "anim" => ExportKind::AnimatedImage,
            "image" => ExportKind::StillImage,
            _ => ExportKind::Video,
        };
        if s.default_video_codec.is_available(&self.available_encoders) {
            self.export_codec = s.default_video_codec;
        }
        self.export_quality = s.default_video_quality;
        self.export_advanced = AdvancedExportSettings::from_preset(
            self.export_codec,
            self.export_quality,
            &self.available_encoders,
        );
        if s.default_anim_format.is_available(&self.available_encoders) {
            self.anim_format = s.default_anim_format;
        }
        self.anim_quality = s.default_anim_quality;
        self.anim_advanced =
            AnimAdvancedSettings::from_preset(self.anim_format, self.anim_quality, 24.0);
        if s.default_still_format.is_available(&self.available_encoders) {
            self.still_format = s.default_still_format;
        }
        self.still_quality = s.default_still_quality;
        self.still_advanced =
            StillImageAdvancedSettings::from_preset(self.still_format, self.still_quality);
        self.export_resolution = s.default_resolution;
        self.export_aspect_ratio = s.default_aspect_ratio;
        self.export_web_optimize = s.default_web_optimize;
        if !s.default_target_mb.trim().is_empty() {
            self.export_target_mb_input = s.default_target_mb.clone();
        }
        self.export_allow_resize = s.default_allow_resize;
    }

    pub(in crate::app) fn open_global_output_dir_picker(&mut self, ctx: &egui::Context) {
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

    pub(in crate::app) fn open_combine_file_picker(&mut self, ctx: &egui::Context) {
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

    pub(in crate::app) fn add_combine_paths(&mut self, paths: Vec<PathBuf>) {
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

    pub(in crate::app) fn trigger_combine_export(&mut self, ctx: &egui::Context) {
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
                .add_filter(&filter_label, &[&*ext])
                .add_filter("All Files", &["*"]);
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            dialog.save_file()
        }));
    }

    pub(in crate::app) fn begin_combine_export_to_path(&mut self, mut output_path: PathBuf, ctx: &egui::Context) {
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
            allow_resolution_resize: self.export_allow_resize,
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

    pub(in crate::app) fn batch_selected_visible_items(&self) -> Vec<BatchItem> {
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

    pub(in crate::app) fn start_batch_run(&mut self, ctx: &egui::Context) {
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

    pub(in crate::app) fn cancel_batch_run(&mut self) {
        if let Some(handle) = &self.active_batch {
            handle.cancel();
            if let Some(p) = &mut self.batch_progress {
                p.current_item_msg = "Cancelling batch...".to_string();
            }
        }
    }

    pub(in crate::app) fn invalidate_batch_preview_if(&mut self, item_id: u64) {
        if self.batch_preview_item_id == Some(item_id) {
            self.batch_preview_item_id = None;
            self.batch_preview_rx = None;
        }
    }

    pub(in crate::app) fn open_sequence_frame_manager(&mut self, item_id: u64, ctx: &egui::Context) {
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

    pub(in crate::app) fn close_sequence_frame_manager(&mut self) {
        if let Some(loader) = self.batch_grid_loader.take() {
            loader.cancel();
        }
        self.batch_frame_manager_item_id = None;
        self.batch_grid_thumbs.clear();
    }

    pub(in crate::app) fn refresh_batch_preview(&mut self, ctx: &egui::Context) {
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

    pub(in crate::app) fn toggle_play_pause_in_clip(&mut self, ctx: &egui::Context) {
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

    pub(in crate::app) fn delete_hovered_timeline_item(&mut self, item: HoveredTimelineItem, ctx: &egui::Context) {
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
            HoveredTimelineItem::TimedText(target) => {
                self.push_undo_now();
                let gm = TimelineGroupMember::TimedText(target);
                self.group_selection.remove(&gm);
                self.timeline_groups.remove(&gm);
                match target {
                    TimedTextTarget::TopBottom => {
                        self.caption.delete_top_bottom();
                    }
                    TimedTextTarget::FreePrimary => {
                        self.caption.delete_free_primary();
                        self.selected_free_text_id = FREE_TEXT_NONE;
                    }
                    TimedTextTarget::ExtraFree(id) => {
                        self.caption.delete_extra_free(id);
                        if self.selected_free_text_id == id {
                            self.selected_free_text_id = FREE_TEXT_NONE;
                        }
                    }
                }
            }
            HoveredTimelineItem::Effect(id) => {
                self.effects.retain(|e| e.id != id);
                if self.selected_effect_id == Some(id) {
                    self.selected_effect_id = self.effects.first().map(|e| e.id);
                }
                if self.timeline_paint_target == Some(TimelinePaintTarget::Effect(id)) {
                    self.timeline_paint_target = None;
                }
            }
            HoveredTimelineItem::SpeedRegion(id) => {
                self.speed_regions.retain(|r| r.id != id);
                if self.selected_speed_region_id == Some(id) {
                    self.selected_speed_region_id = self.speed_regions.first().map(|r| r.id);
                }
                if self.timeline_paint_target == Some(TimelinePaintTarget::SpeedRegion(id)) {
                    self.timeline_paint_target = None;
                }
            }
            HoveredTimelineItem::AudioEffect(id) => {
                self.audio_effect_regions.retain(|r| r.id != id);
                if self.selected_audio_effect_id == Some(id) {
                    self.selected_audio_effect_id = self.audio_effect_regions.first().map(|r| r.id);
                }
                if self.timeline_paint_target == Some(TimelinePaintTarget::AudioEffect(id)) {
                    self.timeline_paint_target = None;
                }
            }
        }
    }

    pub(in crate::app) fn remove_external_audio_by_id(&mut self, id: u64, ctx: &egui::Context) {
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
}
