use super::super::*;

impl ClipatronApp {
    pub(in crate::app) fn render_still_image_export_controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        // Format selector: PNG | WebP | AVIF | JPEG
        ui.horizontal_wrapped(|ui| {
            ui.add_sized([74.0, 22.0], egui::Label::new("Format"));
            for fmt in StillImageFormat::ALL {
                let avail = fmt.is_available(&self.available_encoders);
                ui.add_enabled_ui(avail, |ui| {
                    if ui
                        .selectable_label(self.still_format == fmt, fmt.label())
                        .clicked()
                    {
                        self.still_format = fmt;
                        self.still_advanced.apply_preset(fmt, self.still_quality);
                    }
                });
            }
        });

        ui.add_space(4.0);

        // Quality selector (disabled automatically when Target filesize is active, matching Video export)
        let still_target_controls_q = self.export_web_optimize;
        ui.horizontal(|ui| {
            ui.add_sized([74.0, 22.0], egui::Label::new("Quality"));
            ui.add_enabled_ui(!still_target_controls_q, |ui| {
                egui::ComboBox::from_id_salt("still_quality_combo")
                    .width(ui.available_width())
                    .selected_text(if still_target_controls_q {
                        "Auto (Target Size)"
                    } else {
                        self.still_quality.label()
                    })
                    .show_ui(ui, |ui| {
                        for preset in QualityPreset::ALL {
                            let resp = ui.selectable_value(
                                &mut self.still_quality,
                                preset,
                                preset.label(),
                            );
                            if resp.clicked() {
                                self.still_advanced
                                    .apply_preset(self.still_format, self.still_quality);
                            }
                        }
                    });
            });
        });

        ui.add_space(4.0);
        theme::well_frame().show(ui, |ui| {
            ui.label(
                RichText::new(
                    self.still_advanced
                        .summary(self.still_format, &self.available_encoders),
                )
                .monospace()
                .size(11.0)
                .color(theme::text_secondary()),
            );
        });

        ui.add_space(6.0);

