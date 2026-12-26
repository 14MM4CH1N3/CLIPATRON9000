use super::*;

impl ClipatronApp {
    pub(in crate::app) fn render_batch_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("batch_export_panel")
            .resizable(true)
            .default_width(326.0)
            .min_width(290.0)
            .max_width(440.0)
            .frame(
                Frame::new()
                    .fill(theme::bg_void())
                    .inner_margin(Margin {
                        left: 0,
                        right: 14,
                        top: 0,
                        bottom: 12,
                    }),
            )
            .show(ctx, |ui| {
                let panel_resp = theme::deck_frame()
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                            let running = self.is_batch_running();

                            // ---- OUTPUT DESTINATION ----
                            ui.label(theme::section_heading("BATCH OUTPUT"));
                            ui.add_space(6.0);

                            ui.add_enabled_ui(!running, |ui| {
                                ui.horizontal(|ui| {
                                    ui.selectable_value(
                                        &mut self.batch_output_mode,
                                        BatchOutputMode::NextToSource,
                                        "Next to source",
                                    );
                                    ui.selectable_value(
                                        &mut self.batch_output_mode,
                                        BatchOutputMode::SingleFolder,
                                        "Single folder",
                                    );
                                });

                                if self.batch_output_mode == BatchOutputMode::SingleFolder {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        let w = (ui.available_width() - 68.0).max(110.0);
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut self.batch_output_dir_input,
                                            )
                                            .desired_width(w)
                                            .hint_text("Output folder..."),
                                        );
                                        if ui
                                            .add_enabled(
                                                self.batch_out_dialog_rx.is_none(),
                                                egui::Button::new("Browse...").small(),
                                            )
                                            .clicked()
                                        {
                                            self.open_batch_output_picker(ctx);
                                        }
                                    });
                                    ui.checkbox(
                                        &mut self.batch_mirror_subdirs,
                                        "Mirror subdirectory structure",
                                    );
                                }

                                ui.checkbox(
                                    &mut self.batch_overwrite,
                                    "Overwrite existing output files",
                                );

