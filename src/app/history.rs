use super::*;

impl ClipatronApp {
    pub(in crate::app) fn capture_editor_snapshot(&self) -> EditorSnapshot {
        EditorSnapshot {
            trim_start_secs: self.trim_start_secs,
            trim_end_secs: self.trim_end_secs,
            segments: self.segments.clone(),
            timeline_markers: self.timeline_markers.clone(),
            source_audio: self.source_audio.clone(),
            external_audios: self.external_audios.clone(),
            mute_video_audio: self.mute_video_audio,
            images_enabled: self.images_enabled,
            overlays: self.overlays.clone(),
            caption: self.caption.clone(),
            effects: self.effects.clone(),
            speed_regions: self.speed_regions.clone(),
            audio_effect_regions: self.audio_effect_regions.clone(),
            timeline_groups: self.timeline_groups.clone(),
            export_speed_input: self.export_speed_input.clone(),
            output_fps: self.output_fps,
            export_kind: self.export_kind,
            export_codec: self.export_codec,
            export_quality: self.export_quality,
            export_include_video: self.export_include_video,
        }
    }

    pub(in crate::app) fn editor_state_fingerprint(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.trim_start_secs.to_bits().hash(&mut h);
        self.trim_end_secs.to_bits().hash(&mut h);
        self.segments.len().hash(&mut h);
        for s in &self.segments {
            s.id.hash(&mut h);
            s.media.path.hash(&mut h);
            s.audio_track.hash(&mut h);
            s.subtitle_track.hash(&mut h);
            s.trim_start_secs.to_bits().hash(&mut h);
            s.trim_end_secs.map(|v| v.to_bits()).hash(&mut h);
            s.still_duration_secs.to_bits().hash(&mut h);
            s.playback_speed.to_bits().hash(&mut h);
            s.freeze_frame_secs.map(|v| v.to_bits()).hash(&mut h);
        }
        self.timeline_markers.len().hash(&mut h);
        for &m in &self.timeline_markers {
            m.to_bits().hash(&mut h);
        }
        self.source_audio.audio_fx.hash_into(&mut h);
        self.source_audio.volume.to_bits().hash(&mut h);
        self.source_audio.pitch_semitones.to_bits().hash(&mut h);
        self.source_audio.mute_regions.len().hash(&mut h);
        for m in &self.source_audio.mute_regions {
            m.id.hash(&mut h);
            m.enabled.hash(&mut h);
            m.start_secs.to_bits().hash(&mut h);
            m.end_secs.to_bits().hash(&mut h);
        }
        self.speed_regions.len().hash(&mut h);
        for sr in &self.speed_regions {
            sr.id.hash(&mut h);
            sr.enabled.hash(&mut h);
            sr.start_secs.to_bits().hash(&mut h);
            sr.end_secs.to_bits().hash(&mut h);
            sr.speed.to_bits().hash(&mut h);
        }
        self.audio_effect_regions.len().hash(&mut h);
        for ar in &self.audio_effect_regions {
            ar.id.hash(&mut h);
            ar.enabled.hash(&mut h);
            ar.start_secs.to_bits().hash(&mut h);
            ar.end_secs.to_bits().hash(&mut h);
            ar.target.hash(&mut h);
            ar.pitch_semitones.to_bits().hash(&mut h);
            ar.fx.hash_into(&mut h);
        }
        self.mute_video_audio.hash(&mut h);
        self.external_audios.len().hash(&mut h);
        for a in &self.external_audios {
            a.id.hash(&mut h);
            a.enabled.hash(&mut h);
            a.volume.to_bits().hash(&mut h);
            a.offset_secs.to_bits().hash(&mut h);
            a.source_end_secs.map(|v| v.to_bits()).hash(&mut h);
            a.play_at_secs.map(|v| v.to_bits()).hash(&mut h);
            a.end_at_secs.map(|v| v.to_bits()).hash(&mut h);
            a.playback_speed.to_bits().hash(&mut h);
            a.pitch_semitones.to_bits().hash(&mut h);
            a.audio_fx.hash_into(&mut h);
        }
        self.images_enabled.hash(&mut h);
        self.overlays.len().hash(&mut h);
        for o in &self.overlays {
            o.hash_into(&mut h);
        }
        self.caption.render_key(1, 1).hash(&mut h);
        self.caption.top_bottom_timed.hash(&mut h);
        self.caption
            .top_bottom_start_secs
            .map(|v| v.to_bits())
            .hash(&mut h);
        self.caption
            .top_bottom_end_secs
            .map(|v| v.to_bits())
            .hash(&mut h);
        self.caption.free_primary_timed.hash(&mut h);
        self.caption
            .free_primary_start_secs
            .map(|v| v.to_bits())
            .hash(&mut h);
        self.caption
            .free_primary_end_secs
            .map(|v| v.to_bits())
            .hash(&mut h);
        for it in &self.caption.extra_free_texts {
            it.timed.hash(&mut h);
            it.start_secs.map(|v| v.to_bits()).hash(&mut h);
            it.end_secs.map(|v| v.to_bits()).hash(&mut h);
        }
        self.effects.len().hash(&mut h);
        for fx in &self.effects {
            fx.hash_into(&mut h);
        }
        // Hash timeline group membership order-independently (XOR of per-entry hashes + count)
        self.timeline_groups.len().hash(&mut h);
        let mut group_acc: u64 = 0;
        for (member, gid) in &self.timeline_groups {
            let mut gh = std::collections::hash_map::DefaultHasher::new();
            member.hash(&mut gh);
            gid.hash(&mut gh);
            group_acc ^= gh.finish();
        }
        group_acc.hash(&mut h);
        self.export_speed_input.hash(&mut h);
        self.output_fps.map(|v| v.to_bits()).hash(&mut h);
        self.export_kind.hash(&mut h);
        self.export_codec.hash(&mut h);
        self.export_quality.hash(&mut h);
        self.export_include_video.hash(&mut h);
        h.finish()
    }

