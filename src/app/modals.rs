use super::*;

impl ClipatronApp {
    pub(in crate::app) fn render_global_output_dir_window(&mut self, ctx: &egui::Context) {
        if !self.show_output_dir_window {
            return;
        }

        let mut open = true;
        let mut apply_typed = false;
        let mut clear_dir = false;
        let mut settings_changed = false;
        let mut theme_changed = false;
        let mut apply_defaults_now = false;
        let mut reset_theme = false;
        let mut reset_all = false;
        let mut pending_layout_mode: Option<theme::UiLayoutMode> = None;

        egui::Window::new("Settings")
            .id(Id::new("global_output_dir_window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(590.0, 500.0))
            .frame(theme::deck_frame().inner_margin(Margin::same(14)))
            .show(ctx, |ui| {
                ui.set_width(562.0);
                ui.set_max_width(562.0);
                // Top category tabs
                ui.horizontal_wrapped(|ui| {
                    let tabs = [
                        (SettingsTab::General, "Output & General"),
                        (SettingsTab::ExportDefaults, "Export Defaults"),
                        (SettingsTab::ThemeColors, "Appearance & Layout"),
                    ];
                    for (tab, label) in tabs {
                        let active = self.settings_tab == tab;
                        let btn = egui::Button::new(
                            RichText::new(label)
                                .strong()
                                .size(12.0)
                                .color(if active {
                                    Color32::WHITE
                                } else {
                                    theme::text_secondary()
                                }),
                        )
                        .fill(if active {
                            theme::cyan_fill()
                        } else {
                            theme::bg_btn_idle()
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if active {
                                theme::cyan()
                            } else {
                                theme::border_well()
                            },
                        ))
                        .min_size(Vec2::new(124.0, 28.0));
                        if ui.add(btn).clicked() {
                            self.settings_tab = tab;
                        }
                    }
                });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(8.0);

                ScrollArea::vertical()
                    .id_salt("settings_window_scroll")
                    .max_height(370.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.set_max_width(546.0);
                        match self.settings_tab {
                        SettingsTab::General => {
                            ui.label(
                                RichText::new("GLOBAL OUTPUT DIRECTORY")
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::cyan()),
                            );
                            ui.label(
                                RichText::new(
                                    "Default folder used for exports across Clip Editor, Batch Editor, and Combine mode.",
                                )
                                .size(11.5)
                                .color(theme::text_secondary()),
                            );
                            ui.add_space(6.0);

                            ui.horizontal(|ui| {
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut self.global_output_dir_input)
                                        .desired_width(446.0)
                                        .font(egui::TextStyle::Monospace)
                                        .hint_text("Choose or paste an output directory..."),
                                );
                                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                    apply_typed = true;
                                }
                                if ui
                                    .add_enabled(
                                        self.global_output_dir_dialog_rx.is_none(),
                                        egui::Button::new("Browse...")
                                            .min_size(Vec2::new(84.0, 26.0)),
                                    )
                                    .clicked()
                                {
                                    self.open_global_output_dir_picker(ctx);
                                }
                            });

                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Save Output Directory")
                                                .strong()
                                                .color(Color32::WHITE),
                                        )
                                        .fill(theme::cyan_fill())
                                        .stroke(Stroke::new(1.0_f32, theme::cyan())),
                                    )
                                    .clicked()
                                {
                                    apply_typed = true;
                                }
                                if self.global_output_dir.is_some()
                                    && ui.button("Clear (Use Default)").clicked()
                                {
                                    clear_dir = true;
                                }
                            });

                            ui.add_space(10.0);
                            if ui
                                .checkbox(
                                    &mut self.quick_save_to_output_dir,
                                    "Auto-save directly into Global Output Directory (skip Save As dialog)",
                                )
                                .on_hover_text(
                                    "When checked and a Global Output Directory is set, Clip Editor and Combine exports save directly into that folder with automatic non-overwriting filenames.",
                                )
                                .changed()
                            {
                                settings_changed = true;
                            }

