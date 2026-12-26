use super::*;

impl ClipatronApp {
    pub(in crate::app) fn refresh_phonk_beat_envelope(&mut self, ctx: &egui::Context) {
        if let Some((key, rx)) = &self.phonk_beat_rx {
            match rx.try_recv() {
                Ok(env) => {
                    self.phonk_beat_envelope_key = *key;
                    self.phonk_beat_envelope = Some(std::sync::Arc::new(env));
                    self.phonk_beat_rx = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.phonk_beat_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        let needs_beats = self.phonk_beat_editor_effect_id.is_some()
            || self.effects.iter().any(|f| {
                f.enabled
                    && f.kind == EffectKind::Phonk
                    && f.effective_phonk_pulse_mode() == PhonkPulseMode::AudioBeatSync
            })
            || self.overlays.iter().any(|ov| {
                ov.enabled
                    && ov.item_effects.iter().any(|f| {
                        f.enabled
                            && f.kind == EffectKind::Phonk
                            && f.effective_phonk_pulse_mode() == PhonkPulseMode::AudioBeatSync
                    })
            });
        if !needs_beats || !self.player.has_media() {
            return;
        }

        let total_dur = self.player.duration_secs().max(0.1);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.mute_video_audio.hash(&mut h);
        (self.source_audio.volume.to_bits()).hash(&mut h);
        ((self.trim_start_secs * 100.0).round() as i64).hash(&mut h);
        ((self.trim_end_secs * 100.0).round() as i64).hash(&mut h);
        ((total_dur * 100.0).round() as i64).hash(&mut h);
        for seg in &self.segments {
            seg.media.path.hash(&mut h);
            seg.audio_track.hash(&mut h);
            ((seg.trim_start_secs * 100.0).round() as i64).hash(&mut h);
            seg.trim_end_secs
                .map(|v| (v * 100.0).round() as i64)
                .hash(&mut h);
            ((seg.effective_speed() * 1000.0).round() as i64).hash(&mut h);
        }
        for ext in &self.external_audios {
            ext.enabled.hash(&mut h);
            ext.path.hash(&mut h);
            ext.loop_audio.hash(&mut h);
            (ext.volume.to_bits()).hash(&mut h);
            ((ext.offset_secs * 100.0).round() as i64).hash(&mut h);
            ext.source_end_secs
                .map(|v| (v * 100.0).round() as i64)
                .hash(&mut h);
            ext.play_at_secs
                .map(|v| (v * 100.0).round() as i64)
                .hash(&mut h);
            ext.end_at_secs
                .map(|v| (v * 100.0).round() as i64)
                .hash(&mut h);
            ((ext.playback_speed * 1000.0).round() as i64).hash(&mut h);
        }
        for ov in &self.overlays {
            if ov.is_video && ov.has_audio {
                ov.enabled.hash(&mut h);
                ov.audio_enabled.hash(&mut h);
                ov.path.hash(&mut h);
                (ov.audio_volume.to_bits()).hash(&mut h);
            }
        }
        let key = h.finish();

        if self.phonk_beat_envelope_key == key && self.phonk_beat_envelope.is_some() {
            return;
        }
        if self.phonk_beat_rx.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }

        let sources = collect_timeline_beat_sources(
            &self.segments,
            &self.external_audios,
            &self.overlays,
            self.images_enabled,
            self.mute_video_audio,
            self.source_audio.volume,
            self.trim_start_secs,
            self.trim_end_secs,
            total_dur,
        );
        let (tx, rx) = mpsc::channel();
        let ctx_clone = ctx.clone();
        self.phonk_beat_rx = Some((key, rx));
        std::thread::spawn(move || {
            let env = analyze_timeline_beat_envelope(&sources, total_dur);
            let _ = tx.send(env);
            ctx_clone.request_repaint();
        });
    }

    pub(in crate::app) fn refresh_caption_preview(&mut self, ctx: &egui::Context) {
        if !self.caption.is_active() {
            self.caption_preview_key = None;
            self.caption_banner_texture = None;
            self.caption_poster_texture = None;
            self.caption_poster_layout = None;
            self.caption_preview_texture = None;
            self.caption_preview_mode = CaptionMode::Off;
            self.caption_floating_boxes.clear();
            return;
        }

        let (vw, vh) = if let Some(tex) = self.player.texture() {
            let s = tex.size();
            (s[0] as u32, s[1] as u32)
        } else if let Some(info) = self.player.media_info() {
            crate::player::compute_preview_size(info.width, info.height)
        } else {
            (640, 360)
        };

        let cur_time = if self.scrubbing {
            self.scrub_value
        } else {
            self.player.position_secs()
        };
        let global_post_fx = evaluate_effects_preview_with_beats(
            &self.effects,
            cur_time,
            self.phonk_beat_envelope.as_deref(),
        )
        .post_composite_subset();
        let global_post_hash = if global_post_fx.has_pixel_fx() {
            global_post_fx.pixel_fx_hash()
        } else {
            0u64
        };
        let mut kh = std::collections::hash_map::DefaultHasher::new();
        self.caption
            .render_key_at(vw, vh, Some(cur_time), self.trim_end_secs)
            .hash(&mut kh);
        global_post_hash.hash(&mut kh);
        let key = kh.finish();
        if self.caption_preview_key == Some(key) {
            return;
        }

        let font = self.font_catalog.resolve_font(&self.caption.font);
        if let Some(rendered) = render_caption_preview_at(
            &self.caption,
            &font,
            vw,
            vh,
            Some(cur_time),
            self.trim_end_secs,
        ) {
            if let Some(banner) = rendered.banner {
                let w = banner.width() as usize;
                let h = banner.height() as usize;
                let img = ColorImage::from_rgba_unmultiplied([w, h], banner.as_raw());
                match &mut self.caption_banner_texture {
                    Some(tex) => tex.set(img, TextureOptions::LINEAR),
                    None => {
                        self.caption_banner_texture = Some(ctx.load_texture(
                            "live_caption_banner_preview",
                            img,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
            } else {
                self.caption_banner_texture = None;
            }

            if let Some(poster) = rendered.poster {
                let pw = poster.image.width();
                let ph = poster.image.height();
                self.caption_poster_layout =
                    Some((pw, ph, poster.vid_x, poster.vid_y, poster.vid_w, poster.vid_h));
                let mut raw = poster.image.as_raw().clone();
                if global_post_fx.has_pixel_fx() {
                    let processed =
                        apply_pixel_effects_preview(&raw, pw as usize, ph as usize, &global_post_fx);
                    if processed.len() == raw.len() {
                        raw = processed;
                    }
                }
                let img = ColorImage::from_rgba_unmultiplied([pw as usize, ph as usize], &raw);
                match &mut self.caption_poster_texture {
                    Some(tex) => tex.set(img, TextureOptions::LINEAR),
                    None => {
                        self.caption_poster_texture = Some(ctx.load_texture(
                            "live_caption_poster_preview",
                            img,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
            } else {
                self.caption_poster_texture = None;
                self.caption_poster_layout = None;
            }

            if let Some(on_vid) = rendered.on_video {
                let w = on_vid.width() as usize;
                let h = on_vid.height() as usize;
                let mut raw = on_vid.as_raw().clone();
                if global_post_fx.has_pixel_fx() {
                    let processed = apply_pixel_effects_preview(&raw, w, h, &global_post_fx);
                    if processed.len() == raw.len() {
                        let preserve_blurred_alpha =
                            global_post_fx.blur_radius > 0 || global_post_fx.pixelate_block > 0;
                        for i in (0..raw.len()).step_by(4) {
                            if preserve_blurred_alpha {
                                raw[i] = processed[i];
                                raw[i + 1] = processed[i + 1];
                                raw[i + 2] = processed[i + 2];
                                raw[i + 3] = processed[i + 3];
                            } else if raw[i + 3] > 0 {
                                raw[i] = processed[i];
                                raw[i + 1] = processed[i + 1];
                                raw[i + 2] = processed[i + 2];
                            }
                        }
                    }
                }
                let img = ColorImage::from_rgba_unmultiplied([w, h], &raw);
                match &mut self.caption_preview_texture {
                    Some(tex) => tex.set(img, TextureOptions::LINEAR),
                    None => {
                        self.caption_preview_texture = Some(ctx.load_texture(
                            "live_caption_preview",
                            img,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
            } else {
                self.caption_preview_texture = None;
            }

            self.caption_preview_mode = if self.caption_preview_texture.is_some() {
                CaptionMode::OnContent
            } else if self.caption_banner_texture.is_some() {
                CaptionMode::AboveContent
            } else {
                CaptionMode::Off
            };
            self.caption_floating_boxes = rendered.floating_boxes;
            self.caption_preview_key = Some(key);
        } else {
            self.caption_banner_texture = None;
            self.caption_poster_texture = None;
            self.caption_poster_layout = None;
            self.caption_preview_texture = None;
            self.caption_preview_mode = CaptionMode::Off;
            self.caption_floating_boxes.clear();
            self.caption_preview_key = Some(key);
        }
    }

    pub(in crate::app) fn poll_background_tasks(&mut self, ctx: &egui::Context) {
        // Poll custom font picker
        if let Some(rx) = &self.font_dialog_rx {
            match rx.try_recv() {
                Ok(Some(path)) => {
                    self.font_dialog_rx = None;
                    let name = path
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "Custom Font".to_string());
                    let choice = FontChoice::System { name, path };
                    if self.app_mode == AppMode::BatchCrawler && self.batch_edit_per_item {
                        if let Some(sel_id) = self.batch_inspected_id {
                            let default_cap = self.caption.clone();
                            if let Some(item) = self.batch_items.iter_mut().find(|i| i.id == sel_id) {
                                let cap = item.custom_caption.get_or_insert(default_cap);
                                cap.font = choice;
                                self.batch_caption_preview_key = None;
                            }
                        }
                    } else {
                        self.caption.font = choice.clone();
                        if self.caption.is_above_enabled() {
                            self.caption.above_block_style.font = Some(choice.clone());
                        }
                        if self.caption.is_top_bottom_enabled() {
                            self.caption.top_bottom_block_style.font = Some(choice.clone());
                        }
                        if self.caption.is_free_enabled() {
                            if self.selected_free_text_id == 0 {
                                self.caption.free_primary_block_style.font = Some(choice.clone());
                            } else if let Some(it) = self
                                .caption
                                .extra_free_texts
                                .iter_mut()
                                .find(|i| i.id == self.selected_free_text_id)
                            {
                                it.block_style.font = Some(choice.clone());
                            }
                        }
                        self.caption_preview_key = None;
                        self.batch_caption_preview_key = None;
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.font_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll external audio picker
        if let Some(rx) = &self.audio_dialog_rx {
            match rx.try_recv() {
                Ok(Some(paths)) => {
                    self.audio_dialog_rx = None;
                    if !paths.is_empty() {
                        self.add_external_audio_paths(paths, ctx);
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.audio_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll multi-clip append picker
        if let Some(rx) = &self.add_clips_dialog_rx {
            match rx.try_recv() {
                Ok(Some(paths)) => {
                    self.add_clips_dialog_rx = None;
                    if !paths.is_empty() {
                        self.append_local_clip_paths(paths, ctx);
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.add_clips_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll insert-clip-at-playhead picker
        if let Some(rx) = &self.insert_clips_dialog_rx {
            match rx.try_recv() {
                Ok(Some(paths)) => {
                    self.insert_clips_dialog_rx = None;
                    if !paths.is_empty() {
                        self.insert_local_clip_paths_at_playhead(paths, ctx);
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.insert_clips_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll image overlay picker (supports multi-select)
        if let Some(rx) = &self.image_dialog_rx {
            match rx.try_recv() {
                Ok(Some(paths)) => {
                    self.image_dialog_rx = None;
                    if !paths.is_empty() {
                        self.add_image_overlay_paths(paths, ctx);
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.image_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll global output directory picker
        if let Some(rx) = &self.global_output_dir_dialog_rx {
            match rx.try_recv() {
                Ok(Some(dir)) => {
                    self.global_output_dir_dialog_rx = None;
                    self.apply_global_output_dir(Some(dir.clone()));
                    self.banner = BannerState::Success(format!(
                        "Global output directory set to {}",
                        dir.display()
                    ));
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.global_output_dir_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll combine mode file picker (multi-select)
        if let Some(rx) = &self.combine_dialog_rx {
            match rx.try_recv() {
                Ok(Some(paths)) => {
                    self.combine_dialog_rx = None;
                    if !paths.is_empty() {
                        self.add_combine_paths(paths);
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.combine_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll combine mode save dialog
        if let Some(rx) = &self.combine_save_dialog_rx {
            match rx.try_recv() {
                Ok(Some(path)) => {
                    self.combine_save_dialog_rx = None;
                    self.begin_combine_export_to_path(path, ctx);
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.combine_save_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll explicit Project Save / Load file dialogs
        if let Some(rx) = &self.project_save_dialog_rx {
            match rx.try_recv() {
                Ok(Some(mut path)) => {
                    self.project_save_dialog_rx = None;
                    if path.extension().is_none() {
                        path.set_extension("clipatron.json");
                    }
                    let state = self.build_project_state();
                    match save_project_to_path(&path, &state) {
                        Ok(()) => {
                            self.last_project_path = Some(path.clone());
                            self.banner = BannerState::Success(format!(
                                "Saved project → {}",
                                path.display()
                            ));
                        }
                        Err(e) => self.banner = BannerState::Error(e),
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.project_save_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.project_load_dialog_rx {
            match rx.try_recv() {
                Ok(Some(path)) => {
                    self.project_load_dialog_rx = None;
                    match load_project_from_path(&path) {
                        Ok(state) => {
                            self.last_project_path = Some(path.clone());
                            self.apply_project_state(state, ctx, false);
                        }
                        Err(e) => self.banner = BannerState::Error(e),
                    }
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.project_load_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll batch root folder picker
        if let Some(rx) = &self.batch_root_dialog_rx {
            match rx.try_recv() {
                Ok(Some(dir)) => {
                    self.batch_root_dialog_rx = None;
                    self.last_browse_dir = Some(dir.clone());
                    self.batch_root_input = dir.display().to_string();
                    self.trigger_batch_scan();
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.batch_root_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll batch output folder picker
        if let Some(rx) = &self.batch_out_dialog_rx {
            match rx.try_recv() {
                Ok(Some(dir)) => {
                    self.batch_out_dialog_rx = None;
                    self.last_export_dir = Some(dir.clone());
                    self.batch_output_dir_input = dir.display().to_string();
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.batch_out_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll open file picker
        if let Some(rx) = &self.file_dialog_rx {
            match rx.try_recv() {
                Ok(Some(path)) => {
                    self.file_dialog_rx = None;
                    if let Some(parent) = path.parent() {
                        self.last_browse_dir = Some(parent.to_path_buf());
                    }
                    let path_str = path.display().to_string();
                    self.source_input = path_str.clone();
                    self.trigger_load(path_str, ctx);
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.file_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll export save dialog
        if let Some(rx) = &self.save_dialog_rx {
            match rx.try_recv() {
                Ok(Some(path)) => {
                    self.save_dialog_rx = None;
                    self.begin_export_to_path(path, ctx);
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.save_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll active video loader
        let mut finish_load = false;
        let mut loaded_media = None;
        let mut failed_msg = None;
        let mut was_cancelled = false;

        if let Some(handle) = &self.active_load {
            loop {
                match handle.try_recv() {
                    Ok(LoadEvent::Status(msg)) => {
                        let current_prog = match &self.banner {
                            BannerState::Loading { progress, .. } => *progress,
                            _ => None,
                        };
                        self.banner = BannerState::Loading {
                            message: msg,
                            progress: current_prog,
                        };
                    }
                    Ok(LoadEvent::Progress(prog)) => {
                        let current_msg = match &self.banner {
                            BannerState::Loading { message, .. } => message.clone(),
                            _ => "Loading...".to_string(),
                        };
                        self.banner = BannerState::Loading {
                            message: current_msg,
                            progress: prog,
                        };
                    }
                    Ok(LoadEvent::Loaded(info)) => {
                        loaded_media = Some(info);
                        finish_load = true;
                        break;
                    }
                    Ok(LoadEvent::Failed(err)) => {
                        failed_msg = Some(err);
                        finish_load = true;
                        break;
                    }
                    Ok(LoadEvent::Cancelled) => {
                        was_cancelled = true;
                        finish_load = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        finish_load = true;
                        break;
                    }
                }
            }
        }

        if finish_load {
            self.active_load = None;
        }

        if let Some(info) = loaded_media {
            self.banner = BannerState::Hidden;
            let append = self.append_mode_load && !self.segments.is_empty();
            self.append_mode_load = false;
            if append {
                self.append_media_segment(info, ctx);
            } else {
                let id = self.next_segment_id;
                self.next_segment_id += 1;
                let seg = ClipSegment::from_media(id, info);
                let duration = seg.duration_secs();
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
                self.set_trim_end(duration);
                self.sync_external_audios_to_player(ctx);
                self.update_window_title_for_sequence(ctx);
            }
        } else if let Some(err) = failed_msg {
            self.append_mode_load = false;
            self.banner = BannerState::Error(err);
        } else if was_cancelled {
            self.append_mode_load = false;
            self.banner = BannerState::Hidden;
        }

        // Poll active video export
        let mut finish_export = false;
        let mut export_done: Option<(PathBuf, u64)> = None;
        let mut export_err: Option<String> = None;

        if let Some(handle) = &self.active_export {
            loop {
                match handle.try_recv() {
                    Ok(ExportEvent::Status(msg)) => {
                        let prev_p = self.export_status.as_ref().map(|s| s.progress).unwrap_or(0.0);
                        self.export_status = Some(ExportStatus {
                            message: msg,
                            progress: prev_p,
                        });
                    }
                    Ok(ExportEvent::Progress(p)) => {
                        let prev_msg = self
                            .export_status
                            .as_ref()
                            .map(|s| s.message.clone())
                            .unwrap_or_else(|| "Encoding...".to_string());
                        self.export_status = Some(ExportStatus {
                            message: prev_msg,
                            progress: p,
                        });
                    }
                    Ok(ExportEvent::Finished { path, size_bytes }) => {
                        export_done = Some((path, size_bytes));
                        finish_export = true;
                        break;
                    }
                    Ok(ExportEvent::Failed(err)) => {
                        export_err = Some(err);
                        finish_export = true;
                        break;
                    }
                    Ok(ExportEvent::Cancelled) => {
                        finish_export = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        finish_export = true;
                        break;
                    }
                }
            }
        }

        if finish_export {
            self.active_export = None;
            self.export_status = None;
        }
        if let Some((path, size_bytes)) = export_done {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string());
            self.exported_since_last_edit = true;
        self.last_exported_hash = self.editor_state_fingerprint();
        self.banner = BannerState::Success(format!(
                "Exported {} ({})  →  {}",
                name,
                format_file_size(size_bytes),
                path.display()
            ));
        } else if let Some(err) = export_err {
            self.banner = BannerState::Error(format!("Export failed: {err}"));
        }

        if let Some(err) = self.player.take_error() {
            self.banner = BannerState::Error(err);
        }

        // Poll async batch item preview loader (Video / AnimatedImage / ImageSequence)
        if let Some(rx) = &self.batch_preview_rx {
            match rx.try_recv() {
                Ok(res) => {
                    self.batch_preview_rx = None;
                    if self.batch_inspected_id == Some(res.item_id) {
                        let thumbs: Vec<LoadedPreviewThumb> = res
                            .thumbs
                            .into_iter()
                            .enumerate()
                            .map(|(i, raw)| {
                                let color_img = ColorImage::from_rgba_unmultiplied(
                                    [raw.width, raw.height],
                                    &raw.rgba,
                                );
                                let tex = ctx.load_texture(
                                    format!("batch_prev_{}_{i}", res.item_id),
                                    color_img,
                                    TextureOptions::LINEAR,
                                );
                                LoadedPreviewThumb {
                                    label: raw.label,
                                    subtitle: raw.subtitle,
                                    frame_index: raw.frame_index,
                                    texture: tex,
                                }
                            })
                            .collect();
                        self.batch_preview_data = Some(LoadedBatchPreview {
                            item_id: res.item_id,
                            width: res.width,
                            height: res.height,
                            duration_secs: res.duration_secs,
                            fps: res.fps,
                            format_desc: res.format_desc,
                            frame_count: res.frame_count,
                            trim_bounds: res.trim_bounds,
                            thumbs,
                            error: res.error,
                        });
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.batch_preview_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll progressive thumbnails for the Sequence Frame Manager modal
        let mut grid_done = false;
        if let Some(loader) = &self.batch_grid_loader {
            let item_id = loader.item_id;
            for _ in 0..16 {
                match loader.receiver.try_recv() {
                    Ok((idx, w, h, rgba)) => {
                        if self.batch_frame_manager_item_id == Some(item_id) {
                            let color_img = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                            let tex = ctx.load_texture(
                                format!("batch_grid_{item_id}_{idx}"),
                                color_img,
                                TextureOptions::LINEAR,
                            );
                            self.batch_grid_thumbs.insert(idx, tex);
                        }
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        grid_done = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }
        }
        if grid_done {
            self.batch_grid_loader = None;
        }

        // Poll active batch export runner
        let mut batch_finished: Option<(usize, usize, bool)> = None;
        let mut batch_events: Vec<BatchEvent> = Vec::new();
        if let Some(handle) = &self.active_batch {
            loop {
                match handle.try_recv() {
                    Ok(ev) => batch_events.push(ev),
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        batch_finished = Some((0, 0, true));
                        break;
                    }
                }
            }
        }
        for ev in batch_events {
            match ev {
                BatchEvent::ItemStarted {
                    id,
                    index,
                    total,
                    label,
                } => {
                    self.batch_progress = Some(BatchRunProgress {
                        current_index: index,
                        total,
                        current_label: label,
                        current_item_progress: 0.0,
                        current_item_msg: "Starting...".to_string(),
                    });
                    if let Some(item) = self.batch_items.iter_mut().find(|i| i.id == id) {
                        item.status = BatchItemStatus::Running {
                            progress: 0.0,
                            message: "Starting...".to_string(),
                        };
                    }
                }
                BatchEvent::ItemProgress {
                    id,
                    progress,
                    message,
                } => {
                    if let Some(p) = &mut self.batch_progress {
                        if progress > 0.0 {
                            p.current_item_progress = progress;
                        }
                        p.current_item_msg = message.clone();
                    }
                    if let Some(item) = self.batch_items.iter_mut().find(|i| i.id == id) {
                        let next_p = match &item.status {
                            BatchItemStatus::Running { progress: prev, .. } if progress <= 0.0 => {
                                *prev
                            }
                            _ => progress,
                        };
                        item.status = BatchItemStatus::Running {
                            progress: next_p,
                            message,
                        };
                    }
                }
                BatchEvent::ItemFinished {
                    id,
                    output_path,
                    size_bytes,
                } => {
                    if let Some(item) = self.batch_items.iter_mut().find(|i| i.id == id) {
                        item.status = BatchItemStatus::Done {
                            output_path,
                            size_bytes,
                        };
                    }
                }
                BatchEvent::ItemFailed { id, error } => {
                    if let Some(item) = self.batch_items.iter_mut().find(|i| i.id == id) {
                        item.status = BatchItemStatus::Failed(error);
                    }
                }
                BatchEvent::AllDone {
                    succeeded,
                    failed,
                    cancelled,
                } => {
                    batch_finished = Some((succeeded, failed, cancelled));
                }
            }
        }
        if let Some((succeeded, failed, cancelled)) = batch_finished {
            self.active_batch = None;
            self.batch_progress = None;
            if cancelled {
                for item in &mut self.batch_items {
                    if matches!(
                        item.status,
                        BatchItemStatus::Queued | BatchItemStatus::Running { .. }
                    ) {
                        item.status = BatchItemStatus::Cancelled;
                    }
                }
                self.banner = BannerState::Error(format!(
                    "Batch cancelled ({succeeded} exported, {failed} failed)."
                ));
            } else if failed > 0 {
                self.banner = BannerState::Error(format!(
                    "Batch finished: {succeeded} exported, {failed} failed (click failed items for details)."
                ));
            } else {
                self.banner = BannerState::Success(format!(
                    "Batch complete: exported {succeeded} {} file(s)!",
                    self.anim_format.short_name()
                ));
            }
        }
    }

    pub(in crate::app) fn handle_shortcuts_and_drops(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            let paths: Vec<PathBuf> = dropped.into_iter().filter_map(|f| f.path).collect();
            if !paths.is_empty() {
                if paths.len() == 1 && paths[0].is_dir() {
                    if self.player.is_playing() {
                        self.player.pause();
                    }
                    self.pending_drop_media = None;
                    self.app_mode = AppMode::BatchCrawler;
                    self.batch_root_input = paths[0].display().to_string();
                    self.trigger_batch_scan();
                    return;
                }
                if self.app_mode == AppMode::BatchCrawler {
                    if let Some(parent) = paths[0].parent() {
                        self.batch_root_input = parent.display().to_string();
                        self.trigger_batch_scan();
                    }
                    return;
                }
                if self.app_mode == AppMode::Combine {
                    let files: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
                    if !files.is_empty() {
                        self.add_combine_paths(files);
                    }
                    return;
                }
                let has_loaded_source = self.player.has_media()
                    || !self.segments.is_empty()
                    || self.active_load.is_some();
                let file_paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
                if has_loaded_source {
                    let (media_files, audio_files) = classify_add_clip_drop(&file_paths);
                    if !media_files.is_empty() {
                        // Open the dedicated 3-box Drop Action popup so the user can choose
                        // Overlay, + Add Clip, or Insert Clip with reliable click/hover feedback.
                        self.pending_drop_media = Some(PendingDropMedia {
                            media_files,
                            audio_files,
                        });
                    } else if !audio_files.is_empty() {
                        self.add_external_audio_paths(audio_files, ctx);
                    } else if !file_paths.is_empty() {
                        self.banner = BannerState::Error(
                            "Unsupported dropped file type. Use Browse in the Source bar to replace the source clip.".to_string(),
                        );
                    }
                } else {
                    match classify_single_clip_drop(false, &file_paths) {
                        SingleClipDropAction::LoadInitialSource(first) => {
                            let path_str = first.display().to_string();
                            self.source_input = path_str.clone();
                            self.trigger_load(path_str, ctx);
                        }
                        SingleClipDropAction::AddMedia { overlays, audios } => {
                            if !overlays.is_empty() {
                                self.add_image_overlay_paths(overlays, ctx);
                            }
                            if !audios.is_empty() {
                                self.add_external_audio_paths(audios, ctx);
                            }
                        }
                        SingleClipDropAction::Unsupported => {}
                    }
                }
            }
        }

        let open_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O));
        if open_pressed {
            match self.app_mode {
                AppMode::SingleClip => self.open_file_picker(ctx),
                AppMode::BatchCrawler => self.open_batch_root_picker(ctx),
                AppMode::Combine => self.open_combine_file_picker(ctx),
            }
        }

        let focus_bar = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::L));
        if focus_bar {
            self.focus_source_next_frame = true;
        }

        if self.app_mode != AppMode::SingleClip {
            return;
        }

        // Undo / Redo (Ctrl+Z / Ctrl+Y / Ctrl+Shift+Z) and Copy / Paste (Ctrl+C / Ctrl+V)
        if !ctx.wants_keyboard_input() && !self.is_exporting() {
            let redo_pressed = ctx.input_mut(|i| {
                i.consume_key(Modifiers::COMMAND, Key::Y)
                    || i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
            });
            let undo_pressed =
                !redo_pressed && ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
            if undo_pressed {
                self.perform_undo(ctx);
            } else if redo_pressed {
                self.perform_redo(ctx);
            }

            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::C)) {
                self.copy_selected_or_hovered_item();
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::V)) {
                self.paste_clipboard_item(ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
                if let Some(p) = self.last_project_path.clone() {
                    let state = self.build_project_state();
                    match save_project_to_path(&p, &state) {
                        Ok(()) => {
                            self.banner =
                                BannerState::Success(format!("Saved project → {}", p.display()));
                        }
                        Err(e) => self.banner = BannerState::Error(e),
                    }
                } else {
                    self.open_project_save_dialog(ctx);
                }
            }
        }

        // Remove hovered timeline item or selected image/text overlay with Backspace or Delete (when not typing)
        if !ctx.wants_keyboard_input() && !self.is_exporting() {
            let can_del_hover = self.hovered_timeline_item.is_some();
            let can_del_overlay = self.selected_overlay_id.is_some();
            let can_del_free_text = self.caption.is_free_enabled()
                && self.selected_free_text_id != FREE_TEXT_NONE
                && (self.selected_free_text_id > 0
                    || !self.caption.free_text.is_empty()
                    || self.caption.free_primary_timed
                    || self.caption.free_primary_start_secs.is_some()
                    || self.caption.free_primary_end_secs.is_some()
                    || self.caption.has_free_primary_motion());
            let can_del_text_tab = self.side_tab == SideTab::Text
                && (!self.caption.top_text.is_empty()
                    || !self.caption.bottom_text.is_empty()
                    || !self.caption.caption_text.is_empty()
                    || (self.caption.is_top_bottom_enabled()
                        && (self.caption.top_bottom_timed
                            || self.caption.top_bottom_start_secs.is_some()
                            || self.caption.top_bottom_end_secs.is_some())));
            if can_del_hover || can_del_overlay || can_del_free_text || can_del_text_tab {
                let del_pressed = ctx.input_mut(|i| {
                    i.consume_key(Modifiers::NONE, Key::Backspace)
                        || i.consume_key(Modifiers::NONE, Key::Delete)
                });
                if del_pressed {
                    if let Some(hovered) = self.hovered_timeline_item {
                        self.delete_hovered_timeline_item(hovered, ctx);
                    } else if can_del_free_text && self.side_tab == SideTab::Text {
                        self.push_undo_now();
                        if self.selected_free_text_id > 0 {
                            let tid = self.selected_free_text_id;
                            let gm = TimelineGroupMember::TimedText(TimedTextTarget::ExtraFree(tid));
                            self.group_selection.remove(&gm);
                            self.timeline_groups.remove(&gm);
                            self.caption.delete_extra_free(tid);
                            self.selected_free_text_id = FREE_TEXT_NONE;
                        } else {
                            let gm = TimelineGroupMember::TimedText(TimedTextTarget::FreePrimary);
                            self.group_selection.remove(&gm);
                            self.timeline_groups.remove(&gm);
                            self.caption.delete_free_primary();
                            self.selected_free_text_id = FREE_TEXT_NONE;
                        }
                    } else if can_del_overlay {
                        self.push_undo_now();
                        self.remove_selected_overlay(ctx);
                    } else if can_del_free_text {
                        self.push_undo_now();
                        if self.selected_free_text_id > 0 {
                            let tid = self.selected_free_text_id;
                            let gm = TimelineGroupMember::TimedText(TimedTextTarget::ExtraFree(tid));
                            self.group_selection.remove(&gm);
                            self.timeline_groups.remove(&gm);
                            self.caption.delete_extra_free(tid);
                            self.selected_free_text_id = FREE_TEXT_NONE;
                        } else {
                            let gm = TimelineGroupMember::TimedText(TimedTextTarget::FreePrimary);
                            self.group_selection.remove(&gm);
                            self.timeline_groups.remove(&gm);
                            self.caption.delete_free_primary();
                            self.selected_free_text_id = FREE_TEXT_NONE;
                        }
                    } else if !self.caption.caption_text.is_empty() {
                        self.push_undo_now();
                        self.caption.caption_text.clear();
                    } else if !self.caption.top_text.is_empty()
                        || !self.caption.bottom_text.is_empty()
                        || self.caption.is_top_bottom_enabled()
                    {
                        self.push_undo_now();
                        let gm = TimelineGroupMember::TimedText(TimedTextTarget::TopBottom);
                        self.group_selection.remove(&gm);
                        self.timeline_groups.remove(&gm);
                        self.caption.delete_top_bottom();
                    }
                }
            }
        }

        // Playback & trim shortcuts (disabled while typing inside any text input)
        if !ctx.wants_keyboard_input() && self.player.has_media() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) {
                self.toggle_play_pause_in_clip(ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Comma)) {
                self.player.step_frames(-1, ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Period)) {
                self.player.step_frames(1, ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowLeft)) {
                self.player.seek_relative(-5.0, ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowRight)) {
                self.player.seek_relative(5.0, ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::M)) {
                self.player.toggle_mute();
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::M)) {
                let pos = self.player.position_secs();
                self.toggle_timeline_marker_at(pos);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::I)) {
                let pos = self.player.position_secs();
                self.set_trim_start(pos);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::O)) {
                let pos = self.player.position_secs();
                self.set_trim_end(pos);
            }
            if theme::is_kdenlive_ui() {
                if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::S)) {
                    self.kdenlive_tool = KdenliveTimelineTool::Select;
                }
                if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::X)) {
                    self.kdenlive_tool = KdenliveTimelineTool::Razor;
                }
            }
        }
    }
}