    pub(in crate::app) fn autosave_fingerprint(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.editor_state_fingerprint().hash(&mut h);
        self.combine_items.len().hash(&mut h);
        for item in &self.combine_items {
            item.hash_into(&mut h);
        }
        self.combine_layout.hash(&mut h);
        self.combine_layout_opts.hash(&mut h);
        self.combine_sync_mode.hash(&mut h);
        self.combine_gap_px.hash(&mut h);
        self.combine_transparent_bg.hash(&mut h);
        self.combine_bg_color.hash(&mut h);
        h.finish()
    }

    pub(in crate::app) fn record_undo_checkpoint_if_needed(&mut self) {
        if !self.player.has_media() {
            return;
        }
        let cur_hash = self.editor_state_fingerprint();
        if self.last_committed_snapshot.is_none() {
            self.last_committed_snapshot = Some(self.capture_editor_snapshot());
            self.last_committed_hash = cur_hash;
            self.last_edit_observed_hash = cur_hash;
            self.last_edit_observed_at = Instant::now();
            return;
        }
        if cur_hash != self.last_edit_observed_hash {
            self.last_edit_observed_hash = cur_hash;
            self.last_edit_observed_at = Instant::now();
        }
        let busy_dragging = self.timeline_drag.is_some()
            || self.dragging_overlay_id.is_some()
            || self.dragging_free_text_id.is_some();
        if !busy_dragging
            && cur_hash != self.last_committed_hash
            && self.last_edit_observed_at.elapsed().as_millis() >= 250
        {
            if let Some(prev) = self.last_committed_snapshot.take() {
                self.undo_stack.push(prev);
                if self.undo_stack.len() > 80 {
                    self.undo_stack.remove(0);
                }
                self.redo_stack.clear();
            }
            self.last_committed_snapshot = Some(self.capture_editor_snapshot());
            self.last_committed_hash = cur_hash;
        }
    }

    pub(in crate::app) fn push_undo_now(&mut self) {
        if !self.player.has_media() {
            return;
        }
        let snap = self.capture_editor_snapshot();
        let h = self.editor_state_fingerprint();
        self.undo_stack.push(snap.clone());
        if self.undo_stack.len() > 80 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.last_committed_snapshot = Some(snap);
        self.last_committed_hash = h;
        self.last_edit_observed_hash = h;
        self.last_edit_observed_at = Instant::now();
    }