                            ui.add_space(10.0);
                            ui.label(
                                RichText::new(
                                    "All settings are stored locally and loaded automatically whenever CLIPATRON9000 starts.",
                                )
                                .size(11.0)
                                .color(theme::text_muted()),
                            );
                        }

                        SettingsTab::ExportDefaults => {
                            ui.label(
                                RichText::new("DEFAULT EXPORT SETTINGS")
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::cyan()),
                            );
                            ui.label(
                                RichText::new(
                                    "Applied automatically on startup and when starting a New project.",
                                )
                                .size(11.5)
                                .color(theme::text_secondary()),
                            );
                            ui.add_space(8.0);

                            // Default export mode
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("Default Export Mode:")
                                        .size(12.0)
                                        .color(theme::text_primary()),
                                );
                                for (code, label) in [
                                    ("video", "Video"),
                                    ("anim", "GIF / Animated"),
                                    ("image", "Still Image"),
                                ] {
                                    if ui
                                        .selectable_label(
                                            self.app_settings.default_export_kind == code,
                                            label,
                                        )
                                        .clicked()
                                    {
                                        self.app_settings.default_export_kind = code.to_string();
                                        settings_changed = true;
                                    }
                                }
                            });

                            ui.add_space(8.0);
                            egui::Grid::new("settings_export_defaults_grid")
                                .num_columns(2)
                                .spacing(Vec2::new(14.0, 8.0))
                                .show(ui, |ui| {
                                    // Video Codec
                                    ui.label("Video Codec:");
                                    egui::ComboBox::from_id_salt("set_def_video_codec")
                                        .width(220.0)
                                        .selected_text(self.app_settings.default_video_codec.label())
                                        .show_ui(ui, |ui| {
                                            for c in CodecPreset::ALL {
                                                let avail =
                                                    c.is_available(&self.available_encoders);
                                                ui.add_enabled_ui(avail, |ui| {
                                                    if ui
                                                        .selectable_value(
                                                            &mut self
                                                                .app_settings
                                                                .default_video_codec,
                                                            c,
                                                            c.label(),
                                                        )
                                                        .changed()
                                                    {
                                                        settings_changed = true;
                                                    }
                                                });
                                            }
                                        });
                                    ui.end_row();

                                    // Video Quality
                                    ui.label("Video Quality:");
                                    egui::ComboBox::from_id_salt("set_def_video_qual")
                                        .width(220.0)
                                        .selected_text(
                                            self.app_settings.default_video_quality.label(),
                                        )
                                        .show_ui(ui, |ui| {
                                            for q in QualityPreset::ALL {
                                                if ui
                                                    .selectable_value(
                                                        &mut self
                                                            .app_settings
                                                            .default_video_quality,
                                                        q,
                                                        q.label(),
                                                    )
                                                    .changed()
                                                {
                                                    settings_changed = true;
                                                }
                                            }
                                        });
                                    ui.end_row();

                                    // Animated Format
                                    ui.label("Animated Format:");
                                    egui::ComboBox::from_id_salt("set_def_anim_fmt")
                                        .width(220.0)
                                        .selected_text(self.app_settings.default_anim_format.label())
                                        .show_ui(ui, |ui| {
                                            for fmt in AnimFormat::ALL {
                                                let avail =
                                                    fmt.is_available(&self.available_encoders);
                                                ui.add_enabled_ui(avail, |ui| {
                                                    if ui
                                                        .selectable_value(
                                                            &mut self
                                                                .app_settings
                                                                .default_anim_format,
                                                            fmt,
                                                            fmt.label(),
                                                        )
                                                        .changed()
                                                    {
                                                        settings_changed = true;
                                                    }
                                                });
                                            }
                                        });
                                    ui.end_row();

                                    // Animated Quality
                                    ui.label("Animated Quality:");
                                    egui::ComboBox::from_id_salt("set_def_anim_qual")
                                        .width(220.0)
                                        .selected_text(
                                            self.app_settings.default_anim_quality.label(),
                                        )
                                        .show_ui(ui, |ui| {
                                            for q in QualityPreset::ALL {
                                                if ui
                                                    .selectable_value(
                                                        &mut self
                                                            .app_settings
                                                            .default_anim_quality,
                                                        q,
                                                        q.label(),
                                                    )
                                                    .changed()
                                                {
                                                    settings_changed = true;
                                                }
                                            }
                                        });
                                    ui.end_row();

                                    // Still Image Format
                                    ui.label("Still Image Format:");
                                    egui::ComboBox::from_id_salt("set_def_still_fmt")
                                        .width(220.0)
                                        .selected_text(
                                            self.app_settings.default_still_format.label(),
                                        )
                                        .show_ui(ui, |ui| {
                                            for fmt in StillImageFormat::ALL {
                                                let avail =
                                                    fmt.is_available(&self.available_encoders);
                                                ui.add_enabled_ui(avail, |ui| {
                                                    if ui
                                                        .selectable_value(
                                                            &mut self
                                                                .app_settings
                                                                .default_still_format,
                                                            fmt,
                                                            fmt.label(),
                                                        )
                                                        .changed()
                                                    {
                                                        settings_changed = true;
                                                    }
                                                });
                                            }
                                        });
                                    ui.end_row();

                                    // Still Image Quality
                                    ui.label("Still Image Quality:");
                                    egui::ComboBox::from_id_salt("set_def_still_qual")
                                        .width(220.0)
                                        .selected_text(
                                            self.app_settings.default_still_quality.label(),
                                        )
                                        .show_ui(ui, |ui| {
                                            for q in QualityPreset::ALL {
                                                if ui
                                                    .selectable_value(
                                                        &mut self
                                                            .app_settings
                                                            .default_still_quality,
                                                        q,
                                                        q.label(),
                                                    )
                                                    .changed()
                                                {
                                                    settings_changed = true;
                                                }
                                            }
                                        });
                                    ui.end_row();

                                    // Resolution
                                    ui.label("Default Resolution:");
                                    egui::ComboBox::from_id_salt("set_def_res")
                                        .width(220.0)
                                        .selected_text(self.app_settings.default_resolution.label())
                                        .show_ui(ui, |ui| {
                                            for r in ResolutionPreset::ALL {
                                                if ui
                                                    .selectable_value(
                                                        &mut self.app_settings.default_resolution,
                                                        r,
                                                        r.label(),
                                                    )
                                                    .changed()
                                                {
                                                    settings_changed = true;
                                                }
                                            }
                                        });
                                    ui.end_row();

                                    // Aspect Ratio
                                    ui.label("Default Aspect Ratio:");
                                    egui::ComboBox::from_id_salt("set_def_aspect")
                                        .width(220.0)
                                        .selected_text(
                                            self.app_settings.default_aspect_ratio.label(),
                                        )
                                        .show_ui(ui, |ui| {
                                            for a in AspectRatioMode::ALL {
                                                if ui
                                                    .selectable_value(
                                                        &mut self.app_settings.default_aspect_ratio,
                                                        a,
                                                        a.label(),
                                                    )
                                                    .changed()
                                                {
                                                    settings_changed = true;
                                                }
                                            }
                                        });
                                    ui.end_row();
                                });

                            ui.add_space(8.0);
                            if ui
                                .checkbox(
                                    &mut self.app_settings.default_web_optimize,
                                    "Enable Target Filesize cap by default",
                                )
                                .changed()
                            {
                                settings_changed = true;
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Default Target MB:");
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(
                                            &mut self.app_settings.default_target_mb,
                                        )
                                        .desired_width(60.0)
                                        .font(egui::TextStyle::Monospace),
                                    )
                                    .changed()
                                {
                                    settings_changed = true;
                                }
                                for mb in ["8", "10", "15", "25", "50"] {
                                    if ui
                                        .selectable_label(
                                            self.app_settings.default_target_mb.trim() == mb,
                                            format!("{mb} MB"),
                                        )
                                        .clicked()
                                    {
                                        self.app_settings.default_target_mb = mb.to_string();
                                        settings_changed = true;
                                    }
                                }
                            });
                            if ui
                                .checkbox(
                                    &mut self.app_settings.default_allow_resize,
                                    "Allow automatic resolution downscaling when hitting Target Filesize",
                                )
                                .changed()
                            {
                                settings_changed = true;
                            }

                            ui.add_space(10.0);
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Apply Export Defaults to Current Project")
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(theme::cyan_fill())
                                    .stroke(Stroke::new(1.0_f32, theme::cyan())),
                                )
                                .clicked()
                            {
                                apply_defaults_now = true;
                            }
                        }

                        SettingsTab::ThemeColors => {
                            ui.label(
                                RichText::new("UI LAYOUT MODE")
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::cyan()),
                            );
                            ui.label(
                                RichText::new(
                                    "Switch between Standard CLIPATRON9000 and an authentic Kdenlive NLE dock layout (Menu bar, Project Bin, Project Monitor, Razor tool & Kdenlive timeline).",
                                )
                                .size(11.0)
                                .color(theme::text_secondary()),
                            );
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for mode in theme::UiLayoutMode::ALL {
                                    let active = self.app_settings.ui_layout == mode;
                                    let btn = egui::Button::new(
                                        RichText::new(mode.label()).strong().size(12.0).color(
                                            if active {
                                                Color32::WHITE
                                            } else {
                                                theme::text_primary()
                                            },
                                        ),
                                    )
                                    .fill(if active {
                                        theme::cyan_fill()
                                    } else {
                                        theme::bg_btn_idle()
                                    })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if active {
                                            theme::cyan()
                                        } else {
                                            theme::border_well()
                                        },
                                    ))
                                    .min_size(Vec2::new(190.0, 28.0));
                                    if ui.add(btn).clicked() {
                                        pending_layout_mode = Some(mode);
                                    }
                                }
                            });

                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("THEME PRESETS")
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::cyan()),
                            );
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                for (name, preset_fn) in theme::ThemeColors::PRESETS {
                                    let preset = preset_fn();
                                    let is_active = self.app_settings.theme_colors == preset;
                                    let swatch = Color32::from_rgb(
                                        preset.primary[0],
                                        preset.primary[1],
                                        preset.primary[2],
                                    );
                                    let btn = egui::Button::new(
                                        RichText::new(format!("■ {name}"))
                                            .size(11.5)
                                            .color(if is_active { Color32::WHITE } else { swatch }),
                                    )
                                    .fill(if is_active {
                                        theme::cyan_fill()
                                    } else {
                                        theme::bg_btn_idle()
                                    })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if is_active {
                                            theme::cyan()
                                        } else {
                                            theme::border_well()
                                        },
                                    ));
                                    if ui.add(btn).clicked() {
                                        self.app_settings.theme_colors = preset;
                                        theme_changed = true;
                                    }
                                }
                            });

                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("CUSTOMIZE COLORS (LIVE)")
                                    .monospace()
                                    .size(11.0)
                                    .color(theme::cyan()),
                            );
                            ui.add_space(4.0);

                            egui::Grid::new("settings_theme_colors_grid")
                                .num_columns(3)
                                .spacing(Vec2::new(12.0, 7.0))
                                .show(ui, |ui| {
                                    let tc = &mut self.app_settings.theme_colors;
                                    let mut color_row = |ui: &mut egui::Ui,
                                                         label: &str,
                                                         desc: &str,
                                                         rgb: &mut [u8; 3]| {
                                        ui.label(
                                            RichText::new(label)
                                                .strong()
                                                .size(12.0)
                                                .color(theme::text_primary()),
                                        );
                                        if ui.color_edit_button_srgb(rgb).changed() {
                                            theme_changed = true;
                                        }
                                        ui.label(
                                            RichText::new(desc)
                                                .size(11.0)
                                                .color(theme::text_secondary()),
                                        );
                                        ui.end_row();
                                    };

                                    color_row(
                                        ui,
                                        "Primary Accent",
                                        "Active tabs, buttons, borders & workspace grid",
                                        &mut tc.primary,
                                    );
                                    color_row(
                                        ui,
                                        "Secondary Accent",
                                        "Transforms, free-floating badges & panel glow",
                                        &mut tc.secondary,
                                    );
                                    color_row(
                                        ui,
                                        "Highlight Accent",
                                        "Markers, speed zones & warning badges",
                                        &mut tc.highlight,
                                    );
                                    color_row(
                                        ui,
                                        "Active / Status",
                                        "ON toggles, ready badges & success states",
                                        &mut tc.status_active,
                                    );
                                    color_row(
                                        ui,
                                        "Danger / Alert",
                                        "Delete, cancel, mute & error indicators",
                                        &mut tc.danger,
                                    );
                                    color_row(
                                        ui,
                                        "Deep Background",
                                        "Outer app void & monitor backdrop",
                                        &mut tc.bg_void,
                                    );
                                    color_row(
                                        ui,
                                        "Panel Surface",
                                        "Sidebars, cards & timeline panels",
                                        &mut tc.bg_panel,
                                    );
                                    color_row(
                                        ui,
                                        "Text Color",
                                        "Primary labels & secondary text tint",
                                        &mut tc.text_primary,
                                    );
                                });

                            ui.add_space(10.0);
                            if ui.button("Reset Theme to Default (Garfield Orange)").clicked() {
                                reset_theme = true;
                            }
                        }
                    }
                    });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new("Reset All Settings").color(theme::crimson_text()))
                        .on_hover_text(
                            "Reset output directory, export defaults, layout, and theme colors to factory defaults",
                        )
                        .clicked()
                    {
                        reset_all = true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            self.show_output_dir_window = false;
                        }
                    });
                });
            });

        if let Some(mode) = pending_layout_mode {
            self.set_ui_layout_mode(mode, ctx);
        }

        if reset_all {
            self.app_settings = AppSettings::default();
            self.quick_save_to_output_dir = false;
            self.apply_global_output_dir(None);
            theme::set_ui_layout(self.app_settings.ui_layout);
            theme::set_colors(self.app_settings.theme_colors);
            theme::apply_theme_visuals(ctx);
            self.apply_export_defaults_to_session();
            self.persist_global_settings();
            self.banner =
                BannerState::Success("All application settings reset to defaults.".to_string());
        } else if reset_theme {
            self.app_settings.theme_colors = theme::ThemeColors::default();
            theme::set_colors(self.app_settings.theme_colors);
            theme::apply_theme_visuals(ctx);
            self.persist_global_settings();
        } else if theme_changed {
            theme::set_colors(self.app_settings.theme_colors);
            theme::apply_theme_visuals(ctx);
            self.persist_global_settings();
        }

        if clear_dir {
            self.apply_global_output_dir(None);
            self.banner = BannerState::Success("Global output directory cleared.".to_string());
        } else if apply_typed {
            let trimmed = self.global_output_dir_input.trim();
            if trimmed.is_empty() {
                self.apply_global_output_dir(None);
            } else {
                let p = crate::loader::normalize_local_path(trimmed);
                let _ = std::fs::create_dir_all(&p);
                self.apply_global_output_dir(Some(p.clone()));
                self.banner = BannerState::Success(format!(
                    "Global output directory set to {}",
                    p.display()
                ));
            }
        } else if settings_changed {
            self.persist_global_settings();
        }

        if apply_defaults_now {
            self.apply_export_defaults_to_session();
            self.persist_global_settings();
            self.banner =
                BannerState::Success("Export defaults applied to current project.".to_string());
        }

        if !open {
            self.show_output_dir_window = false;
        }
    }

    pub(in crate::app) fn render_item_timeline_window(&mut self, ctx: &egui::Context) {
        let Some(target) = self.item_timeline_target else {
            return;
        };
        let dur_max = self.player.duration_secs().max(0.5);
        let play_t = self.player.position_secs().clamp(0.0, dur_max);
        let clip_s = self.trim_start_secs;
        let clip_e = self.trim_end_secs.max(clip_s + 0.1);

        let (title, empty_msg, salt_id) = match target {
            ItemTimelineTarget::Overlay(ov_id) => {
                let Some(ov) = self.overlays.iter().find(|o| o.id == ov_id) else {
                    self.item_timeline_target = None;
                    return;
                };
                (
                    format!("Item Timeline — {}", ov.name),
                    "No effects on this item yet. Click any effect above to apply it to this video/GIF/image.",
                    ("ov_win_tl", ov_id),
                )
            }
            ItemTimelineTarget::FreePrimaryText => {
                if !self.caption.is_free_enabled() {
                    self.item_timeline_target = None;
                    return;
                }
                let lbl = if self.caption.free_text.trim().is_empty() {
                    "Text #1".to_string()
                } else {
                    truncate_middle(self.caption.free_text.trim(), 24)
                };
                (
                    format!("Item Timeline — Text: {}", lbl),
                    "No effects on this text yet. Click any effect above to apply it to this Free Floating text.",
                    ("txt_win_tl", 0u64),
                )
            }
            ItemTimelineTarget::ExtraFreeText(tid) => {
                let Some(it) = self.caption.extra_free_texts.iter().find(|t| t.id == tid) else {
                    self.item_timeline_target = None;
                    return;
                };
                let lbl = if it.text.trim().is_empty() {
                    format!("Text #{}", tid + 1)
                } else {
                    truncate_middle(it.text.trim(), 24)
                };
                (
                    format!("Item Timeline — Text: {}", lbl),
                    "No effects on this text yet. Click any effect above to apply it to this Free Floating text.",
                    ("txt_win_tl", tid),
                )
            }
        };

        let mut open = true;
        let mut jump_to: Option<f64> = None;

        egui::Window::new(title)
            .id(Id::new("item_effects_timeline_win"))
            .open(&mut open)
            .resizable(true)
            .default_width(580.0)
            .default_height(380.0)
            .show(ctx, |ui| {
                let (item_s, item_e, applied_transforms, item_effects): (
                    f64,
                    f64,
                    &mut Vec<OverlayTransformEffect>,
                    &mut Vec<VideoEffect>,
                ) = match target {
                    ItemTimelineTarget::Overlay(ov_id) => {
                        let Some(ov) = self.overlays.iter_mut().find(|o| o.id == ov_id) else {
                            return;
                        };
                        let s = ov.start_secs.unwrap_or(clip_s);
                        let e = ov.end_secs.unwrap_or(clip_e).max(s + 0.1);
                        (s, e, &mut ov.applied_transforms, &mut ov.item_effects)
                    }
                    ItemTimelineTarget::FreePrimaryText => {
                        let s = self.caption.free_primary_start_secs.unwrap_or(clip_s);
                        let e = self.caption.free_primary_end_secs.unwrap_or(clip_e).max(s + 0.1);
                        (
                            s,
                            e,
                            &mut self.caption.free_primary_applied_transforms,
                            &mut self.caption.free_primary_item_effects,
                        )
                    }
                    ItemTimelineTarget::ExtraFreeText(tid) => {
                        let Some(it) = self.caption.extra_free_texts.iter_mut().find(|t| t.id == tid) else {
                            return;
                        };
                        let s = it.start_secs.unwrap_or(clip_s);
                        let e = it.end_secs.unwrap_or(clip_e).max(s + 0.1);
                        (s, e, &mut it.applied_transforms, &mut it.item_effects)
                    }
                };

                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Active Window: {:.2}s → {:.2}s (Playhead: {:.2}s)",
                            item_s, item_e, play_t
                        ))
                        .monospace()
                        .size(11.0)
                        .color(theme::cyan_bright()),
                    );
                });
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Add individual visual effects to this item (previews live & exports cleanly):")
                        .size(11.0)
                        .color(theme::text_secondary()),
                );
                ui.horizontal_wrapped(|ui| {
                    for kind in EffectKind::ALL {
                        if ui.small_button(format!("+ {}", kind.label())).clicked() {
                            let next_id = item_effects
                                .iter()
                                .map(|e| e.id)
                                .max()
                                .unwrap_or(0)
                                + 1;
                            let mut fx = VideoEffect::new(next_id, kind, item_s, item_e);
                            fx.start_secs = item_s;
                            fx.end_secs = item_e;
                            item_effects.push(fx);
                        }
                    }
                });
                ui.add_space(6.0);
                render_item_internal_timeline(
                    ui,
                    salt_id,
                    item_s,
                    item_e,
                    play_t,
                    applied_transforms,
                    item_effects,
                );
                ui.separator();
                ScrollArea::vertical()
                    .id_salt("item_tl_fx_list_scroll")
                    .max_height(200.0)
                    .show(ui, |ui| {
                        if item_effects.is_empty() {
                            ui.label(
                                RichText::new(empty_msg)
                                    .size(11.0)
                                    .color(theme::text_muted()),
                            );
                        } else {
                            let mut del_idx: Option<usize> = None;
                            for (fi, fx) in item_effects.iter_mut().enumerate() {
                                theme::well_frame().show(ui, |ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.checkbox(&mut fx.enabled, "");
                                        ui.label(
                                            RichText::new(fx.kind.label())
                                                .strong()
                                                .color(theme::cyan_bright()),
                                        );
                                        ui.label("Strength");
                                        let mut pct = fx.intensity * 100.0;
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut pct)
                                                    .range(1.0..=10000.0)
                                                    .speed(2.0)
                                                    .fixed_decimals(0)
                                                    .suffix("%"),
                                            )
                                            .changed()
                                        {
                                            fx.intensity = (pct / 100.0).clamp(0.01, 100.0);
                                        }
                                        ui.label("Time");
                                        ui.add(
                                            egui::DragValue::new(&mut fx.start_secs)
                                                .range(0.0..=(fx.end_secs - 0.05).max(0.0))
                                                .speed(0.05)
                                                .suffix("s")
                                                .max_decimals(2),
                                        );
                                        ui.label("→");
                                        ui.add(
                                            egui::DragValue::new(&mut fx.end_secs)
                                                .range((fx.start_secs + 0.05).min(dur_max)..=dur_max)
                                                .speed(0.05)
                                                .suffix("s")
                                                .max_decimals(2),
                                        );
                                        if ui.small_button("Go").clicked() {
                                            jump_to = Some(fx.start_secs);
                                        }
                                        if ui
                                            .small_button(RichText::new("×").color(theme::crimson()))
                                            .clicked()
                                        {
                                            del_idx = Some(fi);
                                        }
                                    });
                                    if fx.kind == EffectKind::ColorShift {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label("Temp");
                                            ui.add(egui::Slider::new(&mut fx.color_temp, -1.0..=1.0).show_value(false));
                                            ui.label("Hue");
                                            ui.add(egui::Slider::new(&mut fx.hue_deg, -180.0..=180.0).show_value(false));
                                            ui.label("Tint");
                                            ui.add(egui::Slider::new(&mut fx.tint_strength, 0.0..=1.0).show_value(false));
                                            ui.color_edit_button_srgb(&mut fx.color);
                                        });
                                    } else if fx.kind == EffectKind::Shake {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.label("Shake Speed");
                                            ui.add(
                                                egui::Slider::new(&mut fx.shake_speed, 0.05..=3.0)
                                                    .logarithmic(true)
                                                    .clamping(egui::SliderClamping::Never)
                                                    .suffix("×")
                                                    .max_decimals(2),
                                            );
                                            fx.shake_speed = fx.shake_speed.clamp(0.02, 20.0);
                                        });
                                    } else if fx.kind == EffectKind::LostMedia {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.checkbox(&mut fx.lost_media_scanlines, "Scanlines");
                                            ui.checkbox(&mut fx.lost_media_tracking_bar, "Rolling Line");
                                            ui.checkbox(&mut fx.lost_media_bottom_bar, "Bottom Noise Bar");
                                            ui.checkbox(&mut fx.lost_media_glitch_lines, "Glitch Lines");
                                            ui.checkbox(&mut fx.lost_media_noise, "Random Noise");
                                        });
                                    } else if fx.kind == EffectKind::Phonk {
                                        ui.horizontal_wrapped(|ui| {
                                            let cur_mode = fx.effective_phonk_pulse_mode();
                                            for m in PhonkPulseMode::ALL {
                                                if ui.selectable_label(cur_mode == m, m.label()).clicked() {
                                                    fx.phonk_pulse_mode = m;
                                                    fx.phonk_pulse = m != PhonkPulseMode::Off;
                                                }
                                            }
                                            if cur_mode == PhonkPulseMode::Fixed130Bpm {
                                                ui.add(
                                                    egui::DragValue::new(&mut fx.phonk_bpm)
                                                        .range(10.0..=1000.0)
                                                        .speed(0.5)
                                                        .max_decimals(1)
                                                        .suffix(" BPM"),
                                                );
                                            }
                                            if cur_mode != PhonkPulseMode::Off {
                                                ui.label("Bump");
                                                ui.add(
                                                    egui::Slider::new(
                                                        &mut fx.phonk_bump_strength,
                                                        0.0..=3.0,
                                                    )
                                                    .clamping(egui::SliderClamping::Never)
                                                    .show_value(false),
                                                );
                                                fx.phonk_bump_strength =
                                                    fx.phonk_bump_strength.clamp(0.0, 10.0);
                                            }
                                            ui.checkbox(&mut fx.phonk_rgb_split, "RGB Split");
                                            ui.checkbox(&mut fx.phonk_grain, "Grain & Vignette");
                                            ui.checkbox(&mut fx.phonk_color_flash, "Color Flash");
                                            if fx.phonk_color_flash {
                                                ui.label("Flash");
                                                ui.add(
                                                    egui::Slider::new(
                                                        &mut fx.phonk_flash_strength,
                                                        0.0..=3.0,
                                                    )
                                                    .clamping(egui::SliderClamping::Never)
                                                    .show_value(false),
                                                );
                                                fx.phonk_flash_strength =
                                                    fx.phonk_flash_strength.clamp(0.0, 10.0);
                                                for fm in PhonkFlashMode::ALL {
                                                    if ui
                                                        .selectable_label(
                                                            fx.phonk_flash_mode == fm,
                                                            fm.label(),
                                                        )
                                                        .clicked()
                                                    {
                                                        fx.phonk_flash_mode = fm;
                                                    }
                                                }
                                                if fx.phonk_flash_mode == PhonkFlashMode::Bpm {
                                                    ui.add(
                                                        egui::DragValue::new(&mut fx.phonk_flash_bpm)
                                                            .range(10.0..=1000.0)
                                                            .speed(0.5)
                                                            .max_decimals(1)
                                                            .suffix(" BPM"),
                                                    );
                                                }
                                            }
                                            ui.color_edit_button_srgb(&mut fx.color);
                                        });
                                    } else if fx.kind == EffectKind::Tuff {
                                        ui.horizontal_wrapped(|ui| {
                                            ui.checkbox(&mut fx.tuff_color_shift, "Color Shifter");
                                            if fx.tuff_color_shift {
                                                ui.add(
                                                    egui::Slider::new(
                                                        &mut fx.tuff_color_shift_strength,
                                                        0.0..=3.0,
                                                    )
                                                    .clamping(egui::SliderClamping::Never)
                                                    .show_value(false),
                                                );
                                                fx.tuff_color_shift_strength =
                                                    fx.tuff_color_shift_strength.clamp(0.0, 10.0);
                                                ui.color_edit_button_srgb(&mut fx.color);
                                            }
                                        });
                                    } else if fx.kind.uses_color() {
                                        ui.horizontal(|ui| {
                                            ui.label("Color");
                                            ui.color_edit_button_srgb(&mut fx.color);
                                        });
                                    }
                                });
                                ui.add_space(3.0);
                            }
                            if let Some(di) = del_idx {
                                item_effects.remove(di);
                            }
                        }
                    });
            });

        if let Some(t) = jump_to {
            self.player.seek_to(t, ctx);
        }
        if !open {
            self.item_timeline_target = None;
        }
    }
}
