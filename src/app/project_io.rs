use super::*;

impl ClipatronApp {
    pub(in crate::app) fn build_project_state(&self) -> ProjectState {
        ProjectState {
            version: 1,
            source_input: self.source_input.clone(),
            segments: self
                .segments
                .iter()
                .map(|s| SavedClipSegment {
                    path: s.media.path.clone(),
                    trim_start_secs: s.trim_start_secs,
                    trim_end_secs: s.trim_end_secs,
                    still_duration_secs: s.still_duration_secs,
                    audio_track: s.audio_track,
                    subtitle_track: s.subtitle_track,
                    freeze_frame_secs: s.freeze_frame_secs,
                    playback_speed: s.playback_speed,
                })
                .collect(),
            trim_start_secs: self.trim_start_secs,
            trim_end_secs: self.trim_end_secs,
            source_audio: self.source_audio.clone(),
            mute_video_audio: self.mute_video_audio,
            speed_regions: self.speed_regions.clone(),
            audio_effect_regions: self.audio_effect_regions.clone(),
            timeline_markers: self.timeline_markers.clone(),
            output_fps: self.output_fps,
            external_audios: self.external_audios.clone(),
            overlays: self.overlays.iter().map(ImageOverlay::to_saved).collect(),
            images_enabled: self.images_enabled,
            effects: self.effects.clone(),
            caption: self.caption.clone(),
            export_mode_animated: self.export_kind == ExportKind::AnimatedImage,
            export_mode_still_image: self.export_kind == ExportKind::StillImage,
            export_still_format: self.still_format,
            export_still_quality: self.still_quality,
            export_still_advanced: self.still_advanced.clone(),
            export_still_use_current_time: self.still_use_current_time,
            export_still_time_secs: self.still_time_secs,
            export_include_video: self.export_include_video,
            export_audio_only_ext: self.export_audio_only_ext.clone(),
            export_codec: self.export_codec,
            export_quality: self.export_quality,
            export_advanced: self.export_advanced.clone(),
            export_anim_format: self.anim_format,
            export_anim_quality: self.anim_quality,
            export_anim_advanced: self.anim_advanced.clone(),
            export_resolution: self.export_resolution,
            export_aspect_ratio: self.export_aspect_ratio,
            export_custom_aspect_input: self.export_custom_aspect_input.clone(),
            export_aspect_fit: self.export_aspect_fit,
            export_custom_w: self.export_custom_w_input.clone(),
            export_custom_h: self.export_custom_h_input.clone(),
            export_speed_input: self.export_speed_input.clone(),
            export_web_optimize: self.export_web_optimize,
            export_target_mb_input: self.export_target_mb_input.clone(),
            export_allow_resize: self.export_allow_resize,
            combine_items: self
                .combine_items
                .iter()
                .map(|c| SavedCombineItem {
                    id: c.id,
                    path: c.path.clone(),
                    enabled: c.enabled,
                    flip_h: c.flip_h,
                    flip_v: c.flip_v,
                    mirror: c.mirror,
                    manual_speed: c.manual_speed,
                    pos_x: c.pos_x,
                    pos_y: c.pos_y,
                    scale: c.scale,
                    rotation_deg: c.rotation_deg,
                    opacity: c.opacity,
                })
                .collect(),
            combine_layout: self.combine_layout,
            combine_layout_opts: self.combine_layout_opts,
            combine_sync_mode: self.combine_sync_mode,
            combine_gap_px: self.combine_gap_px,
            combine_transparent_bg: self.combine_transparent_bg,
            combine_bg_color: self.combine_bg_color,
        }
    }