    pub(in crate::app) fn restore_editor_snapshot(&mut self, snap: EditorSnapshot, ctx: &egui::Context) {
        let segs_changed = self.segments.len() != snap.segments.len()
            || self
                .segments
                .iter()
                .zip(snap.segments.iter())
                .any(|(a, b)| {
                    a.id != b.id
                        || (a.trim_start_secs - b.trim_start_secs).abs() > 1e-6
                        || a.trim_end_secs != b.trim_end_secs
                        || (a.still_duration_secs - b.still_duration_secs).abs() > 1e-6
                        || (a.playback_speed - b.playback_speed).abs() > 1e-6
                        || a.audio_track != b.audio_track
                        || a.subtitle_track != b.subtitle_track
                        || a.freeze_frame_secs != b.freeze_frame_secs
                });
        if segs_changed {
            self.segments = snap.segments;
            self.selected_segment_idx = self
                .selected_segment_idx
                .min(self.segments.len().saturating_sub(1));
            self.player.set_segments(self.segments.clone(), ctx);
            self.refresh_selected_segment_trim_inputs(true);
        }
        self.timeline_markers = snap.timeline_markers;
        self.trim_start_secs = snap.trim_start_secs;
        self.trim_end_secs = snap.trim_end_secs;
        self.trim_start_input = format_timestamp(self.trim_start_secs, true);
        self.trim_end_input = format_timestamp(self.trim_end_secs, true);
        self.trim_start_valid = true;
        self.trim_end_valid = true;
        self.player
            .set_clip_bounds(self.trim_start_secs, self.trim_end_secs);

        self.source_audio = snap.source_audio;
        self.external_audios = snap.external_audios;
        self.mute_video_audio = snap.mute_video_audio;
        self.images_enabled = snap.images_enabled;
        self.overlays = snap.overlays;
        self.overlay_fx_keys.clear();
        self.caption = snap.caption;
        self.effects = snap.effects;
        self.speed_regions = snap.speed_regions;
        self.audio_effect_regions = snap.audio_effect_regions;
        self.timeline_groups = snap.timeline_groups;
        self.export_speed_input = snap.export_speed_input;
        self.output_fps = snap.output_fps;
        if let Some(fps) = self.output_fps {
            self.output_fps_custom = format!("{fps:.0}");
        }
        self.export_kind = snap.export_kind;
        self.export_codec = snap.export_codec;
        self.export_quality = snap.export_quality;
        self.export_include_video = snap.export_include_video;

        // Ensure every restored overlay has an active GPU texture uploaded
        let active_ids: HashSet<u64> = self.overlays.iter().map(|o| o.id).collect();
        self.overlay_textures.retain(|id, _| active_ids.contains(id));
        for ov in &self.overlays {
            if !self.overlay_textures.contains_key(&ov.id) || ov.is_shape() {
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
            }
        }

        if let Some(sel) = self.selected_overlay_id {
            if !active_ids.contains(&sel) {
                self.selected_overlay_id = self.overlays.last().map(|o| o.id);
            }
        }
        if let Some(sel) = self.selected_audio_id {
            if !self.external_audios.iter().any(|a| a.id == sel) {
                self.selected_audio_id = self.external_audios.last().map(|a| a.id);
            }
        }
        if let Some(sel) = self.selected_effect_id {
            if !self.effects.iter().any(|e| e.id == sel) {
                self.selected_effect_id = self.effects.last().map(|e| e.id);
            }
        }

        self.caption_preview_key = None;
        self.refresh_selected_audio_inputs(true);
        self.refresh_selected_overlay_time_inputs(true);
        self.sync_source_audio_to_player(ctx);
        self.sync_external_audios_to_player(ctx);

        let h = self.editor_state_fingerprint();
        self.last_committed_snapshot = Some(self.capture_editor_snapshot());
        self.last_committed_hash = h;
        self.last_edit_observed_hash = h;
        self.last_edit_observed_at = Instant::now();
    }

