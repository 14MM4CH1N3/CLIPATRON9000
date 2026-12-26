use super::*;

impl ClipatronApp {
    pub(in crate::app) fn tick_combine_preview(&mut self, ctx: &egui::Context) {
        let enabled_items: Vec<&CombineItem> =
            self.combine_items.iter().filter(|i| i.enabled).collect();
        if enabled_items.is_empty() {
            self.combine_preview_tex = None;
            return;
        }

        let speed = self.parsed_speed().unwrap_or(1.0);
        let plan = compute_sync_plan(&self.combine_items, self.combine_sync_mode, speed);
        let any_anim = plan.per_item.iter().any(|p| p.is_animated);

        let preview_fps = self
            .anim_advanced
            .fps
            .clamp(1.0, self.anim_format.max_fps())
            .min(60.0);

        if self.combine_playing && any_anim {
            let now = Instant::now();
            if let Some(prev) = self.combine_last_tick {
                let dt = now.duration_since(prev).as_secs_f64().min(0.25);
                self.combine_play_clock =
                    (self.combine_play_clock + dt).rem_euclid(plan.output_duration_secs.max(0.05));
            }
            self.combine_last_tick = Some(now);
            let interval_ms = (1000.0 / preview_fps).round().max(16.0) as u64;
            ctx.request_repaint_after(std::time::Duration::from_millis(interval_ms));
        } else {
            self.combine_last_tick = None;
        }

        // Compute render key so we only re-composite when the quantized frame or any transform changes
        let quantized_step = (self.combine_play_clock * preview_fps).floor() as u64;
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        mix(quantized_step);
        mix(preview_fps.to_bits());
        mix(self.combine_layout as u64);
        mix(self.combine_layout_opts.grid_columns as u64);
        mix(self.combine_layout_opts.canvas_width as u64);
        mix(self.combine_layout_opts.canvas_height as u64);
        mix(self.combine_gap_px as u64);
        mix(self.combine_transparent_bg as u64);
        mix(u32::from_le_bytes([
            self.combine_bg_color[0],
            self.combine_bg_color[1],
            self.combine_bg_color[2],
            0,
        ]) as u64);
        mix((speed * 100.0) as u64);
        mix(match self.combine_sync_mode {
            LoopSyncMode::MatchLongest => 1,
            LoopSyncMode::MatchShortest => 2,
            LoopSyncMode::SmartMultiple => 3,
            LoopSyncMode::MatchItem(i) => 100 + i as u64,
            LoopSyncMode::Manual => 4,
        });
        for item in &self.combine_items {
            mix(item.id);
            mix(item.enabled as u64);
            mix(item.flip_h as u64);
            mix(item.flip_v as u64);
            mix(item.mirror as u64);
            mix((item.manual_speed * 100.0) as u64);
            mix(item.pos_x.to_bits() as u64);
            mix(item.pos_y.to_bits() as u64);
            mix(item.scale.to_bits() as u64);
            mix(item.rotation_deg.to_bits() as u64);
            mix(item.opacity.to_bits() as u64);
        }

        if self.combine_last_render_key == h && self.combine_preview_tex.is_some() {
            return;
        }
        self.combine_last_render_key = h;

        let mut sampled_refs: Vec<&CombineItem> = Vec::new();
        let mut sampled_frames: Vec<image::RgbaImage> = Vec::new();
        for (idx, item) in self.combine_items.iter().enumerate() {
            if !item.enabled {
                continue;
            }
            let item_t = if plan.per_item[idx].is_animated {
                self.combine_play_clock * plan.per_item[idx].effective_speed
            } else {
                0.0
            };
            if let Some(raw) = item.sample_preview_frame(item_t) {
                let xformed = apply_item_transforms(raw, item.flip_h, item.flip_v, item.mirror);
                sampled_refs.push(item);
                sampled_frames.push(xformed);
            }
        }

        let bg_rgba = if self.combine_transparent_bg {
            [0, 0, 0, 0]
        } else {
            [
                self.combine_bg_color[0],
                self.combine_bg_color[1],
                self.combine_bg_color[2],
                255,
            ]
        };

        if let Some(comp) = composite_combine_frame(
            &sampled_refs,
            &sampled_frames,
            self.combine_layout,
            self.combine_layout_opts,
            self.combine_gap_px,
            bg_rgba,
        ) {
            let w = comp.width() as usize;
            let h = comp.height() as usize;
            let color_img = ColorImage::from_rgba_unmultiplied([w, h], comp.as_raw());
            match &mut self.combine_preview_tex {
                Some(tex) => tex.set(color_img, TextureOptions::LINEAR),
                None => {
                    self.combine_preview_tex = Some(ctx.load_texture(
                        "combine_live_preview",
                        color_img,
                        TextureOptions::LINEAR,
                    ));
                }
            }
        }
    }

    pub(in crate::app) fn render_combine_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("combine_export_panel")
            .resizable(true)
            .default_width(328.0)
            .min_width(292.0)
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
                            let exporting = self.is_exporting();

                            ui.label(theme::section_heading("LAYOUT & LOOP SYNC"));
                            ui.add_space(6.0);

                            ui.add_enabled_ui(!exporting, |ui| {
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Layout"));
                                    egui::ComboBox::from_id_salt("combine_layout_combo")
                                        .width(ui.available_width())
                                        .selected_text(self.combine_layout.label())
                                        .show_ui(ui, |ui| {
                                            for lay in CombineLayout::ALL {
                                                ui.selectable_value(
                                                    &mut self.combine_layout,
                                                    lay,
                                                    lay.label(),
                                                );
                                            }
                                        });
                                });