        // Frame Timestamp selector: current timeline playhead OR custom timestamp (auto-seeks!)
        theme::well_frame().show(ui, |ui| {
            let cur_pos = self.player.position_secs();
            let fps = self.player.media_info().map(|m| m.fps).unwrap_or(30.0);
            let cur_frame = (cur_pos * fps).round() as u64;
            ui.horizontal_wrapped(|ui| {
                let cb = ui
                    .checkbox(&mut self.still_use_current_time, "Use current timeline position")
                    .on_hover_text(
                        "Checked: exports the frame at the current playhead.\nUnchecked: specify an exact timestamp and seek the timeline to it.",
                    );
                if cb.changed() && !self.still_use_current_time {
                    self.still_time_secs = cur_pos;
                    self.still_time_input = format_timestamp(cur_pos, true);
                    self.still_time_valid = true;
                }
            });
            if self.still_use_current_time {
                ui.label(
                    RichText::new(format!(
                        "Frame: {}  (f{})",
                        format_timestamp(cur_pos, true),
                        cur_frame
                    ))
                    .monospace()
                    .size(11.0)
                    .color(theme::cyan_bright()),
                );
            } else {
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Time");
                    let mut edit = egui::TextEdit::singleline(&mut self.still_time_input)
                        .desired_width(88.0)
                        .font(egui::TextStyle::Monospace)
                        .hint_text("00:00.000");
                    if !self.still_time_valid {
                        edit = edit.text_color(theme::crimson());
                    }
                    let resp = ui.add(edit).on_hover_text(
                        "Timestamp to capture (MM:SS.mmm, HH:MM:SS.mmm, or seconds). Pressing Enter seeks the preview directly to this frame.",
                    );
                    let mut should_seek = false;
                    if resp.changed() {
                        if let Ok(v) = parse_timestamp(self.still_time_input.trim()) {
                            let dur = self.player.duration_secs().max(0.0);
                            self.still_time_secs = v.clamp(0.0, dur);
                            self.still_time_valid = true;
                        } else {
                            self.still_time_valid = false;
                        }
                    }
                    if resp.lost_focus() && self.still_time_valid {
                        self.still_time_input = format_timestamp(self.still_time_secs, true);
                        should_seek = true;
                    }
                    if ui
                        .small_button("Now")
                        .on_hover_text("Copy current playhead timestamp")
                        .clicked()
                    {
                        self.still_time_secs = cur_pos;
                        self.still_time_input = format_timestamp(cur_pos, true);
                        self.still_time_valid = true;
                    }
                    if ui
                        .add_enabled(
                            self.still_time_valid && self.player.has_media(),
                            egui::Button::new("Seek").small(),
                        )
                        .on_hover_text("Seek timeline to this exact timestamp to preview the exported frame")
                        .clicked()
                    {
                        should_seek = true;
                    }
                    if should_seek && self.player.has_media() {
                        self.player.seek_to(self.still_time_secs, ctx);
                    }
                });
            }
        });

        ui.add_space(4.0);

        // Format-specific Advanced Settings
        egui::CollapsingHeader::new("Advanced Settings")
            .id_salt("still_img_advanced_hdr")
            .default_open(false)
            .show(ui, |ui| {
                match self.still_format {
                    StillImageFormat::Png => {
                        ui.horizontal(|ui| {
                            ui.add_sized([86.0, 20.0], egui::Label::new("Compression"));
                            ui.add(
                                egui::Slider::new(&mut self.still_advanced.png_compression, 0..=9)
                                    .text(""),
                            );
                        });
                    }
                    StillImageFormat::WebP => {
                        ui.checkbox(&mut self.still_advanced.webp_lossless, "Lossless WebP");
                        ui.add_enabled_ui(!self.still_advanced.webp_lossless, |ui| {
                            ui.horizontal(|ui| {
                                ui.add_sized([86.0, 20.0], egui::Label::new("Quality"));
                                ui.add(
                                    egui::Slider::new(&mut self.still_advanced.webp_quality, 1..=100)
                                        .suffix("%"),
                                );
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([86.0, 20.0], egui::Label::new("Effort"));
                            ui.add(
                                egui::Slider::new(
                                    &mut self.still_advanced.webp_compression_level,
                                    0..=6,
                                ),
                            );
                        });
                    }
                    StillImageFormat::Avif => {
                        ui.checkbox(&mut self.still_advanced.avif_lossless, "Lossless AVIF");
                        ui.add_enabled_ui(!self.still_advanced.avif_lossless, |ui| {
                            ui.horizontal(|ui| {
                                ui.add_sized([86.0, 20.0], egui::Label::new("CRF"));
                                ui.add(
                                    egui::Slider::new(&mut self.still_advanced.avif_crf, 0..=63),
                                );
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([86.0, 20.0], egui::Label::new("Speed"));
                            ui.add(
                                egui::Slider::new(&mut self.still_advanced.avif_speed, 0..=8),
                            );
                        });
                    }
                    StillImageFormat::Jpg => {
                        ui.horizontal(|ui| {
                            ui.add_sized([86.0, 20.0], egui::Label::new("Quality"));
                            ui.add(
                                egui::Slider::new(&mut self.still_advanced.jpg_quality, 1..=100)
                                    .suffix("%"),
                            );
                        });
                    }
                }
                ui.add_space(3.0);
                ui.label(
                    RichText::new("Extra FFmpeg args")
                        .size(11.0)
                        .color(Color32::from_rgb(154, 163, 178)),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.still_advanced.extra_args)
                        .desired_width(ui.available_width())
                        .font(egui::TextStyle::Monospace)
                        .hint_text("e.g. -color_primaries bt709"),
                );
            });
    }

    pub(in crate::app) fn render_anim_export_controls(&mut self, ui: &mut egui::Ui) {
        let prev_fmt = self.anim_format;
        let prev_q = self.anim_quality;

        // Format selector: GIF (gifski) | Animated WebP | Animated AVIF | APNG
        ui.horizontal(|ui| {
            ui.add_sized([74.0, 22.0], egui::Label::new("Format"));
            egui::ComboBox::from_id_salt("anim_format_combo")
                .width(ui.available_width())
                .selected_text(self.anim_format.label())
                .show_ui(ui, |ui| {
                    for fmt in AnimFormat::ALL {
                        let avail = fmt.is_available(&self.available_encoders);
                        let label = if avail {
                            fmt.label().to_string()
                        } else {
                            format!("{} (unavailable)", fmt.label())
                        };
                        ui.add_enabled_ui(avail, |ui| {
                            ui.selectable_value(&mut self.anim_format, fmt, label);
                        });
                    }
                });
        });

        ui.add_space(6.0);

        // Quality preset selector (automatically controlled by Target filesize when enabled, matching Video export)
        let target_controls_quality = self.export_web_optimize;
        ui.horizontal(|ui| {
            ui.add_sized([74.0, 22.0], egui::Label::new("Quality"));
            ui.add_enabled_ui(!target_controls_quality, |ui| {
                egui::ComboBox::from_id_salt("anim_quality_combo")
                    .width(ui.available_width())
                    .selected_text(if target_controls_quality {
                        "Auto (Target Size)"
                    } else {
                        self.anim_quality.label()
                    })
                    .show_ui(ui, |ui| {
                        for q in QualityPreset::ALL {
                            ui.selectable_value(&mut self.anim_quality, q, q.label());
                        }
                    });
            });
        });

        if self.anim_format != prev_fmt || self.anim_quality != prev_q {
            let keep_fps = self.anim_advanced.fps.clamp(1.0, self.anim_format.max_fps());
            let keep_loop = self.anim_advanced.loop_mode;
            let keep_pp = self.anim_advanced.ping_pong;
            let keep_trim = self.anim_advanced.trim_transparency;
            self.anim_advanced =
                AnimAdvancedSettings::from_preset(self.anim_format, self.anim_quality, keep_fps);
            self.anim_advanced.loop_mode = keep_loop;
            self.anim_advanced.ping_pong = keep_pp;
            self.anim_advanced.trim_transparency = keep_trim;
        }

        let preset_defaults = AnimAdvancedSettings::from_preset(
            self.anim_format,
            self.anim_quality,
            self.anim_advanced.fps,
        );
        let is_modified = !target_controls_quality && self.anim_advanced != preset_defaults;

        // Live summary badge
        ui.add_space(4.0);
        theme::telemetry_badge_frame().show(ui, |ui| {
            let mut text = if target_controls_quality {
                let mb_str = self
                    .parsed_target_mb()
                    .map(|mb| format!("Target {mb:.2} MB"))
                    .unwrap_or_else(|| "Target size".to_string());
                let resize_str = if self.export_allow_resize {
                    "auto Q/size/FPS"
                } else {
                    "auto Q/FPS (keep res)"
                };
                format!(
                    "{} • {mb_str} ({resize_str}) • {:.0} fps",
                    self.anim_format.short_name(),
                    self.anim_advanced.fps
                )
            } else {
                self.anim_advanced
                    .summary(self.anim_format, &self.available_encoders)
            };
            if is_modified {
                text.push_str("  (custom)");
            }
            ui.label(
                RichText::new(text)
                    .monospace()
                    .size(11.0)
                    .color(theme::cyan_bright()),
            );
        });

        ui.add_space(6.0);

        // FPS control
        let max_fps = self.anim_format.max_fps();
        ui.horizontal(|ui| {
            ui.add_sized([74.0, 20.0], egui::Label::new("FPS"));
            ui.add(
                egui::DragValue::new(&mut self.anim_advanced.fps)
                    .range(1.0..=max_fps)
                    .speed(0.5)
                    .fixed_decimals(0),
            );
            for preset in [12.0, 15.0, 24.0, 30.0] {
                if ui.small_button(format!("{preset:.0}")).clicked() {
                    self.anim_advanced.fps = preset;
                }
            }
            if ui
                .small_button("Src")
                .on_hover_text("Match source video FPS (capped to format max)")
                .clicked()
            {
                self.anim_advanced.fps = self.player.fps().clamp(1.0, max_fps).round();
            }
        });

        ui.add_space(4.0);

        // Loop mode + Ping-Pong bounce
        ui.horizontal(|ui| {
            ui.add_sized([74.0, 20.0], egui::Label::new("Loop"));
            let mut loop_choice = match self.anim_advanced.loop_mode {
                LoopMode::Infinite => 0,
                LoopMode::Once => 1,
                LoopMode::Count(_) => 2,
            };
            egui::ComboBox::from_id_salt("anim_loop_combo")
                .width(96.0)
                .selected_text(self.anim_advanced.loop_mode.label())
                .show_ui(ui, |ui| {
                    if ui.selectable_value(&mut loop_choice, 0, "Infinite").clicked() {
                        self.anim_advanced.loop_mode = LoopMode::Infinite;
                    }
                    if ui.selectable_value(&mut loop_choice, 1, "Play Once").clicked() {
                        self.anim_advanced.loop_mode = LoopMode::Once;
                    }
                    if ui.selectable_value(&mut loop_choice, 2, "Custom...").clicked() {
                        if !matches!(self.anim_advanced.loop_mode, LoopMode::Count(_)) {
                            self.anim_advanced.loop_mode = LoopMode::Count(3);
                        }
                    }
                });
            if let LoopMode::Count(ref mut n) = self.anim_advanced.loop_mode {
                ui.add(egui::DragValue::new(n).range(2..=100).suffix("×"));
            }
        });

        ui.checkbox(
            &mut self.anim_advanced.ping_pong,
            "Ping-Pong (bounce forward & reverse)",
        );

        ui.checkbox(
            &mut self.anim_advanced.trim_transparency,
            "Trim transparency (auto-crop empty borders)",
        )
        .on_hover_text(
            "Detects transparent margins across all frames (e.g. a 1000×1000 GIF that is half transparent) and resizes output to the tight non-transparent bounding box.",
        );

        ui.add_space(4.0);

        // Format-specific Advanced Options dropdown
        egui::CollapsingHeader::new(
            RichText::new(if is_modified {
                "Advanced Format Options (modified)"
            } else {
                "Advanced Format Options"
            })
            .size(12.0),
        )
        .default_open(false)
        .show(ui, |ui| {
            theme::well_frame().show(ui, |ui| {
                    if target_controls_quality {
                        ui.label(
                            RichText::new("Quality & lossless controls are automatically managed by Target filesize.")
                                .size(11.0)
                                .color(theme::amber()),
                        );
                        ui.add_space(4.0);
                    }
                    ui.add_enabled_ui(!target_controls_quality, |ui| {
                    match self.anim_format {
                        AnimFormat::Gif => {
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Quality"));
                                ui.add(
                                    egui::DragValue::new(&mut self.anim_advanced.gif_quality)
                                        .range(1..=100),
                                );
                                ui.label(
                                    RichText::new("(1–100)")
                                        .size(11.0)
                                        .color(Color32::from_rgb(130, 138, 154)),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Motion Q"));
                                ui.add(
                                    egui::DragValue::new(
                                        &mut self.anim_advanced.gif_motion_quality,
                                    )
                                    .range(1..=100),
                                )
                                .on_hover_text("Lower values compress motion smear more aggressively");
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Lossy Q"));
                                ui.add(
                                    egui::DragValue::new(
                                        &mut self.anim_advanced.gif_lossy_quality,
                                    )
                                    .range(1..=100),
                                );
                            });
                            ui.checkbox(
                                &mut self.anim_advanced.gif_fast,
                                "Fast mode (~3× faster, lower palette quality)",
                            );
                            ui.checkbox(
                                &mut self.anim_advanced.gif_extra_effort,
                                "Extra effort (slower, maximum quality)",
                            );
                        }
                        AnimFormat::WebP => {
                            ui.checkbox(&mut self.anim_advanced.webp_lossless, "Lossless WebP");
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Quality"));
                                ui.add(
                                    egui::DragValue::new(&mut self.anim_advanced.webp_quality)
                                        .range(0..=100),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Compression"));
                                ui.add(
                                    egui::DragValue::new(
                                        &mut self.anim_advanced.webp_compression_level,
                                    )
                                    .range(0..=6),
                                )
                                .on_hover_text("0 = fastest, 6 = smallest file");
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Preset"));
                                egui::ComboBox::from_id_salt("webp_preset_combo")
                                    .width(ui.available_width())
                                    .selected_text(&self.anim_advanced.webp_preset)
                                    .show_ui(ui, |ui| {
                                        for p in [
                                            "default", "picture", "photo", "drawing", "icon",
                                            "text",
                                        ] {
                                            ui.selectable_value(
                                                &mut self.anim_advanced.webp_preset,
                                                p.to_string(),
                                                p,
                                            );
                                        }
                                    });
                            });
                        }
                        AnimFormat::Avif => {
                            ui.checkbox(&mut self.anim_advanced.avif_lossless, "Lossless AVIF");
                            ui.add_enabled_ui(!self.anim_advanced.avif_lossless, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_sized([82.0, 18.0], egui::Label::new("CRF"));
                                    ui.add(
                                        egui::DragValue::new(&mut self.anim_advanced.avif_crf)
                                            .range(0..=63),
                                    )
                                    .on_hover_text("Lower = higher quality, larger file");
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Preset"));
                                egui::ComboBox::from_id_salt("avif_preset_combo")
                                    .width(ui.available_width())
                                    .selected_text(&self.anim_advanced.avif_preset)
                                    .show_ui(ui, |ui| {
                                        for p in [
                                            "2", "3", "4", "5", "6", "7", "8", "9", "10", "11",
                                            "12",
                                        ] {
                                            ui.selectable_value(
                                                &mut self.anim_advanced.avif_preset,
                                                p.to_string(),
                                                p,
                                            );
                                        }
                                    });
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Pix Fmt"));
                                egui::ComboBox::from_id_salt("avif_pixfmt_combo")
                                    .width(ui.available_width())
                                    .selected_text(&self.anim_advanced.avif_pix_fmt)
                                    .show_ui(ui, |ui| {
                                        for fmt in ["yuv420p", "yuv420p10le"] {
                                            ui.selectable_value(
                                                &mut self.anim_advanced.avif_pix_fmt,
                                                fmt.to_string(),
                                                fmt,
                                            );
                                        }
                                    });
                            });
                        }
                        AnimFormat::Apng => {
                            ui.checkbox(
                                &mut self.anim_advanced.apng_lossless_rgb24,
                                "Full 24-bit Lossless RGB",
                            );
                            ui.add_enabled_ui(!self.anim_advanced.apng_lossless_rgb24, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_sized([82.0, 18.0], egui::Label::new("Max Colors"));
                                    ui.add(
                                        egui::DragValue::new(
                                            &mut self.anim_advanced.apng_palette_colors,
                                        )
                                        .range(16..=256),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.add_sized([82.0, 18.0], egui::Label::new("Dither"));
                                    egui::ComboBox::from_id_salt("apng_dither_combo")
                                        .width(ui.available_width())
                                        .selected_text(&self.anim_advanced.apng_dither)
                                        .show_ui(ui, |ui| {
                                            for d in [
                                                "sierra2_4a",
                                                "floyd_steinberg",
                                                "bayer",
                                                "none",
                                            ] {
                                                ui.selectable_value(
                                                    &mut self.anim_advanced.apng_dither,
                                                    d.to_string(),
                                                    d,
                                                );
                                            }
                                        });
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Predictor"));
                                egui::ComboBox::from_id_salt("apng_pred_combo")
                                    .width(ui.available_width())
                                    .selected_text(&self.anim_advanced.apng_pred)
                                    .show_ui(ui, |ui| {
                                        for p in ["mixed", "paeth", "avg", "up", "sub", "none"] {
                                            ui.selectable_value(
                                                &mut self.anim_advanced.apng_pred,
                                                p.to_string(),
                                                p,
                                            );
                                        }
                                    });
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([82.0, 18.0], egui::Label::new("Compression"));
                                ui.add(
                                    egui::DragValue::new(
                                        &mut self.anim_advanced.apng_compression_level,
                                    )
                                    .range(0..=9),
                                );
                            });
                        }
                    }
                    });

                    if self.anim_format != AnimFormat::Gif {
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new("Extra FFmpeg args")
                                .size(11.0)
                                .color(Color32::from_rgb(154, 163, 178)),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.anim_advanced.extra_args)
                                .desired_width(ui.available_width())
                                .font(egui::TextStyle::Monospace)
                                .hint_text("Optional extra FFmpeg flags"),
                        );
                    }

                    if is_modified {
                        ui.add_space(4.0);
                        if ui.small_button("Reset to Preset Defaults").clicked() {
                            self.anim_advanced = preset_defaults;
                        }
                    }
                });
        });
    }
}