    pub(in crate::app) fn perform_undo(&mut self, ctx: &egui::Context) {
        // First, if there are uncommitted changes since last_committed_snapshot, revert to last_committed_snapshot!
        let cur_hash = self.editor_state_fingerprint();
        if cur_hash != self.last_committed_hash {
            if let Some(committed) = self.last_committed_snapshot.clone() {
                let cur = self.capture_editor_snapshot();
                self.redo_stack.push(cur);
                self.restore_editor_snapshot(committed, ctx);
                return;
            }
        }
        if let Some(prev) = self.undo_stack.pop() {
            let cur = self.capture_editor_snapshot();
            self.redo_stack.push(cur);
            if self.redo_stack.len() > 80 {
                self.redo_stack.remove(0);
            }
            self.restore_editor_snapshot(prev, ctx);
        }
    }

    pub(in crate::app) fn perform_redo(&mut self, ctx: &egui::Context) {
        if let Some(next) = self.redo_stack.pop() {
            let cur = self.capture_editor_snapshot();
            self.undo_stack.push(cur);
            if self.undo_stack.len() > 80 {
                self.undo_stack.remove(0);
            }
            self.restore_editor_snapshot(next, ctx);
        }
    }

    pub(in crate::app) fn copy_selected_or_hovered_item(&mut self) {
        // 1) Hovered timeline item takes highest priority
        let picked = match self.hovered_timeline_item {
            Some(HoveredTimelineItem::Overlay(id)) => self
                .overlays
                .iter()
                .find(|o| o.id == id)
                .cloned()
                .map(ClipboardItem::Overlay),
            Some(HoveredTimelineItem::ExternalAudio(id)) => self
                .external_audios
                .iter()
                .find(|a| a.id == id)
                .cloned()
                .map(ClipboardItem::ExternalAudio),
            Some(HoveredTimelineItem::Effect(id)) => self
                .effects
                .iter()
                .find(|e| e.id == id)
                .cloned()
                .map(ClipboardItem::Effect),
            Some(HoveredTimelineItem::SpeedRegion(id)) => self
                .speed_regions
                .iter()
                .find(|r| r.id == id)
                .cloned()
                .map(ClipboardItem::SpeedRegion),
            Some(HoveredTimelineItem::AudioEffect(id)) => self
                .audio_effect_regions
                .iter()
                .find(|r| r.id == id)
                .cloned()
                .map(ClipboardItem::AudioEffect),
            Some(HoveredTimelineItem::MuteRegion(id)) => self
                .source_audio
                .mute_regions
                .iter()
                .find(|m| m.id == id)
                .cloned()
                .map(ClipboardItem::MuteRegion),
            Some(HoveredTimelineItem::TimedText(TimedTextTarget::ExtraFree(id))) => self
                .caption
                .extra_free_texts
                .iter()
                .find(|t| t.id == id)
                .cloned()
                .map(ClipboardItem::FreeText),
            _ => None,
        };

        // 2) Otherwise copy active item based on current tab / selection
        let item = picked.or_else(|| match self.side_tab {
            SideTab::Images => self
                .selected_overlay_id
                .and_then(|id| self.overlays.iter().find(|o| o.id == id).cloned())
                .map(ClipboardItem::Overlay),
            SideTab::Effects => self
                .selected_effect_id
                .and_then(|id| self.effects.iter().find(|e| e.id == id).cloned())
                .map(ClipboardItem::Effect),
            SideTab::Text => {
                if self.selected_free_text_id != FREE_TEXT_NONE && self.selected_free_text_id > 0 {
                    self.caption
                        .extra_free_texts
                        .iter()
                        .find(|t| t.id == self.selected_free_text_id)
                        .cloned()
                        .map(ClipboardItem::FreeText)
                } else if self.selected_free_text_id == 0
                    && !self.caption.free_text.trim().is_empty()
                {
                    Some(ClipboardItem::FreeText(FloatingTextItem {
                        id: 0,
                        text: self.caption.free_text.clone(),
                        pos_x: self.caption.pos_x,
                        pos_y: self.caption.pos_y,
                        size_scale: self.caption.free_size_scale,
                        rotation_deg: self.caption.free_rotation_deg,
                        opacity: self.caption.free_primary_opacity,
                        text_color: self.caption.free_text_color,
                        outline: self.caption.free_primary_outline,
                        enabled: true,
                        wrap: self.caption.free_wrap,
                        style: self.caption.style,
                        timed: self.caption.free_primary_timed,
                        start_secs: self.caption.free_primary_start_secs,
                        end_secs: self.caption.free_primary_end_secs,
                        keyframes: self.caption.free_primary_keyframes.clone(),
                        applied_transforms: self.caption.free_primary_applied_transforms.clone(),
                        visual_fx: self.caption.free_primary_fx,
                        fade_in_secs: self.caption.free_primary_fade_in_secs,
                        fade_out_secs: self.caption.free_primary_fade_out_secs,
                        item_effects: self.caption.free_primary_item_effects.clone(),
                        block_style: self.caption.free_primary_block_style.clone(),
                        background: self.caption.free_primary_bg,
                        animation: self.caption.free_primary_anim,
                        anim_duration_secs: self.caption.free_primary_anim_duration,
                    }))
                } else {
                    None
                }
            }
            SideTab::Export => self
                .selected_audio_id
                .and_then(|id| self.external_audios.iter().find(|a| a.id == id).cloned())
                .map(ClipboardItem::ExternalAudio)
                .or_else(|| {
                    self.selected_overlay_id
                        .and_then(|id| self.overlays.iter().find(|o| o.id == id).cloned())
                        .map(ClipboardItem::Overlay)
                }),
        });

        if let Some(clip) = item {
            let desc = match &clip {
                ClipboardItem::Overlay(o) => format!("Copied overlay '{}'", o.name),
                ClipboardItem::ExternalAudio(a) => format!("Copied audio '{}'", a.name),
                ClipboardItem::Effect(e) => format!("Copied effect '{}'", e.kind.label()),
                ClipboardItem::FreeText(t) => {
                    format!("Copied text '{}'", truncate_middle(t.text.trim(), 16))
                }
                ClipboardItem::MuteRegion(_) => "Copied mute section".to_string(),
                ClipboardItem::SpeedRegion(sr) => format!("Copied speed region ({:.2}×)", sr.speed),
                ClipboardItem::AudioEffect(ar) => format!("Copied audio FX ({})", ar.summary_label()),
            };
            self.clipboard = Some(clip);
            self.banner = BannerState::Success(desc);
        }
    }

