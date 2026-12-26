use super::*;

impl ClipatronApp {
    pub(in crate::app) fn render_kdenlive_top_panel(&mut self, ctx: &egui::Context) {
        let mut switch_to_standard = false;
        let mut open_settings_appearance = false;
        let mut trigger_render = false;

        egui::TopBottomPanel::top("source_panel")
            .frame(
                Frame::new()
                    .fill(theme::bg_panel())
                    .stroke(Stroke::new(1.0_f32, theme::border_well()))
                    .inner_margin(Margin::symmetric(8, 3)),
            )
            .show(ctx, |ui| {
                let busy = self.is_loading() || self.is_exporting();
                let has_media = self.player.has_media();

                // Row 1: Authentic Kdenlive / KDE Menu Bar + Workspace Switcher
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    egui::menu::bar(ui, |ui| {
                        ui.menu_button("File", |ui| {
                            if ui
                                .add_enabled(!self.is_exporting(), egui::Button::new("New Project"))
                                .clicked()
                            {
                                self.reset_new_project();
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(
                                    !busy && self.file_dialog_rx.is_none(),
                                    egui::Button::new("Open Media... (Ctrl+O)"),
                                )
                                .clicked()
                            {
                                self.open_file_picker(ctx);
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(
                                    !busy && self.add_clips_dialog_rx.is_none(),
                                    egui::Button::new("Append Clip(s) to Sequence..."),
                                )
                                .clicked()
                            {
                                self.open_add_clips_picker(ctx);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui
                                .add_enabled(
                                    !self.is_exporting() && self.project_save_dialog_rx.is_none(),
                                    egui::Button::new("Save Project... (Ctrl+S)"),
                                )
                                .clicked()
                            {
                                self.open_project_save_dialog(ctx);
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(
                                    !self.is_exporting() && self.project_load_dialog_rx.is_none(),
                                    egui::Button::new("Open Project..."),
                                )
                                .clicked()
                            {
                                self.open_project_load_dialog(ctx);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui
                                .add_enabled(
                                    has_media && !busy,
                                    egui::Button::new("Render / Export..."),
                                )
                                .clicked()
                            {
                                trigger_render = true;
                                ui.close_menu();
                            }
                        });

                        ui.menu_button("Edit", |ui| {
                            if ui
                                .add_enabled(!self.undo_stack.is_empty(), egui::Button::new("Undo (Ctrl+Z)"))
                                .clicked()
                            {
                                self.perform_undo(ctx);
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(!self.redo_stack.is_empty(), egui::Button::new("Redo (Ctrl+Y)"))
                                .clicked()
                            {
                                self.perform_redo(ctx);
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Copy Selected (Ctrl+C)").clicked() {
                                self.copy_selected_or_hovered_item();
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(self.clipboard.is_some(), egui::Button::new("Paste (Ctrl+V)"))
                                .clicked()
                            {
                                self.paste_clipboard_item(ctx);
                                ui.close_menu();
                            }
                        });

                        ui.menu_button("Timeline", |ui| {
                            if ui
                                .selectable_label(
                                    self.kdenlive_tool == KdenliveTimelineTool::Select,
                                    "Selection Tool (S)",
                                )
                                .clicked()
                            {
                                self.kdenlive_tool = KdenliveTimelineTool::Select;
                                ui.close_menu();
                            }
                            if ui
                                .selectable_label(
                                    self.kdenlive_tool == KdenliveTimelineTool::Razor,
                                    "Razor / Cut Tool (X)",
                                )
                                .clicked()
                            {
                                self.kdenlive_tool = KdenliveTimelineTool::Razor;
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui
                                .add_enabled(has_media && !busy, egui::Button::new("Split at Playhead"))
                                .clicked()
                            {
                                self.split_segment_at_playhead(ctx);
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(has_media && !busy, egui::Button::new("Cut Out Selection / Drag Cut"))
                                .clicked()
                            {
                                self.cut_out_selection(ctx);
                                ui.close_menu();
                            }
                            let can_dec = !self.segments.is_empty()
                                && !busy
                                && self
                                    .segments
                                    .get(self.selected_segment_idx.min(self.segments.len() - 1))
                                    .is_some_and(|s| !s.is_static_duration() && s.audio_track.is_some());
                            if ui
                                .add_enabled(can_dec, egui::Button::new("Decouple Audio to Timeline"))
                                .clicked()
                            {
                                let idx = self
                                    .selected_segment_idx
                                    .min(self.segments.len().saturating_sub(1));
                                self.decouple_segment_audio(idx, ctx);
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(has_media && !busy, egui::Button::new("Toggle Marker (M)"))
                                .clicked()
                            {
                                let p = self.player.position_secs();
                                self.toggle_timeline_marker_at(p);
                                ui.close_menu();
                            }
                        });

                        ui.menu_button("View", |ui| {
                            if ui.button("Switch to Standard CLIPATRON9000 UI").clicked() {
                                switch_to_standard = true;
                                ui.close_menu();
                            }
                            ui.separator();
                            let dur = self.player.duration_secs().max(0.0);
                            let pos = self.player.position_secs();
                            if ui
                                .add_enabled(has_media && dur > 0.0, egui::Button::new("Zoom In Timeline"))
                                .clicked()
                            {
                                self.zoom_timeline_around(self.timeline_zoom * 1.6, pos, dur);
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(has_media && dur > 0.0, egui::Button::new("Zoom Out Timeline"))
                                .clicked()
                            {
                                self.zoom_timeline_around(self.timeline_zoom / 1.6, pos, dur);
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(has_media && dur > 0.0, egui::Button::new("Fit Timeline"))
                                .clicked()
                            {
                                self.timeline_zoom = 1.0;
                                self.timeline_view_start = 0.0;
                                ui.close_menu();
                            }
                        });

                        ui.menu_button("Settings", |ui| {
                            if ui.button("Configure CLIPATRON9000...").clicked() {
                                self.show_output_dir_window = true;
                                ui.close_menu();
                            }
                            if ui.button("Appearance & Layout...").clicked() {
                                open_settings_appearance = true;
                                ui.close_menu();
                            }
                            if ui.button("Switch to Standard UI").clicked() {
                                switch_to_standard = true;
                                ui.close_menu();
                            }
                        });
                    });

                    // Right-aligned Kdenlive Workspace Switcher + Settings
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .small_button("Settings")
                            .on_hover_text("Open Settings (Output Directory, Export Defaults, UI Layout & Theme Colors)")
                            .clicked()
                        {
                            self.show_output_dir_window = !self.show_output_dir_window;
                        }
                        ui.separator();
                        ui.add_enabled_ui(!self.is_exporting(), |ui| {
                            if ui
                                .selectable_label(self.app_mode == AppMode::Combine, "Combine")
                                .clicked()
                            {
                                if self.player.is_playing() {
                                    self.player.pause();
                                }
                                self.combine_last_tick = Some(Instant::now());
                                self.app_mode = AppMode::Combine;
                            }
                            if ui
                                .selectable_label(self.app_mode == AppMode::BatchCrawler, "Batch")
                                .clicked()
                            {
                                if self.player.is_playing() {
                                    self.player.pause();
                                }
                                self.app_mode = AppMode::BatchCrawler;
                            }
                            if ui
                                .selectable_label(self.app_mode == AppMode::SingleClip, "Editing")
                                .clicked()
                            {
                                self.app_mode = AppMode::SingleClip;
                            }
                        });
                        ui.label(
                            RichText::new("CLIPATRON9000")
                                .monospace()
                                .size(10.5)
                                .color(theme::text_muted()),
                        );
                    });
                });

                ui.separator();

                // Row 2: Compact Kdenlive Main Toolbar
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    match self.app_mode {
                        AppMode::SingleClip => {
                            if ui
                                .add_enabled(
                                    !busy && self.file_dialog_rx.is_none(),
                                    egui::Button::new("Open...").small(),
                                )
                                .on_hover_text("Open source video, GIF, or image (Ctrl+O)")
                                .clicked()
                            {
                                self.open_file_picker(ctx);
                            }
                            let add_resp = ui
                                .add_enabled(
                                    !busy && self.add_clips_dialog_rx.is_none(),
                                    egui::Button::new("+ Add Clip").small(),
                                )
                                .on_hover_text("Append clip(s) to the end of the timeline sequence");
                            if add_resp.clicked() {
                                self.open_add_clips_picker(ctx);
                            }

                            ui.separator();

                            let input_w = (ui.available_width() - 320.0).max(160.0);
                            let resp = ui.add_enabled(
                                !busy,
                                egui::TextEdit::singleline(&mut self.source_input)
                                    .desired_width(input_w)
                                    .hint_text("Video / GIF path or URL..."),
                            );
                            if self.focus_source_next_frame {
                                resp.request_focus();
                                self.focus_source_next_frame = false;
                            }
                            if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                let src = self.source_input.clone();
                                self.trigger_load(src, ctx);
                            }
                            if self.is_loading() {
                                if ui.small_button("Cancel").clicked() {
                                    self.cancel_load();
                                }
                            } else if ui
                                .add_enabled(
                                    !busy && !self.source_input.trim().is_empty(),
                                    egui::Button::new("Load").small(),
                                )
                                .clicked()
                            {
                                let src = self.source_input.clone();
                                self.trigger_load(src, ctx);
                            }

                            ui.separator();

                            if ui
                                .add_enabled(!self.undo_stack.is_empty() && !busy, egui::Button::new("Undo").small())
                                .clicked()
                            {
                                self.perform_undo(ctx);
                            }
                            if ui
                                .add_enabled(!self.redo_stack.is_empty() && !busy, egui::Button::new("Redo").small())
                                .clicked()
                            {
                                self.perform_redo(ctx);
                            }
                            if ui
                                .add_enabled(
                                    !self.is_exporting() && self.project_save_dialog_rx.is_none(),
                                    egui::Button::new("Save").small(),
                                )
                                .clicked()
                            {
                                self.open_project_save_dialog(ctx);
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let render_btn = egui::Button::new(
                                    RichText::new("● Render")
                                        .strong()
                                        .size(11.5)
                                        .color(Color32::WHITE),
                                )
                                .fill(Color32::from_rgb(178, 44, 58))
                                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(218, 68, 83)))
                                .min_size(Vec2::new(78.0, 22.0));
                                if ui
                                    .add_enabled(has_media && !busy, render_btn)
                                    .on_hover_text("Render / Export project using current settings")
                                    .clicked()
                                {
                                    trigger_render = true;
                                }
                            });
                        }
                        AppMode::BatchCrawler => {
                            let running = self.is_batch_running();
                            ui.label(RichText::new("Batch Root:").size(11.5).color(theme::text_secondary()));
                            let w = (ui.available_width() - 180.0).max(180.0);
                            let r = ui.add_enabled(
                                !running,
                                egui::TextEdit::singleline(&mut self.batch_root_input)
                                    .desired_width(w)
                                    .hint_text("Select folder to crawl..."),
                            );
                            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                self.trigger_batch_scan();
                            }
                            if ui
                                .add_enabled(!running && self.batch_root_dialog_rx.is_none(), egui::Button::new("Browse...").small())
                                .clicked()
                            {
                                self.open_batch_root_picker(ctx);
                            }
                            if ui
                                .add_enabled(!running && !self.batch_root_input.trim().is_empty(), egui::Button::new("Scan").small())
                                .clicked()
                            {
                                self.trigger_batch_scan();
                            }
                        }
                        AppMode::Combine => {
                            let exporting = self.is_exporting();
                            if ui
                                .add_enabled(!exporting && self.combine_dialog_rx.is_none(), egui::Button::new("+ Add Images / GIFs...").small())
                                .clicked()
                            {
                                self.open_combine_file_picker(ctx);
                            }
                            if !self.combine_items.is_empty()
                                && ui.add_enabled(!exporting, egui::Button::new("Clear All").small()).clicked()
                            {
                                self.combine_items.clear();
                                self.combine_selected_id = None;
                                self.combine_preview_tex = None;
                                self.combine_last_render_key = 0;
                            }
                        }
                    }
                });

                // Compact inline status/error banner when active
                if !matches!(self.banner, BannerState::Hidden) {
                    ui.add_space(3.0);
                    let (bg, border, txt_col, text) = match &self.banner {
                        BannerState::Loading { message, progress } => (
                            theme::cyan_dim_bg(),
                            theme::cyan(),
                            theme::cyan_bright(),
                            match progress {
                                Some(p) => format!("{message} ({:.0}%)", (p * 100.0).clamp(0.0, 100.0)),
                                None => message.clone(),
                            },
                        ),
                        BannerState::Success(m) => (
                            theme::emerald_fill(),
                            theme::emerald(),
                            theme::emerald_bright(),
                            m.clone(),
                        ),
                        BannerState::Error(m) => (
                            theme::crimson_bg(),
                            theme::crimson(),
                            theme::crimson_text(),
                            m.clone(),
                        ),
                        BannerState::Hidden => (Color32::TRANSPARENT, Color32::TRANSPARENT, Color32::WHITE, String::new()),
                    };
                    Frame::new()
                        .fill(bg)
                        .stroke(Stroke::new(1.0_f32, border))
                        .corner_radius(CornerRadius::same(2))
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(text).size(11.0).color(txt_col));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !matches!(self.banner, BannerState::Loading { .. })
                                        && ui.small_button("x").clicked()
                                    {
                                        self.banner = BannerState::Hidden;
                                    }
                                });
                            });
                        });
                }
            });

        if switch_to_standard {
            self.set_ui_layout_mode(theme::UiLayoutMode::Standard, ctx);
        }
        if open_settings_appearance {
            self.settings_tab = SettingsTab::ThemeColors;
            self.show_output_dir_window = true;
        }
        if trigger_render {
            self.open_export_save_dialog(ctx);
        }
    }

    pub(in crate::app) fn render_kdenlive_left_dock(&mut self, ctx: &egui::Context) {
        let mut pending_seek: Option<f64> = None;
        let mut pending_decouple: Option<usize> = None;
        let mut pending_remove_seg: Option<usize> = None;
        let mut pending_select_audio: Option<u64> = None;
        let mut pending_select_overlay: Option<u64> = None;

        egui::SidePanel::left("kdenlive_left_dock")
            .resizable(true)
            .default_width(292.0)
            .min_width(240.0)
            .max_width(440.0)
            .frame(
                Frame::new()
                    .fill(theme::bg_void())
                    .inner_margin(Margin {
                        left: 4,
                        right: 2,
                        top: 3,
                        bottom: 2,
                    }),
            )
            .show(ctx, |ui| {
                let dock_resp = theme::deck_frame()
                    .inner_margin(Margin::same(6))
                    .show(ui, |ui| {
                        let title = match self.kdenlive_left_tab {
                            KdenliveLeftTab::ProjectBin => "Project Bin",
                            KdenliveLeftTab::Effects => "Effects & Speed",
                            KdenliveLeftTab::Titles => "Titles & Captions",
                            KdenliveLeftTab::Overlays => "Overlays & Media",
                        };
                        let badge = match self.kdenlive_left_tab {
                            KdenliveLeftTab::ProjectBin => {
                                Some(format!("{} clip(s)", self.segments.len()))
                            }
                            KdenliveLeftTab::Effects => Some(format!(
                                "{} FX",
                                self.effects.len()
                                    + self.speed_regions.len()
                                    + self.audio_effect_regions.len()
                            )),
                            KdenliveLeftTab::Titles => None,
                            KdenliveLeftTab::Overlays => {
                                Some(format!("{} item(s)", self.overlays.len()))
                            }
                        };
                        theme::kdenlive_dock_header(ui, title, badge.as_deref());
                        ui.add_space(4.0);

                        let exporting = self.is_exporting();
                        let tab_bar_h = 30.0;
                        let scroll_h = (ui.available_height() - tab_bar_h - 6.0).max(120.0);

                        ScrollArea::vertical()
                            .id_salt("kdenlive_left_dock_scroll")
                            .max_height(scroll_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| match self.kdenlive_left_tab {
                                KdenliveLeftTab::ProjectBin => {
                                    // Action bar
                                    ui.horizontal_wrapped(|ui| {
                                        if ui
                                            .add_enabled(
                                                !exporting && self.add_clips_dialog_rx.is_none(),
                                                egui::Button::new("+ Clip").small(),
                                            )
                                            .on_hover_text("Add video, GIF, or image to timeline sequence")
                                            .clicked()
                                        {
                                            self.open_add_clips_picker(ctx);
                                        }
                                        if ui
                                            .add_enabled(
                                                !exporting && self.audio_dialog_rx.is_none(),
                                                egui::Button::new("+ Audio").small(),
                                            )
                                            .on_hover_text("Add external audio track")
                                            .clicked()
                                        {
                                            self.open_external_audio_picker(ctx);
                                        }
                                        if ui
                                            .add_enabled(
                                                !exporting && self.image_dialog_rx.is_none(),
                                                egui::Button::new("+ Overlay").small(),
                                            )
                                            .on_hover_text("Add image / GIF / video overlay")
                                            .clicked()
                                        {
                                            self.open_image_overlay_picker(ctx);
                                        }
                                    });

                                    ui.add_space(5.0);
                                    ui.separator();
                                    ui.add_space(4.0);

                                    // 1) Sequence Clips
                                    ui.label(
                                        RichText::new(format!("Sequence Clips ({})", self.segments.len()))
                                            .strong()
                                            .size(11.0)
                                            .color(theme::cyan_bright()),
                                    );
                                    if self.segments.is_empty() {
                                        ui.label(
                                            RichText::new("Drop videos/GIFs here or click + Clip.")
                                                .size(11.0)
                                                .color(theme::text_muted()),
                                        );
                                    } else {
                                        let spans = sequence_spans(&self.segments);
                                        let seg_count = self.segments.len();
                                        for (idx, seg) in self.segments.iter().enumerate() {
                                            let is_sel = idx == self.selected_segment_idx;
                                            let seg_start = spans.get(idx).map(|s| s.1).unwrap_or(0.0);
                                            let kind = if seg.is_freeze_frame() {
                                                "FRZ"
                                            } else if seg.is_still_image {
                                                "IMG"
                                            } else {
                                                "VID"
                                            };
                                            let has_aud = !seg.is_static_duration() && seg.audio_track.is_some();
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
                                                .corner_radius(CornerRadius::same(2))
                                                .inner_margin(Margin::symmetric(5, 3))
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        let lbl = format!(
                                                            "[{kind}] {} ({:.1}s)",
                                                            truncate_middle(&seg.display_name(), 16),
                                                            seg.duration_secs()
                                                        );
                                                        let r = ui
                                                            .selectable_label(is_sel, RichText::new(lbl).size(11.0))
                                                            .on_hover_text("Click to select • Double-click to jump playhead to start");
                                                        if r.clicked() {
                                                            self.selected_segment_idx = idx;
                                                        }
                                                        if r.double_clicked() {
                                                            pending_seek = Some(seg_start);
                                                        }
                                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                            if seg_count > 1 && ui.small_button("x").clicked() {
                                                                pending_remove_seg = Some(idx);
                                                            }
                                                            if has_aud
                                                                && ui
                                                                    .small_button("Decouple")
                                                                    .on_hover_text("Detach this clip's audio onto timeline")
                                                                    .clicked()
                                                            {
                                                                pending_decouple = Some(idx);
                                                            }
                                                        });
                                                    });
                                                });
                                            ui.add_space(2.0);
                                        }
                                    }

                                    ui.add_space(6.0);

                                    // 2) Audio Tracks (including decoupled main clip audio!)
                                    ui.label(
                                        RichText::new(format!("Audio Tracks ({})", self.external_audios.len()))
                                            .strong()
                                            .size(11.0)
                                            .color(theme::emerald_bright()),
                                    );
                                    if self.external_audios.is_empty() {
                                        ui.label(
                                            RichText::new("None (click + Audio or Decouple a clip).")
                                                .size(10.5)
                                                .color(theme::text_muted()),
                                        );
                                    } else {
                                        for ext in &self.external_audios {
                                            let is_sel = self.selected_audio_id == Some(ext.id);
                                            let lbl = format!(
                                                "[AUD] {} ({:.0}%)",
                                                truncate_middle(&ext.name, 18),
                                                ext.volume * 100.0
                                            );
                                            if ui
                                                .selectable_label(is_sel, RichText::new(lbl).size(11.0))
                                                .clicked()
                                            {
                                                pending_select_audio = Some(ext.id);
                                            }
                                        }
                                    }

                                    ui.add_space(6.0);

                                    // 3) Overlays
                                    ui.label(
                                        RichText::new(format!("Overlays ({})", self.overlays.len()))
                                            .strong()
                                            .size(11.0)
                                            .color(theme::violet()),
                                    );
                                    if self.overlays.is_empty() {
                                        ui.label(
                                            RichText::new("None (drop media on Monitor or click + Overlay).")
                                                .size(10.5)
                                                .color(theme::text_muted()),
                                        );
                                    } else {
                                        for ov in &self.overlays {
                                            let is_sel = self.selected_overlay_id == Some(ov.id);
                                            let lbl = format!("[OVL] {}", truncate_middle(&ov.name, 20));
                                            if ui
                                                .selectable_label(is_sel, RichText::new(lbl).size(11.0))
                                                .clicked()
                                            {
                                                pending_select_overlay = Some(ov.id);
                                            }
                                        }
                                    }
                                }
                                KdenliveLeftTab::Effects => {
                                    self.render_effects_controls(ui, ctx, exporting);
                                }
                                KdenliveLeftTab::Titles => {
                                    self.render_text_editor_controls(ui, ctx, exporting);
                                }
                                KdenliveLeftTab::Overlays => {
                                    self.render_images_controls(ui, ctx, exporting);
                                }
                            });

                        ui.add_space(4.0);
                        ui.separator();
                        ui.add_space(2.0);

                        // Authentic Kdenlive QDockWidget bottom tabs
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            for (tab, lbl) in [
                                (KdenliveLeftTab::ProjectBin, "Project Bin"),
                                (KdenliveLeftTab::Effects, "Effects"),
                                (KdenliveLeftTab::Titles, "Titles"),
                                (KdenliveLeftTab::Overlays, "Overlays"),
                            ] {
                                let active = self.kdenlive_left_tab == tab;
                                if ui
                                    .selectable_label(
                                        active,
                                        RichText::new(lbl).size(11.0).color(if active {
                                            Color32::WHITE
                                        } else {
                                            theme::text_secondary()
                                        }),
                                    )
                                    .clicked()
                                {
                                    self.kdenlive_left_tab = tab;
                                }
                            }
                        });
                    });
                let _ = dock_resp;
            });

        if let Some(t) = pending_seek {
            self.player.seek_to(t, ctx);
        }
        if let Some(idx) = pending_decouple {
            self.decouple_segment_audio(idx, ctx);
        }
        if let Some(idx) = pending_remove_seg {
            self.remove_segment_at(idx, ctx);
        }
        if let Some(id) = pending_select_audio {
            self.selected_audio_id = Some(id);
            self.side_tab = SideTab::Export;
            self.refresh_selected_audio_inputs(true);
        }
        if let Some(id) = pending_select_overlay {
            self.selected_overlay_id = Some(id);
            self.kdenlive_left_tab = KdenliveLeftTab::Overlays;
        }
    }

    pub(in crate::app) fn render_kdenlive_status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("kdenlive_status_bar")
            .exact_height(22.0)
            .frame(
                Frame::new()
                    .fill(theme::bg_panel())
                    .stroke(Stroke::new(1.0_f32, theme::border_well()))
                    .inner_margin(Margin::symmetric(8, 2)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let tool_txt = match self.kdenlive_tool {
                        KdenliveTimelineTool::Select => "Tool: Select (S)",
                        KdenliveTimelineTool::Razor => "Tool: Razor (X) — Click video clip to split",
                    };
                    ui.label(
                        RichText::new(tool_txt)
                            .monospace()
                            .size(10.5)
                            .color(if self.kdenlive_tool == KdenliveTimelineTool::Razor {
                                theme::crimson_text()
                            } else {
                                theme::cyan_bright()
                            }),
                    );
                    ui.separator();
                    let pos = if self.scrubbing {
                        self.scrub_value
                    } else {
                        self.player.position_secs()
                    };
                    let dur = self.player.duration_secs().max(0.0);
                    ui.label(
                        RichText::new(format!(
                            "{} / {}  (f{})",
                            format_timestamp(pos, true),
                            format_timestamp(dur, true),
                            self.player.current_frame()
                        ))
                        .monospace()
                        .size(10.5)
                        .color(theme::text_primary()),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new(format!(
                            "{} clip(s) • {} audio • Zoom {:.1}×",
                            self.segments.len(),
                            self.external_audios.len(),
                            self.timeline_zoom
                        ))
                        .size(10.5)
                        .color(theme::text_secondary()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("Kdenlive UI")
                                        .monospace()
                                        .size(10.0)
                                        .color(theme::cyan_bright()),
                                )
                                .frame(false),
                            )
                            .on_hover_text("Click to configure UI layout or switch back to Standard UI")
                            .clicked()
                        {
                            self.settings_tab = SettingsTab::ThemeColors;
                            self.show_output_dir_window = true;
                        }
                    });
                });
            });
    }

    pub(in crate::app) fn render_top_panel(&mut self, ctx: &egui::Context) {
        if theme::is_kdenlive_ui() {
            self.render_kdenlive_top_panel(ctx);
            return;
        }
        egui::TopBottomPanel::top("source_panel")
            .frame(
                Frame::new()
                    .fill(theme::bg_void())
                    .inner_margin(Margin::symmetric(14, 10)),
            )
            .show(ctx, |ui| {
                let card_resp = theme::deck_frame()
                    .inner_margin(Margin::symmetric(14, 9))
                    .show(ui, |ui| {
                        // Branded CLIPATRON9000 header
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("CLIPATRON")
                                    .monospace()
                                    .strong()
                                    .size(16.0)
                                    .color(theme::text_primary()),
                            );
                            Frame::new()
                                .fill(theme::cyan_dim_bg())
                                .stroke(Stroke::new(1.0_f32, theme::cyan()))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(5, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("9000")
                                            .monospace()
                                            .strong()
                                            .size(12.0)
                                            .color(theme::cyan_bright()),
                                    );
                                });

                            ui.add_space(10.0);
                            ui.separator();
                            ui.add_space(6.0);

                            // Mode switcher: Clip Editor (default) | Batch Crawler | Combine
                            let switching_disabled = self.is_exporting();
                            ui.add_enabled_ui(!switching_disabled, |ui| {
                                let single_active = self.app_mode == AppMode::SingleClip;
                                let batch_active = self.app_mode == AppMode::BatchCrawler;
                                let combine_active = self.app_mode == AppMode::Combine;

                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Clip Editor").strong().size(12.0).color(
                                                if single_active {
                                                    Color32::WHITE
                                                } else {
                                                    theme::text_secondary()
                                                },
                                            ),
                                        )
                                        .fill(if single_active {
                                            theme::cyan_fill()
                                        } else {
                                            theme::bg_btn_idle()
                                        })
                                        .stroke(if single_active {
                                            Stroke::new(1.2_f32, theme::cyan())
                                        } else {
                                            Stroke::new(1.0_f32, theme::border_well())
                                        })
                                        .min_size(Vec2::new(98.0, 24.0)),
                                    )
                                    .on_hover_text("Single video / GIF trimmer & editor (default)")
                                    .clicked()
                                {
                                    self.app_mode = AppMode::SingleClip;
                                }

                                let batch_label = if !self.batch_items.is_empty() {
                                    format!("Batch Editor ({})", self.batch_items.len())
                                } else {
                                    "Batch Editor".to_string()
                                };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(batch_label).strong().size(12.0).color(
                                                if batch_active {
                                                    Color32::WHITE
                                                } else {
                                                    theme::text_secondary()
                                                },
                                            ),
                                        )
                                        .fill(if batch_active {
                                            theme::cyan_fill()
                                        } else {
                                            theme::bg_btn_idle()
                                        })
                                        .stroke(if batch_active {
                                            Stroke::new(1.2_f32, theme::cyan())
                                        } else {
                                            Stroke::new(1.0_f32, theme::border_well())
                                        })
                                        .min_size(Vec2::new(118.0, 24.0)),
                                    )
                                    .on_hover_text("Crawl subdirectories for videos, animated images, and image sequences to batch-convert")
                                    .clicked()
                                {
                                    if self.player.is_playing() {
                                        self.player.pause();
                                    }
                                    self.app_mode = AppMode::BatchCrawler;
                                }

                                let combine_label = if !self.combine_items.is_empty() {
                                    format!("Combine ({})", self.combine_items.len())
                                } else {
                                    "Combine".to_string()
                                };
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(combine_label).strong().size(12.0).color(
                                                if combine_active {
                                                    Color32::WHITE
                                                } else {
                                                    theme::text_secondary()
                                                },
                                            ),
                                        )
                                        .fill(if combine_active {
                                            theme::cyan_fill()
                                        } else {
                                            theme::bg_btn_idle()
                                        })
                                        .stroke(if combine_active {
                                            Stroke::new(1.2_f32, theme::cyan())
                                        } else {
                                            Stroke::new(1.0_f32, theme::border_well())
                                        })
                                        .min_size(Vec2::new(96.0, 24.0)),
                                    )
                                    .on_hover_text("Combine images & GIFs side-by-side, stacked, or on top of each other with flip/mirror & loop sync")
                                    .clicked()
                                {
                                    if self.player.is_playing() {
                                        self.player.pause();
                                    }
                                    self.combine_last_tick = Some(Instant::now());
                                    self.app_mode = AppMode::Combine;
                                }
                            });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                // Application Settings button (Output Directory, Export Defaults & Theme Colors)
                                let settings_open = self.show_output_dir_window;
                                let has_out_dir = self.global_output_dir.is_some();
                                let settings_btn = ui.add(
                                    egui::Button::new(
                                        RichText::new("Settings")
                                            .strong()
                                            .size(11.5)
                                            .color(if settings_open {
                                                Color32::WHITE
                                            } else if has_out_dir {
                                                theme::cyan_bright()
                                            } else {
                                                theme::text_primary()
                                            }),
                                    )
                                    .fill(if settings_open {
                                        theme::cyan_fill()
                                    } else {
                                        theme::bg_btn_idle()
                                    })
                                    .stroke(Stroke::new(
                                        1.0_f32,
                                        if settings_open || has_out_dir {
                                            theme::cyan()
                                        } else {
                                            theme::border_well()
                                        },
                                    ))
                                    .min_size(Vec2::new(78.0, 24.0)),
                                );
                                let settings_hover = match &self.global_output_dir {
                                    Some(p) => format!(
                                        "Application Settings (Default Directory, Export Defaults, Theme Colors)\nOutput Directory: {}",
                                        p.display()
                                    ),
                                    None => "Application Settings: configure default output directory, default export video/image settings, and theme colors".to_string(),
                                };
                                if settings_btn.on_hover_text(settings_hover).clicked() {
                                    self.show_output_dir_window = !self.show_output_dir_window;
                                }

                                // Project Save / Load / New controls (autosaves automatically every 3s & on exit)
                                if ui
                                    .add_enabled(
                                        !self.is_exporting(),
                                        egui::Button::new(RichText::new("New").size(11.0))
                                            .min_size(Vec2::new(40.0, 24.0)),
                                    )
                                    .on_hover_text("Start a fresh project and clear autosave")
                                    .clicked()
                                {
                                    self.reset_new_project();
                                }
                                if ui
                                    .add_enabled(
                                        !self.is_exporting() && self.project_load_dialog_rx.is_none(),
                                        egui::Button::new(RichText::new("Load").size(11.0))
                                            .min_size(Vec2::new(46.0, 24.0)),
                                    )
                                    .on_hover_text("Load a saved .clipatron.json project")
                                    .clicked()
                                {
                                    self.open_project_load_dialog(ctx);
                                }
                                if ui
                                    .add_enabled(
                                        !self.is_exporting() && self.project_save_dialog_rx.is_none(),
                                        egui::Button::new(RichText::new("Save").size(11.0))
                                            .min_size(Vec2::new(46.0, 24.0)),
                                    )
                                    .on_hover_text("Save project state to a .clipatron.json file (Ctrl+S). Session also autosaves automatically!")
                                    .clicked()
                                {
                                    self.open_project_save_dialog(ctx);
                                }
                                if last_autosave_file_path().is_file()
                                    && ui
                                        .add_enabled(
                                            !self.is_exporting(),
                                            egui::Button::new(
                                                RichText::new("Load Last Autosave")
                                                    .size(11.0)
                                                    .color(theme::amber()),
                                            )
                                            .min_size(Vec2::new(118.0, 24.0)),
                                        )
                                        .on_hover_text("Restore the most recent autosaved session (available after clean export exits too)")
                                        .clicked()
                                {
                                    if let Ok(saved) = load_project_from_path(&last_autosave_file_path()) {
                                        self.apply_project_state(saved, ctx, false);
                                    }
                                }

                                ui.add_space(6.0);

                                if self.is_exporting() {
                                    ui.label(
                                        RichText::new("Exporting...")
                                            .size(11.0)
                                            .color(theme::amber()),
                                    );
                                } else if self.is_loading() {
                                    ui.label(
                                        RichText::new("Loading...")
                                            .size(11.0)
                                            .color(theme::cyan()),
                                    );
                                }
                            });
                        });

                        ui.add_space(6.0);

                        // Mode-specific top input bar
                        match self.app_mode {
                            AppMode::SingleClip => {
                                // Source input row
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Source")
                                            .strong()
                                            .color(theme::cyan()),
                                    );

                                    let busy = self.is_loading() || self.is_exporting();
                                    let has_clips = !self.segments.is_empty();
                                    let browse_width = 86.0;
                                    let add_clip_width = 92.0;
                                    let append_width = if has_clips { 74.0 } else { 0.0 };
                                    let action_width = 78.0;
                                    let extra_gap = if has_clips { 34.0 } else { 26.0 };
                                    let input_width = (ui.available_width()
                                        - browse_width
                                        - add_clip_width
                                        - append_width
                                        - action_width
                                        - extra_gap)
                                        .max(150.0);

                                    let input_id = Id::new("source_url_or_path_input");
                                    let response = ui.add_enabled(
                                        !busy,
                                        egui::TextEdit::singleline(&mut self.source_input)
                                            .id(input_id)
                                            .desired_width(input_width)
                                            .hint_text("Paste a video, GIF, or image URL/path..."),
                                    );

                                    if self.focus_source_next_frame {
                                        response.request_focus();
                                        self.focus_source_next_frame = false;
                                    }

                                    if response.lost_focus()
                                        && ui.input(|i| i.key_pressed(Key::Enter))
                                    {
                                        let src = self.source_input.clone();
                                        self.trigger_load(src, ctx);
                                    }

                                    let browse_btn = ui.add_enabled(
                                        !busy && self.file_dialog_rx.is_none(),
                                        egui::Button::new("Browse...")
                                            .min_size(Vec2::new(browse_width, 28.0)),
                                    );
                                    if browse_btn
                                        .on_hover_text("Load a video, GIF, or image (Ctrl+O)")
                                        .clicked()
                                    {
                                        self.open_file_picker(ctx);
                                    }

                                    let add_clip_btn = ui.add_enabled(
                                        !busy && self.add_clips_dialog_rx.is_none(),
                                        egui::Button::new(
                                            RichText::new("+ Add Clip...")
                                                .color(theme::cyan_bright()),
                                        )
                                        .fill(theme::cyan_dim_bg())
                                        .stroke(Stroke::new(1.0_f32, theme::cyan()))
                                        .min_size(Vec2::new(add_clip_width, 28.0)),
                                    );
                                    let add_clip_resp = add_clip_btn.on_hover_text(
                                        "Append one or more videos, GIFs, or images to play right after the current clip(s)",
                                    );
                                    if add_clip_resp.clicked() {
                                        self.open_add_clips_picker(ctx);
                                    }

                                    if self.is_loading() {
                                        let cancel_btn = ui.add(
                                            egui::Button::new(
                                                RichText::new("Cancel")
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(theme::crimson_fill())
                                            .stroke(Stroke::new(1.0_f32, theme::crimson()))
                                            .min_size(Vec2::new(action_width, 28.0)),
                                        );
                                        if cancel_btn.clicked() {
                                            self.cancel_load();
                                        }
                                    } else {
                                        if has_clips {
                                            let append_btn = ui.add_enabled(
                                                !self.is_exporting(),
                                                egui::Button::new(
                                                    RichText::new("+ Add")
                                                        .strong()
                                                        .color(Color32::WHITE),
                                                )
                                                .fill(theme::violet_dim_bg())
                                                .stroke(Stroke::new(1.0_f32, theme::violet()))
                                                .min_size(Vec2::new(append_width, 28.0)),
                                            );
                                            if append_btn
                                                .on_hover_text(
                                                    "Append the URL or file path in Source to the end of the sequence",
                                                )
                                                .clicked()
                                            {
                                                let src = self.source_input.clone();
                                                self.trigger_append_load(src, ctx);
                                            }
                                        }
                                        let load_btn = ui.add_enabled(
                                            !self.is_exporting(),
                                            egui::Button::new(
                                                RichText::new("Load")
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(theme::cyan_fill())
                                            .stroke(Stroke::new(1.0_f32, theme::cyan()))
                                            .min_size(Vec2::new(action_width, 28.0)),
                                        );
                                        if load_btn
                                            .on_hover_text("Load source (replaces current clip sequence)")
                                            .clicked()
                                        {
                                            let src = self.source_input.clone();
                                            self.trigger_load(src, ctx);
                                        }
                                    }
                                });
                            }
                            AppMode::BatchCrawler => {
                                // Root folder crawler input row
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Folder")
                                            .strong()
                                            .color(theme::cyan()),
                                    );

                                    let busy = self.is_batch_running();
                                    let browse_width = 122.0;
                                    let action_width = 88.0;
                                    let input_width =
                                        (ui.available_width() - browse_width - action_width - 20.0)
                                            .max(180.0);

                                    let input_id = Id::new("batch_root_folder_input");
                                    let response = ui.add_enabled(
                                        !busy,
                                        egui::TextEdit::singleline(&mut self.batch_root_input)
                                            .id(input_id)
                                            .desired_width(input_width)
                                            .hint_text("Choose or paste a root folder to crawl all subdirectories (or drop a folder here)..."),
                                    );

                                    if self.focus_source_next_frame {
                                        response.request_focus();
                                        self.focus_source_next_frame = false;
                                    }

                                    if response.lost_focus()
                                        && ui.input(|i| i.key_pressed(Key::Enter))
                                    {
                                        self.trigger_batch_scan();
                                    }

                                    let browse_btn = ui.add_enabled(
                                        !busy && self.batch_root_dialog_rx.is_none(),
                                        egui::Button::new("Browse Folder...")
                                            .min_size(Vec2::new(browse_width, 28.0)),
                                    );
                                    if browse_btn
                                        .on_hover_text("Pick a root folder to recursively crawl (Ctrl+O)")
                                        .clicked()
                                    {
                                        self.open_batch_root_picker(ctx);
                                    }

                                    let scan_btn = ui.add_enabled(
                                        !busy,
                                        egui::Button::new(
                                            RichText::new("Scan").strong().color(Color32::WHITE),
                                        )
                                        .fill(theme::cyan_fill())
                                        .stroke(Stroke::new(1.0_f32, theme::cyan()))
                                        .min_size(Vec2::new(action_width, 28.0)),
                                    );
                                    if scan_btn.clicked() {
                                        self.trigger_batch_scan();
                                    }
                                });
                            }
                            AppMode::Combine => {
                                ui.horizontal(|ui| {
                                    let busy = self.is_exporting();
                                    if ui
                                        .add_enabled(
                                            !busy && self.combine_dialog_rx.is_none(),
                                            egui::Button::new(
                                                RichText::new("+ Add Images / GIFs...")
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(theme::cyan_fill())
                                            .stroke(Stroke::new(1.0_f32, theme::cyan()))
                                            .min_size(Vec2::new(160.0, 28.0)),
                                        )
                                        .on_hover_text(
                                            "Pick images, GIFs, WebPs, or clips to combine (Ctrl+O or drag & drop)",
                                        )
                                        .clicked()
                                    {
                                        self.open_combine_file_picker(ctx);
                                    }

                                    ui.separator();
                                    ui.label(
                                        RichText::new("Layout")
                                            .size(11.5)
                                            .color(theme::text_secondary()),
                                    );
                                    ui.add_enabled_ui(!busy, |ui| {
                                        for lay in CombineLayout::ALL {
                                            if ui
                                                .selectable_value(
                                                    &mut self.combine_layout,
                                                    lay,
                                                    lay.label(),
                                                )
                                                .changed()
                                            {
                                                self.combine_last_render_key = 0;
                                            }
                                        }
                                    });

                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if !self.combine_items.is_empty()
                                            && ui
                                                .add_enabled(
                                                    !busy,
                                                    egui::Button::new("Clear All")
                                                        .min_size(Vec2::new(76.0, 26.0)),
                                                )
                                                .clicked()
                                        {
                                            self.combine_items.clear();
                                            self.combine_selected_id = None;
                                            self.combine_preview_tex = None;
                                            self.combine_last_render_key = 0;
                                        }
                                    });
                                });
                            }
                        }
                    });

                theme::paint_top_glow_line(
                    ui.painter(),
                    card_resp.response.rect,
                    theme::cyan(),
                    theme::violet(),
                );

                // Inline banner (loading / success / error)
                match &self.banner {
                    BannerState::Hidden => {}
                    BannerState::Loading { message, progress } => {
                        ui.add_space(7.0);
                        Frame::new()
                            .fill(theme::cyan_dim_bg())
                            .stroke(Stroke::new(1.0_f32, theme::cyan()))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(Margin::symmetric(12, 7))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(
                                        RichText::new(message)
                                            .color(theme::cyan_bright()),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if let Some(p) = progress {
                                            ui.add(
                                                ProgressBar::new(*p)
                                                    .fill(theme::cyan())
                                                    .desired_width(200.0)
                                                    .desired_height(12.0),
                                            );
                                        }
                                    });
                                });
                            });
                    }
                    BannerState::Success(msg) => {
                        let text = msg.clone();
                        let mut dismiss = false;
                        ui.add_space(7.0);
                        Frame::new()
                            .fill(theme::emerald_fill())
                            .stroke(Stroke::new(1.0_f32, theme::emerald()))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(Margin::symmetric(12, 7))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(text)
                                            .color(theme::emerald_bright()),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("Dismiss").clicked() {
                                            dismiss = true;
                                        }
                                    });
                                });
                            });
                        if dismiss {
                            self.banner = BannerState::Hidden;
                        }
                    }
                    BannerState::Error(err) => {
                        let err_text = err.clone();
                        let mut dismiss = false;
                        ui.add_space(7.0);
                        Frame::new()
                            .fill(theme::crimson_bg())
                            .stroke(Stroke::new(1.0_f32, theme::crimson()))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(Margin::symmetric(12, 7))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(err_text)
                                            .color(theme::crimson_text()),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("Dismiss").clicked() {
                                            dismiss = true;
                                        }
                                    });
                                });
                            });
                        if dismiss {
                            self.banner = BannerState::Hidden;
                        }
                    }
                }
            });
    }
}