    pub(in crate::app) fn apply_project_state(&mut self, state: ProjectState, ctx: &egui::Context, is_autosave: bool) {
        self.player.unload();
        self.segments.clear();
        self.overlays.clear();
        self.overlay_textures.clear();
        self.overlay_fx_keys.clear();
        self.fx_preview_key = None;
        self.fx_preview_texture = None;
        self.timeline_groups.clear();
        self.group_selection.clear();
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.last_committed_snapshot = None;
        self.phonk_beat_envelope = None;
        self.phonk_beat_envelope_key = 0;
        self.phonk_beat_rx = None;
        self.external_audios.clear();
        self.combine_items.clear();

        let mut missing_files = 0usize;
        for seg_saved in state.segments {
            if !seg_saved.path.is_file() {
                missing_files += 1;
                continue;
            }
            if let Ok(info) = probe_media(&seg_saved.path, None, None, false) {
                let id = self.next_segment_id;
                self.next_segment_id += 1;
                let mut seg = ClipSegment::from_media(id, info);
                seg.trim_start_secs = seg_saved.trim_start_secs;
                seg.trim_end_secs = seg_saved.trim_end_secs;
                seg.still_duration_secs = seg_saved.still_duration_secs.max(0.2);
                seg.audio_track = seg_saved.audio_track;
                seg.subtitle_track = seg_saved.subtitle_track;
                seg.freeze_frame_secs = seg_saved.freeze_frame_secs;
                seg.playback_speed = if seg_saved.playback_speed.is_finite() && seg_saved.playback_speed > 0.01 {
                    seg_saved.playback_speed.clamp(0.05, 100.0)
                } else {
                    1.0
                };
                self.segments.push(seg);
            } else {
                missing_files += 1;
            }
        }

        self.source_input = state.source_input;
        if !self.segments.is_empty() {
            let total_dur = sequence_total_duration(&self.segments);
            self.player.set_segments(self.segments.clone(), ctx);
            self.trim_start_secs = state.trim_start_secs.clamp(0.0, total_dur.max(0.0));
            self.trim_end_secs = if state.trim_end_secs > self.trim_start_secs + 0.05 {
                state.trim_end_secs.min(total_dur.max(state.trim_end_secs))
            } else {
                total_dur
            };
            self.trim_start_input = format_timestamp(self.trim_start_secs, true);
            self.trim_end_input = format_timestamp(self.trim_end_secs, true);
            self.player
                .set_clip_bounds(self.trim_start_secs, self.trim_end_secs);
            self.selected_segment_idx = 0;
            self.refresh_selected_segment_trim_inputs(true);
        } else {
            self.trim_start_secs = 0.0;
            self.trim_end_secs = 0.0;
            self.trim_start_input = "00:00.00".to_string();
            self.trim_end_input = "00:00.00".to_string();
        }

        self.source_audio = state.source_audio;
        self.mute_video_audio = state.mute_video_audio;
        self.speed_regions = state.speed_regions;
        self.audio_effect_regions = state.audio_effect_regions;
        self.next_audio_effect_id = self
            .audio_effect_regions
            .iter()
            .map(|r| r.id)
            .max()
            .unwrap_or(0)
            + 1;
        self.selected_audio_effect_id = self.audio_effect_regions.first().map(|r| r.id);
        self.timeline_markers = state.timeline_markers;
        self.output_fps = state.output_fps;
        if let Some(fps) = state.output_fps {
            self.output_fps_custom = format!("{fps:.0}");
        }
        self.next_speed_region_id = self
            .speed_regions
            .iter()
            .map(|r| r.id)
            .max()
            .unwrap_or(0)
            + 1;
        self.selected_speed_region_id = self.speed_regions.first().map(|r| r.id);

        for ext in state.external_audios {
            if ext.path.is_file() {
                self.next_audio_id = self.next_audio_id.max(ext.id + 1);
                self.external_audios.push(ext);
            } else {
                missing_files += 1;
            }
        }
        self.selected_audio_id = self.external_audios.first().map(|a| a.id);

        for ov_s in state.overlays {
            let loaded_ov = if let Some(shape_cfg) = ov_s.shape.clone() {
                Ok(ImageOverlay::from_shape(ov_s.id, shape_cfg))
            } else if ov_s.path.is_file() {
                ImageOverlay::load_from_path(ov_s.id, ov_s.path.clone())
            } else {
                Err("missing file".to_string())
            };
            if let Ok(mut ov) = loaded_ov {
                ov.apply_saved(ov_s);
                let cimg = ColorImage::from_rgba_unmultiplied(
                    [ov.image.width() as usize, ov.image.height() as usize],
                    ov.image.as_raw(),
                );
                let tex = ctx.load_texture(
                    format!("overlay_tex_{}", ov.id),
                    cimg,
                    TextureOptions::LINEAR,
                );
                self.overlay_textures.insert(ov.id, tex);
                self.next_overlay_id = self.next_overlay_id.max(ov.id + 1);
                self.overlays.push(ov);
            } else {
                missing_files += 1;
            }
        }
        self.images_enabled = state.images_enabled;
        self.selected_overlay_id = self.overlays.last().map(|o| o.id);

        self.effects = state.effects;
        self.next_effect_id = self.effects.iter().map(|e| e.id).max().unwrap_or(0) + 1;
        self.selected_effect_id = self.effects.first().map(|e| e.id);

        self.caption = state.caption;
        self.next_free_text_id = self
            .caption
            .extra_free_texts
            .iter()
            .map(|t| t.id)
            .max()
            .unwrap_or(0)
            + 1;
        self.selected_free_text_id = 0;

        self.export_kind = if state.export_mode_still_image {
            ExportKind::StillImage
        } else if state.export_mode_animated {
            ExportKind::AnimatedImage
        } else {
            ExportKind::Video
        };
        self.still_format = state.export_still_format;
        self.still_quality = state.export_still_quality;
        self.still_advanced = state.export_still_advanced;
        self.still_use_current_time = state.export_still_use_current_time;
        self.still_time_secs = state.export_still_time_secs.max(0.0);
        self.still_time_input = format_timestamp(self.still_time_secs, true);
        self.still_time_valid = true;
        self.export_include_video = state.export_include_video;
        self.export_audio_only_ext = state.export_audio_only_ext;
        self.export_codec = state.export_codec;
        self.export_quality = state.export_quality;
        self.export_advanced = state.export_advanced;
        self.anim_format = state.export_anim_format;
        self.anim_quality = state.export_anim_quality;
        self.anim_advanced = state.export_anim_advanced;
        self.export_resolution = state.export_resolution;
        self.export_aspect_ratio = state.export_aspect_ratio;
        self.export_custom_aspect_input = state.export_custom_aspect_input;
        self.export_aspect_fit = state.export_aspect_fit;
        self.export_custom_w_input = state.export_custom_w;
        self.export_custom_h_input = state.export_custom_h;
        self.export_speed_input = state.export_speed_input;
        self.export_web_optimize = state.export_web_optimize;
        self.export_target_mb_input = state.export_target_mb_input;
        self.export_allow_resize = state.export_allow_resize;

        for ci in state.combine_items {
            if !ci.path.is_file() {
                continue;
            }
            if let Ok(mut item) = CombineItem::load_from_path(ci.id, ci.path) {
                item.enabled = ci.enabled;
                item.flip_h = ci.flip_h;
                item.flip_v = ci.flip_v;
                item.mirror = ci.mirror;
                item.manual_speed = ci.manual_speed;
                item.pos_x = ci.pos_x;
                item.pos_y = ci.pos_y;
                item.scale = ci.scale;
                item.rotation_deg = ci.rotation_deg;
                item.opacity = ci.opacity;
                self.combine_next_id = self.combine_next_id.max(ci.id + 1);
                self.combine_items.push(item);
            }
        }
        self.combine_layout = state.combine_layout;
        self.combine_layout_opts = state.combine_layout_opts;
        self.combine_sync_mode = state.combine_sync_mode;
        self.combine_gap_px = state.combine_gap_px;
        self.combine_transparent_bg = state.combine_transparent_bg;
        self.combine_bg_color = state.combine_bg_color;
        self.combine_last_render_key = 0;

        self.refresh_selected_audio_inputs(true);
        self.refresh_selected_overlay_time_inputs(true);
        self.sync_source_audio_to_player(ctx);
        self.sync_external_audios_to_player(ctx);
        self.caption_preview_key = None;
        self.last_autosave_hash = self.autosave_fingerprint();

        if is_autosave {
            if !self.segments.is_empty() || !self.combine_items.is_empty() {
                let extra = if missing_files > 0 {
                    format!(" ({missing_files} missing file(s) skipped)")
                } else {
                    String::new()
                };
                self.banner = BannerState::Success(format!(
                    "Restored previous session automatically{extra}"
                ));
            }
        } else {
            let extra = if missing_files > 0 {
                format!(" ({missing_files} missing file(s) skipped)")
            } else {
                String::new()
            };
            self.banner = BannerState::Success(format!("Loaded project cleanly{extra}"));
        }
    }