    pub(in crate::app) fn paste_clipboard_item(&mut self, ctx: &egui::Context) {
        let Some(clip) = self.clipboard.clone() else {
            return;
        };
        if !self.player.has_media() {
            return;
        }
        self.push_undo_now();
        let dur = self.player.duration_secs().max(0.1);
        let play_pos = self.player.position_secs().clamp(0.0, dur);

        match clip {
            ClipboardItem::Overlay(mut ov) => {
                let id = self.next_overlay_id;
                self.next_overlay_id += 1;
                ov.id = id;
                ov.pos_x = (ov.pos_x + 0.04).clamp(0.05, 0.95);
                ov.pos_y = (ov.pos_y + 0.04).clamp(0.05, 0.95);
                let cimg = ColorImage::from_rgba_unmultiplied(
                    [ov.image.width() as usize, ov.image.height() as usize],
                    ov.image.as_raw(),
                );
                let tex = ctx.load_texture(format!("overlay_tex_{id}"), cimg, TextureOptions::LINEAR);
                self.overlay_textures.insert(id, tex);
                self.overlays.push(ov);
                self.images_enabled = true;
                self.selected_overlay_id = Some(id);
                self.side_tab = SideTab::Images;
                self.refresh_selected_overlay_time_inputs(true);
                self.sync_external_audios_to_player(ctx);
            }
            ClipboardItem::ExternalAudio(mut aud) => {
                let id = self.next_audio_id;
                self.next_audio_id += 1;
                let (s, e) =
                    aud.resolved_timeline_span(self.trim_start_secs, self.trim_end_secs, dur);
                let span = (e - s).max(0.1);
                aud.id = id;
                aud.play_at_secs = Some(play_pos.min((dur - 0.05).max(0.0)));
                aud.end_at_secs = Some((play_pos + span).min(dur));
                self.external_audios.push(aud);
                self.selected_audio_id = Some(id);
                self.refresh_selected_audio_inputs(true);
                self.sync_external_audios_to_player(ctx);
            }
            ClipboardItem::Effect(mut fx) => {
                let id = self.next_effect_id;
                self.next_effect_id += 1;
                let span = (fx.end_secs - fx.start_secs).max(0.1);
                fx.id = id;
                fx.start_secs = play_pos.min((dur - 0.05).max(0.0));
                fx.end_secs = (fx.start_secs + span).min(dur);
                self.effects.push(fx);
                self.selected_effect_id = Some(id);
                self.side_tab = SideTab::Effects;
            }
            ClipboardItem::FreeText(mut ft) => {
                let id = self.next_free_text_id;
                self.next_free_text_id += 1;
                ft.id = id;
                ft.pos_x = (ft.pos_x + 0.04).clamp(0.05, 0.95);
                ft.pos_y = (ft.pos_y + 0.04).clamp(0.05, 0.95);
                if self.caption.mode == CaptionMode::Off {
                    self.caption.switch_mode(CaptionMode::OnContent);
                }
                self.caption.free_enabled = true;
                self.caption.extra_free_texts.push(ft);
                self.selected_free_text_id = id;
                self.side_tab = SideTab::Text;
            }
            ClipboardItem::MuteRegion(mut mr) => {
                let id = self.next_mute_region_id;
                self.next_mute_region_id += 1;
                let span = (mr.end_secs - mr.start_secs).max(0.1);
                mr.id = id;
                mr.start_secs = play_pos.min((dur - 0.05).max(0.0));
                mr.end_secs = (mr.start_secs + span).min(dur);
                self.source_audio.mute_regions.push(mr);
                self.selected_mute_region_id = Some(id);
                self.sync_source_audio_to_player(ctx);
            }
            ClipboardItem::SpeedRegion(mut sr) => {
                let id = self.next_speed_region_id;
                self.next_speed_region_id += 1;
                let span = (sr.end_secs - sr.start_secs).max(0.1);
                sr.id = id;
                sr.start_secs = play_pos.min((dur - 0.05).max(0.0));
                sr.end_secs = (sr.start_secs + span).min(dur);
                self.speed_regions.push(sr);
                self.selected_speed_region_id = Some(id);
                self.side_tab = SideTab::Effects;
            }
            ClipboardItem::AudioEffect(mut ar) => {
                let id = self.next_audio_effect_id;
                self.next_audio_effect_id += 1;
                let span = (ar.end_secs - ar.start_secs).max(0.1);
                ar.id = id;
                ar.start_secs = play_pos.min((dur - 0.05).max(0.0));
                ar.end_secs = (ar.start_secs + span).min(dur);
                self.audio_effect_regions.push(ar);
                self.selected_audio_effect_id = Some(id);
                self.side_tab = SideTab::Effects;
            }
        }
    }

