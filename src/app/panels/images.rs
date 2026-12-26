use super::super::*;

impl ClipatronApp {
    pub(in crate::app) fn render_images_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        exporting: bool,
    ) {
        ui.add_enabled_ui(!exporting, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::section_heading("IMAGE OVERLAYS"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let on = self.images_enabled;
                    let toggle_btn = ui.add(
                        egui::Button::new(
                            RichText::new(if on { "ON" } else { "OFF" })
                                .monospace()
                                .strong()
                                .size(11.0)
                                .color(if on {
                                    Color32::WHITE
                                } else {
                                    theme::text_muted()
                                }),
                        )
                        .fill(if on {
                            theme::emerald_btn()
                        } else {
                            theme::bg_btn_idle()
                        })
                        .stroke(if on {
                            Stroke::new(1.0_f32, theme::emerald())
                        } else {
                            Stroke::new(1.0_f32, theme::border_well())
                        })
                        .min_size(Vec2::new(48.0, 22.0)),
                    );
                    if toggle_btn
                        .on_hover_text("Toggle image/video overlays ON / OFF")
                        .clicked()
                    {
                        self.images_enabled = !self.images_enabled;
                        if !self.images_enabled {
                            self.dragging_overlay_id = None;
                        }
                        self.sync_external_audios_to_player(ctx);
                    }
                });
            });
            ui.add_space(6.0);

            if !self.images_enabled && !self.overlays.is_empty() {
                ui.label(
                    RichText::new("Image overlays are OFF (hidden in preview and export). Click ON above to enable.")
                        .size(11.0)
                        .color(theme::amber()),
                );
                ui.add_space(4.0);
            }

            ui.horizontal(|ui| {
                let add_btn = ui.add_enabled(
                    self.image_dialog_rx.is_none(),
                    egui::Button::new(
                        RichText::new("+ Load Image / Video...")
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(theme::cyan_fill())
                    .stroke(Stroke::new(1.0_f32, theme::cyan()))
                    .min_size(Vec2::new(166.0, 28.0)),
                );
                if add_btn
                    .on_hover_text(
                        "Pick one or more images, animated GIFs/WebPs/APNGs, or videos to overlay on the video",
                    )
                    .clicked()
                {
                    self.open_image_overlay_picker(ctx);
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !self.overlays.is_empty() && ui.small_button("Clear All").clicked() {
                        self.overlays.clear();
                        self.overlay_textures.clear();
                        self.selected_overlay_id = None;
                        self.dragging_overlay_id = None;
                        self.sync_external_audios_to_player(ctx);
                    }
                });
            });

            ui.add_space(6.0);

            // Built-in default shapes strip (editable color, border, length, size, rotation, timeline & effects)
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                ui.label(
                    RichText::new("+ Shape:")
                        .strong()
                        .size(11.0)
                        .color(theme::text_secondary()),
                );
                for kind in ShapeKind::ALL {
                    if ui
                        .small_button(kind.short_label())
                        .on_hover_text(format!(
                            "Add editable {} shape overlay (supports color, border, length, rotation, keyframes & FX)",
                            kind.label()
                        ))
                        .clicked()
                    {
                        self.add_shape_overlay(kind, ctx);
                    }
                }
            });

            ui.add_space(6.0);

            if self.overlays.is_empty() {
                ui.label(
                    RichText::new(
                        "Load images, animated GIFs, videos, or click a Shape above to overlay on top of your clip. Drag directly on the preview to move, resize corners, or rotate.",
                    )
                    .size(11.5)
                    .color(Color32::from_rgb(138, 146, 162)),
                );
                return;
            }

            ui.label(
                RichText::new("Drag to move/resize/rotate  •  Backspace to remove")
                    .size(11.0)
                    .color(theme::cyan_bright()),
            );
            ui.add_space(6.0);

            // Layer list (top of list = frontmost z-order)
            let mut move_up_idx: Option<usize> = None;
            let mut move_down_idx: Option<usize> = None;
            let mut remove_idx: Option<usize> = None;
            let mut overlay_audio_dirty = false;
            let len = self.overlays.len();

            for rev_i in (0..len).rev() {
                let ov_id = self.overlays[rev_i].id;
                let is_selected = self.selected_overlay_id == Some(ov_id);
                let fill = if is_selected {
                    theme::cyan_dim_bg()
                } else {
                    theme::bg_well()
                };
                let stroke_col = if is_selected {
                    theme::cyan()
                } else {
                    theme::border_well()
                };

                Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(1.0_f32, stroke_col))
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut self.overlays[rev_i].enabled, "").changed() {
                                overlay_audio_dirty = true;
                            }

                            let short_name = truncate_middle(&self.overlays[rev_i].name, 14);
                            let label_resp = ui.selectable_label(
                                is_selected,
                                RichText::new(short_name).size(11.5),
                            );
                            let fx_lines: Vec<String> = self.overlays[rev_i]
                                .applied_transforms
                                .iter()
                                .filter(|t| t.enabled)
                                .map(|t| format!("• {} ({:.2}s–{:.2}s)", t.summary(), t.from_secs, t.to_secs))
                                .collect();
                            let fx_tip_suffix = if fx_lines.is_empty() {
                                String::new()
                            } else {
                                format!("\nApplied transforms:\n{}", fx_lines.join("\n"))
                            };
                            let hover_tip = if self.overlays[rev_i].is_video {
                                let aud = if !self.overlays[rev_i].has_audio {
                                    "no audio"
                                } else if self.overlays[rev_i].audio_enabled {
                                    "audio on"
                                } else {
                                    "audio muted"
                                };
                                format!(
                                    "{}\nVideo overlay ({}×{} • {:.2}s • {:.2}x • {aud}){fx_tip_suffix}",
                                    self.overlays[rev_i].path.display(),
                                    self.overlays[rev_i].src_width,
                                    self.overlays[rev_i].src_height,
                                    self.overlays[rev_i].anim_duration_secs,
                                    self.overlays[rev_i].playback_speed,
                                )
                            } else if self.overlays[rev_i].is_animated_image() {
                                format!(
                                    "{}\nAnimated ({} frames • {:.2}s loop • {:.2}x){fx_tip_suffix}",
                                    self.overlays[rev_i].path.display(),
                                    self.overlays[rev_i].anim_frames.len(),
                                    self.overlays[rev_i].anim_duration_secs,
                                    self.overlays[rev_i].playback_speed,
                                )
                            } else if self.overlays[rev_i].is_shape() {
                                let kind_lbl = self.overlays[rev_i]
                                    .shape
                                    .as_ref()
                                    .map(|s| s.kind.label())
                                    .unwrap_or("Shape");
                                format!(
                                    "Built-in {kind_lbl} shape ({}×{}){fx_tip_suffix}",
                                    self.overlays[rev_i].src_width,
                                    self.overlays[rev_i].src_height,
                                )
                            } else {
                                format!("{}{fx_tip_suffix}", self.overlays[rev_i].path.display())
                            };
                            if label_resp.on_hover_text(hover_tip).clicked() {
                                self.selected_overlay_id = Some(ov_id);
                            }
                            if self.overlays[rev_i].is_shape() {
                                ui.label(
                                    RichText::new("SHAPE")
                                        .monospace()
                                        .size(9.0)
                                        .color(theme::amber()),
                                );
                            } else if self.overlays[rev_i].is_video {
                                let badge = if self.overlays[rev_i].has_audio {
                                    if self.overlays[rev_i].audio_enabled {
                                        "VID+A"
                                    } else {
                                        "VID"
                                    }
                                } else {
                                    "VID"
                                };
                                let col = if self.overlays[rev_i].has_audio
                                    && self.overlays[rev_i].audio_enabled
                                {
                                    theme::violet()
                                } else {
                                    theme::text_secondary()
                                };
                                ui.label(RichText::new(badge).monospace().size(9.0).color(col));
                            } else if self.overlays[rev_i].is_animated_image() {
                                ui.label(
                                    RichText::new(format!(
                                        "{}f",
                                        self.overlays[rev_i].anim_frames.len()
                                    ))
                                    .monospace()
                                    .size(9.0)
                                    .color(theme::emerald_bright()),
                                );
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .small_button("×")
                                    .on_hover_text("Remove overlay")
                                    .clicked()
                                {
                                    remove_idx = Some(rev_i);
                                }
                                if ui
                                    .add_enabled(rev_i > 0, egui::Button::new("▼").small())
                                    .on_hover_text("Send backward")
                                    .clicked()
                                {
                                    move_down_idx = Some(rev_i);
                                }
                                if ui
                                    .add_enabled(rev_i + 1 < len, egui::Button::new("▲").small())
                                    .on_hover_text("Bring forward")
                                    .clicked()
                                {
                                    move_up_idx = Some(rev_i);
                                }
                            });
                        });
                        // Compact per-overlay applied effects tracker badge strip
                        let active_tags = self.overlays[rev_i].active_effect_tags();
                        if !active_tags.is_empty() {
                            let enabled_tr_cnt = self.overlays[rev_i]
                                .applied_transforms
                                .iter()
                                .filter(|t| t.enabled)
                                .count();
                            let count_note = if enabled_tr_cnt > 0 {
                                format!(" ({enabled_tr_cnt})")
                            } else {
                                String::new()
                            };
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "FX{count_note}: {}",
                                        active_tags.join(" • ")
                                    ))
                                    .monospace()
                                    .size(9.5)
                                    .color(theme::violet()),
                                );
                            });
                        }
                    });
                ui.add_space(3.0);
            }

            if let Some(i) = move_up_idx {
                if i + 1 < self.overlays.len() {
                    self.overlays.swap(i, i + 1);
                }
            }
            if let Some(i) = move_down_idx {
                if i > 0 {
                    self.overlays.swap(i, i - 1);
                }
            }
            if let Some(i) = remove_idx {
                let removed = self.overlays.remove(i);
                self.overlay_textures.remove(&removed.id);
                if self.selected_overlay_id == Some(removed.id) {
                    self.selected_overlay_id = self.overlays.last().map(|o| o.id);
                }
                if self.dragging_overlay_id == Some(removed.id) {
                    self.dragging_overlay_id = None;
                }
                overlay_audio_dirty = true;
            }

            // Selected image inspector
            self.refresh_selected_overlay_time_inputs(false);
            let mut jump_to_overlay_secs: Option<f64> = None;
            let mut resync_overlay_inputs = false;
            let video_dur = self.player.duration_secs().max(0.0);
            let cur_playhead = if self.scrubbing {
                self.scrub_value
            } else {
                self.player.position_secs()
            };

            if let Some(sel_id) = self.selected_overlay_id {
                let mut duplicate_source: Option<ImageOverlay> = None;
                let mut paint_ov_afx_id: Option<u64> = None;
                let mut shape_rebuilt_tex: Option<(u64, ColorImage)> = None;
                if let Some(ov) = self.overlays.iter_mut().find(|o| o.id == sel_id) {
                    ui.add_space(6.0);
                    theme::well_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let header_tip = if let Some(ref sh) = ov.shape {
                                    format!("Editable {} shape overlay", sh.kind.label())
                                } else {
                                    ov.path.display().to_string()
                                };
                                ui.label(
                                    RichText::new(truncate_middle(&ov.name, 20))
                                        .strong()
                                        .size(12.0)
                                        .color(Color32::from_rgb(210, 222, 244)),
                                )
                                .on_hover_text(header_tip);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{}×{}",
                                            ov.src_width.max(ov.image.width()),
                                            ov.src_height.max(ov.image.height())
                                        ))
                                        .monospace()
                                        .size(10.5)
                                        .color(Color32::from_rgb(130, 138, 154)),
                                    );
                                });
                            });

                            // Shape appearance controls (color, fill opacity/hollow, border, length/aspect, star points, corner radius)
                            if ov.shape.is_some() {
                                ui.add_space(6.0);
                                let mut shape_changed = false;
                                if let Some(sh) = ov.shape.as_mut() {
                                    let old_kind = sh.kind;
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_sized([50.0, 18.0], egui::Label::new("Shape"));
                                        egui::ComboBox::from_id_salt(("shape_kind_cb", ov.id))
                                            .selected_text(sh.kind.label())
                                            .width(126.0)
                                            .show_ui(ui, |ui| {
                                                for k in ShapeKind::ALL {
                                                    if ui
                                                        .selectable_value(&mut sh.kind, k, k.label())
                                                        .changed()
                                                    {
                                                        shape_changed = true;
                                                    }
                                                }
                                            });
                                        if ui
                                            .small_button("Reset Style")
                                            .on_hover_text("Reset colors, border, and length to this shape's default")
                                            .clicked()
                                        {
                                            *sh = sh.kind.default_config();
                                            shape_changed = true;
                                        }
                                    });
                                    if sh.kind != old_kind && ov.name.starts_with("Shape: ") {
                                        ov.name = format!("Shape: {}", sh.kind.label());
                                    }

                                    // Fill color + fill opacity / Hollow toggle
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_sized([50.0, 18.0], egui::Label::new("Fill"));
                                        let mut fill_c = Color32::from_rgb(
                                            sh.fill_color[0],
                                            sh.fill_color[1],
                                            sh.fill_color[2],
                                        );
                                        if ui.color_edit_button_srgba(&mut fill_c).changed() {
                                            sh.fill_color = [fill_c.r(), fill_c.g(), fill_c.b()];
                                            if sh.fill_alpha <= 0.01 {
                                                sh.fill_alpha = 1.0;
                                            }
                                            shape_changed = true;
                                        }
                                        let mut fill_pct = sh.fill_alpha * 100.0;
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut fill_pct)
                                                    .range(0.0..=100.0)
                                                    .speed(1.0)
                                                    .fixed_decimals(0)
                                                    .suffix("%"),
                                            )
                                            .on_hover_text("Fill opacity (0% = hollow outline only)")
                                            .changed()
                                        {
                                            sh.fill_alpha = (fill_pct / 100.0).clamp(0.0, 1.0);
                                            shape_changed = true;
                                        }
                                        let is_hollow = sh.fill_alpha <= 0.01;
                                        if ui
                                            .small_button(if is_hollow { "Solid" } else { "Hollow" })
                                            .on_hover_text("Toggle between hollow outline and solid fill")
                                            .clicked()
                                        {
                                            sh.fill_alpha = if is_hollow { 1.0 } else { 0.0 };
                                            if !is_hollow && sh.border_width < 0.04 {
                                                sh.border_width = 0.12;
                                            }
                                            shape_changed = true;
                                        }
                                    });

                                    // Border color + border thickness
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_sized([50.0, 18.0], egui::Label::new("Border"));
                                        let mut border_c = Color32::from_rgb(
                                            sh.border_color[0],
                                            sh.border_color[1],
                                            sh.border_color[2],
                                        );
                                        if ui.color_edit_button_srgba(&mut border_c).changed() {
                                            sh.border_color =
                                                [border_c.r(), border_c.g(), border_c.b()];
                                            if sh.border_width <= 0.005 {
                                                sh.border_width = 0.08;
                                            }
                                            shape_changed = true;
                                        }
                                        let mut bw_pct = sh.border_width * 100.0;
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut bw_pct)
                                                    .range(0.0..=45.0)
                                                    .speed(0.4)
                                                    .fixed_decimals(0)
                                                    .suffix("%"),
                                            )
                                            .on_hover_text("Border thickness (0% = no border)")
                                            .changed()
                                        {
                                            sh.border_width = (bw_pct / 100.0).clamp(0.0, 0.45);
                                            shape_changed = true;
                                        }
                                        if sh.border_width > 0.005
                                            && ui.small_button("None").clicked()
                                        {
                                            sh.border_width = 0.0;
                                            if sh.fill_alpha <= 0.01 {
                                                sh.fill_alpha = 1.0;
                                            }
                                            shape_changed = true;
                                        }
                                    });

                                    // Length / Aspect ratio (stretches arrow, line, box, ellipse, etc.)
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_sized([50.0, 18.0], egui::Label::new("Length"));
                                        ui.spacing_mut().slider_width =
                                            (ui.available_width() - 104.0).max(58.0);
                                        if ui
                                            .add(
                                                egui::Slider::new(&mut sh.length_ratio, 0.25..=5.0)
                                                    .clamping(egui::SliderClamping::Never)
                                                    .show_value(false),
                                            )
                                            .changed()
                                        {
                                            sh.length_ratio = sh.length_ratio.clamp(0.2, 8.0);
                                            shape_changed = true;
                                        }
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut sh.length_ratio)
                                                    .range(0.2..=8.0)
                                                    .speed(0.05)
                                                    .fixed_decimals(2)
                                                    .suffix("x"),
                                            )
                                            .on_hover_text("Width-to-height ratio (stretch arrow/line/box length)")
                                            .changed()
                                        {
                                            sh.length_ratio = sh.length_ratio.clamp(0.2, 8.0);
                                            shape_changed = true;
                                        }
                                        if (sh.length_ratio - 1.0).abs() > 0.01
                                            && ui.small_button("1:1").clicked()
                                        {
                                            sh.length_ratio = 1.0;
                                            shape_changed = true;
                                        }
                                    });

                                    // Shape-specific extras
                                    if sh.kind == ShapeKind::Star {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.add_sized([50.0, 18.0], egui::Label::new("Points"));
                                            let mut pts = sh.star_points as i32;
                                            if ui
                                                .add(
                                                    egui::Slider::new(&mut pts, 3..=12)
                                                        .integer(),
                                                )
                                                .changed()
                                            {
                                                sh.star_points = pts.clamp(3, 12) as u8;
                                                shape_changed = true;
                                            }
                                        });
                                    } else if sh.kind == ShapeKind::RoundedRect {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.add_sized([50.0, 18.0], egui::Label::new("Corner"));
                                            let mut cr_pct = sh.corner_radius * 100.0;
                                            if ui
                                                .add(
                                                    egui::Slider::new(&mut cr_pct, 0.0..=50.0)
                                                        .suffix("%"),
                                                )
                                                .changed()
                                            {
                                                sh.corner_radius =
                                                    (cr_pct / 100.0).clamp(0.0, 0.5);
                                                shape_changed = true;
                                            }
                                        });
                                    }
                                }
                                if shape_changed {
                                    ov.rebuild_shape_image();
                                    let cimg = ColorImage::from_rgba_unmultiplied(
                                        [ov.image.width() as usize, ov.image.height() as usize],
                                        ov.image.as_raw(),
                                    );
                                    shape_rebuilt_tex = Some((ov.id, cimg));
                                }
                            }

                            ui.add_space(6.0);

                            // Size (% of video width; editable up to 5000%)
                            ui.horizontal(|ui| {
                                ui.add_sized([50.0, 18.0], egui::Label::new("Size"));
                                let mut size_pct = ov.scale * 100.0;
                                ui.spacing_mut().slider_width =
                                    (ui.available_width() - 68.0).max(70.0);
                                if ui
                                    .add(
                                        egui::Slider::new(&mut size_pct, 5.0..=200.0)
                                            .clamping(egui::SliderClamping::Never)
                                            .show_value(false),
                                    )
                                    .changed()
                                {
                                    ov.scale = (size_pct / 100.0).clamp(0.01, 50.0);
                                }
                                let mut dv_pct = ov.scale * 100.0;
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut dv_pct)
                                            .range(1.0..=5000.0)
                                            .speed(1.0)
                                            .fixed_decimals(0)
                                            .suffix("%"),
                                    )
                                    .changed()
                                {
                                    ov.scale = (dv_pct / 100.0).clamp(0.01, 50.0);
                                }
                            });

                            // Rotation
                            ui.horizontal(|ui| {
                                ui.add_sized([50.0, 18.0], egui::Label::new("Rotate"));
                                ui.spacing_mut().slider_width =
                                    (ui.available_width() - 68.0).max(70.0);
                                ui.add(
                                    egui::Slider::new(&mut ov.rotation_deg, -180.0..=180.0)
                                        .clamping(egui::SliderClamping::Never)
                                        .show_value(false),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut ov.rotation_deg)
                                        .range(-36000.0..=36000.0)
                                        .speed(1.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                            });
                            ui.horizontal(|ui| {
                                ui.add_sized([50.0, 18.0], egui::Label::new(""));
                                if ui.small_button("-90°").clicked() {
                                    ov.rotation_deg =
                                        ((ov.rotation_deg - 90.0 + 180.0).rem_euclid(360.0)) - 180.0;
                                }
                                if ui.small_button("+90°").clicked() {
                                    ov.rotation_deg =
                                        ((ov.rotation_deg + 90.0 + 180.0).rem_euclid(360.0)) - 180.0;
                                }
                                if ov.rotation_deg.abs() > 0.1 && ui.small_button("0°").clicked() {
                                    ov.rotation_deg = 0.0;
                                }
                            });

                            // Opacity
                            ui.horizontal(|ui| {
                                ui.add_sized([50.0, 18.0], egui::Label::new("Opacity"));
                                let mut op_pct = ov.opacity * 100.0;
                                ui.spacing_mut().slider_width =
                                    (ui.available_width() - 68.0).max(60.0);
                                let sl = ui.add(
                                    egui::Slider::new(&mut op_pct, 0.0..=100.0).show_value(false),
                                );
                                let dv = ui.add(
                                    egui::DragValue::new(&mut op_pct)
                                        .range(0.0..=100.0)
                                        .speed(1.0)
                                        .fixed_decimals(0)
                                        .suffix("%"),
                                );
                                if sl.changed() || dv.changed() {
                                    ov.opacity = (op_pct / 100.0).clamp(0.0, 1.0);
                                }
                            });

                            // X position
                            ui.horizontal(|ui| {
                                ui.add_sized([50.0, 18.0], egui::Label::new("Pos X"));
                                let mut x_pct = ov.pos_x * 100.0;
                                ui.spacing_mut().slider_width =
                                    (ui.available_width() - 68.0).max(60.0);
                                let sl = ui.add(
                                    egui::Slider::new(&mut x_pct, 0.0..=100.0)
                                        .clamping(egui::SliderClamping::Never)
                                        .show_value(false),
                                );
                                let dv = ui.add(
                                    egui::DragValue::new(&mut x_pct)
                                        .range(-500.0..=600.0)
                                        .speed(1.0)
                                        .fixed_decimals(0)
                                        .suffix("%"),
                                );
                                if sl.changed() || dv.changed() {
                                    ov.pos_x = (x_pct / 100.0).clamp(-5.0, 6.0);
                                }
                            });

                            // Y position
                            ui.horizontal(|ui| {
                                ui.add_sized([50.0, 18.0], egui::Label::new("Pos Y"));
                                let mut y_pct = ov.pos_y * 100.0;
                                ui.spacing_mut().slider_width =
                                    (ui.available_width() - 68.0).max(60.0);
                                let sl = ui.add(
                                    egui::Slider::new(&mut y_pct, 0.0..=100.0)
                                        .clamping(egui::SliderClamping::Never)
                                        .show_value(false),
                                );
                                let dv = ui.add(
                                    egui::DragValue::new(&mut y_pct)
                                        .range(-500.0..=600.0)
                                        .speed(1.0)
                                        .fixed_decimals(0)
                                        .suffix("%"),
                                );
                                if sl.changed() || dv.changed() {
                                    ov.pos_y = (y_pct / 100.0).clamp(-5.0, 6.0);
                                }
                            });

                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if ui.small_button("Center").clicked() {
                                    ov.pos_x = 0.5;
                                    ov.pos_y = 0.5;
                                }
                                if ui.small_button("Reset Size").clicked() {
                                    ov.scale = 0.30;
                                }
                                if ui.small_button("Duplicate").clicked() {
                                    duplicate_source = Some(ov.clone());
                                }
                            });

                            if ov.is_animated() {
                                ui.add_space(6.0);
                                ui.separator();
                                ui.add_space(4.0);

                                ui.label(
                                    RichText::new("PLAYBACK & AUDIO")
                                        .monospace()
                                        .strong()
                                        .size(10.5)
                                        .color(theme::violet()),
                                );
                                ui.add_space(3.0);

                                // Overlay playback speed (for animated images and video overlays)
                                ui.horizontal(|ui| {
                                    ui.add_sized([50.0, 18.0], egui::Label::new("Speed"));
                                    let mut spd = ov.playback_speed as f32;
                                    ui.spacing_mut().slider_width =
                                        (ui.available_width() - 62.0).max(60.0);
                                    let sl = ui.add(
                                        egui::Slider::new(&mut spd, 0.25..=4.0)
                                            .clamping(egui::SliderClamping::Never)
                                            .logarithmic(true)
                                            .show_value(false),
                                    );
                                    if sl.changed() {
                                        ov.playback_speed = (spd as f64).clamp(0.05, 100.0);
                                    }
                                    if sl.drag_stopped() {
                                        overlay_audio_dirty = true;
                                    }
                                    let mut spd_dv = ov.playback_speed;
                                    let dv = ui.add(
                                        egui::DragValue::new(&mut spd_dv)
                                            .range(0.05..=100.0)
                                            .speed(0.05)
                                            .fixed_decimals(2)
                                            .suffix("x"),
                                    );
                                    if dv.changed() {
                                        ov.playback_speed = spd_dv.clamp(0.05, 100.0);
                                        overlay_audio_dirty = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.add_sized([50.0, 18.0], egui::Label::new(""));
                                    for (lbl, val) in [("0.5×", 0.5), ("1×", 1.0), ("2×", 2.0)] {
                                        let active = (ov.playback_speed - val).abs() < 0.01;
                                        if ui.selectable_label(active, lbl).clicked() {
                                            ov.playback_speed = val;
                                            overlay_audio_dirty = true;
                                        }
                                    }
                                    ui.add_space(6.0);
                                    if ui
                                        .checkbox(&mut ov.loop_playback, "Loop")
                                        .on_hover_text(
                                            "Repeat when shorter than its visible timeline window",
                                        )
                                        .changed()
                                    {
                                        overlay_audio_dirty = true;
                                    }
                                });

                                if ov.is_video {
                                    ui.add_space(3.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.checkbox(&mut ov.video_enabled, "Show overlay video")
                                            .on_hover_text(
                                                "Uncheck to hide this overlay's video and keep ONLY its audio track",
                                            );
                                        if ov.has_audio {
                                            if ui
                                                .checkbox(&mut ov.audio_enabled, "Audio")
                                                .on_hover_text(
                                                    "Mix this overlaid video's audio into live preview and exported video",
                                                )
                                                .changed()
                                            {
                                                overlay_audio_dirty = true;
                                            }
                                        }
                                    });
                                    if ov.has_audio {
                                        if ov.audio_enabled {
                                            ui.horizontal(|ui| {
                                                ui.add_sized([50.0, 18.0], egui::Label::new("Volume"));
                                                let mut vol_pct = ov.audio_volume * 100.0;
                                                ui.spacing_mut().slider_width =
                                                    (ui.available_width() - 68.0).max(60.0);
                                                let vsl = ui.add(
                                                    egui::Slider::new(&mut vol_pct, 0.0..=500.0)
                                                        .clamping(egui::SliderClamping::Never)
                                                        .show_value(false),
                                                );
                                                let vdv = ui.add(
                                                    egui::DragValue::new(&mut vol_pct)
                                                        .range(0.0..=10000.0)
                                                        .speed(2.0)
                                                        .suffix("%")
                                                        .max_decimals(0),
                                                );
                                                if vsl.changed() || vdv.changed() {
                                                    ov.audio_volume =
                                                        (vol_pct / 100.0).clamp(0.0, 100.0);
                                                }
                                                if vsl.drag_stopped()
                                                    || vdv.drag_stopped()
                                                    || vdv.lost_focus()
                                                {
                                                    overlay_audio_dirty = true;
                                                }
                                            });
                                            ui.horizontal(|ui| {
                                                ui.add_sized([46.0, 18.0], egui::Label::new("Pitch"));
                                                let reset_reserve = if ov.audio_pitch_semitones.abs() > 0.05 {
                                                    26.0
                                                } else {
                                                    0.0
                                                };
                                                ui.spacing_mut().slider_width =
                                                    (ui.available_width() - 78.0 - reset_reserve)
                                                        .max(46.0);
                                                let psl = ui.add(
                                                    egui::Slider::new(
                                                        &mut ov.audio_pitch_semitones,
                                                        -12.0..=12.0,
                                                    )
                                                    .clamping(egui::SliderClamping::Never)
                                                    .show_value(false),
                                                );
                                                let pdv = ui.add(
                                                    egui::DragValue::new(
                                                        &mut ov.audio_pitch_semitones,
                                                    )
                                                    .range(-48.0..=48.0)
                                                    .speed(0.1)
                                                    .suffix(" st")
                                                    .max_decimals(1),
                                                );
                                                if psl.drag_stopped()
                                                    || pdv.drag_stopped()
                                                    || pdv.lost_focus()
                                                {
                                                    overlay_audio_dirty = true;
                                                }
                                                if ov.audio_pitch_semitones.abs() > 0.05
                                                    && ui
                                                        .small_button("0")
                                                        .on_hover_text("Reset pitch to 0 semitones")
                                                        .clicked()
                                                {
                                                    ov.audio_pitch_semitones = 0.0;
                                                    overlay_audio_dirty = true;
                                                }
                                            });
                                            if render_audio_fx_controls(
                                                ui,
                                                &mut ov.audio_fx,
                                                ("ov_audio_fx", ov.id),
                                            ) {
                                                overlay_audio_dirty = true;
                                            }
                                            if self.app_mode == AppMode::SingleClip
                                                && ui
                                                    .small_button(
                                                        RichText::new("+ Paint Timed Audio FX")
                                                            .color(theme::cyan_bright()),
                                                    )
                                                    .on_hover_text(
                                                        "Create a paintable timed Audio FX section on the timeline targeting ONLY this video overlay's audio",
                                                    )
                                                    .clicked()
                                            {
                                                paint_ov_afx_id = Some(ov.id);
                                            }
                                        }
                                    } else {
                                        ui.label(
                                            RichText::new("Video has no audio track")
                                                .size(10.5)
                                                .color(theme::text_muted()),
                                        );
                                    }
                                }
                            }

                            if self.app_mode == AppMode::SingleClip {
                                ui.add_space(6.0);
                                ui.separator();
                                ui.add_space(4.0);

                                // Entrance / Transition animation (Slam Top/Bottom, Slide, Pop In, Bounce)
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("Transition")
                                            .size(11.0)
                                            .color(theme::text_secondary()),
                                    );
                                    egui::ComboBox::from_id_salt(("ov_entrance_anim", ov.id))
                                        .width(116.0)
                                        .truncate()
                                        .selected_text(ov.entrance_anim.label())
                                        .show_ui(ui, |ui| {
                                            for kind in crate::caption::TextAnimationKind::OVERLAY_ALL {
                                                ui.selectable_value(&mut ov.entrance_anim, kind, kind.label());
                                            }
                                        });
                                    if ov.entrance_anim != crate::caption::TextAnimationKind::None {
                                        ui.add(
                                            egui::DragValue::new(&mut ov.entrance_anim_duration_secs)
                                                .range(0.05..=3600.0)
                                                .speed(0.05)
                                                .suffix("s"),
                                        )
                                        .on_hover_text("Transition duration in seconds");
                                    }
                                });

                                ui.add_space(4.0);

                                // TIMED TRANSFORMS ("Rotate / Move / Size / Fade from X to Y") + Tracked Effects List
                                ui.label(
                                    RichText::new("TIMED TRANSFORMS")
                                        .monospace()
                                        .strong()
                                        .size(10.5)
                                        .color(theme::violet()),
                                );
                                ui.add_space(3.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label("Fade In");
                                    ui.add(
                                        egui::DragValue::new(&mut ov.fade_in_secs)
                                            .range(0.0..=30.0)
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    )
                                    .on_hover_text("Smoothly fade overlay in from transparent");
                                    ui.label("Fade Out");
                                    ui.add(
                                        egui::DragValue::new(&mut ov.fade_out_secs)
                                            .range(0.0..=30.0)
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    )
                                    .on_hover_text("Smoothly fade overlay out to transparent");
                                });
                                ui.add_space(4.0);

                                let dur_max = self.player.duration_secs().max(0.5);
                                let play_t = self.player.position_secs().clamp(0.0, dur_max);
                                let clip_s = self.trim_start_secs;
                                let clip_e = self.trim_end_secs.max(clip_s + 0.1);

                                // Interactive internal mini-timeline for this overlay's transforms & FX
                                let ov_tl_s = ov.start_secs.unwrap_or(clip_s);
                                let ov_tl_e = ov.end_secs.unwrap_or(clip_e).max(ov_tl_s + 0.1);
                                render_item_internal_timeline(
                                    ui,
                                    ("ov_mini_tl", ov.id),
                                    ov_tl_s,
                                    ov_tl_e,
                                    play_t,
                                    &mut ov.applied_transforms,
                                    &mut ov.item_effects,
                                );

                                // Tracked list of applied transforms on this overlay (toggleable, editable, removable!)
                                if !ov.applied_transforms.is_empty() {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "APPLIED TRANSFORMS ({})",
                                                ov.applied_transforms.len()
                                            ))
                                            .monospace()
                                            .strong()
                                            .size(9.5)
                                            .color(theme::cyan()),
                                        );
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if ui
                                                .small_button("Clear")
                                                .on_hover_text("Remove all applied transforms on this overlay")
                                                .clicked()
                                            {
                                                ov.applied_transforms.clear();
                                            }
                                        });
                                    });
                                    ui.add_space(2.0);
                                    let mut del_tr: Option<usize> = None;
                                    for (ti, tr) in ov.applied_transforms.iter_mut().enumerate() {
                                        Frame::new()
                                            .fill(if tr.enabled {
                                                theme::violet_dim_bg()
                                            } else {
                                                theme::bg_monitor()
                                            })
                                            .stroke(Stroke::new(
                                                1.0_f32,
                                                if tr.enabled {
                                                    theme::violet()
                                                } else {
                                                    theme::border_well()
                                                },
                                            ))
                                            .corner_radius(CornerRadius::same(4))
                                            .inner_margin(Margin::symmetric(5, 3))
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.checkbox(&mut tr.enabled, "");
                                                    ui.label(
                                                        RichText::new(tr.summary())
                                                            .monospace()
                                                            .size(10.0)
                                                            .color(if tr.enabled {
                                                                theme::text_primary()
                                                            } else {
                                                                theme::text_muted()
                                                            }),
                                                    );
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            if ui
                                                                .small_button("×")
                                                                .on_hover_text("Remove this transform")
                                                                .clicked()
                                                            {
                                                                del_tr = Some(ti);
                                                            }
                                                            if ui
                                                                .small_button("Go")
                                                                .on_hover_text("Jump playhead to start")
                                                                .clicked()
                                                            {
                                                                jump_to_overlay_secs = Some(tr.from_secs);
                                                            }
                                                        },
                                                    );
                                                });
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.label(
                                                        RichText::new("Time")
                                                            .size(10.0)
                                                            .color(theme::text_muted()),
                                                    );
                                                    ui.add(
                                                        egui::DragValue::new(&mut tr.from_secs)
                                                            .range(0.0..=dur_max)
                                                            .speed(0.05)
                                                            .suffix("s")
                                                            .max_decimals(2),
                                                    );
                                                    ui.label("→");
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(&mut tr.to_secs)
                                                                .range(0.0..=dur_max)
                                                                .speed(0.05)
                                                                .suffix("s")
                                                                .max_decimals(2),
                                                        )
                                                        .changed()
                                                        && tr.to_secs <= tr.from_secs + 0.05
                                                    {
                                                        tr.to_secs =
                                                            (tr.from_secs + 0.05).min(dur_max);
                                                    }
                                                });
                                            });
                                        ui.add_space(2.0);
                                    }
                                    if let Some(ti) = del_tr {
                                        ov.applied_transforms.remove(ti);
                                    }
                                    ui.add_space(4.0);
                                }

                                // Quick "Add Transform (From X -> Y)" builder (compact wrapping, zero horizontal clip!)
                                ui.label(
                                    RichText::new("ADD TRANSFORM (FROM X → Y)")
                                        .monospace()
                                        .strong()
                                        .size(9.5)
                                        .color(theme::cyan()),
                                );
                                ui.add_space(2.0);
                                ui.horizontal_wrapped(|ui| {
                                    for k in OverlayTransformKind::ALL {
                                        ui.selectable_value(&mut self.ov_xf_kind, k, k.label());
                                    }
                                });
                                ui.add_space(3.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("From").size(10.5));
                                    ui.add(
                                        egui::DragValue::new(&mut self.ov_xf_from_secs)
                                            .range(0.0..=dur_max)
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    );
                                    if ui
                                        .small_button("Start")
                                        .on_hover_text("Set From time to Clip Start")
                                        .clicked()
                                    {
                                        self.ov_xf_from_secs = clip_s;
                                        if self.ov_xf_to_secs <= self.ov_xf_from_secs + 0.05 {
                                            self.ov_xf_to_secs = clip_e.max(clip_s + 0.05);
                                        }
                                    }
                                    if ui
                                        .small_button("Now")
                                        .on_hover_text("Set From time to current playhead")
                                        .clicked()
                                    {
                                        self.ov_xf_from_secs = play_t;
                                        if self.ov_xf_to_secs <= self.ov_xf_from_secs + 0.05 {
                                            self.ov_xf_to_secs = (play_t + 2.0).min(dur_max);
                                        }
                                    }
                                    ui.label(RichText::new("To").size(10.5));
                                    ui.add(
                                        egui::DragValue::new(&mut self.ov_xf_to_secs)
                                            .range(0.0..=dur_max)
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    );
                                    if ui
                                        .small_button("Now")
                                        .on_hover_text("Set To time to current playhead")
                                        .clicked()
                                    {
                                        self.ov_xf_to_secs =
                                            play_t.max(self.ov_xf_from_secs + 0.05);
                                    }
                                    if ui
                                        .small_button("End")
                                        .on_hover_text("Set To time to Clip End")
                                        .clicked()
                                    {
                                        self.ov_xf_to_secs =
                                            clip_e.max(self.ov_xf_from_secs + 0.05);
                                    }
                                });
                                ui.add_space(2.0);

                                match self.ov_xf_kind {
                                    OverlayTransformKind::Rotate => {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Angle").size(10.5));
                                            ui.add(
                                                egui::DragValue::new(&mut self.ov_xf_start_rot)
                                                    .range(-1440.0..=1440.0)
                                                    .speed(2.0)
                                                    .suffix("°")
                                                    .max_decimals(0),
                                            );
                                            ui.label("→");
                                            ui.add(
                                                egui::DragValue::new(&mut self.ov_xf_end_rot)
                                                    .range(-1440.0..=1440.0)
                                                    .speed(2.0)
                                                    .suffix("°")
                                                    .max_decimals(0),
                                            );
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            for (lbl, delta) in [
                                                ("+90°", 90.0_f32),
                                                ("+180°", 180.0),
                                                ("+360°", 360.0),
                                                ("-360°", -360.0),
                                            ] {
                                                if ui.small_button(lbl).clicked() {
                                                    self.ov_xf_start_rot = ov.rotation_deg;
                                                    self.ov_xf_end_rot = (ov.rotation_deg + delta)
                                                        .clamp(-1440.0, 1440.0);
                                                }
                                            }
                                        });
                                    }
                                    OverlayTransformKind::Move => {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Start").size(10.5));
                                            let mut sx = self.ov_xf_start_x * 100.0;
                                            let mut sy = self.ov_xf_start_y * 100.0;
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut sx)
                                                        .range(-25.0..=125.0)
                                                        .speed(1.0)
                                                        .prefix("X:")
                                                        .suffix("%")
                                                        .max_decimals(0),
                                                )
                                                .changed()
                                            {
                                                self.ov_xf_start_x = sx / 100.0;
                                            }
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut sy)
                                                        .range(-25.0..=125.0)
                                                        .speed(1.0)
                                                        .prefix("Y:")
                                                        .suffix("%")
                                                        .max_decimals(0),
                                                )
                                                .changed()
                                            {
                                                self.ov_xf_start_y = sy / 100.0;
                                            }
                                            if ui
                                                .small_button("Cur")
                                                .on_hover_text("Copy overlay's current position")
                                                .clicked()
                                            {
                                                self.ov_xf_start_x = ov.pos_x;
                                                self.ov_xf_start_y = ov.pos_y;
                                            }
                                        });
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("End  ").size(10.5));
                                            let mut ex = self.ov_xf_end_x * 100.0;
                                            let mut ey = self.ov_xf_end_y * 100.0;
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut ex)
                                                        .range(-25.0..=125.0)
                                                        .speed(1.0)
                                                        .prefix("X:")
                                                        .suffix("%")
                                                        .max_decimals(0),
                                                )
                                                .changed()
                                            {
                                                self.ov_xf_end_x = ex / 100.0;
                                            }
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut ey)
                                                        .range(-25.0..=125.0)
                                                        .speed(1.0)
                                                        .prefix("Y:")
                                                        .suffix("%")
                                                        .max_decimals(0),
                                                )
                                                .changed()
                                            {
                                                self.ov_xf_end_y = ey / 100.0;
                                            }
                                            if ui
                                                .small_button("Cur")
                                                .on_hover_text("Copy overlay's current position")
                                                .clicked()
                                            {
                                                self.ov_xf_end_x = ov.pos_x;
                                                self.ov_xf_end_y = ov.pos_y;
                                            }
                                        });
                                    }
                                    OverlayTransformKind::Scale => {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Size").size(10.5));
                                            let mut s0 = self.ov_xf_start_scale * 100.0;
                                            let mut s1 = self.ov_xf_end_scale * 100.0;
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut s0)
                                                        .range(5.0..=400.0)
                                                        .speed(1.0)
                                                        .suffix("%")
                                                        .max_decimals(0),
                                                )
                                                .changed()
                                            {
                                                self.ov_xf_start_scale = s0 / 100.0;
                                            }
                                            ui.label("→");
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut s1)
                                                        .range(5.0..=400.0)
                                                        .speed(1.0)
                                                        .suffix("%")
                                                        .max_decimals(0),
                                                )
                                                .changed()
                                            {
                                                self.ov_xf_end_scale = s1 / 100.0;
                                            }
                                        });
                                    }
                                    OverlayTransformKind::Fade => {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(RichText::new("Opacity").size(10.5));
                                            let mut o0 = self.ov_xf_start_opacity * 100.0;
                                            let mut o1 = self.ov_xf_end_opacity * 100.0;
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut o0)
                                                        .range(0.0..=100.0)
                                                        .speed(1.0)
                                                        .suffix("%")
                                                        .max_decimals(0),
                                                )
                                                .changed()
                                            {
                                                self.ov_xf_start_opacity = o0 / 100.0;
                                            }
                                            ui.label("→");
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut o1)
                                                        .range(0.0..=100.0)
                                                        .speed(1.0)
                                                        .suffix("%")
                                                        .max_decimals(0),
                                                )
                                                .changed()
                                            {
                                                self.ov_xf_end_opacity = o1 / 100.0;
                                            }
                                            if ui.small_button("In").clicked() {
                                                self.ov_xf_start_opacity = 0.0;
                                                self.ov_xf_end_opacity = 1.0;
                                            }
                                            if ui.small_button("Out").clicked() {
                                                self.ov_xf_start_opacity = 1.0;
                                                self.ov_xf_end_opacity = 0.0;
                                            }
                                        });
                                    }
                                }

                                ui.add_space(3.0);
                                let (sa, sb, ea, eb) = match self.ov_xf_kind {
                                    OverlayTransformKind::Rotate => {
                                        (self.ov_xf_start_rot, 0.0, self.ov_xf_end_rot, 0.0)
                                    }
                                    OverlayTransformKind::Move => (
                                        self.ov_xf_start_x,
                                        self.ov_xf_start_y,
                                        self.ov_xf_end_x,
                                        self.ov_xf_end_y,
                                    ),
                                    OverlayTransformKind::Scale => {
                                        (self.ov_xf_start_scale, 0.0, self.ov_xf_end_scale, 0.0)
                                    }
                                    OverlayTransformKind::Fade => (
                                        self.ov_xf_start_opacity,
                                        0.0,
                                        self.ov_xf_end_opacity,
                                        0.0,
                                    ),
                                };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(format!(
                                                "+ Add {} ({:.2}s → {:.2}s)",
                                                self.ov_xf_kind.label(),
                                                self.ov_xf_from_secs,
                                                self.ov_xf_to_secs.max(self.ov_xf_from_secs + 0.05)
                                            ))
                                            .size(11.0)
                                            .strong(),
                                        )
                                        .fill(theme::violet_dim_bg()),
                                    )
                                    .on_hover_text(
                                        "Add a tracked transform to this image or video overlay (stacks cleanly and can be toggled or removed individually)",
                                    )
                                    .clicked()
                                {
                                    ov.apply_timed_transform(
                                        self.ov_xf_kind,
                                        self.ov_xf_from_secs,
                                        self.ov_xf_to_secs,
                                        sa,
                                        sb,
                                        ea,
                                        eb,
                                        clip_s,
                                        clip_e,
                                    );
                                }

                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .small_button("+ Keyframe at Playhead")
                                        .on_hover_text(
                                            "Record the overlay's current Position, Size, Rotation, and Opacity at the current playhead timestamp.",
                                        )
                                        .clicked()
                                    {
                                        let pose = ov.evaluate_pose_at(play_t, clip_s, clip_e);
                                        let use_pose = !ov.keyframes.is_empty();
                                        ov.upsert_keyframe(OverlayKeyframe {
                                            time_secs: play_t,
                                            pos_x: if use_pose { pose.pos_x } else { ov.pos_x },
                                            pos_y: if use_pose { pose.pos_y } else { ov.pos_y },
                                            scale: if use_pose { pose.scale } else { ov.scale },
                                            rotation_deg: if use_pose {
                                                pose.rotation_deg
                                            } else {
                                                ov.rotation_deg
                                            },
                                            opacity: if use_pose { pose.opacity } else { ov.opacity },
                                        });
                                    }
                                    if !ov.keyframes.is_empty()
                                        && ui
                                            .small_button("Clear KFs")
                                            .on_hover_text("Remove all manual keyframes on this overlay")
                                            .clicked()
                                    {
                                        ov.keyframes.clear();
                                    }
                                });
                                if !ov.keyframes.is_empty() {
                                    ui.add_space(3.0);
                                    let mut del_kf: Option<usize> = None;
                                    let mut resort_kfs = false;
                                    for (ki, kf) in ov.keyframes.iter_mut().enumerate() {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label(
                                                RichText::new(format!("#{}", ki + 1))
                                                    .monospace()
                                                    .size(9.5)
                                                    .color(theme::cyan()),
                                            );
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut kf.time_secs)
                                                        .range(0.0..=dur_max)
                                                        .speed(0.05)
                                                        .suffix("s")
                                                        .max_decimals(2),
                                                )
                                                .on_hover_text("Keyframe timestamp")
                                                .changed()
                                            {
                                                resort_kfs = true;
                                            }
                                            ui.add(
                                                egui::DragValue::new(&mut kf.rotation_deg)
                                                    .range(-1440.0..=1440.0)
                                                    .speed(2.0)
                                                    .suffix("°")
                                                    .max_decimals(0),
                                            )
                                            .on_hover_text("Rotation at this keyframe");
                                            let mut op_pct = kf.opacity * 100.0;
                                            if ui
                                                .add(
                                                    egui::DragValue::new(&mut op_pct)
                                                        .range(0.0..=100.0)
                                                        .speed(1.0)
                                                        .suffix("%")
                                                        .max_decimals(0),
                                                )
                                                .on_hover_text("Opacity at this keyframe")
                                                .changed()
                                            {
                                                kf.opacity = (op_pct / 100.0).clamp(0.0, 1.0);
                                            }
                                            if ui.small_button("Go").clicked() {
                                                jump_to_overlay_secs = Some(kf.time_secs);
                                            }
                                            if ui.small_button("×").clicked() {
                                                del_kf = Some(ki);
                                            }
                                        });
                                    }
                                    if let Some(ki) = del_kf {
                                        ov.keyframes.remove(ki);
                                    }
                                    if resort_kfs {
                                        ov.keyframes.sort_by(|a, b| {
                                            a.time_secs
                                                .partial_cmp(&b.time_secs)
                                                .unwrap_or(std::cmp::Ordering::Equal)
                                        });
                                    }
                                }

                                ui.add_space(6.0);
                                ui.separator();
                                ui.add_space(4.0);

                                ui.label(
                                    RichText::new("ON-SCREEN TIMING")
                                        .monospace()
                                        .strong()
                                        .size(10.5)
                                        .color(theme::cyan()),
                                );
                                ui.add_space(3.0);

                                // Start
                                ui.horizontal(|ui| {
                                    ui.add_sized([50.0, 18.0], egui::Label::new("Start"));
                                    let mut edit =
                                        egui::TextEdit::singleline(&mut self.overlay_start_input)
                                            .desired_width(78.0)
                                            .font(egui::TextStyle::Monospace)
                                            .hint_text("Clip start");
                                    if !self.overlay_start_valid {
                                        edit = edit.text_color(theme::crimson());
                                    }
                                    let resp = ui.add(edit).on_hover_text(
                                        "Timestamp when this overlay appears on screen (leave blank for Clip Start)",
                                    );
                                    if resp.changed() || resp.lost_focus() {
                                        let trimmed = self.overlay_start_input.trim();
                                        if trimmed.is_empty() {
                                            ov.start_secs = None;
                                            self.overlay_start_valid = true;
                                        } else if let Ok(v) = parse_timestamp(trimmed) {
                                            let clamped = if video_dur > 0.0 {
                                                v.clamp(0.0, video_dur)
                                            } else {
                                                v.max(0.0)
                                            };
                                            ov.start_secs = Some(clamped);
                                            if let Some(e) = ov.end_secs {
                                                if e <= clamped + 0.05 {
                                                    let ne = if video_dur > 0.0 {
                                                        (clamped + 1.0).min(video_dur)
                                                    } else {
                                                        clamped + 1.0
                                                    };
                                                    ov.end_secs = Some(ne);
                                                    self.overlay_end_input =
                                                        format_timestamp(ne, true);
                                                }
                                            }
                                            self.overlay_start_valid = true;
                                            if resp.lost_focus() {
                                                self.overlay_start_input =
                                                    format_timestamp(clamped, true);
                                            }
                                        } else {
                                            self.overlay_start_valid = false;
                                        }
                                    }
                                    if ui
                                        .small_button("Start")
                                        .on_hover_text("Appear at Clip Start")
                                        .clicked()
                                    {
                                        ov.start_secs = Some(self.trim_start_secs);
                                        resync_overlay_inputs = true;
                                    }
                                    if ui
                                        .small_button("Now")
                                        .on_hover_text("Appear at current playhead position")
                                        .clicked()
                                    {
                                        ov.start_secs = Some(cur_playhead);
                                        if let Some(e) = ov.end_secs {
                                            if e <= cur_playhead + 0.05 {
                                                ov.end_secs = Some(if video_dur > 0.0 {
                                                    (cur_playhead + 2.0).min(video_dur)
                                                } else {
                                                    cur_playhead + 2.0
                                                });
                                            }
                                        }
                                        resync_overlay_inputs = true;
                                    }
                                });

                                ui.add_space(2.0);

                                // End
                                ui.horizontal_wrapped(|ui| {
                                    ui.add_sized([50.0, 18.0], egui::Label::new("End"));
                                    let mut edit =
                                        egui::TextEdit::singleline(&mut self.overlay_end_input)
                                            .desired_width(78.0)
                                            .font(egui::TextStyle::Monospace)
                                            .hint_text("Clip end");
                                    if !self.overlay_end_valid {
                                        edit = edit.text_color(theme::crimson());
                                    }
                                    let resp = ui.add(edit).on_hover_text(
                                        "Timestamp when this overlay disappears (leave blank to automatically follow Clip End)",
                                    );
                                    if resp.changed() || resp.lost_focus() {
                                        let trimmed = self.overlay_end_input.trim();
                                        if trimmed.is_empty() {
                                            ov.end_secs = None;
                                            self.overlay_end_valid = true;
                                        } else if let Ok(v) = parse_timestamp(trimmed) {
                                            let s = ov.start_secs.unwrap_or(self.trim_start_secs);
                                            let clamped = if video_dur > 0.0 {
                                                v.clamp((s + 0.05).min(video_dur), video_dur)
                                            } else {
                                                v.max(s + 0.05)
                                            };
                                            ov.end_secs = Some(clamped);
                                            self.overlay_end_valid = true;
                                            if resp.lost_focus() {
                                                self.overlay_end_input =
                                                    format_timestamp(clamped, true);
                                            }
                                        } else {
                                            self.overlay_end_valid = false;
                                        }
                                    }
                                    if ui
                                        .small_button("Now")
                                        .on_hover_text("Hide at current playhead position")
                                        .clicked()
                                    {
                                        let s = ov.start_secs.unwrap_or(self.trim_start_secs);
                                        let e = if video_dur > 0.0 {
                                            cur_playhead.clamp((s + 0.05).min(video_dur), video_dur)
                                        } else {
                                            cur_playhead.max(s + 0.05)
                                        };
                                        ov.end_secs = Some(e);
                                        resync_overlay_inputs = true;
                                    }
                                    if ui
                                        .small_button("End")
                                        .on_hover_text("Hide at Clip End (tracks Clip Finish)")
                                        .clicked()
                                    {
                                        ov.end_secs = None;
                                        resync_overlay_inputs = true;
                                    }
                                });

                                ui.add_space(2.0);

                                // Duration control
                                let clip_end = if self.trim_end_secs > self.trim_start_secs {
                                    self.trim_end_secs
                                } else if video_dur > 0.0 {
                                    video_dur
                                } else {
                                    5.0
                                };
                                let eff_start = ov.start_secs.unwrap_or(self.trim_start_secs);
                                let eff_end = ov.end_secs.unwrap_or(clip_end);
                                let mut dur_secs = (eff_end - eff_start).max(0.1);
                                ui.horizontal(|ui| {
                                    ui.add_sized([50.0, 18.0], egui::Label::new("Length"));
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut dur_secs)
                                                .range(0.05..=3600.0)
                                                .speed(0.1)
                                                .fixed_decimals(2)
                                                .suffix("s"),
                                        )
                                        .on_hover_text(
                                            "How long this image stays visible on screen",
                                        )
                                        .changed()
                                    {
                                        let s = ov.start_secs.unwrap_or(self.trim_start_secs);
                                        ov.start_secs = Some(s);
                                        let ne = if video_dur > 0.0 {
                                            (s + dur_secs).min(video_dur)
                                        } else {
                                            s + dur_secs
                                        };
                                        ov.end_secs = Some(ne);
                                        resync_overlay_inputs = true;
                                    }
                                    if ui
                                        .small_button("At Now (2s)")
                                        .on_hover_text("Show this image for 2 seconds starting at the playhead")
                                        .clicked()
                                    {
                                        ov.start_secs = Some(cur_playhead);
                                        let ne = (cur_playhead + 2.0).min(clip_end);
                                        ov.end_secs = Some(ne.max(cur_playhead + 0.05));
                                        resync_overlay_inputs = true;
                                    }
                                    if ov.has_custom_timing()
                                        && ui
                                            .small_button("Full Clip")
                                            .on_hover_text("Automatically match Clip Start → Clip Finish")
                                            .clicked()
                                    {
                                        ov.start_secs = None;
                                        ov.end_secs = None;
                                        resync_overlay_inputs = true;
                                    }
                                });

                                ui.add_space(3.0);
                                let is_painting = self.timeline_paint_target
                                    == Some(TimelinePaintTarget::Overlay(sel_id));
                                ui.horizontal(|ui| {
                                    let btn_text = if is_painting {
                                        "Drag on timeline... (Cancel)"
                                    } else {
                                        "Select on Timeline"
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(btn_text)
                                                    .size(10.5)
                                                    .strong()
                                                    .color(if is_painting {
                                                        Color32::WHITE
                                                    } else {
                                                        theme::cyan_bright()
                                                    }),
                                            )
                                            .fill(if is_painting {
                                                theme::cyan_fill()
                                            } else {
                                                theme::bg_btn_idle()
                                            })
                                            .stroke(Stroke::new(1.0_f32, theme::cyan())),
                                        )
                                        .on_hover_text(
                                            "Drag on this image's timeline lane to pick when it appears and disappears",
                                        )
                                        .clicked()
                                    {
                                        self.timeline_paint_target = if is_painting {
                                            None
                                        } else {
                                            Some(TimelinePaintTarget::Overlay(sel_id))
                                        };
                                    }
                                    if !ov.is_visible_at_in_clip(cur_playhead, clip_end) && ov.enabled {
                                        if ui
                                            .small_button("Jump to Image")
                                            .on_hover_text(
                                                "Seek playhead to when this image appears",
                                            )
                                            .clicked()
                                        {
                                            jump_to_overlay_secs = Some(ov.start_secs.unwrap_or(self.trim_start_secs));
                                        }
                                    }
                                });
                            }
                        });
                }

                if let Some((sid, cimg)) = shape_rebuilt_tex {
                    if let Some(tex) = self.overlay_textures.get_mut(&sid) {
                        tex.set(cimg, TextureOptions::LINEAR);
                    } else {
                        let tex = ctx.load_texture(
                            format!("image_overlay_{sid}"),
                            cimg,
                            TextureOptions::LINEAR,
                        );
                        self.overlay_textures.insert(sid, tex);
                    }
                    self.overlay_fx_keys.remove(&sid);
                }

                if resync_overlay_inputs {
                    self.refresh_selected_overlay_time_inputs(true);
                    overlay_audio_dirty = true;
                }
                if let Some(t) = jump_to_overlay_secs {
                    self.player.seek_to(t, ctx);
                }

                if let Some(mut dup) = duplicate_source {
                    let new_id = self.next_overlay_id;
                    self.next_overlay_id += 1;
                    dup.id = new_id;
                    dup.pos_x = (dup.pos_x + 0.05).clamp(0.05, 0.95);
                    dup.pos_y = (dup.pos_y + 0.05).clamp(0.05, 0.95);
                    let w = dup.image.width() as usize;
                    let h = dup.image.height() as usize;
                    let color_img = ColorImage::from_rgba_unmultiplied([w, h], dup.image.as_raw());
                    let tex = ctx.load_texture(
                        format!("image_overlay_{new_id}"),
                        color_img,
                        TextureOptions::LINEAR,
                    );
                    self.overlay_textures.insert(new_id, tex);
                    self.selected_overlay_id = Some(new_id);
                    self.overlays.push(dup);
                    self.refresh_selected_overlay_time_inputs(true);
                    overlay_audio_dirty = true;
                }

                if let Some(oid) = paint_ov_afx_id {
                    let mut preset = AudioFxSettings::default();
                    preset.bass_db = 12.0;
                    self.add_audio_effect_region(
                        AudioEffectTarget::OverlayAudio(oid),
                        0.0,
                        preset,
                        true,
                    );
                }

                if overlay_audio_dirty {
                    self.sync_external_audios_to_player(ctx);
                }
            }
        });
    }
}