                                ui.add_space(5.0);
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 20.0], egui::Label::new("Name pattern"));
                                    let w = (ui.available_width() - 44.0).max(110.0);
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.batch_name_template)
                                            .desired_width(w)
                                            .font(egui::TextStyle::Monospace)
                                            .hint_text("{name}"),
                                    )
                                    .on_hover_text(
                                        "Filename template for all items (e.g. sticker_{index} or {parent}_{name}). Per-item custom names override this.",
                                    );
                                    if !self.batch_name_template.is_empty()
                                        && ui
                                            .small_button("×")
                                            .on_hover_text("Reset to default filenames")
                                            .clicked()
                                    {
                                        self.batch_name_template.clear();
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.add_space(74.0);
                                    for tok in ["{name}", "{parent}", "{index}", "{format}"] {
                                        if ui
                                            .small_button(tok)
                                            .on_hover_text(format!("Insert {tok} into name pattern"))
                                            .clicked()
                                        {
                                            if !self.batch_name_template.is_empty()
                                                && !self.batch_name_template.ends_with('_')
                                                && !self.batch_name_template.ends_with('-')
                                            {
                                                self.batch_name_template.push('_');
                                            }
                                            self.batch_name_template.push_str(tok);
                                        }
                                    }
                                });
                            });

                            ui.add_space(8.0);
                            ui.separator();
                            ui.add_space(6.0);

                            // ---- MODE TABS: FORMAT | TEXT | IMAGES (supports All Items OR per-item!) ----
                            let inspected_idx = self
                                .batch_inspected_id
                                .and_then(|id| self.batch_items.iter().position(|i| i.id == id));
                            if inspected_idx.is_none() {
                                self.batch_edit_per_item = false;
                            }
                            let effective_per_item =
                                self.batch_edit_per_item && inspected_idx.is_some();

                            ui.horizontal(|ui| {
                                let tab_w = ((ui.available_width() - 16.0) / 3.0).max(68.0);
                                let export_selected = self.side_tab == SideTab::Export;
                                let text_selected = self.side_tab == SideTab::Text;
                                let images_selected = self.side_tab == SideTab::Images;

                                let (text_on, active_img_count) =
                                    if let (true, Some(b_idx)) = (effective_per_item, inspected_idx) {
                                        let item = &self.batch_items[b_idx];
                                        let t_on = item
                                            .custom_caption
                                            .as_ref()
                                            .unwrap_or(&self.caption)
                                            .is_enabled();
                                        let img_cnt = match &item.custom_overlays {
                                            Some((true, ovs)) => {
                                                ovs.iter().filter(|o| o.enabled).count()
                                            }
                                            Some((false, _)) => 0,
                                            None => {
                                                if self.images_enabled {
                                                    self.overlays
                                                        .iter()
                                                        .filter(|o| o.enabled)
                                                        .count()
                                                } else {
                                                    0
                                                }
                                            }
                                        };
                                        (t_on, img_cnt)
                                    } else {
                                        let t_on = self.caption.is_enabled();
                                        let img_cnt = if self.images_enabled {
                                            self.overlays.iter().filter(|o| o.enabled).count()
                                        } else {
                                            0
                                        };
                                        (t_on, img_cnt)
                                    };
                                let images_on = active_img_count > 0;
                                let images_label = if active_img_count > 0 {
                                    format!("Images ({active_img_count})")
                                } else {
                                    "Images".to_string()
                                };

                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Format").strong().color(if export_selected {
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
                                    .clicked()
                                {
                                    self.side_tab = SideTab::Text;
                                }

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
                                    .clicked()
                                {
                                    self.side_tab = SideTab::Images;
                                }
                            });

                            ui.add_space(8.0);

                            if self.side_tab == SideTab::Text || self.side_tab == SideTab::Images {
                                // ---- EDIT SCOPE SWITCHER: ALL ITEMS (DEFAULT) vs SELECTED ITEM ----
                                let inspected_name = inspected_idx
                                    .map(|i| self.batch_items[i].display_name.clone());
                                theme::well_frame().show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new("APPLY TO")
                                                .monospace()
                                                .strong()
                                                .size(10.0)
                                                .color(theme::text_secondary()),
                                        );
                                        ui.selectable_value(
                                            &mut self.batch_edit_per_item,
                                            false,
                                            "All Items (Default)",
                                        );
                                        ui.add_enabled_ui(inspected_idx.is_some(), |ui| {
                                            let lbl = match &inspected_name {
                                                Some(n) => {
                                                    format!("Item: {}", truncate_middle(n, 15))
                                                }
                                                None => "Selected Item".to_string(),
                                            };
                                            ui.selectable_value(
                                                &mut self.batch_edit_per_item,
                                                true,
                                                lbl,
                                            );
                                        });
                                    });
                                });

                                ui.add_space(6.0);

                                // Live WYSIWYG overlay preview on the inspected item's frame!
                                if let Some(b_idx) = inspected_idx {
                                    self.render_batch_live_overlay_preview(ui, ctx, b_idx, running);
                                    ui.add_space(6.0);
                                }

                                let editing_item_idx = if self.batch_edit_per_item {
                                    inspected_idx
                                } else {
                                    None
                                };

                                if self.side_tab == SideTab::Text {
                                    if let Some(b_idx) = editing_item_idx {
                                        let has_custom = self.batch_items[b_idx].custom_caption.is_some();
                                        let item_name = self.batch_items[b_idx].display_name.clone();
                                        if !has_custom {
                                            ui.label(
                                                RichText::new(format!(
                                                    "'{item_name}' currently uses the shared default text."
                                                ))
                                                .size(11.0)
                                                .color(theme::text_secondary()),
                                            );
                                            ui.add_space(4.0);
                                            ui.add_enabled_ui(!running, |ui| {
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new("Customize Text")
                                                                    .strong()
                                                                    .color(Color32::WHITE),
                                                            )
                                                            .fill(theme::cyan_fill())
                                                            .stroke(Stroke::new(1.0_f32, theme::cyan())),
                                                        )
                                                        .clicked()
                                                    {
                                                        let cloned = self.caption.clone();
                                                        self.batch_items[b_idx].custom_caption =
                                                            Some(cloned);
                                                        self.batch_caption_preview_key = None;
                                                    }
                                                    if ui
                                                        .button("Start Blank")
                                                        .on_hover_text(
                                                            "Create fresh per-item text without copying defaults",
                                                        )
                                                        .clicked()
                                                    {
                                                        let mut blank = CaptionConfig::default();
                                                        blank.switch_mode(CaptionMode::AboveContent);
                                                        self.batch_items[b_idx].custom_caption =
                                                            Some(blank);
                                                        self.batch_caption_preview_key = None;
                                                    }
                                                });
                                            });
                                        } else {
                                            let mut reset_to_default = false;
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Custom text for {item_name}"
                                                    ))
                                                    .strong()
                                                    .size(11.0)
                                                    .color(theme::emerald_bright()),
                                                );
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add_enabled(
                                                                !running,
                                                                egui::Button::new("Reset to Default")
                                                                    .small(),
                                                            )
                                                            .clicked()
                                                        {
                                                            reset_to_default = true;
                                                        }
                                                    },
                                                );
                                            });
                                            ui.add_space(4.0);
                                            if reset_to_default {
                                                self.batch_items[b_idx].custom_caption = None;
                                                self.batch_caption_preview_key = None;
                                            } else if let Some(mut item_cap) =
                                                self.batch_items[b_idx].custom_caption.take()
                                            {
                                                std::mem::swap(&mut self.caption, &mut item_cap);
                                                self.render_text_editor_controls(ui, ctx, running);
                                                std::mem::swap(&mut self.caption, &mut item_cap);
                                                self.batch_items[b_idx].custom_caption =
                                                    Some(item_cap);
                                            }
                                        }
                                    } else {
                                        self.render_text_editor_controls(ui, ctx, running);
                                    }
                                } else {
                                    // SideTab::Images
                                    if let Some(b_idx) = editing_item_idx {
                                        let has_custom =
                                            self.batch_items[b_idx].custom_overlays.is_some();
                                        let item_name = self.batch_items[b_idx].display_name.clone();
                                        if !has_custom {
                                            ui.label(
                                                RichText::new(format!(
                                                    "'{item_name}' currently uses the shared default images."
                                                ))
                                                .size(11.0)
                                                .color(theme::text_secondary()),
                                            );
                                            ui.add_space(4.0);
                                            ui.add_enabled_ui(!running, |ui| {
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .add(
                                                            egui::Button::new(
                                                                RichText::new("Customize Images")
                                                                    .strong()
                                                                    .color(Color32::WHITE),
                                                            )
                                                            .fill(theme::cyan_fill())
                                                            .stroke(Stroke::new(1.0_f32, theme::cyan())),
                                                        )
                                                        .clicked()
                                                    {
                                                        let cloned = self.clone_overlays_with_fresh_ids(
                                                            &self.overlays.clone(),
                                                            ctx,
                                                        );
                                                        self.batch_selected_overlay_id =
                                                            cloned.last().map(|o| o.id);
                                                        self.batch_items[b_idx].custom_overlays =
                                                            Some((self.images_enabled, cloned));
                                                    }
                                                    if ui
                                                        .button("Start Blank")
                                                        .on_hover_text(
                                                            "Start with no image overlays on this item",
                                                        )
                                                        .clicked()
                                                    {
                                                        self.batch_selected_overlay_id = None;
                                                        self.batch_items[b_idx].custom_overlays =
                                                            Some((true, Vec::new()));
                                                    }
                                                });
                                            });
                                        } else {
                                            let mut reset_to_default = false;
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Custom images for {item_name}"
                                                    ))
                                                    .strong()
                                                    .size(11.0)
                                                    .color(theme::emerald_bright()),
                                                );
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if ui
                                                            .add_enabled(
                                                                !running,
                                                                egui::Button::new("Reset to Default")
                                                                    .small(),
                                                            )
                                                            .clicked()
                                                        {
                                                            reset_to_default = true;
                                                        }
                                                    },
                                                );
                                            });
                                            ui.add_space(4.0);
                                            if reset_to_default {
                                                self.batch_items[b_idx].custom_overlays = None;
                                                self.batch_selected_overlay_id = None;
                                            } else if let Some((mut item_en, mut item_ovs)) =
                                                self.batch_items[b_idx].custom_overlays.take()
                                            {
                                                if !self.batch_selected_overlay_id.is_some_and(
                                                    |sid| item_ovs.iter().any(|o| o.id == sid),
                                                ) {
                                                    self.batch_selected_overlay_id =
                                                        item_ovs.last().map(|o| o.id);
                                                }
                                                let saved_en = self.images_enabled;
                                                let saved_sel = self.selected_overlay_id;
                                                let mut saved_ovs =
                                                    std::mem::replace(&mut self.overlays, item_ovs);
                                                self.images_enabled = item_en;
                                                self.selected_overlay_id =
                                                    self.batch_selected_overlay_id;

                                                self.render_images_controls(ui, ctx, running);

                                                item_en = self.images_enabled;
                                                self.batch_selected_overlay_id =
                                                    self.selected_overlay_id;
                                                item_ovs = std::mem::replace(
                                                    &mut self.overlays,
                                                    std::mem::take(&mut saved_ovs),
                                                );
                                                self.images_enabled = saved_en;
                                                self.selected_overlay_id = saved_sel;
                                                self.batch_items[b_idx].custom_overlays =
                                                    Some((item_en, item_ovs));
                                            }
                                        }
                                    } else {
                                        self.render_images_controls(ui, ctx, running);
                                    }
                                }
                            } else {
                                ui.label(theme::section_heading("ANIMATED EXPORT OPTIONS"));
                                ui.add_space(6.0);

                                ui.add_enabled_ui(!running, |ui| {
                                    // Reuse exact same animated format / quality / FPS / Loop / Ping-Pong / Advanced controls
                                    self.render_anim_export_controls(ui);

                                    ui.add_space(6.0);

                                    // Speed multiplier
                                    ui.horizontal_wrapped(|ui| {
                                        ui.add_sized([74.0, 22.0], egui::Label::new("Speed"));
                                        let speed_ok = self.parsed_speed().is_some();
                                        let mut edit = egui::TextEdit::singleline(
                                            &mut self.export_speed_input,
                                        )
                                        .desired_width(58.0)
                                        .font(egui::TextStyle::Monospace)
                                        .hint_text("1.0");
                                        if !speed_ok {
                                            edit = edit.text_color(theme::crimson());
                                        }
                                        ui.add(edit);
                                        ui.label("x");
                                        for preset in ["0.5", "1.0", "1.5", "2.0"] {
                                            if ui.small_button(format!("{preset}x")).clicked() {
                                                self.export_speed_input = preset.to_string();
                                            }
                                        }
                                    });

                                    ui.add_space(6.0);

                                    // Resolution selector (up to 4K)
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 22.0], egui::Label::new("Resolution"));
                                        egui::ComboBox::from_id_salt("batch_res_combo")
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
                                    ui.horizontal_wrapped(|ui| {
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
                                        ui.horizontal_wrapped(|ui| {
                                            ui.add_sized([74.0, 20.0], egui::Label::new("Ratio"));
                                            let mut edit = egui::TextEdit::singleline(
                                                &mut self.export_custom_aspect_input,
                                            )
                                            .desired_width(72.0)
                                            .font(egui::TextStyle::Monospace)
                                            .hint_text("9:16");
                                            if custom_ar_res.is_err() {
                                                edit = edit.text_color(theme::crimson());
                                            }
                                            ui.add(edit);
                                            for quick in ["9:16", "1:1", "21:9"] {
                                                if ui.small_button(quick).clicked() {
                                                    self.export_custom_aspect_input =
                                                        quick.to_string();
                                                }
                                            }
                                        });
                                        if let Err(err) = custom_ar_res {
                                            ui.label(
                                                RichText::new(err)
                                                    .size(11.0)
                                                    .color(theme::crimson_text()),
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

                                    ui.add_space(8.0);
                                    self.render_anim_target_filesize_control(ui);
                                });
                            }

                            ui.add_space(12.0);
                            ui.separator();
                            ui.add_space(10.0);

                            // ---- BATCH PROGRESS / RUN BUTTON ----
                            if let Some(prog) = &self.batch_progress {
                                let overall = if prog.total > 0 {
                                    ((prog.current_index as f32 + prog.current_item_progress)
                                        / prog.total as f32)
                                        .clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                ui.label(
                                    RichText::new(format!(
                                        "Item {} / {}: {}",
                                        (prog.current_index + 1).min(prog.total),
                                        prog.total,
                                        prog.current_label
                                    ))
                                    .strong()
                                    .size(12.0)
                                    .color(theme::cyan_bright()),
                                );
                                ui.label(
                                    RichText::new(&prog.current_item_msg)
                                        .size(11.0)
                                        .color(theme::text_secondary()),
                                );
                                ui.add_space(4.0);
                                ui.add(
                                    ProgressBar::new(overall)
                                        .fill(theme::cyan())
                                        .desired_width(ui.available_width())
                                        .desired_height(12.0),
                                );
                                ui.add_space(8.0);
                                let cancel_btn = ui.add(
                                    egui::Button::new(
                                        RichText::new("Cancel Batch")
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(theme::crimson_fill())
                                    .stroke(Stroke::new(1.0_f32, theme::crimson()))
                                    .min_size(Vec2::new(ui.available_width(), 34.0)),
                                );
                                if cancel_btn.clicked() {
                                    self.cancel_batch_run();
                                }
                            } else {
                                let selected_count = self.batch_selected_visible_items().len();
                                let can_run = selected_count > 0
                                    && !self.is_loading()
                                    && self.parsed_speed().is_some()
                                    && self.custom_aspect_is_valid()
                                    && (!self.export_web_optimize
                                        || self.parsed_target_mb().is_some())
                                    && self.anim_format.is_available(&self.available_encoders)
                                    && (self.batch_output_mode == BatchOutputMode::NextToSource
                                        || !self.batch_output_dir_input.trim().is_empty());

                                let btn_label = format!(
                                    "Batch Export {selected_count} as {}...",
                                    self.anim_format.short_name()
                                );
                                let run_btn = ui.add_enabled(
                                    can_run,
                                    egui::Button::new(
                                        RichText::new(btn_label)
                                            .strong()
                                            .size(13.5)
                                            .color(Color32::WHITE),
                                    )
                                    .fill(theme::cyan_fill())
                                    .stroke(Stroke::new(1.2_f32, theme::cyan()))
                                    .min_size(Vec2::new(ui.available_width(), 36.0)),
                                );
                                if run_btn.clicked() {
                                    self.start_batch_run(ctx);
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

    pub(in crate::app) fn clone_overlays_with_fresh_ids(
        &mut self,
        src: &[ImageOverlay],
        ctx: &egui::Context,
    ) -> Vec<ImageOverlay> {
        let mut out = Vec::with_capacity(src.len());
        for orig in src {
            let new_id = self.next_overlay_id;
            self.next_overlay_id += 1;
            let mut copy = orig.clone();
            copy.id = new_id;
            let w = copy.image.width() as usize;
            let h = copy.image.height() as usize;
            let color_img = ColorImage::from_rgba_unmultiplied([w, h], copy.image.as_raw());
            let tex = ctx.load_texture(
                format!("image_overlay_{new_id}"),
                color_img,
                TextureOptions::LINEAR,
            );
            self.overlay_textures.insert(new_id, tex);
            out.push(copy);
        }
        out
    }

    /// Interactive WYSIWYG preview of the inspected batch item's first frame with its effective
    /// text caption and draggable image overlays.
    pub(in crate::app) fn render_batch_live_overlay_preview(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        item_idx: usize,
        running: bool,
    ) {
        let item_id = self.batch_items[item_idx].id;
        let thumb_info = self
            .batch_preview_data
            .as_ref()
            .filter(|p| p.item_id == item_id)
            .and_then(|p| p.thumbs.first().map(|t| (t.texture.id(), t.texture.size_vec2())));

        let Some((frame_tex_id, frame_size)) = thumb_info else {
            return;
        };

        let editing_custom_cap = self.batch_edit_per_item
            && self.batch_items[item_idx].custom_caption.is_some();
        let editing_custom_ovs = self.batch_edit_per_item
            && self.batch_items[item_idx].custom_overlays.is_some();

        // Effective caption (for preview rendering)
        let eff_cap = self.batch_items[item_idx]
            .custom_caption
            .as_ref()
            .unwrap_or(&self.caption)
            .clone();

        // Refresh cached caption preview texture for batch preview canvas
        let vw = frame_size.x.round().max(32.0) as u32;
        let vh = frame_size.y.round().max(32.0) as u32;
        if !eff_cap.is_active() {
            self.batch_caption_preview_key = None;
            self.batch_caption_preview_texture = None;
            self.batch_caption_preview_mode = CaptionMode::Off;
        } else {
            let key = eff_cap.render_key(vw, vh);
            if self.batch_caption_preview_key != Some(key) {
                let font = self.font_catalog.resolve_font(&eff_cap.font);
                if let Some(rendered) = render_caption_image(&eff_cap, &font, vw, vh) {
                    let rw = rendered.image.width() as usize;
                    let rh = rendered.image.height() as usize;
                    let img = ColorImage::from_rgba_unmultiplied([rw, rh], rendered.image.as_raw());
                    match &mut self.batch_caption_preview_texture {
                        Some(tex) => tex.set(img, TextureOptions::LINEAR),
                        None => {
                            self.batch_caption_preview_texture = Some(ctx.load_texture(
                                "batch_live_caption_preview",
                                img,
                                TextureOptions::LINEAR,
                            ));
                        }
                    }
                    self.batch_caption_preview_mode = rendered.mode;
                    self.batch_caption_preview_key = Some(key);
                } else {
                    self.batch_caption_preview_texture = None;
                    self.batch_caption_preview_mode = CaptionMode::Off;
                    self.batch_caption_preview_key = Some(key);
                }
            }
        }

        let (eff_img_enabled, eff_ovs_snapshot): (bool, Vec<ImageOverlay>) =
            match &self.batch_items[item_idx].custom_overlays {
                Some((en, ovs)) => (*en, ovs.clone()),
                None => (self.images_enabled, self.overlays.clone()),
            };

        let banner_h_px = if self.batch_caption_preview_mode == CaptionMode::AboveContent {
            self.batch_caption_preview_texture
                .as_ref()
                .map(|t| t.size()[1] as f32)
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let total_src_w = frame_size.x.max(1.0);
        let total_src_h = frame_size.y.max(1.0) + banner_h_px;

        let max_w = (ui.available_width() - 8.0).clamp(160.0, 380.0);
        let max_h = 178.0;
        let scale = (max_w / total_src_w).min(max_h / total_src_h).min(1.0);
        let disp_w = (total_src_w * scale).max(40.0);
        let disp_banner_h = banner_h_px * scale;
        let disp_vid_h = (frame_size.y * scale).max(32.0);
        let total_disp_h = disp_banner_h + disp_vid_h;

        enum BatchOverlayEdit {
            Move(u64, f32, f32),
            Resize(u64, f32),
            Rotate(u64, f32),
        }
        let mut next_free_text_pos: Option<(f32, f32)> = None;
        let mut next_overlay_edit: Option<BatchOverlayEdit> = None;
        let mut clicked_ov_id: Option<u64> = None;

        theme::well_frame().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("LIVE PREVIEW")
                        .monospace()
                        .strong()
                        .size(10.0)
                        .color(theme::cyan()),
                );
                ui.label(
                    RichText::new(truncate_middle(&self.batch_items[item_idx].display_name, 18))
                        .monospace()
                        .size(10.0)
                        .color(theme::text_secondary()),
                );
            });
            ui.add_space(3.0);

            let (outer_rect, _) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), total_disp_h),
                Sense::hover(),
            );
            let canvas_rect = egui::Rect::from_center_size(
                outer_rect.center(),
                Vec2::new(disp_w, total_disp_h),
            );
            let vid_rect = egui::Rect::from_min_size(
                egui::pos2(canvas_rect.left(), canvas_rect.top() + disp_banner_h),
                Vec2::new(disp_w, disp_vid_h),
            );
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            let painter = ui.painter();

            // 1) AboveContent banner
            if disp_banner_h > 0.5 {
                if let Some(cap_tex) = self.batch_caption_preview_texture.as_ref() {
                    let cap_rect = egui::Rect::from_min_size(
                        canvas_rect.min,
                        Vec2::new(disp_w, disp_banner_h),
                    );
                    painter.image(cap_tex.id(), cap_rect, uv, Color32::WHITE);
                }
            }

            // 2) Frame thumbnail on transparency checkerboard
            paint_transparency_checkerboard(painter, vid_rect, 6.0);
            painter.image(frame_tex_id, vid_rect, uv, Color32::WHITE);

            let active_sel = if self.batch_edit_per_item {
                self.batch_selected_overlay_id
            } else {
                self.selected_overlay_id
            };

            // 3) Image overlays (with rotation support)
            if eff_img_enabled {
                let clipped = painter.with_clip_rect(vid_rect);
                for ov in &eff_ovs_snapshot {
                    if !ov.enabled || ov.opacity <= 0.005 {
                        continue;
                    }
                    if let Some(tex) = self.overlay_textures.get(&ov.id) {
                        let (lx, ty, dw, dh) =
                            ov.rect_in_canvas(vid_rect.width(), vid_rect.height());
                        let r = egui::Rect::from_min_size(
                            egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                            Vec2::new(dw, dh),
                        );
                        let alpha = (ov.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
                        paint_rotated_image(
                            &clipped,
                            tex.id(),
                            r,
                            ov.rotation_deg,
                            Color32::from_white_alpha(alpha),
                        );
                    }
                }
            }

            // 4) OnContent text overlay
            if self.batch_caption_preview_mode == CaptionMode::OnContent {
                if let Some(cap_tex) = self.batch_caption_preview_texture.as_ref() {
                    painter.image(cap_tex.id(), vid_rect, uv, Color32::WHITE);
                }
            }

            painter.rect_stroke(
                canvas_rect,
                CornerRadius::same(2),
                Stroke::new(1.0_f32, theme::border_deck()),
                egui::StrokeKind::Inside,
            );

            // 4b) Transform gizmo on selected overlay
            let can_drag_img = !running
                && eff_img_enabled
                && eff_ovs_snapshot.iter().any(|o| o.enabled && o.opacity > 0.005)
                && (!self.batch_edit_per_item || editing_custom_ovs);
            let can_drag_txt = !running
                && self.batch_caption_preview_mode == CaptionMode::OnContent
                && eff_cap.free_position
                && (!self.batch_edit_per_item || editing_custom_cap);

            if can_drag_img {
                if let Some(sel_id) = active_sel.or(self.batch_dragging_overlay_id) {
                    if let Some(ov) = eff_ovs_snapshot
                        .iter()
                        .find(|o| o.id == sel_id && o.enabled && o.opacity > 0.005)
                    {
                        let (lx, ty, dw, dh) =
                            ov.rect_in_canvas(vid_rect.width(), vid_rect.height());
                        let r = egui::Rect::from_min_size(
                            egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                            Vec2::new(dw, dh),
                        );
                        paint_overlay_transform_gizmo(
                            painter,
                            r,
                            ov.rotation_deg,
                            true,
                            theme::cyan_bright(),
                            15.0,
                            3.8,
                            4.2,
                        );
                    }
                }
            }

            // 5) Direct drag-to-move/resize/rotate for images and free-position text!
            if can_drag_img || can_drag_txt {
                let drag_resp = ui.interact(
                    vid_rect.expand(18.0).intersect(outer_rect.expand(12.0)),
                    Id::new(("batch_live_preview_drag", item_id)),
                    Sense::click_and_drag(),
                );
                if drag_resp.drag_started() {
                    self.batch_dragging_overlay_id = None;
                    self.batch_dragging_free_text = false;
                    if let Some(pos) = ctx
                        .input(|i| i.pointer.press_origin().or_else(|| i.pointer.interact_pos()))
                    {
                        let mut hit: Option<(u64, OverlayDragMode)> = None;
                        if can_drag_img {
                            // 1) Check selected overlay's rotate & corner resize handles first
                            if let Some(sel_id) = active_sel {
                                if let Some(ov) = eff_ovs_snapshot
                                    .iter()
                                    .find(|o| o.id == sel_id && o.enabled && o.opacity > 0.005)
                                {
                                    let (lx, ty, dw, dh) =
                                        ov.rect_in_canvas(vid_rect.width(), vid_rect.height());
                                    let r = egui::Rect::from_min_size(
                                        egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                                        Vec2::new(dw, dh),
                                    );
                                    let center = r.center();
                                    let rot_pos =
                                        overlay_rotate_handle_pos(r, ov.rotation_deg, 15.0);
                                    if pos.distance(rot_pos) <= 9.0 {
                                        hit = Some((
                                            ov.id,
                                            OverlayDragMode::Rotate {
                                                orig_rot_deg: ov.rotation_deg,
                                                start_angle_rad: (pos - center).angle(),
                                            },
                                        ));
                                    } else {
                                        let corners = overlay_rotated_corners(r, ov.rotation_deg);
                                        if corners.iter().any(|c| pos.distance(*c) <= 8.0) {
                                            hit = Some((
                                                ov.id,
                                                OverlayDragMode::Resize {
                                                    orig_scale: ov.scale,
                                                    orig_dist_px: (pos - center)
                                                        .length()
                                                        .max(4.0),
                                                },
                                            ));
                                        }
                                    }
                                }
                            }
                            // 2) Otherwise hit-test visible overlay bodies front-to-back
                            if hit.is_none() && vid_rect.contains(pos) {
                                for ov in eff_ovs_snapshot.iter().rev() {
                                    if !ov.enabled || ov.opacity <= 0.005 {
                                        continue;
                                    }
                                    let (lx, ty, dw, dh) =
                                        ov.rect_in_canvas(vid_rect.width(), vid_rect.height());
                                    let r = egui::Rect::from_min_size(
                                        egui::pos2(vid_rect.left() + lx, vid_rect.top() + ty),
                                        Vec2::new(dw, dh),
                                    );
                                    if point_in_rotated_rect(pos, r, ov.rotation_deg) {
                                        let nx =
                                            (pos.x - vid_rect.left()) / vid_rect.width().max(1.0);
                                        let ny =
                                            (pos.y - vid_rect.top()) / vid_rect.height().max(1.0);
                                        hit = Some((
                                            ov.id,
                                            OverlayDragMode::Move {
                                                grab_offset: (nx - ov.pos_x, ny - ov.pos_y),
                                            },
                                        ));
                                        break;
                                    }
                                }
                            }
                        }
                        if let Some((oid, mode)) = hit {
                            self.batch_dragging_overlay_id = Some(oid);
                            self.batch_overlay_drag_mode = mode;
                            clicked_ov_id = Some(oid);
                        } else if can_drag_txt && vid_rect.contains(pos) {
                            self.batch_dragging_free_text = true;
                        }
                    }
                }
                if drag_resp.dragged() {
                    if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                        let nx = (pos.x - vid_rect.left()) / vid_rect.width().max(1.0);
                        let ny = (pos.y - vid_rect.top()) / vid_rect.height().max(1.0);
                        if let Some(oid) = self.batch_dragging_overlay_id {
                            if let Some(ov) = eff_ovs_snapshot.iter().find(|o| o.id == oid) {
                                let center = egui::pos2(
                                    vid_rect.left() + ov.pos_x * vid_rect.width(),
                                    vid_rect.top() + ov.pos_y * vid_rect.height(),
                                );
                                match self.batch_overlay_drag_mode {
                                    OverlayDragMode::Move { grab_offset } => {
                                        next_overlay_edit = Some(BatchOverlayEdit::Move(
                                            oid,
                                            (nx - grab_offset.0).clamp(-0.25, 1.25),
                                            (ny - grab_offset.1).clamp(-0.25, 1.25),
                                        ));
                                        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                    }
                                    OverlayDragMode::Resize {
                                        orig_scale,
                                        orig_dist_px,
                                    } => {
                                        let cur_dist = (pos - center).length().max(2.0);
                                        let new_scale = (orig_scale * (cur_dist / orig_dist_px))
                                            .clamp(0.05, 2.5);
                                        next_overlay_edit =
                                            Some(BatchOverlayEdit::Resize(oid, new_scale));
                                        ctx.set_cursor_icon(resize_cursor_for_delta(pos - center));
                                    }
                                    OverlayDragMode::Rotate {
                                        orig_rot_deg,
                                        start_angle_rad,
                                    } => {
                                        let shift_held = ctx.input(|i| i.modifiers.shift);
                                        let cur_angle = (pos - center).angle();
                                        let delta_deg = (cur_angle - start_angle_rad).to_degrees();
                                        let mut deg =
                                            normalize_deg_signed(orig_rot_deg + delta_deg);
                                        if shift_held {
                                            deg =
                                                normalize_deg_signed((deg / 15.0).round() * 15.0);
                                        }
                                        next_overlay_edit =
                                            Some(BatchOverlayEdit::Rotate(oid, deg));
                                        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                    }
                                }
                            }
                        } else if self.batch_dragging_free_text {
                            next_free_text_pos = Some((nx.clamp(-0.25, 1.25), ny.clamp(-0.25, 1.25)));
                        }
                    }
                }
                if drag_resp.drag_stopped() {
                    self.batch_dragging_overlay_id = None;
                    self.batch_dragging_free_text = false;
                }
            }
        });

        if let Some(oid) = clicked_ov_id {
            if self.batch_edit_per_item {
                self.batch_selected_overlay_id = Some(oid);
            } else {
                self.selected_overlay_id = Some(oid);
            }
        }
        if let Some(edit) = next_overlay_edit {
            let apply = |ov: &mut ImageOverlay, edit: &BatchOverlayEdit| match *edit {
                BatchOverlayEdit::Move(_, nx, ny) => {
                    ov.pos_x = nx;
                    ov.pos_y = ny;
                }
                BatchOverlayEdit::Resize(_, sc) => {
                    ov.scale = sc;
                }
                BatchOverlayEdit::Rotate(_, deg) => {
                    ov.rotation_deg = deg;
                }
            };
            let target_id = match edit {
                BatchOverlayEdit::Move(id, _, _)
                | BatchOverlayEdit::Resize(id, _)
                | BatchOverlayEdit::Rotate(id, _) => id,
            };
            if self.batch_edit_per_item {
                if let Some((_, ovs)) = &mut self.batch_items[item_idx].custom_overlays {
                    if let Some(ov) = ovs.iter_mut().find(|o| o.id == target_id) {
                        apply(ov, &edit);
                    }
                }
            } else if let Some(ov) = self.overlays.iter_mut().find(|o| o.id == target_id) {
                apply(ov, &edit);
            }
        }
        if let Some((nx, ny)) = next_free_text_pos {
            let apply_ft = |cap: &mut CaptionConfig, sel_id: u64, nx: f32, ny: f32| {
                if sel_id == 0 {
                    cap.pos_x = nx;
                    cap.pos_y = ny;
                } else if let Some(it) = cap.extra_free_texts.iter_mut().find(|i| i.id == sel_id) {
                    it.pos_x = nx;
                    it.pos_y = ny;
                } else {
                    cap.pos_x = nx;
                    cap.pos_y = ny;
                }
            };
            let sel_id = self.selected_free_text_id;
            if self.batch_edit_per_item {
                if let Some(cap) = &mut self.batch_items[item_idx].custom_caption {
                    apply_ft(cap, sel_id, nx, ny);
                }
            } else {
                apply_ft(&mut self.caption, sel_id, nx, ny);
            }
        }
    }

    pub(in crate::app) fn render_batch_inspector_panel(&mut self, ctx: &egui::Context) {
        let Some(sel_id) = self.batch_inspected_id else {
            return;
        };
        if self.batch_items.is_empty() {
            return;
        }
        let Some(item_idx) = self.batch_items.iter().position(|i| i.id == sel_id) else {
            return;
        };
        let item = self.batch_items[item_idx].clone();
        let running = self.is_batch_running();
        let root_path_buf = crate::loader::normalize_local_path(self.batch_root_input.trim());
        let out_dir_buf = if self.batch_output_mode == BatchOutputMode::SingleFolder {
            let trimmed = self.batch_output_dir_input.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(crate::loader::normalize_local_path(trimmed))
            }
        } else {
            None
        };
        let path_cfg_opt = if !self.batch_root_input.trim().is_empty()
            && (self.batch_output_mode == BatchOutputMode::NextToSource || out_dir_buf.is_some())
        {
            Some(BatchOutputPathConfig {
                root_dir: root_path_buf.as_path(),
                output_mode: self.batch_output_mode,
                output_dir: out_dir_buf.as_deref(),
                mirror_subdirs: self.batch_mirror_subdirs,
                overwrite_existing: self.batch_overwrite,
                name_template: &self.batch_name_template,
                format: self.anim_format,
            })
        } else {
            None
        };

        let mut open_frame_manager_for: Option<u64> = None;
        let mut clicked_lightbox: Option<BatchLightboxState> = None;
        let mut custom_name_buf = item.custom_output_name.clone();
        let mut custom_name_changed = false;
        let mut jump_edit_tab: Option<SideTab> = None;

        egui::TopBottomPanel::bottom("batch_inspector_panel")
            .resizable(true)
            .default_height(228.0)
            .min_height(162.0)
            .max_height(400.0)
            .frame(
                Frame::new()
                    .fill(theme::bg_void())
                    .inner_margin(Margin {
                        left: 14,
                        right: 10,
                        top: 0,
                        bottom: 12,
                    }),
            )
            .show(ctx, |ui| {
                let panel_resp = theme::deck_frame()
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ScrollArea::vertical()
                            .id_salt("batch_inspector_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                // Header row
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(theme::section_heading("DETECTION PREVIEW"));
                                    ui.label(
                                        RichText::new(&item.rel_path)
                                            .monospace()
                                            .strong()
                                            .size(11.5)
                                            .color(theme::text_primary()),
                                    );

                                    if let Some((active, total)) = item.sequence_frame_counts() {
                                        let btn_lbl = if active < total {
                                            format!("All Frames ({active}/{total})...")
                                        } else {
                                            format!("All Frames ({total})...")
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(btn_lbl)
                                                        .strong()
                                                        .size(11.0)
                                                        .color(Color32::WHITE),
                                                )
                                                .fill(theme::cyan_fill())
                                                .stroke(Stroke::new(1.0_f32, theme::cyan())),
                                            )
                                            .on_hover_text(
                                                "View every frame in this sequence and choose frames to exclude",
                                            )
                                            .clicked()
                                        {
                                            open_frame_manager_for = Some(item.id);
                                        }
                                    }

                                    // Quick per-item Text & Images edit buttons
                                    ui.add_enabled_ui(!running, |ui| {
                                        let txt_lbl = if item.has_custom_caption() {
                                            "Edit Text*"
                                        } else {
                                            "Edit Text"
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(txt_lbl).size(10.5).color(
                                                        if item.has_custom_caption() {
                                                            theme::emerald_bright()
                                                        } else {
                                                            theme::text_primary()
                                                        },
                                                    ),
                                                )
                                                .small(),
                                            )
                                            .on_hover_text(
                                                "Customize text caption specifically for this item",
                                            )
                                            .clicked()
                                        {
                                            jump_edit_tab = Some(SideTab::Text);
                                        }

                                        let img_lbl = if item.has_custom_overlays() {
                                            "Edit Images*"
                                        } else {
                                            "Edit Images"
                                        };
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(img_lbl).size(10.5).color(
                                                        if item.has_custom_overlays() {
                                                            theme::emerald_bright()
                                                        } else {
                                                            theme::text_primary()
                                                        },
                                                    ),
                                                )
                                                .small(),
                                            )
                                            .on_hover_text(
                                                "Customize image overlays specifically for this item",
                                            )
                                            .clicked()
                                        {
                                            jump_edit_tab = Some(SideTab::Images);
                                        }
                                    });
                                });

                                // Per-item custom output filename row
                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("Output name:")
                                            .size(11.0)
                                            .color(theme::text_secondary()),
                                    );
                                    let default_hint = item.default_stem();
                                    let ext = self.anim_format.extension();
                                    ui.add_enabled_ui(!running, |ui| {
                                        let resp = ui
                                            .add(
                                                egui::TextEdit::singleline(&mut custom_name_buf)
                                                    .desired_width(170.0)
                                                    .font(egui::TextStyle::Monospace)
                                                    .hint_text(&default_hint),
                                            )
                                            .on_hover_text(
                                                "Type a custom output filename for this item (leave blank to use default / name pattern)",
                                            );
                                        if resp.changed() {
                                            custom_name_changed = true;
                                        }
                                        ui.label(
                                            RichText::new(format!(".{ext}"))
                                                .monospace()
                                                .size(11.0)
                                                .color(theme::text_muted()),
                                        );
                                        if !custom_name_buf.is_empty()
                                            && ui
                                                .small_button("×")
                                                .on_hover_text("Reset to automatic filename")
                                                .clicked()
                                        {
                                            custom_name_buf.clear();
                                            custom_name_changed = true;
                                        }
                                    });

                                    if let Some(cfg) = &path_cfg_opt {
                                        let mut preview_item = item.clone();
                                        preview_item.custom_output_name = custom_name_buf.clone();
                                        if let Ok(out_p) = preview_output_path(
                                            &preview_item,
                                            cfg,
                                            Some(item_idx),
                                        ) {
                                            let out_name = out_p
                                                .file_name()
                                                .map(|n| n.to_string_lossy().into_owned())
                                                .unwrap_or_else(|| out_p.display().to_string());
                                            ui.label(
                                                RichText::new(format!("→ {out_name}"))
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(theme::emerald_bright()),
                                            )
                                            .on_hover_text(out_p.display().to_string());
                                        }
                                    }
                                });

                                ui.add_space(4.0);

                                let preview_ready = self
                                    .batch_preview_data
                                    .as_ref()
                                    .filter(|p| p.item_id == sel_id);
                                let loading_preview =
                                    self.batch_preview_rx.is_some() && preview_ready.is_none();

                                // Metadata summary line (wrapped cleanly so nothing gets cut off)
                                match &item.kind {
                                    BatchItemKind::ImageSequence {
                                        dir,
                                        frames,
                                        excluded,
                                        width,
                                        height,
                                        ..
                                    } => {
                                        let total = frames.len();
                                        let active = total.saturating_sub(
                                            excluded.iter().filter(|&&i| i < total).count(),
                                        );
                                        let speed = self.parsed_speed().unwrap_or(1.0);
                                        let eff_fps = (self.anim_advanced.fps * speed)
                                            .clamp(1.0, self.anim_format.max_fps());
                                        let est_dur = active as f64 / eff_fps;
                                        let pp_note = if self.anim_advanced.ping_pong {
                                            format!(" ({:.2}s ping-pong)", est_dur * 2.0)
                                        } else {
                                            String::new()
                                        };
                                        let frame_text = if active < total {
                                            format!("{active}/{total} frames included")
                                        } else {
                                            format!("{total} frames")
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!(
                                                    "Image Sequence  •  {frame_text}  •  {width}×{height}  •  ~{est_dur:.2}s at {eff_fps:.0} fps{pp_note}  •  {}",
                                                    dir.display()
                                                ))
                                                .monospace()
                                                .size(11.0)
                                                .color(theme::text_secondary()),
                                            )
                                            .wrap(),
                                        );
                                    }
                                    BatchItemKind::AnimatedImage {
                                        path,
                                        file_size_bytes,
                                        format_label,
                                    } => {
                                        let meta_line = if let Some(prev) = preview_ready {
                                            let mut parts = vec![prev.format_desc.clone()];
                                            if prev.width > 0 && prev.height > 0 {
                                                parts.push(format!("{}×{}", prev.width, prev.height));
                                            }
                                            if let Some(fc) = prev.frame_count {
                                                parts.push(format!("{fc} frames"));
                                            }
                                            if let Some(dur) = prev.duration_secs {
                                                parts.push(format!("{dur:.2}s"));
                                            }
                                            if let Some(fps) = prev.fps {
                                                parts.push(format!("{fps:.1} fps"));
                                            }
                                            parts.push(format_file_size(*file_size_bytes));
                                            parts.push(path.display().to_string());
                                            parts.join("  •  ")
                                        } else {
                                            format!(
                                                "Animated {format_label}  •  {}  •  {}",
                                                format_file_size(*file_size_bytes),
                                                path.display()
                                            )
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(meta_line)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(theme::text_secondary()),
                                            )
                                            .wrap(),
                                        );
                                    }
                                    BatchItemKind::Video {
                                        path,
                                        file_size_bytes,
                                    } => {
                                        let meta_line = if let Some(prev) = preview_ready {
                                            let mut parts = vec![prev.format_desc.clone()];
                                            if prev.width > 0 && prev.height > 0 {
                                                parts.push(format!("{}×{}", prev.width, prev.height));
                                            }
                                            if let Some(dur) = prev.duration_secs {
                                                parts.push(format_timestamp(dur, false));
                                            }
                                            if let Some(fps) = prev.fps {
                                                parts.push(format!("{fps:.1} fps"));
                                            }
                                            parts.push(format_file_size(*file_size_bytes));
                                            parts.push(path.display().to_string());
                                            parts.join("  •  ")
                                        } else {
                                            format!(
                                                "Video File  •  {}  •  {}",
                                                format_file_size(*file_size_bytes),
                                                path.display()
                                            )
                                        };
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(meta_line)
                                                    .monospace()
                                                    .size(11.0)
                                                    .color(theme::text_secondary()),
                                            )
                                            .wrap(),
                                        );
                                    }
                                }

                                // Transparency trim badge (if transparent borders detected)
                                if let Some(crop) = preview_ready.and_then(|p| p.trim_bounds) {
                                    ui.add_space(3.0);
                                    let (msg, fg) = if self.anim_advanced.trim_transparency {
                                        (
                                            format!(
                                                "Trim transparency active: {}×{} → {}×{} (crop at {}, {})",
                                                crop.src_w, crop.src_h, crop.w, crop.h, crop.x, crop.y
                                            ),
                                            theme::emerald_bright(),
                                        )
                                    } else {
                                        (
                                            format!(
                                                "Transparent border detected: {}×{} → {}×{}  (enable 'Trim transparency' to auto-crop)",
                                                crop.src_w, crop.src_h, crop.w, crop.h
                                            ),
                                            theme::cyan_bright(),
                                        )
                                    };
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(msg).monospace().size(10.5).color(fg),
                                        )
                                        .wrap(),
                                    );
                                }

                                if let BatchItemStatus::Failed(err) = &item.status {
                                    ui.add_space(3.0);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(format!("Export Error: {err}"))
                                                .size(11.0)
                                                .color(theme::crimson_text()),
                                        )
                                        .wrap(),
                                    );
                                }

                                ui.add_space(6.0);

                                // Preview frames strip (Videos, Animated Images, AND Image Sequences!)
                                if loading_preview {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label(
                                            RichText::new("Loading preview frames...")
                                                .size(11.5)
                                                .color(theme::text_secondary()),
                                        );
                                    });
                                } else if let Some(prev) = preview_ready {
                                    if let Some(err) = &prev.error {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("Preview unavailable: {err}"))
                                                    .size(11.0)
                                                    .color(theme::crimson_text()),
                                            )
                                            .wrap(),
                                        );
                                    } else if !prev.thumbs.is_empty() {
                                        let show_crop = self.anim_advanced.trim_transparency
                                            .then_some(prev.trim_bounds)
                                            .flatten();
                                        let is_seq = item.is_sequence();

                                        ScrollArea::horizontal()
                                            .id_salt("batch_inspector_thumbs_scroll")
                                            .auto_shrink([false, true])
                                            .show(ui, |ui| {
                                                ui.horizontal(|ui| {
                                                    for (t_idx, thumb) in
                                                        prev.thumbs.iter().enumerate()
                                                    {
                                                        let tsz = thumb.texture.size_vec2();
                                                        let scale = (132.0 / tsz.x.max(1.0))
                                                            .min(82.0 / tsz.y.max(1.0))
                                                            .min(1.0);
                                                        let disp = Vec2::new(
                                                            (tsz.x * scale).max(24.0),
                                                            (tsz.y * scale).max(24.0),
                                                        );

                                                        ui.vertical(|ui| {
                                                            let (rect, resp) = ui.allocate_exact_size(
                                                                disp + Vec2::splat(6.0),
                                                                Sense::click(),
                                                            );
                                                            let painter = ui.painter();
                                                            let border_col = if resp.hovered() {
                                                                theme::cyan_bright()
                                                            } else {
                                                                theme::border_deck()
                                                            };
                                                            painter.rect(
                                                                rect,
                                                                CornerRadius::same(4),
                                                                theme::bg_monitor(),
                                                                Stroke::new(
                                                                    if resp.hovered() { 1.5_f32 } else { 1.0_f32 },
                                                                    border_col,
                                                                ),
                                                                egui::StrokeKind::Inside,
                                                            );
                                                            let img_rect = rect.shrink(3.0);
                                                            paint_transparency_checkerboard(
                                                                painter, img_rect, 6.0,
                                                            );
                                                            painter.image(
                                                                thumb.texture.id(),
                                                                img_rect,
                                                                egui::Rect::from_min_max(
                                                                    egui::pos2(0.0, 0.0),
                                                                    egui::pos2(1.0, 1.0),
                                                                ),
                                                                Color32::WHITE,
                                                            );
                                                            if let Some(crop) = show_crop {
                                                                paint_trim_crop_overlay(
                                                                    painter, img_rect, crop,
                                                                );
                                                            }

                                                            let resp = resp
                                                                .on_hover_cursor(
                                                                    egui::CursorIcon::PointingHand,
                                                                )
                                                                .on_hover_text(
                                                                    "Click to inspect frame larger",
                                                                );
                                                            if resp.clicked() {
                                                                if is_seq {
                                                                    if let Some(fi) =
                                                                        thumb.frame_index
                                                                    {
                                                                        clicked_lightbox = Some(
                                                                            BatchLightboxState::SequenceFrame {
                                                                                item_id: item.id,
                                                                                frame_index: fi,
                                                                                loaded_frame_index: None,
                                                                                texture: None,
                                                                            },
                                                                        );
                                                                    }
                                                                } else {
                                                                    clicked_lightbox = Some(
                                                                        BatchLightboxState::PreviewThumb {
                                                                            item_id: item.id,
                                                                            thumb_index: t_idx,
                                                                        },
                                                                    );
                                                                }
                                                            }

                                                            ui.label(
                                                                RichText::new(format!(
                                                                    "{}  {}",
                                                                    thumb.label, thumb.subtitle
                                                                ))
                                                                .monospace()
                                                                .size(10.0)
                                                                .color(theme::text_secondary()),
                                                            );
                                                        });
                                                        ui.add_space(6.0);
                                                    }

                                                    // Ordered frame summary beside thumbnails for ImageSequence
                                                    if let BatchItemKind::ImageSequence {
                                                        frames,
                                                        excluded,
                                                        ..
                                                    } = &item.kind
                                                    {
                                                        ui.vertical(|ui| {
                                                            ui.label(
                                                                RichText::new(
                                                                    "Detected Frame Order (click any preview or 'All Frames'):",
                                                                )
                                                                .strong()
                                                                .size(11.0)
                                                                .color(theme::cyan()),
                                                            );
                                                            let names: Vec<String> = frames
                                                                .iter()
                                                                .enumerate()
                                                                .map(|(i, p)| {
                                                                    let n = p
                                                                        .file_name()
                                                                        .map(|s| {
                                                                            s.to_string_lossy()
                                                                                .into_owned()
                                                                        })
                                                                        .unwrap_or_default();
                                                                    if excluded.contains(&i) {
                                                                        format!("#{}: [EXCL] {n}", i + 1)
                                                                    } else {
                                                                        format!("#{}: {n}", i + 1)
                                                                    }
                                                                })
                                                                .collect();
                                                            let shown = if names.len() <= 6 {
                                                                names.join("   ")
                                                            } else {
                                                                format!(
                                                                    "{}   ...   {}",
                                                                    names[..3].join("   "),
                                                                    names[names.len() - 2..]
                                                                        .join("   ")
                                                                )
                                                            };
                                                            ui.label(
                                                                RichText::new(shown)
                                                                    .monospace()
                                                                    .size(10.5)
                                                                    .color(theme::text_primary()),
                                                            );
                                                        });
                                                    }
                                                });
                                            });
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

        if custom_name_changed {
            self.batch_items[item_idx].custom_output_name = custom_name_buf;
        }
        if let Some(tab) = jump_edit_tab {
            self.side_tab = tab;
            self.batch_edit_per_item = true;
            match tab {
                SideTab::Text => {
                    if self.batch_items[item_idx].custom_caption.is_none() {
                        let mut cap = self.caption.clone();
                        if !cap.is_enabled() {
                            cap.switch_mode(CaptionMode::AboveContent);
                        }
                        self.batch_items[item_idx].custom_caption = Some(cap);
                        self.batch_caption_preview_key = None;
                    }
                }
                SideTab::Images => {
                    if self.batch_items[item_idx].custom_overlays.is_none() {
                        let cloned =
                            self.clone_overlays_with_fresh_ids(&self.overlays.clone(), ctx);
                        self.batch_selected_overlay_id = cloned.last().map(|o| o.id);
                        self.batch_items[item_idx].custom_overlays = Some((true, cloned));
                    }
                }
                SideTab::Export | SideTab::Effects => {}
            }
        }
        if let Some(id) = open_frame_manager_for {
            self.open_sequence_frame_manager(id, ctx);
        }
        if let Some(lb) = clicked_lightbox {
            self.batch_lightbox = Some(lb);
        }
    }

    pub(in crate::app) fn render_batch_workspace(&mut self, ctx: &egui::Context) {
        let has_inspector = self.batch_inspected_id.is_some() && !self.batch_items.is_empty();
        let mut open_frame_manager_for: Option<u64> = None;

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::bg_void())
                    .inner_margin(Margin {
                        left: 14,
                        right: 10,
                        top: 0,
                        bottom: if has_inspector { 8 } else { 12 },
                    }),
            )
            .show(ctx, |ui| {
                let outer_resp = theme::deck_frame()
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        let running = self.is_batch_running();

                        // Top filter + bulk selection toolbar
                        let mut bulk_action: Option<u8> = None;
                        ui.horizontal_wrapped(|ui| {
                            for f in BatchFilter::ALL {
                                ui.selectable_value(&mut self.batch_filter, f, f.label());
                            }

                            ui.separator();

                            ui.add_enabled_ui(!running && !self.batch_items.is_empty(), |ui| {
                                if ui.small_button("All").clicked() {
                                    bulk_action = Some(1);
                                }
                                if ui.small_button("None").clicked() {
                                    bulk_action = Some(2);
                                }
                                if ui
                                    .small_button("Videos")
                                    .on_hover_text("Select only visible videos")
                                    .clicked()
                                {
                                    bulk_action = Some(3);
                                }
                                if ui
                                    .small_button("Animated")
                                    .on_hover_text("Select only visible GIF / WebP / APNG / AVIF files")
                                    .clicked()
                                {
                                    bulk_action = Some(4);
                                }
                                if ui
                                    .small_button("Sequences")
                                    .on_hover_text("Select only visible image sequence folders")
                                    .clicked()
                                {
                                    bulk_action = Some(5);
                                }
                            });

                            ui.separator();
                            ui.add(
                                egui::TextEdit::singleline(&mut self.batch_search)
                                    .desired_width(150.0)
                                    .hint_text("Filter path..."),
                            );
                        });

                        ui.add_space(6.0);

                        let q = self.batch_search.trim().to_ascii_lowercase();
                        let visible_indices: Vec<usize> = self
                            .batch_items
                            .iter()
                            .enumerate()
                            .filter(|(_, item)| {
                                item.matches_filter(self.batch_filter)
                                    && (q.is_empty()
                                        || item.rel_path.to_ascii_lowercase().contains(&q)
                                        || item.display_name.to_ascii_lowercase().contains(&q))
                            })
                            .map(|(idx, _)| idx)
                            .collect();

                        if let Some(action) = bulk_action {
                            for &i in &visible_indices {
                                match action {
                                    1 => self.batch_items[i].selected = true,
                                    2 => self.batch_items[i].selected = false,
                                    3 => self.batch_items[i].selected = self.batch_items[i].is_video(),
                                    4 => {
                                        self.batch_items[i].selected =
                                            self.batch_items[i].is_animated_image()
                                    }
                                    5 => {
                                        self.batch_items[i].selected =
                                            self.batch_items[i].is_sequence()
                                    }
                                    _ => {}
                                }
                            }
                        }

                        let selected_vis = visible_indices
                            .iter()
                            .filter(|&&i| self.batch_items[i].selected)
                            .count();
                        let total_vids = self.batch_items.iter().filter(|i| i.is_video()).count();
                        let total_anims = self
                            .batch_items
                            .iter()
                            .filter(|i| i.is_animated_image())
                            .count();
                        let total_seqs =
                            self.batch_items.iter().filter(|i| i.is_sequence()).count();

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Detected: {total_vids} video(s)  •  {total_anims} animated image(s)  •  {total_seqs} image sequence(s)"
                                ))
                                .size(11.5)
                                .color(theme::text_secondary()),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "Selected: {selected_vis} / {} shown",
                                        visible_indices.len()
                                    ))
                                    .monospace()
                                    .size(11.5)
                                    .color(theme::cyan_bright()),
                                );
                            });
                        });

                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(6.0);

                        if self.batch_items.is_empty() {
                            let sz = ui.available_size().max(Vec2::new(160.0, 220.0));
                            let (avail, _) = ui.allocate_exact_size(sz, Sense::hover());
                            theme::paint_empty_workspace_hud(
                                ui.painter(),
                                avail,
                                "BATCH EDITOR",
                                "Pick a root folder above (or drag and drop a folder) to scan all subdirectories.",
                                "Finds videos, animated images (GIF/WebP/APNG/AVIF), and image sequence folders (e.g. dir_a: 1–6.png).",
                                true,
                            );
                            return;
                        }

                        let root_path_buf =
                            crate::loader::normalize_local_path(self.batch_root_input.trim());
                        let out_dir_buf = if self.batch_output_mode == BatchOutputMode::SingleFolder
                        {
                            let trimmed = self.batch_output_dir_input.trim();
                            if trimmed.is_empty() {
                                None
                            } else {
                                Some(crate::loader::normalize_local_path(trimmed))
                            }
                        } else {
                            None
                        };
                        let path_cfg_opt = if !self.batch_root_input.trim().is_empty()
                            && (self.batch_output_mode == BatchOutputMode::NextToSource
                                || out_dir_buf.is_some())
                        {
                            Some(BatchOutputPathConfig {
                                root_dir: root_path_buf.as_path(),
                                output_mode: self.batch_output_mode,
                                output_dir: out_dir_buf.as_deref(),
                                mirror_subdirs: self.batch_mirror_subdirs,
                                overwrite_existing: self.batch_overwrite,
                                name_template: &self.batch_name_template,
                                format: self.anim_format,
                            })
                        } else {
                            None
                        };

                        // Fill 100% of remaining vertical space in CentralPanel (inspector sits cleanly below!)
                        ScrollArea::vertical()
                            .id_salt("batch_items_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for (vis_order, &idx) in visible_indices.iter().enumerate() {
                                    let item_id = self.batch_items[idx].id;
                                    let is_inspected = self.batch_inspected_id == Some(item_id);
                                    let is_seq = self.batch_items[idx].is_sequence();
                                    let rel_path = self.batch_items[idx].rel_path.clone();
                                    let detail = self.batch_items[idx].detail_summary();
                                    let status = self.batch_items[idx].status.clone();
                                    let has_custom_txt = self.batch_items[idx].has_custom_caption();
                                    let custom_img_count = self.batch_items[idx]
                                        .custom_overlays
                                        .as_ref()
                                        .map(|(en, ovs)| {
                                            if *en {
                                                ovs.iter().filter(|o| o.enabled).count()
                                            } else {
                                                0
                                            }
                                        });
                                    let has_custom_name =
                                        !self.batch_items[idx].custom_output_name.trim().is_empty();
                                    let resolved_out_name = path_cfg_opt
                                        .as_ref()
                                        .and_then(|cfg| {
                                            preview_output_path(
                                                &self.batch_items[idx],
                                                cfg,
                                                Some(vis_order),
                                            )
                                            .ok()
                                        })
                                        .and_then(|p| {
                                            p.file_name()
                                                .map(|n| n.to_string_lossy().into_owned())
                                        });
                                    let seq_counts = self.batch_items[idx].sequence_frame_counts();
                                    let anim_fmt_label = match &self.batch_items[idx].kind {
                                        BatchItemKind::AnimatedImage { format_label, .. } => {
                                            Some(format_label.clone())
                                        }
                                        _ => None,
                                    };

                                    let row_fill = if is_inspected {
                                        theme::cyan_dim_bg()
                                    } else {
                                        theme::bg_well()
                                    };
                                    let row_stroke = if is_inspected {
                                        theme::cyan()
                                    } else {
                                        theme::border_well()
                                    };

                                    Frame::new()
                                        .fill(row_fill)
                                        .stroke(Stroke::new(1.0_f32, row_stroke))
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(Margin::symmetric(8, 5))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                let cb_resp = ui.add_enabled(
                                                    !running,
                                                    egui::Checkbox::without_text(
                                                        &mut self.batch_items[idx].selected,
                                                    ),
                                                );
                                                if cb_resp.clicked() {
                                                    let new_val = self.batch_items[idx].selected;
                                                    let shift = ctx.input(|i| i.modifiers.shift);
                                                    if shift {
                                                        if let Some(prev_idx) = self.batch_last_toggle_idx {
                                                            if let Some(prev_vis) = visible_indices.iter().position(|&i| i == prev_idx) {
                                                                let a = prev_vis.min(vis_order);
                                                                let b = prev_vis.max(vis_order);
                                                                for &j in &visible_indices[a..=b] {
                                                                    self.batch_items[j].selected = new_val;
                                                                }
                                                            }
                                                        }
                                                    }
                                                    self.batch_last_toggle_idx = Some(idx);
                                                }

                                                // Kind badge: VIDEO vs GIF/WEBP/APNG/AVIF vs SEQ (N)
                                                let (badge_text, badge_bg, badge_border, badge_fg) =
                                                    if let Some((active, total)) = seq_counts {
                                                        if active < total {
                                                            (
                                                                format!("SEQ ({active}/{total})"),
                                                                Color32::from_rgba_unmultiplied(
                                                                    255, 180, 40, 34,
                                                                ),
                                                                theme::amber(),
                                                                theme::amber(),
                                                            )
                                                        } else {
                                                            (
                                                                format!("SEQ ({total})"),
                                                                theme::emerald_fill(),
                                                                theme::emerald(),
                                                                theme::emerald_bright(),
                                                            )
                                                        }
                                                    } else if let Some(fmt_lbl) = anim_fmt_label {
                                                        (
                                                            fmt_lbl,
                                                            theme::cyan_dim_bg(),
                                                            theme::cyan(),
                                                            theme::cyan_bright(),
                                                        )
                                                    } else {
                                                        (
                                                            "VIDEO".to_string(),
                                                            theme::violet_dim_bg(),
                                                            theme::violet(),
                                                            theme::text_primary(),
                                                        )
                                                    };

                                                let badge_resp = Frame::new()
                                                    .fill(badge_bg)
                                                    .stroke(Stroke::new(1.0_f32, badge_border))
                                                    .corner_radius(CornerRadius::same(3))
                                                    .inner_margin(Margin::symmetric(6, 1))
                                                    .show(ui, |ui| {
                                                        ui.label(
                                                            RichText::new(badge_text)
                                                                .monospace()
                                                                .strong()
                                                                .size(10.5)
                                                                .color(badge_fg),
                                                        );
                                                    })
                                                    .response
                                                    .interact(Sense::click());
                                                if is_seq {
                                                    let badge_resp = badge_resp
                                                        .on_hover_cursor(
                                                            egui::CursorIcon::PointingHand,
                                                        )
                                                        .on_hover_text(
                                                            "Click to view all frames & exclude unwanted ones",
                                                        );
                                                    if badge_resp.clicked() {
                                                        open_frame_manager_for = Some(item_id);
                                                    }
                                                }

                                                // Clickable path: single click inspects, double-click opens Sequence Frame Manager
                                                let shown_rel_path = truncate_middle(&rel_path, 48);
                                                let path_resp = ui.selectable_label(
                                                    is_inspected,
                                                    RichText::new(&shown_rel_path)
                                                        .strong()
                                                        .size(12.5)
                                                        .color(theme::text_primary()),
                                                );
                                                if is_seq {
                                                    path_resp.clone().on_hover_text(
                                                        "Click to preview • Double-click (or click Frames) to view all frames & choose exclusions",
                                                    );
                                                }
                                                if path_resp.double_clicked() && is_seq {
                                                    open_frame_manager_for = Some(item_id);
                                                } else if path_resp.clicked() {
                                                    self.batch_inspected_id = Some(item_id);
                                                }

                                                ui.label(
                                                    RichText::new(&detail)
                                                        .monospace()
                                                        .size(11.0)
                                                        .color(if is_seq {
                                                            theme::cyan_bright()
                                                        } else {
                                                            theme::text_secondary()
                                                        }),
                                                );

                                                if let Some(out_name) = &resolved_out_name {
                                                    if has_custom_name
                                                        || !self
                                                            .batch_name_template
                                                            .trim()
                                                            .is_empty()
                                                    {
                                                        ui.label(
                                                            RichText::new(format!("→ {out_name}"))
                                                                .monospace()
                                                                .size(10.5)
                                                                .color(if has_custom_name {
                                                                    theme::emerald_bright()
                                                                } else {
                                                                    theme::text_secondary()
                                                                }),
                                                        );
                                                    }
                                                }

                                                if has_custom_txt {
                                                    Frame::new()
                                                        .fill(theme::cyan_dim_bg())
                                                        .stroke(Stroke::new(1.0_f32, theme::cyan()))
                                                        .corner_radius(CornerRadius::same(3))
                                                        .inner_margin(Margin::symmetric(4, 1))
                                                        .show(ui, |ui| {
                                                            ui.label(
                                                                RichText::new("TXT")
                                                                    .monospace()
                                                                    .strong()
                                                                    .size(9.5)
                                                                    .color(theme::cyan_bright()),
                                                            );
                                                        });
                                                }
                                                if let Some(cnt) = custom_img_count {
                                                    Frame::new()
                                                        .fill(theme::emerald_fill())
                                                        .stroke(Stroke::new(
                                                            1.0_f32,
                                                            theme::emerald(),
                                                        ))
                                                        .corner_radius(CornerRadius::same(3))
                                                        .inner_margin(Margin::symmetric(4, 1))
                                                        .show(ui, |ui| {
                                                            ui.label(
                                                                RichText::new(format!("IMG ({cnt})"))
                                                                    .monospace()
                                                                    .strong()
                                                                    .size(9.5)
                                                                    .color(theme::emerald_bright()),
                                                            );
                                                        });
                                                }

                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        match &status {
                                                            BatchItemStatus::Idle => {}
                                                            BatchItemStatus::Queued => {
                                                                ui.label(
                                                                    RichText::new("Queued")
                                                                        .monospace()
                                                                        .size(11.0)
                                                                        .color(theme::text_muted()),
                                                                );
                                                            }
                                                            BatchItemStatus::Running {
                                                                progress,
                                                                ..
                                                            } => {
                                                                ui.label(
                                                                    RichText::new(format!(
                                                                        "{:.0}%",
                                                                        progress * 100.0
                                                                    ))
                                                                    .monospace()
                                                                    .strong()
                                                                    .size(11.0)
                                                                    .color(theme::amber()),
                                                                );
                                                                ui.spinner();
                                                            }
                                                            BatchItemStatus::Done {
                                                                output_path,
                                                                size_bytes,
                                                            } => {
                                                                ui.label(
                                                                    RichText::new(format!(
                                                                        "✓ {}",
                                                                        format_file_size(
                                                                            *size_bytes
                                                                        )
                                                                    ))
                                                                    .monospace()
                                                                    .strong()
                                                                    .size(11.0)
                                                                    .color(theme::emerald()),
                                                                )
                                                                .on_hover_text(
                                                                    output_path
                                                                        .display()
                                                                        .to_string(),
                                                                );
                                                            }
                                                            BatchItemStatus::Failed(err) => {
                                                                ui.label(
                                                                    RichText::new("✗ Failed")
                                                                        .strong()
                                                                        .size(11.0)
                                                                        .color(theme::crimson()),
                                                                )
                                                                .on_hover_text(err);
                                                            }
                                                            BatchItemStatus::Cancelled => {
                                                                ui.label(
                                                                    RichText::new("Cancelled")
                                                                        .size(11.0)
                                                                        .color(theme::text_muted()),
                                                                );
                                                            }
                                                        }

                                                        if is_seq {
                                                            if ui
                                                                .add_enabled(
                                                                    !running,
                                                                    egui::Button::new(
                                                                        RichText::new("Frames...")
                                                                            .size(10.5)
                                                                            .color(
                                                                                theme::cyan_bright(),
                                                                            ),
                                                                    )
                                                                    .small(),
                                                                )
                                                                .on_hover_text(
                                                                    "View all frames in this sequence and exclude any unwanted ones",
                                                                )
                                                                .clicked()
                                                            {
                                                                open_frame_manager_for =
                                                                    Some(item_id);
                                                            }
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    ui.add_space(3.0);
                                }
                            });
                    });
                theme::paint_top_glow_line(
                    ui.painter(),
                    outer_resp.response.rect,
                    theme::cyan(),
                    theme::violet(),
                );
            });

        if let Some(id) = open_frame_manager_for {
            self.open_sequence_frame_manager(id, ctx);
        }
    }

    pub(in crate::app) fn render_batch_frame_manager(&mut self, ctx: &egui::Context) {
        let Some(item_id) = self.batch_frame_manager_item_id else {
            return;
        };
        let Some(item_idx) = self.batch_items.iter().position(|i| i.id == item_id) else {
            self.close_sequence_frame_manager();
            return;
        };

        let (title, total_frames, frames_snapshot, excluded_snapshot) =
            match &self.batch_items[item_idx].kind {
                BatchItemKind::ImageSequence {
                    frames, excluded, ..
                } => (
                    self.batch_items[item_idx].rel_path.clone(),
                    frames.len(),
                    frames.clone(),
                    excluded.clone(),
                ),
                _ => {
                    self.close_sequence_frame_manager();
                    return;
                }
            };

        let active_count = total_frames
            .saturating_sub(excluded_snapshot.iter().filter(|&&i| i < total_frames).count());
        let running = self.is_batch_running();
        let show_crop = self
            .anim_advanced
            .trim_transparency
            .then(|| {
                self.batch_preview_data
                    .as_ref()
                    .filter(|p| p.item_id == item_id)
                    .and_then(|p| p.trim_bounds)
            })
            .flatten();

        let screen = ctx.screen_rect();
        let default_size = Vec2::new(
            (screen.width() * 0.82).clamp(520.0, 1180.0),
            (screen.height() * 0.78).clamp(380.0, 780.0),
        );

        let mut open = true;
        let mut exclusions_changed = false;
        let mut toggle_indices: Vec<usize> = Vec::new();
        let mut bulk_action: Option<u8> = None; // 1=all, 2=none, 3=invert, 4=every 2nd
        let mut open_lightbox_frame: Option<usize> = None;

        egui::Window::new(format!("Sequence Frames — {title}"))
            .id(Id::new("batch_sequence_frame_manager"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(default_size)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(theme::deck_frame().inner_margin(Margin::same(12)))
            .show(ctx, |ui| {
                // Toolbar
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Included: {active_count} / {total_frames} frames"
                        ))
                        .monospace()
                        .strong()
                        .size(12.0)
                        .color(if active_count == 0 {
                            theme::crimson()
                        } else if active_count < total_frames {
                            theme::amber()
                        } else {
                            theme::emerald_bright()
                        }),
                    );

                    ui.separator();

                    ui.add_enabled_ui(!running, |ui| {
                        if ui.small_button("Include All").clicked() {
                            bulk_action = Some(1);
                        }
                        if ui.small_button("Exclude All").clicked() {
                            bulk_action = Some(2);
                        }
                        if ui.small_button("Invert").clicked() {
                            bulk_action = Some(3);
                        }
                        if ui
                            .small_button("Keep Every 2nd")
                            .on_hover_text("Keep odd-numbered frames (#1, #3, #5...) and exclude even ones")
                            .clicked()
                        {
                            bulk_action = Some(4);
                        }
                    });

                    ui.separator();
                    ui.label(
                        RichText::new("Zoom")
                            .size(11.0)
                            .color(theme::text_secondary()),
                    );
                    ui.add(
                        egui::Slider::new(&mut self.batch_grid_thumb_size, 84.0..=210.0)
                            .show_value(false),
                    );

                    if self.batch_grid_loader.is_some() {
                        ui.spinner();
                        ui.label(
                            RichText::new(format!(
                                "Loading {}/{total_frames}...",
                                self.batch_grid_thumbs.len()
                            ))
                            .size(10.5)
                            .color(theme::text_muted()),
                        );
                    }
                });

                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Click any thumbnail to inspect large • Toggle checkboxes (or right-click a frame) to exclude frames from the exported GIF",
                    )
                    .size(11.0)
                    .color(theme::text_secondary()),
                );
                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                // Responsive scrollable thumbnail grid
                let thumb_dim = self.batch_grid_thumb_size;
                let card_w = thumb_dim + 16.0;
                let cols = ((ui.available_width() / (card_w + 8.0)).floor() as usize).max(1);

                ScrollArea::vertical()
                    .id_salt("batch_frame_manager_grid_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for row_start in (0..total_frames).step_by(cols) {
                            let row_end = (row_start + cols).min(total_frames);
                            ui.horizontal(|ui| {
                                for f_idx in row_start..row_end {
                                    let is_excluded = excluded_snapshot.contains(&f_idx);
                                    let fname = frames_snapshot[f_idx]
                                        .file_name()
                                        .map(|s| s.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| format!("frame_{}", f_idx + 1));

                                    let card_fill = if is_excluded {
                                        Color32::from_rgba_unmultiplied(45, 16, 24, 180)
                                    } else {
                                        theme::bg_well()
                                    };
                                    let card_stroke = if is_excluded {
                                        theme::crimson()
                                    } else {
                                        theme::border_well()
                                    };

                                    Frame::new()
                                        .fill(card_fill)
                                        .stroke(Stroke::new(1.0_f32, card_stroke))
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(Margin::same(6))
                                        .show(ui, |ui| {
                                            ui.set_width(thumb_dim + 4.0);
                                            ui.vertical(|ui| {
                                                // Clickable thumbnail area
                                                let box_size = Vec2::new(thumb_dim, thumb_dim * 0.78);
                                                let (rect, resp) = ui.allocate_exact_size(
                                                    box_size,
                                                    Sense::click(),
                                                );
                                                let painter = ui.painter();
                                                painter.rect_filled(
                                                    rect,
                                                    CornerRadius::same(3),
                                                    theme::bg_monitor(),
                                                );

                                                if let Some(tex) =
                                                    self.batch_grid_thumbs.get(&f_idx)
                                                {
                                                    let tsz = tex.size_vec2();
                                                    let s = (rect.width() / tsz.x.max(1.0))
                                                        .min(rect.height() / tsz.y.max(1.0));
                                                    let draw_sz = tsz * s;
                                                    let img_rect = egui::Rect::from_center_size(
                                                        rect.center(),
                                                        draw_sz,
                                                    );
                                                    paint_transparency_checkerboard(
                                                        painter, img_rect, 6.0,
                                                    );
                                                    let tint = if is_excluded {
                                                        Color32::from_rgba_unmultiplied(
                                                            160, 120, 120, 135,
                                                        )
                                                    } else {
                                                        Color32::WHITE
                                                    };
                                                    painter.image(
                                                        tex.id(),
                                                        img_rect,
                                                        egui::Rect::from_min_max(
                                                            egui::pos2(0.0, 0.0),
                                                            egui::pos2(1.0, 1.0),
                                                        ),
                                                        tint,
                                                    );
                                                    if let Some(crop) = show_crop {
                                                        paint_trim_crop_overlay(
                                                            painter, img_rect, crop,
                                                        );
                                                    }
                                                } else {
                                                    painter.text(
                                                        rect.center(),
                                                        Align2::CENTER_CENTER,
                                                        "...",
                                                        egui::FontId::monospace(12.0),
                                                        theme::text_muted(),
                                                    );
                                                }

                                                if is_excluded {
                                                    painter.rect_filled(
                                                        egui::Rect::from_min_size(
                                                            rect.min + Vec2::new(4.0, 4.0),
                                                            Vec2::new(62.0, 16.0),
                                                        ),
                                                        CornerRadius::same(3),
                                                        Color32::from_rgba_unmultiplied(
                                                            180, 30, 50, 220,
                                                        ),
                                                    );
                                                    painter.text(
                                                        rect.min + Vec2::new(35.0, 12.0),
                                                        Align2::CENTER_CENTER,
                                                        "EXCLUDED",
                                                        egui::FontId::monospace(9.5),
                                                        Color32::WHITE,
                                                    );
                                                } else if resp.hovered() {
                                                    painter.rect_stroke(
                                                        rect,
                                                        CornerRadius::same(3),
                                                        Stroke::new(1.5_f32, theme::cyan_bright()),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                }

                                                let resp = resp
                                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                    .on_hover_text(
                                                        "Left-click: view large • Right-click: toggle include/exclude",
                                                    );
                                                if resp.clicked() {
                                                    open_lightbox_frame = Some(f_idx);
                                                } else if resp.secondary_clicked() && !running {
                                                    toggle_indices.push(f_idx);
                                                }

                                                ui.add_space(4.0);

                                                // Include checkbox + frame number & filename
                                                let mut included = !is_excluded;
                                                ui.horizontal(|ui| {
                                                    let cb = ui.add_enabled(
                                                        !running,
                                                        egui::Checkbox::without_text(&mut included),
                                                    );
                                                    if cb.changed() {
                                                        toggle_indices.push(f_idx);
                                                    }
                                                    let short_name = truncate_middle(&fname, 16);
                                                    let lbl = RichText::new(format!(
                                                        "#{} {short_name}",
                                                        f_idx + 1
                                                    ))
                                                    .monospace()
                                                    .size(10.0)
                                                    .color(if is_excluded {
                                                        theme::text_muted()
                                                    } else {
                                                        theme::text_primary()
                                                    });
                                                    let lbl = if is_excluded {
                                                        lbl.strikethrough()
                                                    } else {
                                                        lbl
                                                    };
                                                    ui.label(lbl).on_hover_text(&fname);
                                                });
                                            });
                                        });
                                    ui.add_space(4.0);
                                }
                            });
                            ui.add_space(4.0);
                        }
                    });
            });

        if !toggle_indices.is_empty() || bulk_action.is_some() {
            if let Some(BatchItemKind::ImageSequence {
                frames, excluded, ..
            }) = self.batch_items.get_mut(item_idx).map(|i| &mut i.kind)
            {
                let total = frames.len();
                match bulk_action {
                    Some(1) => excluded.clear(),
                    Some(2) => {
                        excluded.clear();
                        for i in 0..total {
                            excluded.insert(i);
                        }
                    }
                    Some(3) => {
                        let next: std::collections::BTreeSet<usize> =
                            (0..total).filter(|i| !excluded.contains(i)).collect();
                        *excluded = next;
                    }
                    Some(4) => {
                        excluded.clear();
                        for i in (1..total).step_by(2) {
                            excluded.insert(i);
                        }
                    }
                    _ => {}
                }
                for idx in toggle_indices {
                    if !excluded.remove(&idx) {
                        excluded.insert(idx);
                    }
                }
                exclusions_changed = true;
            }
        }

        if exclusions_changed {
            self.invalidate_batch_preview_if(item_id);
        }

        if let Some(f_idx) = open_lightbox_frame {
            self.batch_lightbox = Some(BatchLightboxState::SequenceFrame {
                item_id,
                frame_index: f_idx,
                loaded_frame_index: None,
                texture: None,
            });
        }

        if !open {
            self.close_sequence_frame_manager();
        }
    }

    pub(in crate::app) fn render_batch_lightbox(&mut self, ctx: &egui::Context) {
        if self.batch_lightbox.is_none() {
            return;
        }

        // Escape closes lightbox
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.batch_lightbox = None;
            return;
        }

        let left_pressed = ctx.input(|i| i.key_pressed(Key::ArrowLeft));
        let right_pressed = ctx.input(|i| i.key_pressed(Key::ArrowRight));
        let space_pressed = ctx.input(|i| i.key_pressed(Key::Space));

        let mut close_lightbox = false;
        let mut toggle_seq_frame: Option<(u64, usize)> = None;
        let mut open_all_frames_for: Option<u64> = None;

        // First, if SequenceFrame needs to load high-res texture for current frame_index, do it now
        if let Some(BatchLightboxState::SequenceFrame {
            item_id,
            frame_index,
            loaded_frame_index,
            texture,
        }) = &mut self.batch_lightbox
        {
            if let Some(item) = self.batch_items.iter().find(|i| i.id == *item_id) {
                if let BatchItemKind::ImageSequence { frames, .. } = &item.kind {
                    if frames.is_empty() {
                        close_lightbox = true;
                    } else {
                        if left_pressed && *frame_index > 0 {
                            *frame_index -= 1;
                        }
                        if right_pressed && *frame_index + 1 < frames.len() {
                            *frame_index += 1;
                        }
                        *frame_index = (*frame_index).min(frames.len() - 1);
                        if *loaded_frame_index != Some(*frame_index) {
                            let path = &frames[*frame_index];
                            if let Ok((w, h, rgba)) = load_frame_thumbnail(path, 960) {
                                let img = ColorImage::from_rgba_unmultiplied([w, h], &rgba);
                                let tex = ctx.load_texture(
                                    format!("batch_lightbox_seq_{item_id}_{frame_index}"),
                                    img,
                                    TextureOptions::LINEAR,
                                );
                                *texture = Some(tex);
                                *loaded_frame_index = Some(*frame_index);
                            }
                        }
                    }
                } else {
                    close_lightbox = true;
                }
            } else {
                close_lightbox = true;
            }
        } else if let Some(BatchLightboxState::PreviewThumb {
            item_id,
            thumb_index,
        }) = &mut self.batch_lightbox
        {
            let count = self
                .batch_preview_data
                .as_ref()
                .filter(|p| p.item_id == *item_id)
                .map(|p| p.thumbs.len())
                .unwrap_or(0);
            if count == 0 {
                close_lightbox = true;
            } else {
                if left_pressed && *thumb_index > 0 {
                    *thumb_index -= 1;
                }
                if right_pressed && *thumb_index + 1 < count {
                    *thumb_index += 1;
                }
                *thumb_index = (*thumb_index).min(count - 1);
            }
        }

        if close_lightbox {
            self.batch_lightbox = None;
            return;
        }

        let screen = ctx.screen_rect();
        let max_img_w = (screen.width() * 0.72).clamp(320.0, 960.0);
        let max_img_h = (screen.height() * 0.64).clamp(240.0, 680.0);

        let mut open = true;
        let running = self.is_batch_running();
        let trim_on = self.anim_advanced.trim_transparency;

        egui::Window::new("Frame Preview")
            .id(Id::new("batch_frame_lightbox"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .order(egui::Order::Foreground)
            .frame(theme::deck_frame().inner_margin(Margin::same(12)))
            .show(ctx, |ui| match &mut self.batch_lightbox {
                Some(BatchLightboxState::PreviewThumb {
                    item_id,
                    thumb_index,
                }) => {
                    let Some(prev) = self
                        .batch_preview_data
                        .as_ref()
                        .filter(|p| p.item_id == *item_id)
                    else {
                        return;
                    };
                    let total = prev.thumbs.len();
                    let cur = (*thumb_index).min(total.saturating_sub(1));
                    let thumb = &prev.thumbs[cur];
                    let show_crop = trim_on.then_some(prev.trim_bounds).flatten();

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}  •  {}  ({} / {})",
                                thumb.label,
                                thumb.subtitle,
                                cur + 1,
                                total
                            ))
                            .monospace()
                            .strong()
                            .size(12.0)
                            .color(theme::cyan_bright()),
                        );
                        if prev.width > 0 && prev.height > 0 {
                            ui.label(
                                RichText::new(format!("{}×{}", prev.width, prev.height))
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::text_secondary()),
                            );
                        }
                        if let Some(crop) = show_crop {
                            ui.label(
                                RichText::new(format!("→ Trim {}×{}", crop.w, crop.h))
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::emerald_bright()),
                            );
                        }
                    });
                    ui.add_space(6.0);

                    let tsz = thumb.texture.size_vec2();
                    let scale = (max_img_w / tsz.x.max(1.0))
                        .min(max_img_h / tsz.y.max(1.0))
                        .min(2.0);
                    let disp = tsz * scale;
                    let (rect, _) = ui.allocate_exact_size(disp, Sense::hover());
                    let painter = ui.painter();
                    paint_transparency_checkerboard(painter, rect, 10.0);
                    painter.image(
                        thumb.texture.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    if let Some(crop) = show_crop {
                        paint_trim_crop_overlay(painter, rect, crop);
                    }
                    painter.rect_stroke(
                        rect,
                        CornerRadius::same(3),
                        Stroke::new(1.0_f32, theme::border_deck()),
                        egui::StrokeKind::Inside,
                    );

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(cur > 0, egui::Button::new("◀ Prev"))
                            .clicked()
                        {
                            *thumb_index = cur - 1;
                        }
                        if ui
                            .add_enabled(cur + 1 < total, egui::Button::new("Next ▶"))
                            .clicked()
                        {
                            *thumb_index = cur + 1;
                        }
                        ui.label(
                            RichText::new("←/→ to navigate  •  Esc to close")
                                .size(10.5)
                                .color(theme::text_muted()),
                        );
                    });
                }
                Some(BatchLightboxState::SequenceFrame {
                    item_id,
                    frame_index,
                    texture,
                    ..
                }) => {
                    let id = *item_id;
                    let Some(item) = self.batch_items.iter().find(|i| i.id == id) else {
                        return;
                    };
                    let BatchItemKind::ImageSequence {
                        frames,
                        excluded,
                        width,
                        height,
                        ..
                    } = &item.kind
                    else {
                        return;
                    };
                    let total = frames.len();
                    let cur = (*frame_index).min(total.saturating_sub(1));
                    let is_excluded = excluded.contains(&cur);
                    let fname = frames[cur]
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let show_crop = trim_on
                        .then(|| {
                            self.batch_preview_data
                                .as_ref()
                                .filter(|p| p.item_id == id)
                                .and_then(|p| p.trim_bounds)
                        })
                        .flatten();

                    if space_pressed && !running {
                        toggle_seq_frame = Some((id, cur));
                    }

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("Frame #{} / {total}  •  {fname}", cur + 1))
                                .monospace()
                                .strong()
                                .size(12.0)
                                .color(theme::cyan_bright()),
                        );
                        if *width > 0 && *height > 0 {
                            ui.label(
                                RichText::new(format!("{width}×{height}"))
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::text_secondary()),
                            );
                        }
                        if let Some(crop) = show_crop {
                            ui.label(
                                RichText::new(format!("→ Trim {}×{}", crop.w, crop.h))
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::emerald_bright()),
                            );
                        }
                    });
                    ui.add_space(6.0);

                    if let Some(tex) = texture.as_ref() {
                        let tsz = tex.size_vec2();
                        let scale = (max_img_w / tsz.x.max(1.0))
                            .min(max_img_h / tsz.y.max(1.0))
                            .min(2.0);
                        let disp = tsz * scale;
                        let (rect, _) = ui.allocate_exact_size(disp, Sense::hover());
                        let painter = ui.painter();
                        paint_transparency_checkerboard(painter, rect, 10.0);
                        let tint = if is_excluded {
                            Color32::from_rgba_unmultiplied(180, 130, 130, 165)
                        } else {
                            Color32::WHITE
                        };
                        painter.image(
                            tex.id(),
                            rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            tint,
                        );
                        if let Some(crop) = show_crop {
                            paint_trim_crop_overlay(painter, rect, crop);
                        }
                        painter.rect_stroke(
                            rect,
                            CornerRadius::same(3),
                            Stroke::new(
                                1.5_f32,
                                if is_excluded {
                                    theme::crimson()
                                } else {
                                    theme::border_deck()
                                },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        if is_excluded {
                            painter.rect_filled(
                                egui::Rect::from_min_size(
                                    rect.min + Vec2::new(8.0, 8.0),
                                    Vec2::new(92.0, 22.0),
                                ),
                                CornerRadius::same(4),
                                Color32::from_rgba_unmultiplied(180, 30, 50, 230),
                            );
                            painter.text(
                                rect.min + Vec2::new(54.0, 19.0),
                                Align2::CENTER_CENTER,
                                "EXCLUDED",
                                egui::FontId::monospace(11.0),
                                Color32::WHITE,
                            );
                        }
                    } else {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Loading frame...");
                        });
                    }

                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(cur > 0, egui::Button::new("◀ Prev"))
                            .clicked()
                        {
                            *frame_index = cur - 1;
                        }
                        if ui
                            .add_enabled(cur + 1 < total, egui::Button::new("Next ▶"))
                            .clicked()
                        {
                            *frame_index = cur + 1;
                        }

                        ui.separator();

                        let mut included = !is_excluded;
                        if ui
                            .add_enabled(
                                !running,
                                egui::Checkbox::new(&mut included, "Include this frame in export"),
                            )
                            .changed()
                        {
                            toggle_seq_frame = Some((id, cur));
                        }

                        if self.batch_frame_manager_item_id != Some(id) {
                            ui.separator();
                            if ui.button("Open All Frames Grid...").clicked() {
                                open_all_frames_for = Some(id);
                            }
                        }

                        ui.label(
                            RichText::new("←/→ step  •  Space toggle  •  Esc close")
                                .size(10.5)
                                .color(theme::text_muted()),
                        );
                    });
                }
                None => {}
            });

        if let Some((id, f_idx)) = toggle_seq_frame {
            if let Some(item) = self.batch_items.iter_mut().find(|i| i.id == id) {
                if let BatchItemKind::ImageSequence { excluded, .. } = &mut item.kind {
                    if !excluded.remove(&f_idx) {
                        excluded.insert(f_idx);
                    }
                }
            }
            self.invalidate_batch_preview_if(id);
        }

        if let Some(id) = open_all_frames_for {
            self.open_sequence_frame_manager(id, ctx);
        }

        if !open {
            self.batch_lightbox = None;
        }
    }
}