    /// Shift all other timeline members belonging to the same group (or active group selection)
    /// by `delta_secs` so grouped items move together in lockstep!
    pub(in crate::app) fn shift_grouped_peers(
        &mut self,
        primary: TimelineGroupMember,
        delta_secs: f64,
        duration: f64,
    ) -> (bool, bool) {
        if delta_secs.abs() < 1e-6 {
            return (false, false);
        }
        let peers: Vec<TimelineGroupMember> = if let Some(&gid) = self.timeline_groups.get(&primary)
        {
            self.timeline_groups
                .iter()
                .filter_map(|(&m, &g)| (g == gid && m != primary).then_some(m))
                .collect()
        } else if self.group_mode && self.group_selection.contains(&primary) {
            self.group_selection
                .iter()
                .copied()
                .filter(|&m| m != primary)
                .collect()
        } else {
            return (false, false);
        };

        let clip_e = if self.trim_end_secs > self.trim_start_secs {
            self.trim_end_secs
        } else {
            duration
        };
        let mut ext_dirty = false;
        let mut src_dirty = false;
        for member in peers {
            match member {
                TimelineGroupMember::Audio(id) => {
                    if let Some(a) = self.external_audios.iter_mut().find(|x| x.id == id) {
                        let (s, e) =
                            a.resolved_timeline_span(self.trim_start_secs, self.trim_end_secs, duration);
                        let span = (e - s).max(0.05);
                        let ns = (s + delta_secs).clamp(0.0, (duration - span).max(0.0));
                        a.play_at_secs = Some(ns);
                        a.end_at_secs = Some((ns + span).min(duration));
                        ext_dirty = true;
                    }
                }
                TimelineGroupMember::Overlay(id) => {
                    if let Some(ov) = self.overlays.iter_mut().find(|x| x.id == id) {
                        let s = ov.start_secs.unwrap_or(self.trim_start_secs);
                        let e = ov.end_secs.unwrap_or(clip_e);
                        let span = (e - s).max(0.05);
                        let ns = (s + delta_secs).clamp(0.0, (duration - span).max(0.0));
                        ov.start_secs = Some(ns);
                        ov.end_secs = Some((ns + span).min(duration));
                        ext_dirty = true;
                    }
                }
                TimelineGroupMember::Effect(id) => {
                    if let Some(fx) = self.effects.iter_mut().find(|x| x.id == id) {
                        let span = (fx.end_secs - fx.start_secs).max(0.05);
                        let ns = (fx.start_secs + delta_secs).clamp(0.0, (duration - span).max(0.0));
                        fx.start_secs = ns;
                        fx.end_secs = (ns + span).min(duration);
                    }
                }
                TimelineGroupMember::MuteRegion(id) => {
                    if let Some(m) = self.source_audio.mute_regions.iter_mut().find(|x| x.id == id) {
                        let span = (m.end_secs - m.start_secs).max(0.05);
                        let ns = (m.start_secs + delta_secs).clamp(0.0, (duration - span).max(0.0));
                        m.start_secs = ns;
                        m.end_secs = (ns + span).min(duration);
                        src_dirty = true;
                    }
                }
                TimelineGroupMember::SpeedRegion(id) => {
                    if let Some(sr) = self.speed_regions.iter_mut().find(|x| x.id == id) {
                        let span = (sr.end_secs - sr.start_secs).max(0.05);
                        let ns = (sr.start_secs + delta_secs).clamp(0.0, (duration - span).max(0.0));
                        sr.start_secs = ns;
                        sr.end_secs = (ns + span).min(duration);
                    }
                }
                TimelineGroupMember::AudioEffect(id) => {
                    if let Some(ar) = self.audio_effect_regions.iter_mut().find(|x| x.id == id) {
                        let span = (ar.end_secs - ar.start_secs).max(0.05);
                        let ns = (ar.start_secs + delta_secs).clamp(0.0, (duration - span).max(0.0));
                        ar.start_secs = ns;
                        ar.end_secs = (ns + span).min(duration);
                    }
                }
                TimelineGroupMember::TimedText(target) => match target {
                    TimedTextTarget::TopBottom => {
                        let s = self
                            .caption
                            .top_bottom_start_secs
                            .unwrap_or(self.trim_start_secs);
                        let e = self.caption.top_bottom_end_secs.unwrap_or(clip_e);
                        let span = (e - s).max(0.05);
                        let ns = (s + delta_secs).clamp(0.0, (duration - span).max(0.0));
                        self.caption.top_bottom_start_secs = Some(ns);
                        self.caption.top_bottom_end_secs = Some((ns + span).min(duration));
                    }
                    TimedTextTarget::FreePrimary => {
                        let s = self
                            .caption
                            .free_primary_start_secs
                            .unwrap_or(self.trim_start_secs);
                        let e = self.caption.free_primary_end_secs.unwrap_or(clip_e);
                        let span = (e - s).max(0.05);
                        let ns = (s + delta_secs).clamp(0.0, (duration - span).max(0.0));
                        self.caption.free_primary_start_secs = Some(ns);
                        self.caption.free_primary_end_secs = Some((ns + span).min(duration));
                    }
                    TimedTextTarget::ExtraFree(id) => {
                        if let Some(it) = self
                            .caption
                            .extra_free_texts
                            .iter_mut()
                            .find(|x| x.id == id)
                        {
                            let s = it.start_secs.unwrap_or(self.trim_start_secs);
                            let e = it.end_secs.unwrap_or(clip_e);
                            let span = (e - s).max(0.05);
                            let ns = (s + delta_secs).clamp(0.0, (duration - span).max(0.0));
                            it.start_secs = Some(ns);
                            it.end_secs = Some((ns + span).min(duration));
                        }
                    }
                },
            }
        }
        (ext_dirty, src_dirty)
    }
}