    pub(in crate::app) fn open_project_save_dialog(&mut self, ctx: &egui::Context) {
        if self.project_save_dialog_rx.is_some() {
            return;
        }
        let default_name = self
            .last_project_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "project.clipatron.json".to_string());
        let initial_dir = self
            .last_project_path
            .as_ref()
            .and_then(|p| p.parent().map(PathBuf::from))
            .or_else(|| self.global_output_dir.clone());
        self.project_save_dialog_rx = Some(run_file_dialog(ctx, move || {
            let mut d = rfd::FileDialog::new()
                .set_title("Save CLIPATRON9000 Project")
                .set_file_name(&default_name)
                .add_filter("CLIPATRON Project (*.clipatron.json)", &["json"]);
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    d = d.set_directory(dir);
                }
            }
            d.save_file()
        }));
    }

    pub(in crate::app) fn open_project_load_dialog(&mut self, ctx: &egui::Context) {
        if self.project_load_dialog_rx.is_some() {
            return;
        }
        let initial_dir = self
            .last_project_path
            .as_ref()
            .and_then(|p| p.parent().map(PathBuf::from))
            .or_else(|| self.global_output_dir.clone());
        self.project_load_dialog_rx = Some(run_file_dialog(ctx, move || {
            let mut d = rfd::FileDialog::new()
                .set_title("Load CLIPATRON9000 Project")
                .add_filter("CLIPATRON Project (*.clipatron.json)", &["json"]);
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    d = d.set_directory(dir);
                }
            }
            d.pick_file()
        }));
    }

    pub(in crate::app) fn reset_new_project(&mut self) {
        // Clip Editor state
        self.player.unload();
        self.segments.clear();
        self.selected_segment_idx = 0;
        self.source_input.clear();
        self.trim_start_secs = 0.0;
        self.trim_end_secs = 0.0;
        self.trim_start_input = "00:00.00".to_string();
        self.trim_end_input = "00:00.00".to_string();
        self.trim_start_valid = true;
        self.trim_end_valid = true;
        self.timeline_zoom = 1.0;
        self.timeline_view_start = 0.0;
        self.timeline_markers.clear();
        self.timeline_groups.clear();
        self.group_selection.clear();
        self.group_mode = false;
        self.timeline_drag = None;
        self.timeline_paint_target = None;
        self.source_audio = SourceAudioSettings::default();
        self.selected_mute_region_id = None;
        self.speed_regions.clear();
        self.selected_speed_region_id = None;
        self.audio_effect_regions.clear();
        self.selected_audio_effect_id = None;
        self.external_audios.clear();
        self.selected_audio_id = None;
        self.mute_video_audio = false;
        self.overlays.clear();
        self.overlay_textures.clear();
        self.overlay_fx_keys.clear();
        self.selected_overlay_id = None;
        self.item_timeline_target = None;
        self.effects.clear();
        self.selected_effect_id = None;
        self.phonk_beat_envelope_key = 0;
        self.phonk_beat_envelope = None;
        self.phonk_beat_rx = None;
        self.phonk_beat_editor_effect_id = None;
        self.phonk_beat_editor_dragging_idx = None;
        self.phonk_beat_editor_zoom = 1.0;
        self.phonk_beat_editor_view_start = 0.0;
        self.pending_drop_media = None;
        self.fx_preview_texture = None;
        self.fx_preview_key = None;
        self.viewport_zone_select_effect_id = None;
        self.viewport_zone_drag_start = None;
        self.viewport_focus_pick_effect_id = None;
        self.caption = CaptionConfig::default();
        self.caption_preview_key = None;
        self.caption_banner_texture = None;
        self.caption_poster_texture = None;
        self.caption_poster_layout = None;
        self.caption_preview_texture = None;
        self.caption_floating_boxes.clear();
        self.selected_free_text_id = 0;
        self.export_speed_input = "1.0".to_string();
        self.output_fps = None;
        self.export_include_video = true;
        self.apply_export_defaults_to_session();

        // Batch Editor state
        self.batch_root_input.clear();
        self.batch_search.clear();
        self.batch_items.clear();
        self.batch_inspected_id = None;
        self.batch_preview_item_id = None;
        self.batch_preview_rx = None;
        self.batch_preview_data = None;
        self.batch_frame_manager_item_id = None;
        if let Some(loader) = self.batch_grid_loader.take() {
            loader.cancel();
        }
        self.batch_grid_thumbs.clear();
        self.batch_lightbox = None;
        self.batch_last_toggle_idx = None;
        self.batch_caption_preview_texture = None;
        self.batch_caption_preview_key = None;
        self.batch_selected_overlay_id = None;
        self.batch_edit_per_item = false;

        // Combine Mode state
        self.combine_items.clear();
        self.combine_selected_id = None;
        self.combine_preview_tex = None;
        self.combine_last_render_key = 0;
        self.combine_playing = false;
        self.combine_output_name.clear();

        // Project, Undo/Redo, Clipboard, Autosave
        self.last_project_path = None;
        self.clipboard = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.last_committed_snapshot = None;
        self.autosave_pending_restore = false;
        self.exported_since_last_edit = false;
        clear_autosave();
        let _ = std::fs::remove_file(last_autosave_file_path());
        self.last_autosave_hash = self.autosave_fingerprint();
        self.banner = BannerState::Success("Started a fresh project (cleared all modes & markers).".to_string());
    }

    pub(in crate::app) fn maybe_autosave(&mut self) {
        let has_work = !self.segments.is_empty()
            || !self.overlays.is_empty()
            || !self.external_audios.is_empty()
            || !self.combine_items.is_empty()
            || self.caption.is_active();
        if !has_work {
            return;
        }
        let ed_fp = self.editor_state_fingerprint();
        if self.exported_since_last_edit && ed_fp != self.last_exported_hash {
            self.exported_since_last_edit = false;
        }
        let fp = self.autosave_fingerprint();
        if fp != self.last_autosave_hash
            && self.last_autosave_time.elapsed().as_secs_f32() >= 3.0
            && !self.autosave_in_flight.swap(true, AtomicOrdering::AcqRel)
        {
            let state = self.build_project_state();
            let write_active = !self.exported_since_last_edit;
            let in_flight = Arc::clone(&self.autosave_in_flight);
            self.last_autosave_hash = fp;
            self.last_autosave_time = Instant::now();
            // Serialize JSON and write atomically off the UI thread so editing never stutters.
            thread::spawn(move || {
                let _ = save_project_to_path(&last_autosave_file_path(), &state);
                if write_active {
                    let _ = save_project_to_path(&autosave_file_path(), &state);
                }
                in_flight.store(false, AtomicOrdering::Release);
            });
        }
    }
}
