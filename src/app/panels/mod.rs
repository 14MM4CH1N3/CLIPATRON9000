pub(super) mod audio;
pub(super) mod effects;
pub(super) mod export_formats;
pub(super) mod images;
pub(super) mod text;

use super::*;

impl ClipatronApp {
    pub(in crate::app) fn render_export_panel(&mut self, ctx: &egui::Context) {
        let is_kden = theme::is_kdenlive_ui();
        egui::SidePanel::right("export_panel")
            .resizable(true)
            .default_width(if is_kden { 324.0 } else { 340.0 })
            .min_width(286.0)
            .max_width(480.0)
            .frame(
                Frame::new()
                    .fill(theme::bg_void())
                    .inner_margin(if is_kden {
                        Margin {
                            left: 2,
                            right: 4,
                            top: 3,
                            bottom: 2,
                        }
                    } else {
                        Margin {
                            left: 0,
                            right: 14,
                            top: 0,
                            bottom: 0,
                        }
                    }),
            )
            .show(ctx, |ui| {
                let panel_resp = theme::deck_frame()
                    .inner_margin(Margin::same(if is_kden { 8 } else { 12 }))
                    .show(ui, |ui| {
                        if is_kden {
                            theme::kdenlive_dock_header(ui, "Properties & Render", None);
                            ui.add_space(4.0);
                        }
                        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            let has_media = self.player.has_media();
                            let exporting = self.is_exporting();

                            // ---- TRIM RANGE ----
                            ui.label(theme::section_heading("CLIP RANGE"));
                            ui.add_space(6.0);

                            // Start row
                            ui.horizontal(|ui| {
                                ui.add_sized([46.0, 22.0], egui::Label::new("Start"));
                                let mut edit = egui::TextEdit::singleline(&mut self.trim_start_input)
                                    .desired_width(108.0)
                                    .font(egui::TextStyle::Monospace)
                                    .hint_text("00:00.000");
                                if !self.trim_start_valid {
                                    edit = edit.text_color(Color32::from_rgb(248, 130, 138));
                                }
                                let resp = ui.add_enabled(has_media && !exporting, edit);
                                if resp.changed() {
                                    self.sync_trim_start_from_text(false);
                                }
                                if resp.lost_focus() {
                                    self.sync_trim_start_from_text(true);
                                }

                                if ui
                                    .add_enabled(has_media && !exporting, egui::Button::new("Set"))
                                    .on_hover_text("Set Start to current playback time (I)")
                                    .clicked()
                                {
                                    let pos = self.player.position_secs();
                                    self.set_trim_start(pos);
                                }
                                if ui
                                    .add_enabled(has_media && self.trim_start_valid, egui::Button::new("Go"))
                                    .on_hover_text("Jump player to Start timestamp")
                                    .clicked()
                                {
                                    self.player.seek_to(self.trim_start_secs, ctx);
                                }
                            });

                            ui.add_space(4.0);

                            // End row
                            ui.horizontal(|ui| {
                                ui.add_sized([46.0, 22.0], egui::Label::new("End"));
                                let mut edit = egui::TextEdit::singleline(&mut self.trim_end_input)
                                    .desired_width(108.0)
                                    .font(egui::TextStyle::Monospace)
                                    .hint_text("00:00.000");
                                if !self.trim_end_valid {
                                    edit = edit.text_color(Color32::from_rgb(248, 130, 138));
                                }
                                let resp = ui.add_enabled(has_media && !exporting, edit);
                                if resp.changed() {
                                    self.sync_trim_end_from_text(false);
                                }
                                if resp.lost_focus() {
                                    self.sync_trim_end_from_text(true);
                                }

                                if ui
                                    .add_enabled(has_media && !exporting, egui::Button::new("Set"))
                                    .on_hover_text("Set End to current playback time (O)")
                                    .clicked()
                                {
                                    let pos = self.player.position_secs();
                                    self.set_trim_end(pos);
                                }
                                if ui
                                    .add_enabled(has_media && self.trim_end_valid, egui::Button::new("Go"))
                                    .on_hover_text("Jump player to End timestamp")
                                    .clicked()
                                {
                                    self.player.seek_to(self.trim_end_secs, ctx);
                                }
                            });

                            ui.add_space(6.0);

                            let clip_len = (self.trim_end_secs - self.trim_start_secs).max(0.0);
                            let speed_val = self.parsed_speed().unwrap_or(1.0);
                            let out_len = compute_output_duration_with_speed_regions(
                                self.trim_start_secs,
                                self.trim_end_secs,
                                speed_val,
                                &self.speed_regions,
                            );

                            ui.horizontal(|ui| {
                                let len_text = if (speed_val - 1.0).abs() > 0.001 && clip_len > 0.0 {
                                    format!(
                                        "Clip: {} → {}",
                                        format_timestamp(clip_len, true),
                                        format_timestamp(out_len, true)
                                    )
                                } else {
                                    format!("Clip: {}", format_timestamp(clip_len, true))
                                };
                                ui.label(
                                    RichText::new(len_text)
                                        .monospace()
                                        .size(11.5)
                                        .color(Color32::from_rgb(154, 163, 178)),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui
                                        .add_enabled(
                                            has_media && !exporting,
                                            egui::Button::new("Reset").small(),
                                        )
                                        .on_hover_text("Reset range to full video")
                                        .clicked()
                                    {
                                        self.reset_trim();
                                    }
                                });
                            });

                            if has_media && (!self.trim_start_valid || !self.trim_end_valid) {
                                ui.label(
                                    RichText::new("Use MM:SS.mmm, HH:MM:SS.mmm, or seconds")
                                        .size(11.0)
                                        .color(Color32::from_rgb(248, 150, 156)),
                                );
                            } else if has_media && self.trim_end_secs <= self.trim_start_secs {
                                ui.label(
                                    RichText::new("End must be after Start")
                                        .size(11.0)
                                        .color(Color32::from_rgb(248, 150, 156)),
                                );
                            }

                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);

                            // ---- MODE TABS: EXPORT | TEXT | IMAGES | EFFECTS ----
                            ui.horizontal(|ui| {
                                let tab_w = ((ui.available_width() - 22.0) / 4.0).max(56.0);
                                let export_selected = self.side_tab == SideTab::Export;
                                let text_selected = self.side_tab == SideTab::Text;
                                let images_selected = self.side_tab == SideTab::Images;
                                let effects_selected = self.side_tab == SideTab::Effects;
                                let text_on = self.caption.is_enabled();
                                let active_img_count = if self.images_enabled {
                                    self.overlays.iter().filter(|o| o.enabled).count()
                                } else {
                                    0
                                };
                                let images_on = active_img_count > 0;
                                let images_label = if active_img_count > 0 {
                                    format!("Img({active_img_count})")
                                } else {
                                    "Images".to_string()
                                };
                                let active_fx_count = self
                                    .effects
                                    .iter()
                                    .filter(|e| e.enabled)
                                    .count()
                                    + self.speed_regions.iter().filter(|r| r.enabled).count()
                                    + self.audio_effect_regions.iter().filter(|a| a.enabled).count();
                                let fx_on = active_fx_count > 0;
                                let fx_label = if active_fx_count > 0 {
                                    format!("FX({active_fx_count})")
                                } else {
                                    "FX/Spd".to_string()
                                };

                                // Export tab
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Export").strong().color(if export_selected {
                                                Color32::WHITE
                                            } else {
                                                theme::text_secondary()
                                            }),
                                        )
                                        .fill(if export_selected {
                                            theme::cyan_fill()
                                        } else {
                                            theme::bg_btn_idle()
                                        })
                                        .stroke(if export_selected {
                                            Stroke::new(1.3_f32, theme::cyan())
                                        } else {
                                            Stroke::new(1.0_f32, theme::border_well())
                                        })
                                        .min_size(Vec2::new(tab_w, 28.0)),
                                    )
                                    .clicked()
                                {
                                    self.side_tab = SideTab::Export;
                                }

                                // Text tab (highlighted emerald when turned ON)
                                let (text_fill, text_stroke, text_fg) = if text_selected {
                                    (
                                        theme::cyan_fill(),
                                        Stroke::new(
                                            1.6_f32,
                                            if text_on { theme::emerald() } else { theme::cyan() },
                                        ),
                                        Color32::WHITE,
                                    )
                                } else if text_on {
                                    (
                                        theme::emerald_fill(),
                                        Stroke::new(1.2_f32, theme::emerald()),
                                        theme::emerald_bright(),
                                    )
                                } else {
                                    (
                                        theme::bg_btn_idle(),
                                        Stroke::new(1.0_f32, theme::border_well()),
                                        theme::text_secondary(),
                                    )
                                };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Text").strong().color(text_fg),
                                        )
                                        .fill(text_fill)
                                        .stroke(text_stroke)
                                        .min_size(Vec2::new(tab_w, 28.0)),
                                    )
                                    .on_hover_text(if text_on {
                                        "Text overlay is ON"
                                    } else {
                                        "Text overlay is OFF"
                                    })
                                    .clicked()
                                {
                                    self.side_tab = SideTab::Text;
                                }

                                // Images tab (highlighted emerald when turned ON with active image(s))
                                let (img_fill, img_stroke, img_fg) = if images_selected {
                                    (
                                        theme::cyan_fill(),
                                        Stroke::new(
                                            1.6_f32,
                                            if images_on { theme::emerald() } else { theme::cyan() },
                                        ),
                                        Color32::WHITE,
                                    )
                                } else if images_on {
                                    (
                                        theme::emerald_fill(),
                                        Stroke::new(1.2_f32, theme::emerald()),
                                        theme::emerald_bright(),
                                    )
                                } else {
                                    (
                                        theme::bg_btn_idle(),
                                        Stroke::new(1.0_f32, theme::border_well()),
                                        theme::text_secondary(),
                                    )
                                };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(images_label).strong().color(img_fg),
                                        )
                                        .fill(img_fill)
                                        .stroke(img_stroke)
                                        .min_size(Vec2::new(tab_w, 28.0)),
                                    )
                                    .on_hover_text(if images_on {
                                        "Image overlays are ON"
                                    } else {
                                        "Image overlays are OFF"
                                    })
                                    .clicked()
                                {
                                    self.side_tab = SideTab::Images;
                                }

                                // Effects tab (highlighted violet when any effect is active)
                                let (fx_fill, fx_stroke, fx_fg) = if effects_selected {
                                    (
                                        theme::cyan_fill(),
                                        Stroke::new(
                                            1.6_f32,
                                            if fx_on { theme::violet() } else { theme::cyan() },
                                        ),
                                        Color32::WHITE,
                                    )
                                } else if fx_on {
                                    (
                                        theme::violet_dim_bg(),
                                        Stroke::new(1.2_f32, theme::violet()),
                                        Color32::from_rgb(218, 186, 255),
                                    )
                                } else {
                                    (
                                        theme::bg_btn_idle(),
                                        Stroke::new(1.0_f32, theme::border_well()),
                                        theme::text_secondary(),
                                    )
                                };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(fx_label).strong().color(fx_fg),
                                        )
                                        .fill(fx_fill)
                                        .stroke(fx_stroke)
                                        .min_size(Vec2::new(tab_w, 28.0)),
                                    )
                                    .on_hover_text("Timed video effects (Zoom, Flash, Shake, Blur, RGB Split, etc.) & Timed Speed Up / Slow-Mo Regions")
                                    .clicked()
                                {
                                    self.side_tab = SideTab::Effects;
                                }
                            });

                            ui.add_space(8.0);

                            if self.side_tab == SideTab::Text {
                                self.render_text_editor_controls(ui, ctx, exporting);
                                ui.add_space(10.0);
                                ui.separator();
                                ui.add_space(8.0);
                            } else if self.side_tab == SideTab::Images {
                                self.render_images_controls(ui, ctx, exporting);
                                ui.add_space(10.0);
                                ui.separator();
                                ui.add_space(8.0);
                            } else if self.side_tab == SideTab::Effects {
                                self.render_effects_controls(ui, ctx, exporting);
                                ui.add_space(10.0);
                                ui.separator();
                                ui.add_space(8.0);
                            }

                            if self.side_tab == SideTab::Export {
                            // ---- EXPORT SETTINGS ----
                            ui.label(theme::section_heading("EXPORT SETTINGS"));
                            ui.add_space(6.0);

                            // Output kind switcher: Video | Animated Image | Still Image
                            ui.add_enabled_ui(!exporting, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    let is_vid = self.export_kind == ExportKind::Video;
                                    let is_anim = self.export_kind == ExportKind::AnimatedImage;
                                    let is_img = self.export_kind == ExportKind::StillImage;
                                    if ui
                                        .selectable_label(is_vid, RichText::new("Video").strong())
                                        .clicked()
                                    {
                                        self.export_kind = ExportKind::Video;
                                    }
                                    if ui
                                        .selectable_label(
                                            is_anim,
                                            RichText::new("GIF / WebP / AVIF / APNG").strong(),
                                        )
                                        .clicked()
                                    {
                                        self.export_kind = ExportKind::AnimatedImage;
                                    }
                                    if ui
                                        .selectable_label(is_img, RichText::new("Image").strong())
                                        .on_hover_text(
                                            "Export a single frame at the current (or custom) timestamp as PNG, WebP, AVIF, or JPEG with all modifications",
                                        )
                                        .clicked()
                                    {
                                        self.export_kind = ExportKind::StillImage;
                                        if self.still_use_current_time && self.player.has_media() {
                                            let p = self.player.position_secs();
                                            self.still_time_secs = p;
                                            self.still_time_input = format_timestamp(p, true);
                                            self.still_time_valid = true;
                                        }
                                    }
                                });
                                ui.add_space(6.0);

                                if self.export_kind == ExportKind::AnimatedImage {
                                    self.render_anim_export_controls(ui);
                                }
                                if self.export_kind == ExportKind::StillImage {
                                    self.render_still_image_export_controls(ui, ctx);
                                }

                                if self.export_kind == ExportKind::Video {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.checkbox(&mut self.export_include_video, "Include Video")
                                            .on_hover_text(
                                                "Uncheck to turn off video and export ONLY the audio from the clip & overlays",
                                            );
                                        if !self.export_include_video {
                                            ui.label(
                                                RichText::new("Audio Only")
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(theme::violet()),
                                            );
                                        }
                                    });
                                    if !self.export_include_video {
                                        ui.add_space(4.0);
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Format").size(11.5));
                                            for ext in ["mp3", "m4a", "wav", "flac", "ogg"] {
                                                let sel = self.export_audio_only_ext == ext;
                                                if ui
                                                    .selectable_label(sel, ext.to_uppercase())
                                                    .clicked()
                                                {
                                                    self.export_audio_only_ext = ext.to_string();
                                                }
                                            }
                                        });
                                        ui.add_space(4.0);
                                    }
                                }

                                if self.export_kind == ExportKind::Video && self.export_include_video {
                                let prev_codec = self.export_codec;
                                let prev_quality = self.export_quality;

                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Codec"));
                                    egui::ComboBox::from_id_salt("export_codec_combo")
                                        .width(ui.available_width())
                                        .selected_text(self.export_codec.label())
                                        .show_ui(ui, |ui| {
                                            for codec in CodecPreset::ALL {
                                                let avail = codec.is_available(&self.available_encoders);
                                                let text = if avail {
                                                    codec.label().to_string()
                                                } else {
                                                    format!("{} (unavailable)", codec.label())
                                                };
                                                ui.add_enabled_ui(avail, |ui| {
                                                    ui.selectable_value(&mut self.export_codec, codec, text);
                                                });
                                            }
                                        });
                                });

                                ui.add_space(6.0);

                                // Quality presets
                                let target_controls_quality =
                                    self.export_web_optimize && self.export_codec != CodecPreset::Ffv1;
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Quality"));
                                    ui.add_enabled_ui(!target_controls_quality, |ui| {
                                        egui::ComboBox::from_id_salt("export_quality_combo")
                                            .width(ui.available_width())
                                            .selected_text(if target_controls_quality {
                                                "Auto (Target Size)".to_string()
                                            } else {
                                                self.export_quality.label().to_string()
                                            })
                                            .show_ui(ui, |ui| {
                                                for q in QualityPreset::ALL {
                                                    ui.selectable_value(
                                                        &mut self.export_quality,
                                                        q,
                                                        q.label(),
                                                    );
                                                }
                                            });
                                    });
                                });

                                if self.export_codec != prev_codec || self.export_quality != prev_quality {
                                    self.export_advanced = AdvancedExportSettings::from_preset(
                                        self.export_codec,
                                        self.export_quality,
                                        &self.available_encoders,
                                    );
                                }

                                // Live readout of active encoder settings for this mode
                                let live_budget = if target_controls_quality && out_len > 0.05 {
                                    self.parsed_target_mb().map(|mb| {
                                        compute_bitrate_budget(
                                            mb,
                                            out_len,
                                            self.has_export_audio(),
                                        )
                                    })
                                } else {
                                    None
                                };
                                let preset_defaults = AdvancedExportSettings::from_preset(
                                    self.export_codec,
                                    self.export_quality,
                                    &self.available_encoders,
                                );
                                let is_modified = self.export_advanced != preset_defaults;
                                let summary_text = self.export_advanced.summary(
                                    self.export_codec,
                                    &self.available_encoders,
                                    self.export_web_optimize,
                                    live_budget,
                                );

                                ui.add_space(4.0);
                                theme::telemetry_badge_frame().show(ui, |ui| {
                                    let label = if is_modified {
                                        format!("{summary_text}  (custom)")
                                    } else {
                                        summary_text
                                    };
                                    ui.label(
                                        RichText::new(label)
                                            .monospace()
                                            .size(11.0)
                                            .color(theme::cyan_bright()),
                                    );
                                });

                                if self.export_codec == CodecPreset::H264
                                    && self.export_quality == QualityPreset::Lossless
                                    && !target_controls_quality
                                    && !self.available_encoders.has("libx264")
                                {
                                    ui.label(
                                        RichText::new("Note: OpenH264 uses high-bitrate mode; pick AV1, VP9, or FFV1 for bit-exact lossless.")
                                            .size(11.0)
                                            .color(Color32::from_rgb(176, 184, 198)),
                                    );
                                }

                                // Advanced editable quality settings dropdown
                                ui.add_space(4.0);
                                egui::CollapsingHeader::new(
                                    RichText::new(if is_modified {
                                        "Advanced Settings (modified)"
                                    } else {
                                        "Advanced Settings"
                                    })
                                    .size(12.0),
                                )
                                .default_open(false)
                                .show(ui, |ui| {
                                    let encoder = self
                                        .export_codec
                                        .resolve_video_encoder(&self.available_encoders)
                                        .unwrap_or("");

                                    theme::well_frame().show(ui, |ui| {
                                            // Lossless toggle
                                            if encoder_supports_lossless(encoder) && encoder != "ffv1" {
                                                ui.add_enabled_ui(!target_controls_quality, |ui| {
                                                    ui.checkbox(
                                                        &mut self.export_advanced.lossless,
                                                        "Lossless encoding",
                                                    );
                                                });
                                            }

                                            // CRF or Video Bitrate
                                            if encoder_supports_crf(encoder) {
                                                ui.add_enabled_ui(
                                                    !target_controls_quality
                                                        && !self.export_advanced.lossless,
                                                    |ui| {
                                                        ui.horizontal(|ui| {
                                                            ui.add_sized([72.0, 20.0], egui::Label::new("CRF"));
                                                            let mut crf_val = self
                                                                .export_advanced
                                                                .crf
                                                                .unwrap_or(24);
                                                            let max_crf = encoder_crf_max(encoder);
                                                            if ui
                                                                .add(
                                                                    egui::DragValue::new(&mut crf_val)
                                                                        .range(0..=max_crf),
                                                                )
                                                                .on_hover_text(
                                                                    "Lower = higher quality & larger file",
                                                                )
                                                                .changed()
                                                            {
                                                                self.export_advanced.crf =
                                                                    Some(crf_val);
                                                            }
                                                            ui.label(
                                                                RichText::new(format!("(0–{max_crf})"))
                                                                    .size(11.0)
                                                                    .color(Color32::from_rgb(
                                                                        130, 138, 154,
                                                                    )),
                                                            );
                                                        });
                                                    },
                                                );
                                            } else if encoder == "libopenh264" {
                                                ui.add_enabled_ui(!target_controls_quality, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.add_sized(
                                                            [72.0, 20.0],
                                                            egui::Label::new("Bitrate"),
                                                        );
                                                        let mut kbps = self
                                                            .export_advanced
                                                            .video_bitrate_kbps
                                                            .unwrap_or(4000);
                                                        if ui
                                                            .add(
                                                                egui::DragValue::new(&mut kbps)
                                                                    .range(200..=100_000)
                                                                    .speed(100.0)
                                                                    .suffix(" kbps"),
                                                            )
                                                            .changed()
                                                        {
                                                            self.export_advanced
                                                                .video_bitrate_kbps = Some(kbps);
                                                        }
                                                    });
                                                });
                                            }

                                            // Encoder preset / cpu-used / profile
                                            let choices = preset_choices_for_encoder(encoder);
                                            if !choices.is_empty() {
                                                ui.horizontal(|ui| {
                                                    let label_title = match preset_short_label(encoder) {
                                                        "cpu-used" => "CPU Used",
                                                        "profile" => "Profile",
                                                        _ => "Preset",
                                                    };
                                                    ui.add_sized(
                                                        [72.0, 20.0],
                                                        egui::Label::new(label_title),
                                                    );
                                                    egui::ComboBox::from_id_salt("adv_preset_combo")
                                                        .width(ui.available_width())
                                                        .selected_text(&self.export_advanced.encoder_preset)
                                                        .show_ui(ui, |ui| {
                                                            for &choice in choices {
                                                                ui.selectable_value(
                                                                    &mut self.export_advanced.encoder_preset,
                                                                    choice.to_string(),
                                                                    choice,
                                                                );
                                                            }
                                                        });
                                                });
                                            }

                                            // Pixel format
                                            if encoder != "ffv1" {
                                                let pix_locked =
                                                    self.export_web_optimize || encoder == "libopenh264";
                                                ui.horizontal(|ui| {
                                                    ui.add_sized([72.0, 20.0], egui::Label::new("Pix Fmt"));
                                                    ui.add_enabled_ui(!pix_locked, |ui| {
                                                        let shown = if pix_locked {
                                                            "yuv420p"
                                                        } else {
                                                            self.export_advanced.pix_fmt.as_str()
                                                        };
                                                        egui::ComboBox::from_id_salt("adv_pixfmt_combo")
                                                            .width(ui.available_width())
                                                            .selected_text(shown)
                                                            .show_ui(ui, |ui| {
                                                                for fmt in [
                                                                    "yuv420p",
                                                                    "yuv420p10le",
                                                                    "yuv444p",
                                                                ] {
                                                                    ui.selectable_value(
                                                                        &mut self.export_advanced.pix_fmt,
                                                                        fmt.to_string(),
                                                                        fmt,
                                                                    );
                                                                }
                                                            });
                                                    });
                                                });
                                            }

                                            // Audio bitrate
                                            if self.export_codec != CodecPreset::Ffv1 {
                                                ui.add_enabled_ui(!target_controls_quality, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.add_sized(
                                                            [72.0, 20.0],
                                                            egui::Label::new("Audio"),
                                                        );
                                                        ui.add(
                                                            egui::DragValue::new(
                                                                &mut self
                                                                    .export_advanced
                                                                    .audio_bitrate_kbps,
                                                            )
                                                            .range(32..=512)
                                                            .speed(8.0)
                                                            .suffix(" kbps"),
                                                        );
                                                    });
                                                });
                                            }

                                            // Extra FFmpeg args
                                            ui.add_space(3.0);
                                            ui.label(
                                                RichText::new("Extra FFmpeg args")
                                                    .size(11.0)
                                                    .color(Color32::from_rgb(154, 163, 178)),
                                            );
                                            ui.add(
                                                egui::TextEdit::singleline(
                                                    &mut self.export_advanced.extra_args,
                                                )
                                                .desired_width(ui.available_width())
                                                .font(egui::TextStyle::Monospace)
                                                .hint_text("e.g. -g 60 -svtav1-params tune=0"),
                                            );

                                            if is_modified {
                                                ui.add_space(4.0);
                                                if ui
                                                    .small_button("Reset to Preset Defaults")
                                                    .clicked()
                                                {
                                                    self.export_advanced = preset_defaults;
                                                }
                                            }
                                        });
                                });
                                } // end Video codec/quality block

                                ui.add_space(6.0);

                                // Speed multiplier & Output FPS (only for Video and Animated Image)
                                if self.export_kind != ExportKind::StillImage {
                                ui.horizontal_wrapped(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Speed"));
                                    let speed_ok = self.parsed_speed().is_some();
                                    let mut edit =
                                        egui::TextEdit::singleline(&mut self.export_speed_input)
                                            .desired_width(54.0)
                                            .font(egui::TextStyle::Monospace)
                                            .hint_text("1.0");
                                    if !speed_ok {
                                        edit = edit.text_color(Color32::from_rgb(248, 130, 138));
                                    }
                                    ui.add(edit)
                                        .on_hover_text("Global playback & export speed multiplier (previews live)");
                                    ui.label("×");

                                    for preset in ["0.5", "1.0", "1.5", "2.0"] {
                                        if ui.small_button(format!("{preset}×")).clicked() {
                                            self.export_speed_input = preset.to_string();
                                        }
                                    }
                                });
                                // Output FPS selector (Auto preserves source/overlay max FPS up to 240)
                                ui.horizontal_wrapped(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Output FPS"));
                                    if ui
                                        .selectable_label(self.output_fps.is_none(), "Auto")
                                        .on_hover_text("Match source clip / highest overlay FPS (up to 240 FPS)")
                                        .clicked()
                                    {
                                        self.output_fps = None;
                                    }
                                    for fps_p in [24.0_f64, 30.0, 48.0, 60.0] {
                                        let active = self
                                            .output_fps
                                            .is_some_and(|v| (v - fps_p).abs() < 0.01);
                                        if ui
                                            .selectable_label(active, format!("{fps_p:.0}"))
                                            .clicked()
                                        {
                                            self.output_fps = Some(fps_p);
                                            self.output_fps_custom = format!("{fps_p:.0}");
                                        }
                                    }
                                    let resp = ui
                                        .add(
                                            egui::TextEdit::singleline(&mut self.output_fps_custom)
                                                .desired_width(42.0)
                                                .font(egui::TextStyle::Monospace)
                                                .hint_text("fps"),
                                        )
                                        .on_hover_text("Custom output frame rate (1–240 FPS)");
                                    if resp.changed() {
                                        if let Ok(v) = self.output_fps_custom.trim().parse::<f64>() {
                                            if v.is_finite() && (1.0..=240.0).contains(&v) {
                                                self.output_fps = Some(v);
                                            }
                                        }
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.add_sized([74.0, 18.0], egui::Label::new(""));
                                    let sr_count = self.speed_regions.iter().filter(|r| r.enabled).count();
                                    let lbl = if sr_count == 0 {
                                        "+ Timed Speed Zone".to_string()
                                    } else {
                                        format!("Timed Speed Zones ({sr_count})")
                                    };
                                    if ui
                                        .small_button(RichText::new(lbl).color(theme::amber()))
                                        .on_hover_text("Speed up or slow down specific sections of the clip (opens FX & Speed tab)")
                                        .clicked()
                                    {
                                        if self.speed_regions.is_empty() && self.player.has_media() {
                                            let dur_max = self.player.duration_secs().max(0.1);
                                            let cur_pos = self.player.position_secs().clamp(0.0, dur_max);
                                            let id = self.next_speed_region_id;
                                            self.next_speed_region_id += 1;
                                            let s = cur_pos.clamp(0.0, (dur_max - 0.1).max(0.0));
                                            let e = (s + 2.0).min(dur_max).max((s + 0.1).min(dur_max));
                                            self.speed_regions.push(SpeedRegion {
                                                id,
                                                start_secs: s,
                                                end_secs: e,
                                                speed: 2.0,
                                                enabled: true,
                                            });
                                            self.selected_speed_region_id = Some(id);
                                        }
                                        self.side_tab = SideTab::Effects;
                                    }
                                });
                                } // end non-StillImage speed/FPS controls

                                ui.add_space(6.0);

                                // Resolution selector (up to 4K)
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Resolution"));
                                    egui::ComboBox::from_id_salt("export_res_combo")
                                        .width(ui.available_width())
                                        .selected_text(self.export_resolution.label())
                                        .show_ui(ui, |ui| {
                                            for res in ResolutionPreset::ALL {
                                                ui.selectable_value(
                                                    &mut self.export_resolution,
                                                    res,
                                                    res.label(),
                                                );
                                            }
                                        });
                                });

                                if self.export_resolution == ResolutionPreset::Custom {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 22.0], egui::Label::new(""));
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.export_custom_w_input,
                                            )
                                            .desired_width(64.0)
                                            .hint_text("W (auto)"),
                                        );
                                        ui.label("×");
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.export_custom_h_input,
                                            )
                                            .desired_width(64.0)
                                            .hint_text("H (auto)"),
                                        );
                                    });
                                }

                                ui.add_space(4.0);

                                // Aspect ratio selector (Original / 16:9 / 4:3 / Custom)
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 20.0], egui::Label::new("Aspect"));
                                    for ar in AspectRatioMode::ALL {
                                        ui.selectable_value(
                                            &mut self.export_aspect_ratio,
                                            ar,
                                            ar.label(),
                                        );
                                    }
                                });

                                if self.export_aspect_ratio == AspectRatioMode::Custom {
                                    ui.add_space(3.0);
                                    let custom_ar_res = self.parsed_custom_aspect();
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 20.0], egui::Label::new("Ratio"));
                                        let mut edit = egui::TextEdit::singleline(
                                            &mut self.export_custom_aspect_input,
                                        )
                                        .desired_width(72.0)
                                        .font(egui::TextStyle::Monospace)
                                        .hint_text("9:16");
                                        if custom_ar_res.is_err() {
                                            edit = edit.text_color(Color32::from_rgb(248, 130, 138));
                                        }
                                        ui.add(edit)
                                            .on_hover_text("Type any aspect ratio like 9:16, 21:9, 1:1, or 2.35");
                                        for quick in ["9:16", "1:1", "21:9"] {
                                            if ui.small_button(quick).clicked() {
                                                self.export_custom_aspect_input = quick.to_string();
                                            }
                                        }
                                    });
                                    if let Err(err) = custom_ar_res {
                                        ui.label(
                                            RichText::new(err)
                                                .size(11.0)
                                                .color(Color32::from_rgb(248, 150, 156)),
                                        );
                                    }
                                }

                                if self.export_aspect_ratio != AspectRatioMode::Original {
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 20.0], egui::Label::new("Fit"));
                                        ui.selectable_value(
                                            &mut self.export_aspect_fit,
                                            AspectFitMode::Crop,
                                            AspectFitMode::Crop.label(),
                                        );
                                        ui.selectable_value(
                                            &mut self.export_aspect_fit,
                                            AspectFitMode::Pad,
                                            AspectFitMode::Pad.label(),
                                        );
                                    });
                                }

                                // Live computed output dimensions readout
                                if let Some(info) = self.player.media_info() {
                                    let cw = self.export_custom_w_input.trim().parse::<u32>().ok();
                                    let ch = self.export_custom_h_input.trim().parse::<u32>().ok();
                                    let custom_aspect = self.resolved_custom_aspect();
                                    let (ow, oh) = compute_target_video_size(
                                        info.width,
                                        info.height,
                                        self.export_resolution,
                                        self.export_aspect_ratio,
                                        custom_aspect,
                                        cw,
                                        ch,
                                    );
                                    ui.label(
                                        RichText::new(format!("Output frame: {ow} × {oh}"))
                                            .monospace()
                                            .size(11.0)
                                            .color(Color32::from_rgb(132, 142, 160)),
                                    );
                                }

                                if self.export_kind == ExportKind::Video {
                                ui.add_space(10.0);

                                // Source Clip Audio boost, pitch, and mute sections
                                self.render_source_audio_card(ui, ctx);

                                ui.add_space(10.0);

                                // External Audio loader & mix controls
                                self.render_external_audio_card(ui, ctx);

                                if self.export_include_video {
                                ui.add_space(10.0);

                                // Target filesize (with web faststart optimization)
                                let web_resp = ui.checkbox(
                                    &mut self.export_web_optimize,
                                    RichText::new("Target filesize").strong(),
                                );
                                if web_resp.changed()
                                    && self.export_web_optimize
                                    && self.export_codec == CodecPreset::Ffv1
                                {
                                    self.export_codec = CodecPreset::H264;
                                    self.export_advanced = AdvancedExportSettings::from_preset(
                                        self.export_codec,
                                        self.export_quality,
                                        &self.available_encoders,
                                    );
                                }

                                if self.export_web_optimize {
                                    ui.add_space(4.0);
                                    theme::well_frame().show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label("Target size");
                                                let mb_ok = self.parsed_target_mb().is_some();
                                                let mut edit = egui::TextEdit::singleline(
                                                    &mut self.export_target_mb_input,
                                                )
                                                .desired_width(58.0)
                                                .font(egui::TextStyle::Monospace)
                                                .hint_text("8.0");
                                                if !mb_ok {
                                                    edit = edit.text_color(Color32::from_rgb(
                                                        248, 130, 138,
                                                    ));
                                                }
                                                ui.add(edit);
                                                ui.label("MB");
                                            });
                                            ui.add_space(4.0);
                                            ui.horizontal_wrapped(|ui| {
                                                for preset in ["8", "10", "15", "25", "50"] {
                                                    if ui.small_button(format!("{preset} MB")).clicked() {
                                                        self.export_target_mb_input =
                                                            format!("{preset}.0");
                                                    }
                                                }
                                            });
                                            ui.add_space(3.0);
                                            ui.checkbox(
                                                &mut self.export_allow_resize,
                                                "Allow resolution resizing",
                                            )
                                            .on_hover_text(
                                                "ON (default): may lower resolution on very small target sizes to keep video crisp.\nOFF: keeps exact resolution and crushes bitrate strictly to hit target size.",
                                            );
                                            if let Some(mb) = self.parsed_target_mb() {
                                                if out_len > 0.05 {
                                                    let has_aud = self.has_export_audio();
                                                    let b = compute_bitrate_budget(
                                                        mb, out_len, has_aud,
                                                    );
                                                    let detail = if b.audio_kbps > 0 {
                                                        format!(
                                                            "~{} kbps video + {} kbps audio • faststart",
                                                            b.video_kbps, b.audio_kbps
                                                        )
                                                    } else {
                                                        format!(
                                                            "~{} kbps video (no audio) • faststart",
                                                            b.video_kbps
                                                        )
                                                    };
                                                    ui.add_space(3.0);
                                                    ui.label(
                                                        RichText::new(detail)
                                                            .size(11.0)
                                                            .color(Color32::from_rgb(138, 174, 232)),
                                                    );
                                                }
                                            }
                                        });
                                }
                                }
                                } // end Video web_optimize block
                                else {
                                    ui.add_space(10.0);
                                    self.render_anim_target_filesize_control(ui);
                                }
                            });

                            ui.add_space(10.0);
                            ui.separator();
                            ui.add_space(8.0);

                            // ---- INCLUDED TRACKS SUMMARY ----
                            ui.label(theme::section_heading("INCLUDED"));
                            ui.add_space(4.0);

                            let active_ext_count =
                                self.external_audios.iter().filter(|e| e.enabled).count();
                            let audio_desc = if self.export_kind == ExportKind::AnimatedImage {
                                "None (animated image)".to_string()
                            } else if self.export_kind == ExportKind::StillImage {
                                "None (still image)".to_string()
                            } else if active_ext_count > 0 {
                                if self.mute_video_audio {
                                    format!("{active_ext_count} external track(s) (original muted)")
                                } else {
                                    format!("Video + {active_ext_count} external track(s)")
                                }
                            } else if self.mute_video_audio {
                                "Muted".to_string()
                            } else {
                                self.player
                                    .media_info()
                                    .and_then(|m| {
                                        self.player
                                            .selected_audio_track()
                                            .and_then(|i| m.audio_tracks.get(i))
                                            .map(|t| t.label())
                                    })
                                    .unwrap_or_else(|| "None".to_string())
                            };
                            let sub_desc = self
                                .player
                                .media_info()
                                .and_then(|m| {
                                    self.player
                                        .selected_subtitle_track()
                                        .and_then(|i| m.subtitle_tracks.get(i))
                                        .map(|t| t.label())
                                })
                                .unwrap_or_else(|| "Off".to_string());

                            ui.label(
                                RichText::new(format!("Audio:  {audio_desc}"))
                                    .size(12.0)
                                    .color(if active_ext_count > 0
                                        && self.export_kind == ExportKind::Video
                                    {
                                        Color32::from_rgb(148, 194, 255)
                                    } else {
                                        Color32::from_rgb(186, 194, 208)
                                    }),
                            );
                            ui.label(
                                RichText::new(format!("Subs:   {sub_desc}"))
                                    .size(12.0)
                                    .color(Color32::from_rgb(186, 194, 208)),
                            );
                            let cap_desc = if self.caption.is_active() {
                                format!(
                                    "{} ({})",
                                    self.caption.mode.label(),
                                    if self.caption.has_any_outline() {
                                        "outlined"
                                    } else {
                                        "no outline"
                                    }
                                )
                            } else {
                                "Off".to_string()
                            };
                            ui.label(
                                RichText::new(format!("Text:   {cap_desc}"))
                                    .size(12.0)
                                    .color(if self.caption.is_active() {
                                        Color32::from_rgb(148, 194, 255)
                                    } else {
                                        Color32::from_rgb(186, 194, 208)
                                    }),
                            );
                            let active_imgs = if self.images_enabled {
                                self.overlays.iter().filter(|o| o.enabled).count()
                            } else {
                                0
                            };
                            let imgs_desc = if !self.images_enabled && !self.overlays.is_empty() {
                                "Off".to_string()
                            } else if active_imgs == 0 {
                                "None".to_string()
                            } else if active_imgs == 1 {
                                "1 image overlay".to_string()
                            } else {
                                format!("{active_imgs} image overlays")
                            };
                            ui.label(
                                RichText::new(format!("Images: {imgs_desc}"))
                                    .size(12.0)
                                    .color(if active_imgs > 0 {
                                        Color32::from_rgb(148, 194, 255)
                                    } else {
                                        Color32::from_rgb(186, 194, 208)
                                    }),
                            );
                            } // end SideTab::Export

                            ui.add_space(12.0);

                            // ---- EXPORT PROGRESS / BUTTON ----
                            if let Some(st) = &self.export_status {
                                ui.label(RichText::new(&st.message).size(12.0));
                                ui.add_space(4.0);
                                ui.add(
                                    ProgressBar::new(st.progress)
                                        .fill(theme::cyan())
                                        .desired_width(ui.available_width())
                                        .desired_height(12.0),
                                );
                                ui.add_space(8.0);
                                let cancel_btn = ui.add(
                                    egui::Button::new(
                                        RichText::new("Cancel Export")
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(theme::crimson_fill())
                                    .stroke(Stroke::new(1.0_f32, theme::crimson()))
                                    .min_size(Vec2::new(ui.available_width(), 34.0)),
                                );
                                if cancel_btn.clicked() {
                                    self.cancel_export();
                                }
                            } else {
                                let format_available = match self.export_kind {
                                    ExportKind::Video => {
                                        self.export_codec.is_available(&self.available_encoders)
                                    }
                                    ExportKind::AnimatedImage => {
                                        self.anim_format.is_available(&self.available_encoders)
                                    }
                                    ExportKind::StillImage => {
                                        self.still_format.is_available(&self.available_encoders)
                                    }
                                };
                                let can_export = has_media
                                    && !self.is_loading()
                                    && self.save_dialog_rx.is_none()
                                    && self.custom_aspect_is_valid()
                                    && format_available
                                    && if self.export_kind == ExportKind::StillImage {
                                        self.still_use_current_time || self.still_time_valid
                                    } else {
                                        self.trim_start_valid
                                            && self.trim_end_valid
                                            && self.trim_end_secs > self.trim_start_secs + 0.05
                                            && self.parsed_speed().is_some()
                                    };

                                let btn_label = match self.export_kind {
                                    ExportKind::Video => "Export Video...".to_string(),
                                    ExportKind::AnimatedImage => {
                                        format!("Export {}...", self.anim_format.short_name())
                                    }
                                    ExportKind::StillImage => {
                                        format!("Export {}...", self.still_format.label())
                                    }
                                };

                                let export_btn = ui.add_enabled(
                                    can_export,
                                    egui::Button::new(
                                        RichText::new(btn_label)
                                            .strong()
                                            .size(14.0)
                                            .color(Color32::WHITE),
                                    )
                                    .fill(theme::cyan_fill())
                                    .stroke(Stroke::new(1.2_f32, theme::cyan()))
                                    .min_size(Vec2::new(ui.available_width(), 36.0)),
                                );
                                if export_btn.clicked() {
                                    self.open_export_save_dialog(ctx);
                                }
                            }
                        });
                    });
                theme::paint_top_glow_line(
                    ui.painter(),
                    panel_resp.response.rect,
                    theme::cyan(),
                    theme::violet(),
                );
            });
    }

    pub(in crate::app) fn render_anim_target_filesize_control(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(
            &mut self.export_web_optimize,
            RichText::new("Target filesize").strong(),
        );
        if self.export_web_optimize {
            ui.add_space(4.0);
            theme::well_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Target size");
                    let mb_ok = self.parsed_target_mb().is_some();
                    let mut edit = egui::TextEdit::singleline(&mut self.export_target_mb_input)
                        .desired_width(58.0)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("8.0");
                    if !mb_ok {
                        edit = edit.text_color(theme::crimson());
                    }
                    ui.add(edit);
                    ui.label("MB");
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for preset in ["2", "8", "10", "15", "25"] {
                        if ui.small_button(format!("{preset} MB")).clicked() {
                            self.export_target_mb_input = format!("{preset}.0");
                        }
                    }
                });
                ui.add_space(3.0);
                ui.checkbox(&mut self.export_allow_resize, "Allow resolution resizing")
                    .on_hover_text(
                        "ON (default): may lower dimensions to hit target size cleanly.\nOFF: keeps exact dimensions and crushes quality/FPS strictly to hit target size.",
                    );
                ui.add_space(2.0);
                ui.label(
                    RichText::new(if self.export_allow_resize {
                        "Automatically lowers quality, dimensions, or FPS if output exceeds limit."
                    } else {
                        "Keeps exact resolution; crushes quality/FPS only to fit target limit."
                    })
                    .size(10.5)
                    .color(theme::text_secondary()),
                );
            });
        }
    }
}
