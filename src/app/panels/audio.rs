use super::super::*;

impl ClipatronApp {
    pub(in crate::app) fn render_source_audio_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut src_dirty = false;
        let mut add_mute = false;
        let mut remove_mute_id: Option<u64> = None;
        let mut jump_to_secs: Option<f64> = None;
        let duration = self.player.duration_secs().max(0.0);

        theme::well_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("SOURCE CLIP AUDIO")
                        .monospace()
                        .strong()
                        .size(11.5)
                        .color(theme::cyan()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.source_audio.has_modifications()
                        && ui
                            .small_button("Reset")
                            .on_hover_text("Reset source clip volume, pitch, and mute regions")
                            .clicked()
                    {
                        self.source_audio = SourceAudioSettings::default();
                        self.selected_mute_region_id = None;
                        if matches!(
                            self.timeline_paint_target,
                            Some(TimelinePaintTarget::MuteRegion(_))
                        ) {
                            self.timeline_paint_target = None;
                        }
                        src_dirty = true;
                    }
                });
            });

            ui.add_space(4.0);

            // Source clip volume boost (0%..500% slider, editable up to 10000%)
            ui.horizontal(|ui| {
                ui.add_sized([50.0, 18.0], egui::Label::new("Volume"));
                let mut vol_pct = self.source_audio.volume * 100.0;
                ui.spacing_mut().slider_width = (ui.available_width() - 68.0).max(60.0);
                let sl = ui.add(
                    egui::Slider::new(&mut vol_pct, 0.0..=500.0)
                        .clamping(egui::SliderClamping::Never)
                        .show_value(false),
                );
                let dv = ui.add(
                    egui::DragValue::new(&mut vol_pct)
                        .range(0.0..=10000.0)
                        .speed(2.0)
                        .suffix("%")
                        .max_decimals(0),
                );
                if sl.changed() || dv.changed() {
                    self.source_audio.volume = (vol_pct / 100.0).clamp(0.0, 100.0);
                }
                if sl.drag_stopped()
                    || dv.drag_stopped()
                    || dv.lost_focus()
                    || (sl.changed() && !sl.dragged())
                {
                    src_dirty = true;
                }
            });


            ui.add_space(3.0);

            // Source clip pitch shift (-12..+12 slider, editable -48..+48 semitones)
            ui.horizontal(|ui| {
                ui.add_sized([50.0, 18.0], egui::Label::new("Pitch"));
                let mut pitch = self.source_audio.pitch_semitones;
                ui.spacing_mut().slider_width = (ui.available_width() - 68.0).max(60.0);
                let sl = ui.add(
                    egui::Slider::new(&mut pitch, -12.0..=12.0)
                        .clamping(egui::SliderClamping::Never)
                        .step_by(0.5)
                        .show_value(false),
                );
                let dv = ui.add(
                    egui::DragValue::new(&mut pitch)
                        .range(-48.0..=48.0)
                        .speed(0.1)
                        .suffix(" st")
                        .max_decimals(1),
                );
                if sl.changed() || dv.changed() {
                    self.source_audio.pitch_semitones = pitch.clamp(-48.0, 48.0);
                }
                if sl.drag_stopped()
                    || dv.drag_stopped()
                    || dv.lost_focus()
                    || (sl.changed() && !sl.dragged())
                {
                    src_dirty = true;
                }
            });
            if render_audio_fx_controls(ui, &mut self.source_audio.audio_fx, "src_audio_fx") {
                src_dirty = true;
            }
            if ui
                .small_button(RichText::new("+ Paint Timed Audio FX (Main Clip Only)").color(theme::cyan_bright()))
                .on_hover_text("Create a paintable timed Audio FX section on the timeline targeting Main Clip audio only")
                .clicked()
            {
                let mut preset = AudioFxSettings::default();
                preset.bass_db = 12.0;
                self.add_audio_effect_region(AudioEffectTarget::MainClipOnly, 0.0, preset, true);
            }

            ui.add_space(5.0);
            ui.horizontal(|ui| {
                let m_count = self.source_audio.mute_regions.len();
                ui.label(
                    RichText::new(if m_count == 0 {
                        "Mute Sections".to_string()
                    } else {
                        format!("Mute Sections ({m_count})")
                    })
                    .size(11.0)
                    .color(theme::text_secondary()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .small_button("+ Mute Section")
                        .on_hover_text(
                            "Add a muted section on the source clip audio at the current playhead (drag or resize on timeline)",
                        )
                        .clicked()
                    {
                        add_mute = true;
                    }
                });
            });

            if !self.source_audio.mute_regions.is_empty() {
                ui.add_space(3.0);
                let max_t = duration.max(0.1);
                for idx in 0..self.source_audio.mute_regions.len() {
                    let id = self.source_audio.mute_regions[idx].id;
                    let is_sel = self.selected_mute_region_id == Some(id);
                    let is_painting =
                        self.timeline_paint_target == Some(TimelinePaintTarget::MuteRegion(id));
                    Frame::new()
                        .fill(if is_painting || is_sel {
                            Color32::from_rgba_unmultiplied(220, 38, 68, 36)
                        } else {
                            theme::bg_monitor()
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if is_painting || is_sel {
                                theme::crimson()
                            } else {
                                theme::border_well()
                            },
                        ))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(5, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if ui
                                    .checkbox(&mut self.source_audio.mute_regions[idx].enabled, "")
                                    .changed()
                                {
                                    src_dirty = true;
                                }
                                let mut s = self.source_audio.mute_regions[idx].start_secs;
                                let mut e = self.source_audio.mute_regions[idx].end_secs;
                                let s_dv = ui.add(
                                    egui::DragValue::new(&mut s)
                                        .range(0.0..=(e - 0.05).max(0.0))
                                        .speed(0.05)
                                        .suffix("s")
                                        .max_decimals(2),
                                );
                                ui.label("-");
                                let e_dv = ui.add(
                                    egui::DragValue::new(&mut e)
                                        .range((s + 0.05).min(max_t)..=max_t)
                                        .speed(0.05)
                                        .suffix("s")
                                        .max_decimals(2),
                                );
                                if s_dv.changed() || e_dv.changed() {
                                    self.source_audio.mute_regions[idx].start_secs = s;
                                    self.source_audio.mute_regions[idx].end_secs = e.max(s + 0.05);
                                    self.selected_mute_region_id = Some(id);
                                }
                                if s_dv.drag_stopped()
                                    || e_dv.drag_stopped()
                                    || s_dv.lost_focus()
                                    || e_dv.lost_focus()
                                {
                                    src_dirty = true;
                                }
                                if ui.small_button("Start").on_hover_text("Set mute start to Clip Start").clicked() {
                                    let cs = self.trim_start_secs.clamp(0.0, max_t);
                                    self.source_audio.mute_regions[idx].start_secs = cs;
                                    if self.source_audio.mute_regions[idx].end_secs <= cs + 0.05 {
                                        self.source_audio.mute_regions[idx].end_secs = self.trim_end_secs.max(cs + 0.05).min(max_t);
                                    }
                                    src_dirty = true;
                                }
                                if ui.small_button("End").on_hover_text("Set mute end to Clip End").clicked() {
                                    let ce = self.trim_end_secs.clamp(self.source_audio.mute_regions[idx].start_secs + 0.05, max_t);
                                    self.source_audio.mute_regions[idx].end_secs = ce;
                                    src_dirty = true;
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("x").on_hover_text("Delete mute section").clicked() {
                                        remove_mute_id = Some(id);
                                    }
                                    if ui
                                        .small_button(if is_painting { "Cancel" } else { "Paint" })
                                        .on_hover_text("Drag on the timeline to set this mute range")
                                        .clicked()
                                    {
                                        self.selected_mute_region_id = Some(id);
                                        self.timeline_paint_target = if is_painting {
                                            None
                                        } else {
                                            Some(TimelinePaintTarget::MuteRegion(id))
                                        };
                                    }
                                    if ui
                                        .small_button("Go")
                                        .on_hover_text("Jump playhead to start of mute section")
                                        .clicked()
                                    {
                                        jump_to_secs = Some(s);
                                    }
                                });
                            });
                        });
                    ui.add_space(2.0);
                }
            }
        });

        if add_mute {
            self.add_mute_region_at_playhead(ctx);
        }
        if let Some(id) = remove_mute_id {
            self.remove_mute_region_by_id(id, ctx);
        }
        if let Some(t) = jump_to_secs {
            self.player.seek_to(t, ctx);
        }
        if src_dirty {
            self.sync_source_audio_to_player(ctx);
        }
    }

    pub(in crate::app) fn render_external_audio_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.refresh_selected_audio_inputs(false);

        let mut clear_all = false;
        let mut decouple_main_audio = false;
        let mut remove_idx: Option<usize> = None;
        let mut paint_afx_target: Option<AudioEffectTarget> = None;
        let mut audio_changed = false;
        let mut play_start_set_now = false;
        let mut play_start_sync_live = false;
        let mut play_start_sync_reformat = false;
        let mut play_end_set_now = false;
        let mut play_end_clear = false;
        let mut play_end_sync_live = false;
        let mut play_end_sync_reformat = false;
        let mut offset_sync_live = false;
        let mut offset_sync_reformat = false;
        let mut source_end_sync_live = false;
        let mut source_end_sync_reformat = false;
        let mut jump_to_secs: Option<f64> = None;
        let duration = self.player.duration_secs().max(0.0);

        theme::well_frame().show(ui, |ui| {
            let heading = if self.external_audios.is_empty() {
                "AUDIO TRACKS".to_string()
            } else {
                format!("AUDIO TRACKS ({})", self.external_audios.len())
            };
            ui.label(
                RichText::new(heading)
                    .monospace()
                    .strong()
                    .size(11.5)
                    .color(theme::cyan()),
            );
            ui.add_space(3.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        self.audio_dialog_rx.is_none(),
                        egui::Button::new("+ Add Audio...").small(),
                    )
                    .on_hover_text(
                        "Add one or more audio tracks (MP3, WAV, FLAC, OGG, M4A, etc.)",
                    )
                    .clicked()
                {
                    self.open_external_audio_picker(ctx);
                }
                let can_decouple = !self.segments.is_empty()
                    && !self.is_exporting()
                    && self
                        .segments
                        .get(self.selected_segment_idx.min(self.segments.len() - 1))
                        .is_some_and(|s| !s.is_static_duration() && s.audio_track.is_some());
                if ui
                    .add_enabled(
                        can_decouple,
                        egui::Button::new("Decouple Main Audio").small(),
                    )
                    .on_hover_text(
                        "Detach the main clip's audio onto its own editable timeline audio track (move, trim, pitch, speed, or delete independently)",
                    )
                    .clicked()
                {
                    decouple_main_audio = true;
                }
                if !self.external_audios.is_empty() && ui.small_button("Clear").clicked() {
                    clear_all = true;
                }
            });

            if self.external_audios.is_empty() {
                ui.add_space(3.0);
                ui.label(
                    RichText::new(
                        "Add one or more music/SFX tracks and drag them on the timeline to choose exactly where they play.",
                    )
                    .size(11.0)
                    .color(theme::text_muted()),
                );
                return;
            }

            ui.add_space(4.0);
            if ui
                .checkbox(&mut self.mute_video_audio, "Mute original video audio")
                .on_hover_text(
                    "When checked, only your added audio tracks will play. Uncheck to mix with the original video audio.",
                )
                .changed()
            {
                audio_changed = true;
            }

            ui.add_space(4.0);

            // Track list
            for idx in 0..self.external_audios.len() {
                let id = self.external_audios[idx].id;
                let is_selected = self.selected_audio_id == Some(id);
                let is_painting =
                    self.timeline_paint_target == Some(TimelinePaintTarget::Audio(id));
                let (s, e) = self.external_audios[idx].resolved_timeline_span(
                    self.trim_start_secs,
                    self.trim_end_secs,
                    duration,
                );
                let range_text = format!(
                    "{}–{}",
                    format_timestamp(s, false),
                    format_timestamp(e, false)
                );

                let fill = if is_painting {
                    theme::violet_dim_bg()
                } else if is_selected {
                    theme::cyan_dim_bg()
                } else {
                    theme::bg_monitor()
                };
                let stroke = if is_painting {
                    theme::violet()
                } else if is_selected {
                    theme::cyan()
                } else {
                    theme::border_well()
                };

                Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0_f32, stroke))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(5, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui
                                .checkbox(&mut self.external_audios[idx].enabled, "")
                                .changed()
                            {
                                audio_changed = true;
                            }
                            let short_name = truncate_middle(&self.external_audios[idx].name, 16);
                            let resp = ui.selectable_label(
                                is_selected,
                                RichText::new(short_name).size(11.5),
                            );
                            if resp
                                .on_hover_text(self.external_audios[idx].path.display().to_string())
                                .clicked()
                            {
                                self.selected_audio_id = Some(id);
                                self.refresh_selected_audio_inputs(true);
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("×").on_hover_text("Remove track").clicked() {
                                    remove_idx = Some(idx);
                                }
                                ui.label(
                                    RichText::new(range_text)
                                        .monospace()
                                        .size(10.0)
                                        .color(theme::text_secondary()),
                                );
                            });
                        });
                    });
                ui.add_space(2.0);
            }

            // Selected track details
            if let Some(sel_id) = self.selected_audio_id {
                if let Some(ext) = self.external_audios.iter_mut().find(|e| e.id == sel_id) {
                    ui.add_space(4.0);
                    ui.separator();
                    ui.add_space(4.0);

                    // Volume (0%..500% slider, editable up to 10000%)
                    ui.horizontal(|ui| {
                        ui.add_sized([50.0, 18.0], egui::Label::new("Volume"));
                        let mut vol_pct = ext.volume * 100.0;
                        ui.spacing_mut().slider_width = (ui.available_width() - 68.0).max(60.0);
                        let resp = ui.add(
                            egui::Slider::new(&mut vol_pct, 0.0..=500.0)
                                .clamping(egui::SliderClamping::Never)
                                .show_value(false),
                        );
                        let dv = ui.add(
                            egui::DragValue::new(&mut vol_pct)
                                .range(0.0..=10000.0)
                                .speed(2.0)
                                .suffix("%")
                                .max_decimals(0),
                        );
                        if resp.changed() || dv.changed() {
                            ext.volume = (vol_pct / 100.0).clamp(0.0, 100.0);
                        }
                        if resp.drag_stopped()
                            || dv.drag_stopped()
                            || dv.lost_focus()
                            || (resp.changed() && !resp.dragged())
                        {
                            audio_changed = true;
                        }
                    });

                    ui.add_space(3.0);

                    // Speed & Pitch controls for the audio track
                    ui.horizontal(|ui| {
                        ui.add_sized([50.0, 18.0], egui::Label::new("Speed"));
                        let mut spd = ext.playback_speed as f32;
                        ui.spacing_mut().slider_width = (ui.available_width() - 68.0).max(60.0);
                        let sl = ui.add(
                            egui::Slider::new(&mut spd, 0.25..=4.0)
                                .clamping(egui::SliderClamping::Never)
                                .logarithmic(true)
                                .show_value(false),
                        );
                        let dv = ui.add(
                            egui::DragValue::new(&mut spd)
                                .range(0.05..=100.0)
                                .speed(0.02)
                                .suffix("x")
                                .max_decimals(2),
                        );
                        if sl.changed() || dv.changed() {
                            ext.playback_speed = (spd as f64).clamp(0.05, 100.0);
                        }
                        if sl.drag_stopped()
                            || dv.drag_stopped()
                            || dv.lost_focus()
                            || (sl.changed() && !sl.dragged())
                        {
                            audio_changed = true;
                        }
                    });


                    ui.add_space(3.0);

                    ui.horizontal(|ui| {
                        ui.add_sized([50.0, 18.0], egui::Label::new("Pitch"));
                        let mut pitch = ext.pitch_semitones;
                        ui.spacing_mut().slider_width = (ui.available_width() - 68.0).max(60.0);
                        let sl = ui.add(
                            egui::Slider::new(&mut pitch, -12.0..=12.0)
                                .clamping(egui::SliderClamping::Never)
                                .step_by(0.5)
                                .show_value(false),
                        );
                        let dv = ui.add(
                            egui::DragValue::new(&mut pitch)
                                .range(-48.0..=48.0)
                                .speed(0.1)
                                .suffix(" st")
                                .max_decimals(1),
                        );
                        if sl.changed() || dv.changed() {
                            ext.pitch_semitones = pitch.clamp(-48.0, 48.0);
                        }
                        if sl.drag_stopped()
                            || dv.drag_stopped()
                            || dv.lost_focus()
                            || (sl.changed() && !sl.dragged())
                        {
                            audio_changed = true;
                        }
                    });
                    if render_audio_fx_controls(
                        ui,
                        &mut ext.audio_fx,
                        ("ext_audio_fx", ext.id),
                    ) {
                        audio_changed = true;
                    }
                    if ui
                        .small_button(RichText::new("+ Paint Timed Audio FX").color(theme::cyan_bright()))
                        .on_hover_text("Create a paintable timed Audio FX section on the timeline targeting ONLY this audio track")
                        .clicked()
                    {
                        paint_afx_target = Some(AudioEffectTarget::ExternalAudio(ext.id));
                    }

                    ui.add_space(3.0);

                    // Start on video timeline
                    ui.horizontal_wrapped(|ui| {
                        ui.add_sized([50.0, 18.0], egui::Label::new("Start"));
                        let mut edit =
                            egui::TextEdit::singleline(&mut self.ext_audio_start_input)
                                .desired_width(76.0)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("00:00.000");
                        if !self.ext_audio_start_valid {
                            edit = edit.text_color(theme::crimson());
                        }
                        let resp = ui.add(edit).on_hover_text(
                            "Video timestamp where this audio starts playing",
                        );
                        if resp.changed() {
                            play_start_sync_live = true;
                        }
                        if resp.lost_focus() {
                            play_start_sync_reformat = true;
                        }
                        if ui
                            .small_button("Start")
                            .on_hover_text("Start audio at Clip Start")
                            .clicked()
                        {
                            ext.play_at_secs = Some(self.trim_start_secs);
                            self.ext_audio_start_input = format_timestamp(self.trim_start_secs, true);
                            self.ext_audio_start_valid = true;
                            audio_changed = true;
                        }
                        if ui
                            .small_button("Now")
                            .on_hover_text("Start audio at current playhead position")
                            .clicked()
                        {
                            play_start_set_now = true;
                        }
                        if ui
                            .small_button("Go")
                            .on_hover_text("Jump playhead to where this audio starts")
                            .clicked()
                        {
                            jump_to_secs = Some(ext.play_at_secs.unwrap_or(0.0));
                        }
                    });

                    ui.add_space(3.0);

                    // End on video timeline
                    ui.horizontal_wrapped(|ui| {
                        ui.add_sized([50.0, 18.0], egui::Label::new("End"));
                        let mut edit =
                            egui::TextEdit::singleline(&mut self.ext_audio_end_input)
                                .desired_width(76.0)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("Clip end");
                        if !self.ext_audio_end_valid {
                            edit = edit.text_color(theme::crimson());
                        }
                        let resp = ui.add(edit).on_hover_text(
                            "Video timestamp where this audio stops playing (leave blank to automatically follow Clip Finish)",
                        );
                        if resp.changed() {
                            play_end_sync_live = true;
                        }
                        if resp.lost_focus() {
                            play_end_sync_reformat = true;
                        }
                        if ui
                            .small_button("Now")
                            .on_hover_text("Stop audio at current playhead position")
                            .clicked()
                        {
                            play_end_set_now = true;
                        }
                        if ui
                            .small_button("End")
                            .on_hover_text("Stop audio at Clip End (tracks Clip Finish)")
                            .clicked()
                        {
                            play_end_clear = true;
                        }
                    });

                    ui.add_space(3.0);

                    // Audio file sub-range (play a specific portion of the audio file itself)
                    ui.horizontal(|ui| {
                        ui.add_sized([50.0, 18.0], egui::Label::new("File In"));
                        let mut edit =
                            egui::TextEdit::singleline(&mut self.ext_audio_offset_input)
                                .desired_width(78.0)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("00:00.000");
                        if !self.ext_audio_offset_valid {
                            edit = edit.text_color(theme::crimson());
                        }
                        let resp = ui.add(edit).on_hover_text(
                            "Start timestamp inside the audio file itself (e.g. jump straight to the chorus)",
                        );
                        if resp.changed() {
                            offset_sync_live = true;
                        }
                        if resp.lost_focus() {
                            offset_sync_reformat = true;
                        }
                        if let Some(ad) = ext.audio_duration_secs {
                            ui.label(
                                RichText::new(format!("/ {}", format_timestamp(ad, false)))
                                    .monospace()
                                    .size(10.0)
                                    .color(theme::text_muted()),
                            );
                        }
                    });

                    ui.add_space(3.0);

                    ui.horizontal(|ui| {
                        ui.add_sized([50.0, 18.0], egui::Label::new("File Out"));
                        let mut edit =
                            egui::TextEdit::singleline(&mut self.ext_audio_source_end_input)
                                .desired_width(78.0)
                                .font(egui::TextStyle::Monospace)
                                .hint_text("End of file");
                        if !self.ext_audio_source_end_valid {
                            edit = edit.text_color(theme::crimson());
                        }
                        let resp = ui.add(edit).on_hover_text(
                            "Optional stop timestamp inside the audio file itself (leave blank to play to end of audio)",
                        );
                        if resp.changed() {
                            source_end_sync_live = true;
                        }
                        if resp.lost_focus() {
                            source_end_sync_reformat = true;
                        }
                        if !self.ext_audio_source_end_input.trim().is_empty()
                            && ui.small_button("Full").clicked()
                        {
                            self.ext_audio_source_end_input.clear();
                            source_end_sync_reformat = true;
                        }
                    });

                    ui.add_space(4.0);

                    // Interactive Select Area on Timeline button
                    let is_painting =
                        self.timeline_paint_target == Some(TimelinePaintTarget::Audio(sel_id));
                    ui.horizontal(|ui| {
                        let btn_text = if is_painting {
                            "Drag on timeline... (Cancel)"
                        } else {
                            "Select Area on Timeline"
                        };
                        let btn = ui.add(
                            egui::Button::new(
                                RichText::new(btn_text)
                                    .size(11.0)
                                    .strong()
                                    .color(if is_painting {
                                        Color32::WHITE
                                    } else {
                                        theme::cyan_bright()
                                    }),
                            )
                            .fill(if is_painting {
                                theme::violet_dim_bg()
                            } else {
                                theme::bg_btn_idle()
                            })
                            .stroke(Stroke::new(
                                1.0_f32,
                                if is_painting {
                                    theme::violet()
                                } else {
                                    theme::cyan()
                                },
                            )),
                        );
                        if btn
                            .on_hover_text(
                                "Click then drag across this track's lane on the bottom timeline to select exactly where the audio plays",
                            )
                            .clicked()
                        {
                            self.timeline_paint_target = if is_painting {
                                None
                            } else {
                                Some(TimelinePaintTarget::Audio(sel_id))
                            };
                        }
                    });

                    let (rs, re) = ext.resolved_timeline_span(
                        self.trim_start_secs,
                        self.trim_end_secs,
                        duration,
                    );
                    let end_note = if ext.end_at_secs.is_none() {
                        " (follows Clip Finish)"
                    } else {
                        ""
                    };
                    ui.label(
                        RichText::new(format!(
                            "Plays {} → {} ({:.2}s){end_note}",
                            format_timestamp(rs, true),
                            format_timestamp(re, true),
                            (re - rs).max(0.0)
                        ))
                        .monospace()
                        .size(10.5)
                        .color(theme::cyan_bright()),
                    );
                }
            }
        });

        if decouple_main_audio {
            let idx = self
                .selected_segment_idx
                .min(self.segments.len().saturating_sub(1));
            self.decouple_segment_audio(idx, ctx);
            return;
        }

        if clear_all {
            self.external_audios.clear();
            self.selected_audio_id = None;
            self.audio_edit_synced_id = None;
            if matches!(
                self.timeline_paint_target,
                Some(TimelinePaintTarget::Audio(_))
            ) {
                self.timeline_paint_target = None;
            }
            self.refresh_selected_audio_inputs(true);
            self.sync_external_audios_to_player(ctx);
            return;
        }

        if let Some(i) = remove_idx {
            let removed = self.external_audios.remove(i);
            if self.timeline_paint_target == Some(TimelinePaintTarget::Audio(removed.id)) {
                self.timeline_paint_target = None;
            }
            if self.selected_audio_id == Some(removed.id) {
                self.selected_audio_id = self.external_audios.last().map(|e| e.id);
                self.refresh_selected_audio_inputs(true);
            }
            self.sync_external_audios_to_player(ctx);
            return;
        }

        if let Some(target) = paint_afx_target {
            let mut preset = AudioFxSettings::default();
            preset.bass_db = 12.0;
            self.add_audio_effect_region(target, 0.0, preset, true);
        }

        if let Some(t) = jump_to_secs {
            self.player.seek_to(t, ctx);
        }
        if play_start_set_now {
            let pos = self.player.position_secs();
            self.set_selected_audio_start(pos, ctx);
        } else if play_start_sync_reformat {
            self.sync_ext_audio_start_from_text(true, ctx);
        } else if play_start_sync_live {
            self.sync_ext_audio_start_from_text(false, ctx);
        }
        if play_end_set_now {
            let pos = self.player.position_secs();
            self.set_selected_audio_end(Some(pos), ctx);
        } else if play_end_clear {
            self.set_selected_audio_end(None, ctx);
        } else if play_end_sync_reformat {
            self.sync_ext_audio_end_from_text(true, ctx);
        } else if play_end_sync_live {
            self.sync_ext_audio_end_from_text(false, ctx);
        }
        if offset_sync_reformat {
            self.sync_ext_audio_offset_from_text(true, ctx);
        } else if offset_sync_live {
            self.sync_ext_audio_offset_from_text(false, ctx);
        }
        if source_end_sync_reformat {
            self.sync_ext_audio_source_end_from_text(true, ctx);
        } else if source_end_sync_live {
            self.sync_ext_audio_source_end_from_text(false, ctx);
        }
        if audio_changed {
            self.sync_external_audios_to_player(ctx);
        }
    }
}