                                if matches!(
                                    self.combine_layout,
                                    CombineLayout::SideBySide
                                        | CombineLayout::StackedVertical
                                        | CombineLayout::Grid
                                ) {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 20.0], egui::Label::new("Gap"));
                                        ui.spacing_mut().slider_width =
                                            (ui.available_width() - 72.0).max(60.0);
                                        ui.add(
                                            egui::Slider::new(&mut self.combine_gap_px, 0..=40)
                                                .clamping(egui::SliderClamping::Never)
                                                .show_value(false),
                                        );
                                        ui.add(
                                            egui::DragValue::new(&mut self.combine_gap_px)
                                                .range(0..=2000)
                                                .speed(1.0)
                                                .suffix(" px"),
                                        );
                                    });
                                }

                                if self.combine_layout == CombineLayout::Grid {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 20.0], egui::Label::new("Columns"));
                                        ui.add(
                                            egui::DragValue::new(
                                                &mut self.combine_layout_opts.grid_columns,
                                            )
                                            .range(0..=12),
                                        )
                                        .on_hover_text("0 = Auto square grid, or set exact column count");
                                        if self.combine_layout_opts.grid_columns == 0 {
                                            ui.label(
                                                RichText::new("(Auto)")
                                                    .size(10.5)
                                                    .color(theme::text_muted()),
                                            );
                                        }
                                    });
                                }

                                if self.combine_layout == CombineLayout::Freeform {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        ui.add_sized([74.0, 20.0], egui::Label::new("Canvas"));
                                        ui.add(
                                            egui::DragValue::new(
                                                &mut self.combine_layout_opts.canvas_width,
                                            )
                                            .range(64..=4096)
                                            .speed(8)
                                            .suffix("w"),
                                        );
                                        ui.label("×");
                                        ui.add(
                                            egui::DragValue::new(
                                                &mut self.combine_layout_opts.canvas_height,
                                            )
                                            .range(64..=4096)
                                            .speed(8)
                                            .suffix("h"),
                                        );
                                    });
                                    ui.horizontal_wrapped(|ui| {
                                        if let Some(first) = self.combine_items.first() {
                                            if ui
                                                .small_button("Match #1")
                                                .on_hover_text("Match canvas dimensions to Item #1")
                                                .clicked()
                                            {
                                                self.combine_layout_opts.canvas_width =
                                                    first.src_width.clamp(64, 4096);
                                                self.combine_layout_opts.canvas_height =
                                                    first.src_height.clamp(64, 4096);
                                            }
                                        }
                                        for (lbl, cw, ch) in [
                                            ("512²", 512, 512),
                                            ("800×600", 800, 600),
                                            ("1280×720", 1280, 720),
                                            ("1080²", 1080, 1080),
                                        ] {
                                            if ui.small_button(lbl).clicked() {
                                                self.combine_layout_opts.canvas_width = cw;
                                                self.combine_layout_opts.canvas_height = ch;
                                            }
                                        }
                                    });
                                }

                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.checkbox(
                                        &mut self.combine_transparent_bg,
                                        "Transparent background",
                                    );
                                    if !self.combine_transparent_bg {
                                        ui.color_edit_button_srgb(&mut self.combine_bg_color);
                                    }
                                });

                                ui.add_space(6.0);

                                // Loop Sync selector
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Loop Sync"));
                                    egui::ComboBox::from_id_salt("combine_sync_combo")
                                        .width(ui.available_width())
                                        .selected_text(self.combine_sync_mode.label())
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut self.combine_sync_mode,
                                                LoopSyncMode::MatchLongest,
                                                LoopSyncMode::MatchLongest.label(),
                                            );
                                            ui.selectable_value(
                                                &mut self.combine_sync_mode,
                                                LoopSyncMode::MatchShortest,
                                                LoopSyncMode::MatchShortest.label(),
                                            );
                                            ui.selectable_value(
                                                &mut self.combine_sync_mode,
                                                LoopSyncMode::SmartMultiple,
                                                LoopSyncMode::SmartMultiple.label(),
                                            );
                                            for idx in 0..self.combine_items.len() {
                                                if self.combine_items[idx].is_animated {
                                                    let name = truncate_middle(
                                                        &self.combine_items[idx].name,
                                                        14,
                                                    );
                                                    ui.selectable_value(
                                                        &mut self.combine_sync_mode,
                                                        LoopSyncMode::MatchItem(idx),
                                                        format!("Match #{}: {name}", idx + 1),
                                                    );
                                                }
                                            }
                                            ui.selectable_value(
                                                &mut self.combine_sync_mode,
                                                LoopSyncMode::Manual,
                                                LoopSyncMode::Manual.label(),
                                            );
                                        });
                                });

                                // Live loop-sync summary badge
                                if !self.combine_items.is_empty() {
                                    let speed = self.parsed_speed().unwrap_or(1.0);
                                    let plan = compute_sync_plan(
                                        &self.combine_items,
                                        self.combine_sync_mode,
                                        speed,
                                    );
                                    ui.add_space(4.0);
                                    theme::telemetry_badge_frame().show(ui, |ui| {
                                        let mut parts = vec![format!(
                                            "Loop: {:.2}s",
                                            plan.output_duration_secs
                                        )];
                                        for (i, info) in plan.per_item.iter().enumerate() {
                                            if self.combine_items[i].enabled && info.is_animated {
                                                parts.push(format!(
                                                    "#{}: {:.2}× ({}×)",
                                                    i + 1,
                                                    info.effective_speed,
                                                    info.loop_count
                                                ));
                                            }
                                        }
                                        ui.label(
                                            RichText::new(parts.join("  •  "))
                                                .monospace()
                                                .size(10.5)
                                                .color(theme::cyan_bright()),
                                        );
                                    });
                                }
                            });

                            ui.add_space(10.0);
                            ui.separator();
                            ui.add_space(6.0);

                            ui.label(theme::section_heading("OUTPUT SETTINGS"));
                            ui.add_space(6.0);

                            ui.add_enabled_ui(!exporting, |ui| {
                                // Output filename
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Filename"));
                                    let w = (ui.available_width() - 38.0).max(90.0);
                                    ui.add(
                                        egui::TextEdit::singleline(&mut self.combine_output_name)
                                            .desired_width(w)
                                            .font(egui::TextStyle::Monospace)
                                            .hint_text("combined"),
                                    );
                                    ui.label(
                                        RichText::new(format!(".{}", self.anim_format.extension()))
                                            .monospace()
                                            .size(11.0)
                                            .color(theme::text_muted()),
                                    );
                                });

                                ui.add_space(6.0);

                                // Full shared animated export controls (GIF/WebP/AVIF/APNG, Quality, FPS, Loop, Ping-Pong, Trim Transparency, Advanced)
                                self.render_anim_export_controls(ui);

                                ui.add_space(6.0);

                                // Master speed
                                ui.horizontal_wrapped(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Speed"));
                                    let speed_ok = self.parsed_speed().is_some();
                                    let mut edit =
                                        egui::TextEdit::singleline(&mut self.export_speed_input)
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

                                // Resolution preset
                                ui.horizontal(|ui| {
                                    ui.add_sized([74.0, 22.0], egui::Label::new("Resolution"));
                                    egui::ComboBox::from_id_salt("combine_res_combo")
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

                                ui.add_space(8.0);
                                self.render_anim_target_filesize_control(ui);
                            });

                            ui.add_space(12.0);
                            ui.separator();
                            ui.add_space(10.0);

                            // Export progress / action button
                            if let Some(status) = &self.export_status {
                                ui.label(
                                    RichText::new(&status.message)
                                        .strong()
                                        .size(12.0)
                                        .color(theme::cyan_bright()),
                                );
                                ui.add_space(4.0);
                                ui.add(
                                    ProgressBar::new(status.progress)
                                        .fill(theme::cyan())
                                        .desired_width(ui.available_width())
                                        .desired_height(12.0),
                                );
                                ui.add_space(8.0);
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Cancel Export")
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(theme::crimson_fill())
                                        .stroke(Stroke::new(1.0_f32, theme::crimson()))
                                        .min_size(Vec2::new(ui.available_width(), 34.0)),
                                    )
                                    .clicked()
                                {
                                    self.cancel_export();
                                }
                            } else {
                                let enabled_cnt =
                                    self.combine_items.iter().filter(|i| i.enabled).count();
                                let can_export = enabled_cnt > 0
                                    && self.parsed_speed().is_some()
                                    && (!self.export_web_optimize
                                        || self.parsed_target_mb().is_some())
                                    && self.anim_format.is_available(&self.available_encoders)
                                    && self.combine_save_dialog_rx.is_none();

                                let btn_lbl = format!(
                                    "Export Combined {}...",
                                    self.anim_format.short_name()
                                );
                                if ui
                                    .add_enabled(
                                        can_export,
                                        egui::Button::new(
                                            RichText::new(btn_lbl)
                                                .strong()
                                                .size(13.5)
                                                .color(Color32::WHITE),
                                        )
                                        .fill(theme::cyan_fill())
                                        .stroke(Stroke::new(1.2_f32, theme::cyan()))
                                        .min_size(Vec2::new(ui.available_width(), 36.0)),
                                    )
                                    .clicked()
                                {
                                    self.trigger_combine_export(ctx);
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

    pub(in crate::app) fn render_combine_items_panel(&mut self, ctx: &egui::Context) {
        if self.combine_items.is_empty() {
            return;
        }

        let exporting = self.is_exporting();
        let speed = self.parsed_speed().unwrap_or(1.0);
        let plan = compute_sync_plan(&self.combine_items, self.combine_sync_mode, speed);
        let mut move_up: Option<usize> = None;
        let mut move_down: Option<usize> = None;
        let mut remove_idx: Option<usize> = None;
        let len = self.combine_items.len();

        egui::TopBottomPanel::bottom("combine_items_panel")
            .resizable(true)
            .default_height(215.0)
            .min_height(150.0)
            .max_height(360.0)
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
                let resp = theme::deck_frame()
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(theme::section_heading("LAYERS / ITEMS (FLIP, MIRROR & SYNC)"));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(match self.combine_layout {
                                        CombineLayout::SideBySide => "Order: Left → Right",
                                        CombineLayout::StackedVertical => "Order: Top → Bottom",
                                        CombineLayout::Grid => {
                                            "Order: Grid (Left → Right, Top → Bottom)"
                                        }
                                        CombineLayout::Freeform => {
                                            "Order: Bottom → Top (drag layers in preview, Ctrl+wheel to resize)"
                                        }
                                    })
                                    .size(11.0)
                                    .color(theme::text_secondary()),
                                );
                            });
                        });
                        ui.add_space(4.0);

                        ScrollArea::vertical()
                            .id_salt("combine_items_scroll")
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                for idx in 0..len {
                                    let id = self.combine_items[idx].id;
                                    let is_sel = self.combine_selected_id == Some(id);
                                    let sync_info = &plan.per_item[idx];

                                    Frame::new()
                                        .fill(if is_sel {
                                            theme::cyan_dim_bg()
                                        } else {
                                            theme::bg_well()
                                        })
                                        .stroke(Stroke::new(
                                            1.0_f32,
                                            if is_sel {
                                                theme::cyan()
                                            } else {
                                                theme::border_well()
                                            },
                                        ))
                                        .corner_radius(CornerRadius::same(5))
                                        .inner_margin(Margin::symmetric(8, 5))
                                        .show(ui, |ui| {
                                            ui.add_enabled_ui(!exporting, |ui| {
                                                ui.horizontal_wrapped(|ui| {
                                                    ui.checkbox(
                                                        &mut self.combine_items[idx].enabled,
                                                        "",
                                                    );

                                                    // Index badge
                                                    Frame::new()
                                                        .fill(theme::violet_dim_bg())
                                                        .stroke(Stroke::new(1.0_f32, theme::violet()))
                                                        .corner_radius(CornerRadius::same(3))
                                                        .inner_margin(Margin::symmetric(5, 1))
                                                        .show(ui, |ui| {
                                                            ui.label(
                                                                RichText::new(format!("#{}", idx + 1))
                                                                    .monospace()
                                                                    .strong()
                                                                    .size(10.5)
                                                                    .color(theme::cyan_bright()),
                                                            );
                                                        });

                                                    if ui
                                                        .selectable_label(
                                                            is_sel,
                                                            RichText::new(truncate_middle(
                                                                &self.combine_items[idx].name,
                                                                20,
                                                            ))
                                                            .strong()
                                                            .size(12.0),
                                                        )
                                                        .on_hover_text(
                                                            self.combine_items[idx]
                                                                .path
                                                                .display()
                                                                .to_string(),
                                                        )
                                                        .clicked()
                                                    {
                                                        self.combine_selected_id = Some(id);
                                                    }

                                                    // Metadata + live synced speed badge
                                                    let meta = if self.combine_items[idx].is_animated {
                                                        format!(
                                                            "{}×{} • {:.2}s → {:.2}× ({} loop{})",
                                                            self.combine_items[idx].src_width,
                                                            self.combine_items[idx].src_height,
                                                            self.combine_items[idx].duration_secs,
                                                            sync_info.effective_speed,
                                                            sync_info.loop_count,
                                                            if sync_info.loop_count == 1 {
                                                                ""
                                                            } else {
                                                                "s"
                                                            }
                                                        )
                                                    } else {
                                                        format!(
                                                            "{}×{} • Static Image",
                                                            self.combine_items[idx].src_width,
                                                            self.combine_items[idx].src_height,
                                                        )
                                                    };
                                                    ui.label(
                                                        RichText::new(meta)
                                                            .monospace()
                                                            .size(10.5)
                                                            .color(theme::cyan_bright()),
                                                    );

                                                    ui.separator();

                                                    // Flip H / Flip V / Mirror right on the row!
                                                    let fh = &mut self.combine_items[idx].flip_h;
                                                    if ui
                                                        .selectable_label(*fh, "Flip H")
                                                        .on_hover_text("Flip horizontally (left ↔ right)")
                                                        .clicked()
                                                    {
                                                        *fh = !*fh;
                                                    }
                                                    let fv = &mut self.combine_items[idx].flip_v;
                                                    if ui
                                                        .selectable_label(*fv, "Flip V")
                                                        .on_hover_text("Flip vertically (top ↔ bottom)")
                                                        .clicked()
                                                    {
                                                        *fv = !*fv;
                                                    }

                                                    egui::ComboBox::from_id_salt(("combine_mirror", id))
                                                        .width(106.0)
                                                        .selected_text(
                                                            self.combine_items[idx].mirror.label(),
                                                        )
                                                        .show_ui(ui, |ui| {
                                                            for m in MirrorMode::ALL {
                                                                ui.selectable_value(
                                                                    &mut self.combine_items[idx]
                                                                        .mirror,
                                                                    m,
                                                                    m.label(),
                                                                );
                                                            }
                                                        });

                                                    if self.combine_sync_mode == LoopSyncMode::Manual
                                                        && self.combine_items[idx].is_animated
                                                    {
                                                        ui.label("Speed");
                                                        ui.add(
                                                            egui::DragValue::new(
                                                                &mut self.combine_items[idx]
                                                                    .manual_speed,
                                                            )
                                                            .range(0.1..=16.0)
                                                            .speed(0.05)
                                                            .fixed_decimals(2)
                                                            .suffix("×"),
                                                        );
                                                    }

                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            if ui
                                                                .small_button("×")
                                                                .on_hover_text("Remove item")
                                                                .clicked()
                                                            {
                                                                remove_idx = Some(idx);
                                                            }
                                                            if ui
                                                                .add_enabled(
                                                                    idx + 1 < len,
                                                                    egui::Button::new("▼").small(),
                                                                )
                                                                .on_hover_text("Move down / right / forward")
                                                                .clicked()
                                                            {
                                                                move_down = Some(idx);
                                                            }
                                                            if ui
                                                                .add_enabled(
                                                                    idx > 0,
                                                                    egui::Button::new("▲").small(),
                                                                )
                                                                .on_hover_text("Move up / left / back")
                                                                .clicked()
                                                            {
                                                                move_up = Some(idx);
                                                            }
                                                        },
                                                    );
                                                });

                                                // Extra positioning / scale / opacity row in OverlayOnTop / Freeform Canvas layout
                                                if self.combine_layout.supports_free_drag()
                                                    && is_sel
                                                {
                                                    ui.add_space(4.0);
                                                    ui.horizontal_wrapped(|ui| {
                                                        ui.label("Size");
                                                        let mut sc =
                                                            self.combine_items[idx].scale * 100.0;
                                                        if ui
                                                            .add(
                                                                egui::DragValue::new(&mut sc)
                                                                    .range(5.0..=300.0)
                                                                    .speed(1.0)
                                                                    .fixed_decimals(0)
                                                                    .suffix("%"),
                                                            )
                                                            .changed()
                                                        {
                                                            self.combine_items[idx].scale =
                                                                (sc / 100.0).clamp(0.05, 3.0);
                                                        }

                                                        ui.label("Opacity");
                                                        let mut op =
                                                            self.combine_items[idx].opacity * 100.0;
                                                        if ui
                                                            .add(
                                                                egui::DragValue::new(&mut op)
                                                                    .range(0.0..=100.0)
                                                                    .speed(1.0)
                                                                    .fixed_decimals(0)
                                                                    .suffix("%"),
                                                            )
                                                            .changed()
                                                        {
                                                            self.combine_items[idx].opacity =
                                                                (op / 100.0).clamp(0.0, 1.0);
                                                        }

                                                        ui.label("X");
                                                        let mut px =
                                                            self.combine_items[idx].pos_x * 100.0;
                                                        if ui
                                                            .add(
                                                                egui::DragValue::new(&mut px)
                                                                    .range(-25.0..=125.0)
                                                                    .speed(0.5)
                                                                    .fixed_decimals(0)
                                                                    .suffix("%"),
                                                            )
                                                            .changed()
                                                        {
                                                            self.combine_items[idx].pos_x =
                                                                (px / 100.0).clamp(-0.25, 1.25);
                                                        }

                                                        ui.label("Y");
                                                        let mut py =
                                                            self.combine_items[idx].pos_y * 100.0;
                                                        if ui
                                                            .add(
                                                                egui::DragValue::new(&mut py)
                                                                    .range(-25.0..=125.0)
                                                                    .speed(0.5)
                                                                    .fixed_decimals(0)
                                                                    .suffix("%"),
                                                            )
                                                            .changed()
                                                        {
                                                            self.combine_items[idx].pos_y =
                                                                (py / 100.0).clamp(-0.25, 1.25);
                                                        }

                                                        ui.label("Rotate");
                                                        if ui
                                                            .add(
                                                                egui::DragValue::new(
                                                                    &mut self.combine_items[idx]
                                                                        .rotation_deg,
                                                                )
                                                                .range(-360.0..=360.0)
                                                                .speed(1.0)
                                                                .fixed_decimals(0)
                                                                .suffix("°"),
                                                            )
                                                            .changed()
                                                        {
                                                            self.combine_last_render_key = 0;
                                                        }

                                                        if ui.small_button("Center").clicked() {
                                                            self.combine_items[idx].pos_x = 0.5;
                                                            self.combine_items[idx].pos_y = 0.5;
                                                            self.combine_items[idx].rotation_deg =
                                                                0.0;
                                                            self.combine_last_render_key = 0;
                                                        }
                                                        if ui.small_button("Reset 100%").clicked() {
                                                            self.combine_items[idx].scale = 1.0;
                                                            self.combine_items[idx].rotation_deg =
                                                                0.0;
                                                            self.combine_items[idx].opacity = 1.0;
                                                            self.combine_last_render_key = 0;
                                                        }
                                                    });
                                                }
                                            });
                                        });
                                    ui.add_space(3.0);
                                }
                            });
                    });
                theme::paint_top_glow_line(
                    ui.painter(),
                    resp.response.rect,
                    theme::cyan(),
                    theme::violet(),
                );
            });

        if let Some(i) = move_up {
            if i > 0 {
                self.combine_items.swap(i, i - 1);
                if let LoopSyncMode::MatchItem(ref_idx) = self.combine_sync_mode {
                    if ref_idx == i {
                        self.combine_sync_mode = LoopSyncMode::MatchItem(i - 1);
                    } else if ref_idx == i - 1 {
                        self.combine_sync_mode = LoopSyncMode::MatchItem(i);
                    }
                }
                self.combine_last_render_key = 0;
            }
        }
        if let Some(i) = move_down {
            if i + 1 < self.combine_items.len() {
                self.combine_items.swap(i, i + 1);
                if let LoopSyncMode::MatchItem(ref_idx) = self.combine_sync_mode {
                    if ref_idx == i {
                        self.combine_sync_mode = LoopSyncMode::MatchItem(i + 1);
                    } else if ref_idx == i + 1 {
                        self.combine_sync_mode = LoopSyncMode::MatchItem(i);
                    }
                }
                self.combine_last_render_key = 0;
            }
        }
        if let Some(i) = remove_idx {
            let removed = self.combine_items.remove(i);
            if self.combine_selected_id == Some(removed.id) {
                self.combine_selected_id = self.combine_items.last().map(|it| it.id);
            }
            if let LoopSyncMode::MatchItem(ref_idx) = self.combine_sync_mode {
                if ref_idx == i || self.combine_items.is_empty() {
                    self.combine_sync_mode = LoopSyncMode::MatchLongest;
                } else if i < ref_idx {
                    self.combine_sync_mode = LoopSyncMode::MatchItem(ref_idx - 1);
                } else if ref_idx >= self.combine_items.len() {
                    self.combine_sync_mode = LoopSyncMode::MatchLongest;
                }
            }
            self.combine_last_render_key = 0;
        }
    }

    pub(in crate::app) fn render_combine_viewport(&mut self, ctx: &egui::Context) {
        let has_items = !self.combine_items.is_empty();
        let speed = self.parsed_speed().unwrap_or(1.0);
        let plan = compute_sync_plan(&self.combine_items, self.combine_sync_mode, speed);
        let loop_dur = plan.output_duration_secs.max(0.05);

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(theme::bg_void())
                    .inner_margin(Margin {
                        left: 14,
                        right: 10,
                        top: 0,
                        bottom: if has_items { 8 } else { 12 },
                    }),
            )
            .show(ctx, |ui| {
                let outer_resp = theme::deck_frame()
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        if !has_items {
                            let sz = ui.available_size().max(Vec2::new(160.0, 220.0));
                            let (avail, _) = ui.allocate_exact_size(sz, Sense::hover());
                            theme::paint_empty_workspace_hud(
                                ui.painter(),
                                avail,
                                "COMBINE STUDIO",
                                "Click '+ Add Images / GIFs...' above or drag & drop 2+ files here.",
                                "Place Side by Side, Stacked, Grid, or Freeform • Flip / Mirror • Auto-sync loop speeds!",
                                true,
                            );
                            return;
                        }

                        // Reserve compact playback strip at the bottom of the viewport
                        let ctrl_h = 30.0;
                        let canvas_h = (ui.available_height() - ctrl_h - 6.0).max(120.0);
                        let (canvas_area, _) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), canvas_h),
                            Sense::hover(),
                        );
                        theme::paint_monitor_grid(ui.painter(), canvas_area);
                        theme::paint_hud_brackets(
                            ui.painter(),
                            canvas_area,
                            18.0,
                            theme::with_alpha(theme::cyan(), 115),
                        );

                        if let Some(tex) = &self.combine_preview_tex {
                            let tsz = tex.size_vec2();
                            let scale = ((canvas_area.width() - 12.0) / tsz.x.max(1.0))
                                .min((canvas_area.height() - 12.0) / tsz.y.max(1.0))
                                .min(3.0);
                            let disp = tsz * scale;
                            let img_rect = egui::Rect::from_center_size(canvas_area.center(), disp);
                            let painter = ui.painter();
                            paint_transparency_checkerboard(painter, img_rect, 10.0);
                            painter.image(
                                tex.id(),
                                img_rect,
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                ),
                                Color32::WHITE,
                            );
                            painter.rect_stroke(
                                img_rect,
                                CornerRadius::same(2),
                                Stroke::new(1.0_f32, theme::border_deck()),
                                egui::StrokeKind::Inside,
                            );

                            // Interactive Freeform highlight, move, corner-resize, rotate gizmo & off-canvas grab pills
                            if self.combine_layout.supports_free_drag() && !self.is_exporting() {
                                let hover_pos = ctx.input(|i| i.pointer.hover_pos());
                                let ctrl_held =
                                    ctx.input(|i| i.modifiers.ctrl || i.modifiers.command);
                                let shift_held = ctx.input(|i| i.modifiers.shift);

                                let item_screen_rect = |it: &CombineItem| -> egui::Rect {
                                    let (lx, ty, dw, dh) = it.freeform_rect_in_canvas(
                                        img_rect.width(),
                                        img_rect.height(),
                                    );
                                    egui::Rect::from_min_size(
                                        egui::pos2(img_rect.left() + lx, img_rect.top() + ty),
                                        Vec2::new(dw, dh),
                                    )
                                };

                                // Off-canvas edge grab pills so items dragged outside img_rect stay reachable
                                let mut off_pills: Vec<(u64, egui::Rect)> = Vec::new();
                                for (idx, it) in self.combine_items.iter().enumerate() {
                                    if !it.enabled {
                                        continue;
                                    }
                                    let r = item_screen_rect(it);
                                    if !img_rect.contains(r.center()) || !img_rect.intersects(r) {
                                        let lbl = format!(
                                            "↔ #{} {}",
                                            idx + 1,
                                            truncate_middle(&it.name, 10)
                                        );
                                        let pr = paint_offscreen_edge_pill(
                                            painter,
                                            r.center(),
                                            canvas_area.shrink(4.0),
                                            &lbl,
                                            theme::cyan(),
                                        );
                                        off_pills.push((it.id, pr));
                                    }
                                }

                                enum CombineHover {
                                    None,
                                    RotateHandle(u64),
                                    ResizeCorner(u64, Vec2),
                                    Body(u64),
                                }
                                let mut combine_hover = CombineHover::None;
                                if let Some(hp) = hover_pos {
                                    // 1) Selected item's rotate & corner resize handles first
                                    if let Some(sel_id) = self.combine_selected_id {
                                        if let Some(it) = self
                                            .combine_items
                                            .iter()
                                            .find(|i| i.id == sel_id && i.enabled)
                                        {
                                            let r = item_screen_rect(it);
                                            let rot_pos = overlay_rotate_handle_pos(
                                                r,
                                                it.rotation_deg,
                                                22.0,
                                            );
                                            if hp.distance(rot_pos) <= 12.0 {
                                                combine_hover = CombineHover::RotateHandle(it.id);
                                            } else {
                                                for c in
                                                    overlay_rotated_corners(r, it.rotation_deg)
                                                {
                                                    if hp.distance(c) <= 12.0 {
                                                        combine_hover = CombineHover::ResizeCorner(
                                                            it.id,
                                                            c - r.center(),
                                                        );
                                                        break;
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    // 2) Off-canvas edge pills or item bodies front-to-back
                                    if matches!(combine_hover, CombineHover::None) {
                                        if let Some((pid, _)) =
                                            off_pills.iter().rev().find(|(_, pr)| pr.contains(hp))
                                        {
                                            combine_hover = CombineHover::Body(*pid);
                                        } else {
                                            for it in self.combine_items.iter().rev() {
                                                if !it.enabled {
                                                    continue;
                                                }
                                                let r = item_screen_rect(it);
                                                if point_in_rotated_rect(hp, r, it.rotation_deg) {
                                                    combine_hover = CombineHover::Body(it.id);
                                                    break;
                                                }
                                            }
                                        }
                                    }
                                }
                                let hovered_id = match combine_hover {
                                    CombineHover::RotateHandle(id)
                                    | CombineHover::ResizeCorner(id, _)
                                    | CombineHover::Body(id) => Some(id),
                                    CombineHover::None => None,
                                };

                                // Paint crisp highlight & interactive transform gizmo on hovered/selected/grabbed GIF
                                for (idx, it) in self.combine_items.iter().enumerate() {
                                    if !it.enabled {
                                        continue;
                                    }
                                    let is_selected = self.combine_dragging_id == Some(it.id)
                                        || self.combine_selected_id == Some(it.id);
                                    let is_hovered = hovered_id == Some(it.id);
                                    if !is_selected && !is_hovered {
                                        continue;
                                    }
                                    let r = item_screen_rect(it);
                                    let col = if self.combine_dragging_id == Some(it.id) {
                                        theme::cyan_bright()
                                    } else if is_selected {
                                        theme::cyan()
                                    } else {
                                        Color32::from_rgba_unmultiplied(142, 240, 255, 190)
                                    };
                                    paint_overlay_transform_gizmo(
                                        painter,
                                        r,
                                        it.rotation_deg,
                                        is_selected,
                                        col,
                                        22.0,
                                        5.0,
                                        5.5,
                                    );
                                    // Show a clear tag identifying which GIF is being hovered/grabbed
                                    let tag = format!(
                                        "#{} {}",
                                        idx + 1,
                                        truncate_middle(&it.name, 14)
                                    );
                                    let tag_pos = egui::pos2(
                                        (r.left() + 4.0)
                                            .clamp(canvas_area.left() + 4.0, canvas_area.right() - 110.0),
                                        (r.top() - 20.0)
                                            .clamp(canvas_area.top() + 4.0, canvas_area.bottom() - 22.0),
                                    );
                                    paint_transform_hud_badge(painter, tag_pos, &tag);
                                }

                                let drag_resp = ui.interact(
                                    canvas_area,
                                    Id::new("combine_overlay_drag_area"),
                                    Sense::click_and_drag(),
                                );

                                // Ctrl + scroll wheel resizes hovered/selected GIF smoothly
                                if drag_resp.hovered() && ctrl_held {
                                    let sy = ctx.input(|i| i.raw_scroll_delta.y);
                                    if sy.abs() > 0.5 {
                                        let factor =
                                            if sy > 0.0 { 1.08_f32 } else { 1.0 / 1.08_f32 };
                                        let tid = hovered_id
                                            .or(self.combine_selected_id)
                                            .or_else(|| {
                                                self.combine_items
                                                    .iter()
                                                    .rev()
                                                    .find(|it| it.enabled)
                                                    .map(|it| it.id)
                                            });
                                        if let Some(tid) = tid {
                                            if let Some(it) = self
                                                .combine_items
                                                .iter_mut()
                                                .find(|i| i.id == tid)
                                            {
                                                it.scale = (it.scale * factor).clamp(0.05, 4.0);
                                                self.combine_selected_id = Some(tid);
                                                self.combine_last_render_key = 0;
                                            }
                                        }
                                    }
                                }

                                if drag_resp.drag_started() {
                                    self.combine_dragging_id = None;
                                    if let Some(pos) = ctx.input(|i| {
                                        i.pointer
                                            .press_origin()
                                            .or_else(|| i.pointer.interact_pos())
                                    }) {
                                        let nx = (pos.x - img_rect.left())
                                            / img_rect.width().max(1.0);
                                        let ny = (pos.y - img_rect.top())
                                            / img_rect.height().max(1.0);

                                        let mut hit: Option<(u64, OverlayDragMode)> = None;
                                        // 1) Selected item handles
                                        if let Some(sel_id) = self.combine_selected_id {
                                            if let Some(it) = self
                                                .combine_items
                                                .iter()
                                                .find(|i| i.id == sel_id && i.enabled)
                                            {
                                                let r = item_screen_rect(it);
                                                let center = r.center();
                                                let rot_pos = overlay_rotate_handle_pos(
                                                    r,
                                                    it.rotation_deg,
                                                    22.0,
                                                );
                                                if pos.distance(rot_pos) <= 12.0 {
                                                    hit = Some((
                                                        it.id,
                                                        OverlayDragMode::Rotate {
                                                            orig_rot_deg: it.rotation_deg,
                                                            start_angle_rad: (pos - center).angle(),
                                                        },
                                                    ));
                                                } else if overlay_rotated_corners(
                                                    r,
                                                    it.rotation_deg,
                                                )
                                                .iter()
                                                .any(|c| pos.distance(*c) <= 12.0)
                                                {
                                                    hit = Some((
                                                        it.id,
                                                        OverlayDragMode::Resize {
                                                            orig_scale: it.scale,
                                                            orig_dist_px: (pos - center)
                                                                .length()
                                                                .max(4.0),
                                                        },
                                                    ));
                                                }
                                            }
                                        }
                                        // 2) Off-canvas edge pills
                                        if hit.is_none() {
                                            if let Some((pid, _)) =
                                                off_pills.iter().rev().find(|(_, pr)| pr.contains(pos))
                                            {
                                                hit = Some((
                                                    *pid,
                                                    OverlayDragMode::Move {
                                                        grab_offset: (0.0, 0.0),
                                                    },
                                                ));
                                            }
                                        }
                                        // 3) Hit-test enabled GIF bodies front-to-back
                                        if hit.is_none() {
                                            for it in self.combine_items.iter().rev() {
                                                if !it.enabled {
                                                    continue;
                                                }
                                                let r = item_screen_rect(it);
                                                if point_in_rotated_rect(pos, r, it.rotation_deg) {
                                                    if ctrl_held {
                                                        let center = r.center();
                                                        hit = Some((
                                                            it.id,
                                                            OverlayDragMode::Resize {
                                                                orig_scale: it.scale,
                                                                orig_dist_px: (pos - center)
                                                                    .length()
                                                                    .max(12.0),
                                                            },
                                                        ));
                                                    } else {
                                                        hit = Some((
                                                            it.id,
                                                            OverlayDragMode::Move {
                                                                grab_offset: (
                                                                    nx - it.pos_x,
                                                                    ny - it.pos_y,
                                                                ),
                                                            },
                                                        ));
                                                    }
                                                    break;
                                                }
                                            }
                                        }
                                        if let Some((tid, mode)) = hit {
                                            self.combine_dragging_id = Some(tid);
                                            self.combine_selected_id = Some(tid);
                                            self.combine_drag_mode = mode;
                                        }
                                    }
                                }
                                if drag_resp.dragged() {
                                    if let (Some(tid), Some(pos)) = (
                                        self.combine_dragging_id,
                                        ctx.input(|i| i.pointer.interact_pos()),
                                    ) {
                                        let nx = (pos.x - img_rect.left())
                                            / img_rect.width().max(1.0);
                                        let ny = (pos.y - img_rect.top())
                                            / img_rect.height().max(1.0);
                                        if let Some(it) = self
                                            .combine_items
                                            .iter_mut()
                                            .find(|i| i.id == tid)
                                        {
                                            let center = egui::pos2(
                                                img_rect.left() + it.pos_x * img_rect.width(),
                                                img_rect.top() + it.pos_y * img_rect.height(),
                                            );
                                            match self.combine_drag_mode {
                                                OverlayDragMode::Move { grab_offset } => {
                                                    it.pos_x =
                                                        (nx - grab_offset.0).clamp(-0.5, 1.5);
                                                    it.pos_y =
                                                        (ny - grab_offset.1).clamp(-0.5, 1.5);
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                                }
                                                OverlayDragMode::Resize {
                                                    orig_scale,
                                                    orig_dist_px,
                                                } => {
                                                    let cur_dist = (pos - center).length().max(2.0);
                                                    let ns = (orig_scale
                                                        * (cur_dist / orig_dist_px))
                                                        .clamp(0.05, 4.0);
                                                    it.scale = ns;
                                                    ctx.set_cursor_icon(resize_cursor_for_delta(
                                                        pos - center,
                                                    ));
                                                    paint_transform_hud_badge(
                                                        painter,
                                                        pos + Vec2::new(14.0, -14.0),
                                                        &format!("{:.0}%", ns * 100.0),
                                                    );
                                                }
                                                OverlayDragMode::Rotate {
                                                    orig_rot_deg,
                                                    start_angle_rad,
                                                } => {
                                                    let cur_angle = (pos - center).angle();
                                                    let delta_deg =
                                                        (cur_angle - start_angle_rad).to_degrees();
                                                    let mut deg = normalize_deg_signed(
                                                        orig_rot_deg + delta_deg,
                                                    );
                                                    if shift_held {
                                                        deg = normalize_deg_signed(
                                                            (deg / 15.0).round() * 15.0,
                                                        );
                                                    }
                                                    it.rotation_deg = deg;
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                                                    let badge = if shift_held {
                                                        format!("{:.0}° (snap)", deg)
                                                    } else {
                                                        format!("{:.1}°", deg)
                                                    };
                                                    paint_transform_hud_badge(
                                                        painter,
                                                        pos + Vec2::new(14.0, -14.0),
                                                        &badge,
                                                    );
                                                }
                                            }
                                            self.combine_last_render_key = 0;
                                        }
                                    }
                                } else if drag_resp.drag_stopped() {
                                    self.combine_dragging_id = None;
                                } else if drag_resp.clicked() {
                                    if let Some(hid) = hovered_id {
                                        self.combine_selected_id = Some(hid);
                                    }
                                } else if drag_resp.hovered() {
                                    match combine_hover {
                                        CombineHover::RotateHandle(_) | CombineHover::Body(_) => {
                                            ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                        }
                                        CombineHover::ResizeCorner(_, delta) => {
                                            ctx.set_cursor_icon(resize_cursor_for_delta(delta));
                                        }
                                        CombineHover::None => {}
                                    }
                                }
                            }
                        }

                        ui.add_space(6.0);

                        // Compact loop playback bar
                        ui.horizontal(|ui| {
                            let play_lbl = if self.combine_playing { "Pause" } else { "Play" };
                            if ui
                                .add(egui::Button::new(play_lbl).min_size(Vec2::new(58.0, 24.0)))
                                .clicked()
                            {
                                self.combine_playing = !self.combine_playing;
                                if self.combine_playing {
                                    self.combine_last_tick = Some(Instant::now());
                                }
                            }
                            ui.label(
                                RichText::new(format!(
                                    "{:.2}s / {:.2}s",
                                    self.combine_play_clock, loop_dur
                                ))
                                .monospace()
                                .size(11.0)
                                .color(theme::cyan_bright()),
                            );
                            let sw = (ui.available_width() - 12.0).max(80.0);
                            ui.spacing_mut().slider_width = sw;
                            let mut pos = self.combine_play_clock.clamp(0.0, loop_dur);
                            if ui
                                .add(egui::Slider::new(&mut pos, 0.0..=loop_dur).show_value(false))
                                .changed()
                            {
                                self.combine_play_clock = pos;
                                self.combine_last_render_key = 0;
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
    }
}