/// Collapsible Audio Mixing FX rack (Bass/Treble EQ, Echo, Distortion, Bitcrush, Radio, Flanger, Tremolo, Reverse).
pub(in crate::app) fn render_audio_fx_controls(
    ui: &mut egui::Ui,
    fx: &mut AudioFxSettings,
    id_salt: impl std::hash::Hash,
) -> bool {
    let mut changed = false;
    let label = if fx.is_active() {
        "Audio Mixing FX [ON]"
    } else {
        "Audio Mixing FX"
    };
    egui::CollapsingHeader::new(
        RichText::new(label)
            .monospace()
            .size(10.0)
            .color(if fx.is_active() {
                theme::cyan_bright()
            } else {
                theme::text_secondary()
            }),
    )
    .id_salt(id_salt)
    .default_open(fx.is_active())
    .show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label("Bass");
            changed |= ui
                .add(egui::DragValue::new(&mut fx.bass_db).range(-24.0..=36.0).speed(0.5).suffix(" dB"))
                .changed();
            ui.label("Treble");
            changed |= ui
                .add(egui::DragValue::new(&mut fx.treble_db).range(-24.0..=36.0).speed(0.5).suffix(" dB"))
                .changed();
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Echo");
            changed |= ui
                .add(egui::Slider::new(&mut fx.echo_mix, 0.0..=1.0).show_value(false))
                .changed();
            changed |= ui
                .add(egui::DragValue::new(&mut fx.echo_delay_ms).range(20..=2000).speed(5.0).suffix(" ms"))
                .changed();
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Distort");
            changed |= ui
                .add(egui::Slider::new(&mut fx.distortion, 0.0..=1.0).show_value(false))
                .changed();
            ui.label("Crush");
            changed |= ui
                .add(egui::Slider::new(&mut fx.bitcrush, 0.0..=1.0).show_value(false))
                .changed();
        });
        ui.horizontal_wrapped(|ui| {
            changed |= ui.checkbox(&mut fx.radio_filter, "Radio").changed();
            changed |= ui.checkbox(&mut fx.flanger, "Flanger").changed();
            changed |= ui.checkbox(&mut fx.reverse, "Reverse").changed();
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Tremolo");
            changed |= ui
                .add(egui::DragValue::new(&mut fx.tremolo_hz).range(0.0..=30.0).speed(0.2).suffix(" Hz"))
                .changed();
            if fx.is_active() && ui.small_button("Reset FX").clicked() {
                *fx = AudioFxSettings::default();
                changed = true;
            }
        });
    });
    changed
}
