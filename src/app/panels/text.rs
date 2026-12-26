use super::super::*;

impl ClipatronApp {
    pub(in crate::app) fn render_text_editor_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        exporting: bool,
    ) {
        ui.add_enabled_ui(!exporting, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::section_heading("TEXT OVERLAY"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let on = self.caption.is_enabled();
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
                        .on_hover_text("Toggle text overlay ON / OFF")
                        .clicked()
                    {
                        self.caption.toggle_enabled();
                    }
                });
            });
            ui.add_space(6.0);

            // Simultaneous text type toggles: Above Video | Top / Bottom | Free Floating | Demotivational
            let mut above_on = self.caption.is_above_enabled();
            let mut top_bot_on = self.caption.is_top_bottom_enabled();
            let mut free_on = self.caption.is_free_enabled();
            let mut poster_on = self.caption.is_poster_enabled();

            ui.horizontal_wrapped(|ui| {
                if ui
                    .toggle_value(&mut above_on, RichText::new("Above Video").size(11.0))
                    .on_hover_text("Add a caption banner above the video (can be combined with other text modes)")
                    .changed()
                {
                    if self.caption.mode == CaptionMode::Off && above_on {
                        self.caption.switch_mode(CaptionMode::AboveContent);
                    }
                    self.caption.above_enabled = above_on;
                    if !above_on && self.caption.mode == CaptionMode::AboveContent {
                        if top_bot_on || free_on || poster_on {
                            self.caption.mode = CaptionMode::OnContent;
                        } else {
                            self.caption.mode = CaptionMode::Off;
                        }
                    }
                }
                if ui
                    .toggle_value(&mut top_bot_on, RichText::new("Top / Bottom").size(11.0))
                    .on_hover_text("Classic top & bottom caption text on the video (can combine with other text modes)")
                    .changed()
                {
                    if self.caption.mode == CaptionMode::Off && top_bot_on {
                        self.caption.switch_mode(CaptionMode::OnContent);
                        self.caption.free_position = false;
                    }
                    self.caption.top_bottom_enabled = top_bot_on;
                    if !top_bot_on && self.caption.mode == CaptionMode::OnContent && !self.caption.free_position {
                        if free_on {
                            self.caption.free_position = true;
                        } else if above_on {
                            self.caption.mode = CaptionMode::AboveContent;
                        } else if !poster_on {
                            self.caption.mode = CaptionMode::Off;
                        }
                    }
                }
                if ui
                    .toggle_value(&mut free_on, RichText::new("Free Floating").size(11.0))
                    .on_hover_text(
                        "Place one or more text labels anywhere on the frame — drag to move, resize corners, or rotate",
                    )
                    .changed()
                {
                    if self.caption.mode == CaptionMode::Off && free_on {
                        self.caption.switch_mode(CaptionMode::OnContent);
                        self.caption.free_position = true;
                    }
                    self.caption.free_enabled = free_on;
                    if free_on && self.selected_free_text_id == FREE_TEXT_NONE {
                        self.selected_free_text_id = 0;
                    }
                    if !free_on && self.caption.mode == CaptionMode::OnContent && self.caption.free_position {
                        if top_bot_on {
                            self.caption.free_position = false;
                        } else if above_on {
                            self.caption.mode = CaptionMode::AboveContent;
                        } else if !poster_on {
                            self.caption.mode = CaptionMode::Off;
                        }
                    }
                }
                if ui
                    .toggle_value(&mut poster_on, RichText::new("Demotivational").size(11.0))
                    .on_hover_text(
                        "Classic demotivational poster frame: centers the clip in a black matte with a crisp white border and Title + Subtitle underneath",
                    )
                    .changed()
                {
                    // Preserve explicit states of any other currently active text layers
                    self.caption.above_enabled = above_on;
                    self.caption.top_bottom_enabled = top_bot_on;
                    self.caption.free_enabled = free_on;
                    self.caption.poster_enabled = poster_on;
                    if poster_on && self.caption.mode == CaptionMode::Off {
                        self.caption.mode = CaptionMode::OnContent;
                    } else if !poster_on && !above_on && !top_bot_on && !free_on {
                        self.caption.mode = CaptionMode::Off;
                    }
                }
            });

            if self.caption.mode == CaptionMode::Off {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(
                        "Text overlay is OFF. Click ON above or toggle any combination of 'Above Video', 'Top / Bottom', 'Free Floating', and 'Demotivational'.",
                    )
                    .size(11.5)
                    .color(Color32::from_rgb(138, 146, 162)),
                );
                return;
            }

            ui.add_space(6.0);
            let dur_max = self.player.duration_secs().max(0.1);
            let cur_pos = self.player.position_secs().clamp(0.0, dur_max);
            let clip_s = self.trim_start_secs;
            let clip_e = self.trim_end_secs.max(clip_s + 0.1);
            let mut jump_to_text_kf: Option<f64> = None;
            let mut scan_fonts_clicked = false;
            let mut pick_custom_font_clicked = false;
            let sys_fonts_snapshot = self.font_catalog.system_fonts().to_vec();
            let font_picker_busy = self.font_dialog_rx.is_some();

            // 1) Above Video Banner section
            if self.caption.is_above_enabled() {
                theme::well_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("ABOVE VIDEO BANNER")
                            .monospace()
                            .strong()
                            .size(10.5)
                            .color(theme::cyan()),
                    );
                    ui.add(
                        egui::TextEdit::multiline(&mut self.caption.caption_text)
                            .desired_rows(2)
                            .desired_width(ui.available_width())
                            .hint_text("Type text to display above the video (emojis supported)..."),
                    );
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        ui.add_sized([48.0, 18.0], egui::Label::new(RichText::new("Color").size(11.0)));
                        egui::color_picker::color_edit_button_srgb(
                            ui,
                            &mut self.caption.above_text_color,
                        );
                        for (name, rgb) in [
                            ("Black", [0u8, 0, 0]),
                            ("White", [255u8, 255, 255]),
                            ("Yellow", [255u8, 232, 48]),
                            ("Red", [235u8, 52, 52]),
                        ] {
                            let swatch = ui.add(
                                egui::Button::new("")
                                    .fill(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                    .min_size(Vec2::new(16.0, 16.0)),
                            );
                            if swatch.on_hover_text(name).clicked() {
                                self.caption.above_text_color = rgb;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.add_sized([48.0, 18.0], egui::Label::new(RichText::new("BG").size(11.0)));
                        egui::color_picker::color_edit_button_srgb(
                            ui,
                            &mut self.caption.banner_bg_color,
                        );
                        for (name, rgb) in [
                            ("White", [255u8, 255, 255]),
                            ("Black", [0u8, 0, 0]),
                            ("Dark Slate", [28u8, 31, 38]),
                        ] {
                            let swatch = ui.add(
                                egui::Button::new("")
                                    .fill(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                    .min_size(Vec2::new(16.0, 16.0)),
                            );
                            if swatch.on_hover_text(name).clicked() {
                                self.caption.banner_bg_color = rgb;
                            }
                        }
                    });
                    ui.add_space(2.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Position");
                        for pos in crate::caption::BannerPosition::ALL {
                            ui.selectable_value(
                                &mut self.caption.banner_position,
                                pos,
                                pos.label(),
                            );
                        }
                    });
                    render_text_outline_controls(ui, &mut self.caption.above_outline);
                    render_text_block_style_controls(
                        ui,
                        "above_block_style",
                        &mut self.caption.above_block_style,
                        &mut self.caption.font,
                        &mut self.caption.emoji_style,
                        &mut self.font_filter,
                        &sys_fonts_snapshot,
                        font_picker_busy,
                        &mut scan_fonts_clicked,
                        &mut pick_custom_font_clicked,
                    );
                    ui.add_space(2.0);
                    ui.checkbox(&mut self.caption.banner_grow_height, "Grow banner height")
                        .on_hover_text(
                            "ON: top caption banner expands taller freely at full font size.\nOFF: auto-shrinks font size to keep the top banner compact.",
                        );
                });
                ui.add_space(5.0);
            }

            // 2) Top / Bottom section
            if self.caption.is_top_bottom_enabled() {
                theme::well_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("TOP / BOTTOM TEXT")
                                .monospace()
                                .strong()
                                .size(10.5)
                                .color(theme::cyan()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .checkbox(&mut self.caption.top_bottom_timed, "On Timeline")
                                .on_hover_text("Toggle ON to control when Top/Bottom text appears on the timeline (OFF = always visible)")
                                .changed()
                                && self.caption.top_bottom_timed
                                && self.caption.top_bottom_start_secs.is_none()
                            {
                                self.caption.top_bottom_start_secs = Some(cur_pos);
                                self.caption.top_bottom_end_secs = Some((cur_pos + 3.0).min(dur_max));
                            }
                        });
                    });
                    ui.add(
                        egui::TextEdit::multiline(&mut self.caption.top_text)
                            .desired_rows(2)
                            .desired_width(ui.available_width())
                            .hint_text("Top text (emojis supported)"),
                    );
                    ui.add_space(3.0);
                    ui.add(
                        egui::TextEdit::multiline(&mut self.caption.bottom_text)
                            .desired_rows(2)
                            .desired_width(ui.available_width())
                            .hint_text("Bottom text (optional)"),
                    );
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        ui.add_sized([48.0, 18.0], egui::Label::new(RichText::new("Color").size(11.0)));
                        egui::color_picker::color_edit_button_srgb(
                            ui,
                            &mut self.caption.top_bottom_text_color,
                        );
                        for (name, rgb) in [
                            ("White", [255u8, 255, 255]),
                            ("Black", [0u8, 0, 0]),
                            ("Yellow", [255u8, 232, 48]),
                            ("Red", [235u8, 52, 52]),
                        ] {
                            let swatch = ui.add(
                                egui::Button::new("")
                                    .fill(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                    .min_size(Vec2::new(16.0, 16.0)),
                            );
                            if swatch.on_hover_text(name).clicked() {
                                self.caption.top_bottom_text_color = rgb;
                            }
                        }
                    });
                    ui.add_space(2.0);
                    render_text_outline_controls(ui, &mut self.caption.top_bottom_outline);
                    if self.caption.top_bottom_timed {
                        ui.add_space(3.0);
                        ui.horizontal_wrapped(|ui| {
                            let mut s = self.caption.top_bottom_start_secs.unwrap_or(0.0);
                            let mut e = self
                                .caption
                                .top_bottom_end_secs
                                .unwrap_or(self.trim_end_secs.max(s + 0.1));
                            ui.label("Show");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut s)
                                        .range(0.0..=(e - 0.05).max(0.0))
                                        .speed(0.05)
                                        .suffix("s")
                                        .max_decimals(2),
                                )
                                .changed()
                            {
                                self.caption.top_bottom_start_secs = Some(s);
                            }
                            if ui.small_button("Start").on_hover_text("Set to Clip Start").clicked() {
                                self.caption.top_bottom_start_secs = Some(clip_s);
                            }
                            ui.label("to");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut e)
                                        .range((s + 0.05).min(dur_max)..=dur_max)
                                        .speed(0.05)
                                        .suffix("s")
                                        .max_decimals(2),
                                )
                                .changed()
                            {
                                self.caption.top_bottom_end_secs = Some(e);
                            }
                            if ui.small_button("End").on_hover_text("Set to Clip End").clicked() {
                                self.caption.top_bottom_end_secs = Some(clip_e.max(s + 0.05));
                            }
                        });
                        if let Some(jt) = render_timed_text_transform_controls(
                            ui,
                            "tb_text_xf",
                            &mut self.txt_xf,
                            &mut self.caption.top_bottom_fade_in_secs,
                            &mut self.caption.top_bottom_fade_out_secs,
                            &mut self.caption.top_bottom_keyframes,
                            &mut self.caption.top_bottom_applied_transforms,
                            &mut self.caption.top_bottom_item_effects,
                            EvaluatedOverlayPose {
                                pos_x: 0.5,
                                pos_y: 0.5,
                                scale: 1.0,
                                rotation_deg: 0.0,
                                opacity: 1.0,
                            },
                            self.caption.top_bottom_start_secs,
                            self.caption.top_bottom_end_secs,
                            0.1,
                            4.0,
                            cur_pos,
                            dur_max,
                            clip_s,
                            clip_e,
                        ) {
                            jump_to_text_kf = Some(jt);
                        }
                    }
                    render_text_block_style_controls(
                        ui,
                        "tb_block_style",
                        &mut self.caption.top_bottom_block_style,
                        &mut self.caption.font,
                        &mut self.caption.emoji_style,
                        &mut self.font_filter,
                        &sys_fonts_snapshot,
                        font_picker_busy,
                        &mut scan_fonts_clicked,
                        &mut pick_custom_font_clicked,
                    );
                });
                ui.add_space(5.0);
            }

            // 3) Free Floating section
            if self.caption.is_free_enabled() {
                theme::well_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("FREE FLOATING TEXT")
                                .monospace()
                                .strong()
                                .size(10.5)
                                .color(theme::violet()),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .small_button("+ Add Text")
                                .on_hover_text("Add another independent floating text label")
                                .clicked()
                            {
                                let new_id = self.next_free_text_id;
                                self.next_free_text_id += 1;
                                let n = self.caption.extra_free_texts.len();
                                let y_off = (0.25 + (n as f32 * 0.18)) % 0.65;
                                self.caption.extra_free_texts.push(FloatingTextItem {
                                    id: new_id,
                                    text: format!("Text {}", n + 2),
                                    pos_x: 0.5,
                                    pos_y: (0.20 + y_off).clamp(0.15, 0.85),
                                    size_scale: self.caption.free_size_scale,
                                    rotation_deg: 0.0,
                                    opacity: 1.0,
                                    text_color: self.caption.free_text_color,
                                    outline: self.caption.free_primary_outline,
                                    enabled: true,
                                    wrap: self.caption.free_wrap,
                                    style: self.caption.style,
                                    timed: false,
                                    start_secs: None,
                                    end_secs: None,
                                    keyframes: Vec::new(),
                                    applied_transforms: Vec::new(),
                                    visual_fx: TextVisualFx::default(),
                                    fade_in_secs: 0.0,
                                    fade_out_secs: 0.0,
                                    item_effects: Vec::new(),
                                    block_style: crate::caption::TextBlockStyle::default(),
                                    background: crate::caption::TextBackgroundSettings::default(),
                                    animation: crate::caption::TextAnimationKind::None,
                                    anim_duration_secs: 0.55,
                                });
                                self.selected_free_text_id = new_id;
                            }
                        });
                    });

                    // Ensure selected_free_text_id points to a valid block (preserve FREE_TEXT_NONE when deselected!)
                    if self.selected_free_text_id != FREE_TEXT_NONE
                        && self.selected_free_text_id != 0
                        && !self
                            .caption
                            .extra_free_texts
                            .iter()
                            .any(|it| it.id == self.selected_free_text_id)
                    {
                        self.selected_free_text_id = FREE_TEXT_NONE;
                    }

                    // Compact selector chips when there are multiple floating text blocks or none selected
                    if !self.caption.extra_free_texts.is_empty()
                        || self.selected_free_text_id == FREE_TEXT_NONE
                    {
                        ui.add_space(3.0);
                        let mut remove_primary = false;
                        let mut remove_extra: Option<u64> = None;
                        ui.horizontal_wrapped(|ui| {
                            let p_has_fx = self.caption.free_primary_fx.is_active()
                                || self.caption.has_free_primary_motion();
                            let p_fx_tag = if p_has_fx { " ✦" } else { "" };
                            let p_preview = if self.caption.free_text.trim().is_empty() {
                                format!("#1 (empty){p_fx_tag}")
                            } else {
                                format!(
                                    "#1 {}{p_fx_tag}",
                                    truncate_middle(self.caption.free_text.trim(), 12)
                                )
                            };
                            if ui
                                .selectable_label(self.selected_free_text_id == 0, p_preview)
                                .clicked()
                            {
                                self.selected_free_text_id = 0;
                            }
                            if ui
                                .small_button("×")
                                .on_hover_text("Remove floating text #1")
                                .clicked()
                            {
                                remove_primary = true;
                            }
                            for (idx, it) in self.caption.extra_free_texts.iter_mut().enumerate() {
                                let it_fx_tag = if it.visual_fx.is_active() || it.has_motion_animation()
                                {
                                    " ✦"
                                } else {
                                    ""
                                };
                                let lbl = if it.text.trim().is_empty() {
                                    format!("#{} (empty){it_fx_tag}", idx + 2)
                                } else {
                                    format!(
                                        "#{} {}{it_fx_tag}",
                                        idx + 2,
                                        truncate_middle(it.text.trim(), 12)
                                    )
                                };
                                ui.checkbox(&mut it.enabled, "");
                                if ui
                                    .selectable_label(self.selected_free_text_id == it.id, lbl)
                                    .clicked()
                                {
                                    self.selected_free_text_id = it.id;
                                }
                                if ui
                                    .small_button("×")
                                    .on_hover_text("Remove this floating text")
                                    .clicked()
                                {
                                    remove_extra = Some(it.id);
                                }
                            }
                        });
                        if remove_primary {
                            self.push_undo_now();
                            let gm = TimelineGroupMember::TimedText(TimedTextTarget::FreePrimary);
                            self.group_selection.remove(&gm);
                            self.timeline_groups.remove(&gm);
                            self.caption.delete_free_primary();
                            self.selected_free_text_id = FREE_TEXT_NONE;
                        } else if let Some(rid) = remove_extra {
                            self.push_undo_now();
                            let gm = TimelineGroupMember::TimedText(TimedTextTarget::ExtraFree(rid));
                            self.group_selection.remove(&gm);
                            self.timeline_groups.remove(&gm);
                            self.caption.delete_extra_free(rid);
                            if self.selected_free_text_id == rid {
                                self.selected_free_text_id = FREE_TEXT_NONE;
                            }
                        }
                        ui.add_space(4.0);
                    }

                    // Active floating text editor (primary id == 0 or selected extra block)
                    let sel_id = self.selected_free_text_id;
                    if sel_id == 0 {
                        ui.add(
                            egui::TextEdit::multiline(&mut self.caption.free_text)
                                .desired_rows(2)
                                .desired_width(ui.available_width())
                                .hint_text("Type text and drag it anywhere on the video..."),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Pos X"));
                            let mut x_pct = self.caption.pos_x * 100.0;
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 68.0).max(56.0);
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
                                self.caption.pos_x = (x_pct / 100.0).clamp(-5.0, 6.0);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Pos Y"));
                            let mut y_pct = self.caption.pos_y * 100.0;
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 68.0).max(56.0);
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
                                self.caption.pos_y = (y_pct / 100.0).clamp(-5.0, 6.0);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Size"));
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 92.0).max(50.0);
                            ui.add(
                                egui::Slider::new(&mut self.caption.free_size_scale, 0.3..=3.0)
                                    .clamping(egui::SliderClamping::Never)
                                    .show_value(false),
                            );
                            ui.add(
                                egui::DragValue::new(&mut self.caption.free_size_scale)
                                    .range(0.05..=100.0)
                                    .speed(0.05)
                                    .fixed_decimals(2)
                                    .suffix("x"),
                            )
                            .on_hover_text("Independent size multiplier for this Free Floating text (0.05x–100x; does not affect captions)");
                            if (self.caption.free_size_scale - 1.0).abs() > 0.01
                                && ui.small_button("1x").clicked()
                            {
                                self.caption.free_size_scale = 1.0;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Rotate"));
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 62.0).max(60.0);
                            ui.add(
                                egui::Slider::new(
                                    &mut self.caption.free_rotation_deg,
                                    -180.0..=180.0,
                                )
                                .clamping(egui::SliderClamping::Never)
                                .show_value(false),
                            );
                            ui.add(
                                egui::DragValue::new(&mut self.caption.free_rotation_deg)
                                    .range(-36000.0..=36000.0)
                                    .speed(1.0)
                                    .fixed_decimals(0)
                                    .suffix("°"),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new(RichText::new("Color").size(11.0)));
                            egui::color_picker::color_edit_button_srgb(
                                ui,
                                &mut self.caption.free_text_color,
                            );
                            for (name, rgb) in [
                                ("White", [255u8, 255, 255]),
                                ("Black", [0u8, 0, 0]),
                                ("Yellow", [255u8, 232, 48]),
                                ("Red", [235u8, 52, 52]),
                            ] {
                                let swatch = ui.add(
                                    egui::Button::new("")
                                        .fill(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                        .min_size(Vec2::new(16.0, 16.0)),
                                );
                                if swatch.on_hover_text(name).clicked() {
                                    self.caption.free_text_color = rgb;
                                }
                            }
                        });
                        ui.add_space(2.0);
                        render_text_outline_controls(ui, &mut self.caption.free_primary_outline);
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(&mut self.caption.free_wrap, "Wrap text")
                                .on_hover_text("ON: automatically wrap long lines to fit video width.\nOFF: keep each line unwrapped.");
                            if ui
                                .checkbox(&mut self.caption.free_primary_timed, "On Timeline")
                                .on_hover_text("Show this text on the bottom timeline and control when it appears")
                                .changed()
                            {
                                if self.caption.free_primary_timed {
                                    if self.caption.free_primary_start_secs.is_none()
                                        || self.caption.free_primary_end_secs.is_none()
                                    {
                                        let def_s = if cur_pos >= dur_max - 0.15 {
                                            (dur_max - 3.0).max(clip_s).max(0.0)
                                        } else {
                                            cur_pos
                                        };
                                        let def_e = (def_s + 3.0).min(dur_max).max((def_s + 0.1).min(dur_max));
                                        self.caption.free_primary_start_secs = Some(def_s);
                                        self.caption.free_primary_end_secs = Some(def_e);
                                    }
                                } else {
                                    self.caption.free_primary_start_secs = None;
                                    self.caption.free_primary_end_secs = None;
                                }
                            }
                            if ui.small_button("Center").clicked() {
                                self.caption.pos_x = 0.5;
                                self.caption.pos_y = 0.5;
                                self.caption.free_rotation_deg = 0.0;
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            let mut s = self.caption.free_primary_start_secs.unwrap_or(clip_s);
                            let mut e = self
                                .caption
                                .free_primary_end_secs
                                .unwrap_or(clip_e.max(s + 0.1));
                            ui.label("Show");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut s)
                                        .range(0.0..=(e - 0.05).max(0.0))
                                        .speed(0.05)
                                        .suffix("s")
                                        .max_decimals(2),
                                )
                                .changed()
                            {
                                self.caption.free_primary_timed = true;
                                self.caption.free_primary_start_secs = Some(s);
                                if self.caption.free_primary_end_secs.is_none() {
                                    self.caption.free_primary_end_secs = Some(e);
                                }
                            }
                            if ui.small_button("Start").on_hover_text("Set to Clip Start & show on timeline").clicked() {
                                self.caption.free_primary_timed = true;
                                self.caption.free_primary_start_secs = Some(clip_s);
                                if self.caption.free_primary_end_secs.is_none() {
                                    self.caption.free_primary_end_secs = Some(clip_e.max(clip_s + 0.05));
                                }
                            }
                            if ui.small_button("Now").on_hover_text("Set start to playhead & show on timeline").clicked() {
                                let ns = cur_pos.min((e - 0.05).max(0.0));
                                self.caption.free_primary_timed = true;
                                self.caption.free_primary_start_secs = Some(ns);
                                if self.caption.free_primary_end_secs.is_none() {
                                    self.caption.free_primary_end_secs = Some(e.max(ns + 0.05));
                                }
                            }
                            ui.label("→");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut e)
                                        .range((s + 0.05).min(dur_max)..=dur_max)
                                        .speed(0.05)
                                        .suffix("s")
                                        .max_decimals(2),
                                )
                                .changed()
                            {
                                self.caption.free_primary_timed = true;
                                self.caption.free_primary_end_secs = Some(e);
                                if self.caption.free_primary_start_secs.is_none() {
                                    self.caption.free_primary_start_secs = Some(s);
                                }
                            }
                            if ui.small_button("Now").on_hover_text("Set end to playhead & show on timeline").clicked() {
                                let ne = cur_pos.max(s + 0.05).min(dur_max);
                                self.caption.free_primary_timed = true;
                                self.caption.free_primary_end_secs = Some(ne);
                                if self.caption.free_primary_start_secs.is_none() {
                                    self.caption.free_primary_start_secs = Some(s);
                                }
                            }
                            if ui.small_button("End").on_hover_text("Set to Clip End & show on timeline").clicked() {
                                self.caption.free_primary_timed = true;
                                self.caption.free_primary_end_secs = Some(clip_e.max(s + 0.05));
                                if self.caption.free_primary_start_secs.is_none() {
                                    self.caption.free_primary_start_secs = Some(s);
                                }
                            }
                        });
                        render_text_visual_fx_controls(
                            ui,
                            "free_primary_vfx",
                            &mut self.caption.free_primary_fx,
                        );
                        render_text_block_style_controls(
                            ui,
                            "free_primary_block_style",
                            &mut self.caption.free_primary_block_style,
                            &mut self.caption.font,
                            &mut self.caption.emoji_style,
                            &mut self.font_filter,
                            &sys_fonts_snapshot,
                            font_picker_busy,
                            &mut scan_fonts_clicked,
                            &mut pick_custom_font_clicked,
                        );
                        render_text_bg_and_anim_controls(
                            ui,
                            "free_primary_bg_anim",
                            &mut self.caption.free_primary_bg,
                            &mut self.caption.free_primary_anim,
                            &mut self.caption.free_primary_anim_duration,
                        );
                        ui.add_space(3.0);
                        {
                            let fx_cnt = self.caption.free_primary_item_effects.iter().filter(|e| e.enabled).count();
                            let btn_lbl = if fx_cnt > 0 {
                                format!("Open Item Timeline (Effects: {fx_cnt})...")
                            } else {
                                "Open Item Timeline (Effects)...".to_string()
                            };
                            if ui
                                .button(RichText::new(btn_lbl).size(11.0).color(theme::cyan_bright()))
                                .on_hover_text("Add and edit timed visual effects (Zoom, Shake, Blur, Glitch, Lost Media, etc.) on this text block's own internal timeline")
                                .clicked()
                            {
                                self.item_timeline_target = Some(ItemTimelineTarget::FreePrimaryText);
                            }
                        }
                        if let Some(jt) = render_timed_text_transform_controls(
                            ui,
                            "free_primary_text_xf",
                            &mut self.txt_xf,
                            &mut self.caption.free_primary_fade_in_secs,
                            &mut self.caption.free_primary_fade_out_secs,
                            &mut self.caption.free_primary_keyframes,
                            &mut self.caption.free_primary_applied_transforms,
                            &mut self.caption.free_primary_item_effects,
                            EvaluatedOverlayPose {
                                pos_x: self.caption.pos_x,
                                pos_y: self.caption.pos_y,
                                scale: self.caption.free_size_scale,
                                rotation_deg: self.caption.free_rotation_deg,
                                opacity: self.caption.free_primary_opacity,
                            },
                            if self.caption.free_primary_timed {
                                self.caption.free_primary_start_secs
                            } else {
                                None
                            },
                            if self.caption.free_primary_timed {
                                self.caption.free_primary_end_secs
                            } else {
                                None
                            },
                            0.1,
                            20.0,
                            cur_pos,
                            dur_max,
                            clip_s,
                            clip_e,
                        ) {
                            jump_to_text_kf = Some(jt);
                        }
                    } else if let Some(it) = self
                        .caption
                        .extra_free_texts
                        .iter_mut()
                        .find(|i| i.id == sel_id)
                    {
                        ui.add(
                            egui::TextEdit::multiline(&mut it.text)
                                .desired_rows(2)
                                .desired_width(ui.available_width())
                                .hint_text("Type floating text..."),
                        );
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Pos X"));
                            let mut x_pct = it.pos_x * 100.0;
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 68.0).max(56.0);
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
                                it.pos_x = (x_pct / 100.0).clamp(-5.0, 6.0);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Pos Y"));
                            let mut y_pct = it.pos_y * 100.0;
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 68.0).max(56.0);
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
                                it.pos_y = (y_pct / 100.0).clamp(-5.0, 6.0);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Size"));
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 62.0).max(60.0);
                            ui.add(
                                egui::Slider::new(&mut it.size_scale, 0.3..=3.0)
                                    .clamping(egui::SliderClamping::Never)
                                    .show_value(false),
                            );
                            ui.add(
                                egui::DragValue::new(&mut it.size_scale)
                                    .range(0.05..=100.0)
                                    .speed(0.05)
                                    .fixed_decimals(2)
                                    .suffix("x"),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new("Rotate"));
                            ui.spacing_mut().slider_width =
                                (ui.available_width() - 62.0).max(60.0);
                            ui.add(
                                egui::Slider::new(&mut it.rotation_deg, -180.0..=180.0)
                                    .clamping(egui::SliderClamping::Never)
                                    .show_value(false),
                            );
                            ui.add(
                                egui::DragValue::new(&mut it.rotation_deg)
                                    .range(-36000.0..=36000.0)
                                    .speed(1.0)
                                    .fixed_decimals(0)
                                    .suffix("°"),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.add_sized([44.0, 18.0], egui::Label::new(RichText::new("Color").size(11.0)));
                            ui.color_edit_button_srgb(&mut it.text_color);
                            for (name, rgb) in [
                                ("White", [255u8, 255, 255]),
                                ("Black", [0u8, 0, 0]),
                                ("Yellow", [255u8, 232, 48]),
                                ("Red", [235u8, 52, 52]),
                            ] {
                                let swatch = ui.add(
                                    egui::Button::new("")
                                        .fill(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                        .min_size(Vec2::new(16.0, 16.0)),
                                );
                                if swatch.on_hover_text(name).clicked() {
                                    it.text_color = rgb;
                                }
                            }
                        });
                        ui.add_space(2.0);
                        render_text_outline_controls(ui, &mut it.outline);
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(&mut it.wrap, "Wrap text")
                                .on_hover_text("ON: automatically wrap long lines to fit video width.\nOFF: keep each line unwrapped.");
                            if ui
                                .checkbox(&mut it.timed, "On Timeline")
                                .on_hover_text("Show this text on the bottom timeline and control when it appears")
                                .changed()
                            {
                                if it.timed {
                                    if it.start_secs.is_none() || it.end_secs.is_none() {
                                        let def_s = if cur_pos >= dur_max - 0.15 {
                                            (dur_max - 3.0).max(clip_s).max(0.0)
                                        } else {
                                            cur_pos
                                        };
                                        let def_e = (def_s + 3.0).min(dur_max).max((def_s + 0.1).min(dur_max));
                                        it.start_secs = Some(def_s);
                                        it.end_secs = Some(def_e);
                                    }
                                } else {
                                    it.start_secs = None;
                                    it.end_secs = None;
                                }
                            }
                            if ui.small_button("Center").clicked() {
                                it.pos_x = 0.5;
                                it.pos_y = 0.5;
                                it.rotation_deg = 0.0;
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            let mut s = it.start_secs.unwrap_or(clip_s);
                            let mut e = it.end_secs.unwrap_or(clip_e.max(s + 0.1));
                            ui.label("Show");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut s)
                                        .range(0.0..=(e - 0.05).max(0.0))
                                        .speed(0.05)
                                        .suffix("s")
                                        .max_decimals(2),
                                )
                                .changed()
                            {
                                it.timed = true;
                                it.start_secs = Some(s);
                                if it.end_secs.is_none() {
                                    it.end_secs = Some(e);
                                }
                            }
                            if ui.small_button("Start").on_hover_text("Set to Clip Start & show on timeline").clicked() {
                                it.timed = true;
                                it.start_secs = Some(clip_s);
                                if it.end_secs.is_none() {
                                    it.end_secs = Some(clip_e.max(clip_s + 0.05));
                                }
                            }
                            if ui.small_button("Now").on_hover_text("Set start to playhead & show on timeline").clicked() {
                                let ns = cur_pos.min((e - 0.05).max(0.0));
                                it.timed = true;
                                it.start_secs = Some(ns);
                                if it.end_secs.is_none() {
                                    it.end_secs = Some(e.max(ns + 0.05));
                                }
                            }
                            ui.label("→");
                            if ui
                                .add(
                                    egui::DragValue::new(&mut e)
                                        .range((s + 0.05).min(dur_max)..=dur_max)
                                        .speed(0.05)
                                        .suffix("s")
                                        .max_decimals(2),
                                )
                                .changed()
                            {
                                it.timed = true;
                                it.end_secs = Some(e);
                                if it.start_secs.is_none() {
                                    it.start_secs = Some(s);
                                }
                            }
                            if ui.small_button("Now").on_hover_text("Set end to playhead & show on timeline").clicked() {
                                let ne = cur_pos.max(s + 0.05).min(dur_max);
                                it.timed = true;
                                it.end_secs = Some(ne);
                                if it.start_secs.is_none() {
                                    it.start_secs = Some(s);
                                }
                            }
                            if ui.small_button("End").on_hover_text("Set to Clip End & show on timeline").clicked() {
                                it.timed = true;
                                it.end_secs = Some(clip_e.max(s + 0.05));
                                if it.start_secs.is_none() {
                                    it.start_secs = Some(s);
                                }
                            }
                        });
                        render_text_visual_fx_controls(
                            ui,
                            &format!("extra_free_vfx_{}", it.id),
                            &mut it.visual_fx,
                        );
                        render_text_block_style_controls(
                            ui,
                            &format!("extra_free_bs_{}", it.id),
                            &mut it.block_style,
                            &mut self.caption.font,
                            &mut self.caption.emoji_style,
                            &mut self.font_filter,
                            &sys_fonts_snapshot,
                            font_picker_busy,
                            &mut scan_fonts_clicked,
                            &mut pick_custom_font_clicked,
                        );
                        render_text_bg_and_anim_controls(
                            ui,
                            &format!("extra_free_bganim_{}", it.id),
                            &mut it.background,
                            &mut it.animation,
                            &mut it.anim_duration_secs,
                        );
                        ui.add_space(3.0);
                        {
                            let fx_cnt = it.item_effects.iter().filter(|e| e.enabled).count();
                            let btn_lbl = if fx_cnt > 0 {
                                format!("Open Item Timeline (Effects: {fx_cnt})...")
                            } else {
                                "Open Item Timeline (Effects)...".to_string()
                            };
                            if ui
                                .button(RichText::new(btn_lbl).size(11.0).color(theme::cyan_bright()))
                                .on_hover_text("Add and edit timed visual effects (Zoom, Shake, Blur, Glitch, Lost Media, etc.) on this text block's own internal timeline")
                                .clicked()
                            {
                                self.item_timeline_target = Some(ItemTimelineTarget::ExtraFreeText(it.id));
                            }
                        }
                        let base_p = it.base_pose();
                        if let Some(jt) = render_timed_text_transform_controls(
                            ui,
                            &format!("extra_free_text_xf_{}", it.id),
                            &mut self.txt_xf,
                            &mut it.fade_in_secs,
                            &mut it.fade_out_secs,
                            &mut it.keyframes,
                            &mut it.applied_transforms,
                            &mut it.item_effects,
                            base_p,
                            if it.timed { it.start_secs } else { None },
                            if it.timed { it.end_secs } else { None },
                            0.1,
                            20.0,
                            cur_pos,
                            dur_max,
                            clip_s,
                            clip_e,
                        ) {
                            jump_to_text_kf = Some(jt);
                        }
                    } else {
                        ui.label(
                            RichText::new("No text block selected — click a block above or on the video to edit it.")
                                .size(10.5)
                                .color(theme::text_muted()),
                        );
                    }
                });
            }

            // 4) Demotivational Poster Frame section
            if self.caption.is_poster_enabled() {
                ui.add_space(6.0);
                theme::well_frame().show(ui, |ui| {
                    ui.label(
                        RichText::new("DEMOTIVATIONAL POSTER")
                            .monospace()
                            .strong()
                            .size(10.5)
                            .color(theme::amber()),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Title").size(11.0).strong());
                        egui::color_picker::color_edit_button_srgb(
                            ui,
                            &mut self.caption.poster_title_color,
                        );
                        ui.label("Size");
                        ui.add(
                            egui::DragValue::new(&mut self.caption.poster_title_scale)
                                .range(0.1..=10.0)
                                .speed(0.05)
                                .suffix("×")
                                .max_decimals(2),
                        );
                    });
                    ui.add(
                        egui::TextEdit::singleline(&mut self.caption.poster_title)
                            .desired_width(ui.available_width())
                            .hint_text("MOTIVATION"),
                    );
                    render_text_block_style_controls(
                        ui,
                        "poster_title_style",
                        &mut self.caption.poster_title_style,
                        &mut self.caption.font,
                        &mut self.caption.emoji_style,
                        &mut self.font_filter,
                        &sys_fonts_snapshot,
                        font_picker_busy,
                        &mut scan_fonts_clicked,
                        &mut pick_custom_font_clicked,
                    );

                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Subtitle").size(11.0).strong());
                        egui::color_picker::color_edit_button_srgb(
                            ui,
                            &mut self.caption.poster_subtitle_color,
                        );
                        ui.label("Size");
                        ui.add(
                            egui::DragValue::new(&mut self.caption.poster_subtitle_scale)
                                .range(0.1..=10.0)
                                .speed(0.05)
                                .suffix("×")
                                .max_decimals(2),
                        );
                    });
                    ui.add(
                        egui::TextEdit::multiline(&mut self.caption.poster_subtitle)
                            .desired_rows(2)
                            .desired_width(ui.available_width())
                            .hint_text("If you want to generate memes, you must first try."),
                    );
                    render_text_block_style_controls(
                        ui,
                        "poster_subtitle_style",
                        &mut self.caption.poster_subtitle_style,
                        &mut self.caption.font,
                        &mut self.caption.emoji_style,
                        &mut self.font_filter,
                        &sys_fonts_snapshot,
                        font_picker_busy,
                        &mut scan_fonts_clicked,
                        &mut pick_custom_font_clicked,
                    );

                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Matte");
                        egui::color_picker::color_edit_button_srgb(
                            ui,
                            &mut self.caption.poster_bg_color,
                        );
                        ui.label("Border");
                        egui::color_picker::color_edit_button_srgb(
                            ui,
                            &mut self.caption.poster_border_color,
                        );
                        ui.add(
                            egui::DragValue::new(&mut self.caption.poster_border_px)
                                .range(0.0..=32.0)
                                .speed(0.2)
                                .suffix("px")
                                .max_decimals(1),
                        )
                        .on_hover_text("Border thickness (0 = hidden)");
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Inner Gap");
                        ui.add(
                            egui::DragValue::new(&mut self.caption.poster_gap_px)
                                .range(0.0..=40.0)
                                .speed(0.25)
                                .suffix("px")
                                .max_decimals(1),
                        )
                        .on_hover_text("Dark gap between the video and the border line");
                        ui.label("Padding");
                        let mut pad_pct = self.caption.poster_pad_pct * 100.0;
                        if ui
                            .add(
                                egui::DragValue::new(&mut pad_pct)
                                    .range(3.0..=45.0)
                                    .speed(0.5)
                                    .suffix("%")
                                    .max_decimals(0),
                            )
                            .on_hover_text("Outer matte padding around the video")
                            .changed()
                        {
                            self.caption.poster_pad_pct = (pad_pct / 100.0).clamp(0.03, 0.45);
                        }
                    });
                });
            }

            if let Some(t) = jump_to_text_kf {
                self.player.seek_to(t, ctx);
            }
            if scan_fonts_clicked {
                let count = self.font_catalog.rescan_system_fonts();
                self.font_scan_status = Some(format!("Found {count} system fonts"));
            }
            if pick_custom_font_clicked {
                self.open_custom_font_picker(ctx);
            }
            if let Some(msg) = &self.font_scan_status {
                ui.label(RichText::new(msg).size(10.0).color(theme::emerald_bright()));
            }

            ui.add_space(6.0);

            // Dynamic Size Scale (for Above Banner & Top/Bottom; Free Floating blocks have per-item Size)
            let (ref_w, ref_h) = self
                .player
                .media_info()
                .map(|m| (m.width, m.height))
                .unwrap_or((1280, 720));
            let est_px = compute_dynamic_font_px(ref_w, ref_h, self.caption.size_scale);

            if self.caption.is_above_enabled() || self.caption.is_top_bottom_enabled() {
                ui.horizontal_wrapped(|ui| {
                    ui.label("Banner Size");
                    ui.spacing_mut().slider_width = 86.0;
                    ui.add(
                        egui::Slider::new(&mut self.caption.size_scale, 0.3..=3.0)
                            .clamping(egui::SliderClamping::Never)
                            .show_value(false),
                    );
                    ui.add(
                        egui::DragValue::new(&mut self.caption.size_scale)
                            .range(0.05..=100.0)
                            .speed(0.05)
                            .fixed_decimals(2)
                            .suffix("x"),
                    )
                    .on_hover_text("Caption font size multiplier for Above Video & Top/Bottom text");
                    if (self.caption.size_scale - 1.0).abs() > 0.01 && ui.small_button("1x").clicked() {
                        self.caption.size_scale = 1.0;
                    }
                });
                ui.label(
                    RichText::new(format!(
                        "Auto-scales (~{:.0} px at {}×{})",
                        est_px, ref_w, ref_h
                    ))
                    .size(10.5)
                    .color(theme::text_secondary()),
                );
            }

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Clear All Text").clicked() {
                    self.caption.caption_text.clear();
                    self.caption.top_text.clear();
                    self.caption.bottom_text.clear();
                    self.caption.free_text.clear();
                    self.caption.extra_free_texts.clear();
                    self.selected_free_text_id = 0;
                }
            });
        });
    }
}

pub(in crate::app) struct TextTransformUiState {
    kind: OverlayTransformKind,
    from_secs: f64,
    to_secs: f64,
    start_rot: f32,
    end_rot: f32,
    start_x: f32,
    start_y: f32,
    end_x: f32,
    end_y: f32,
    start_scale: f32,
    end_scale: f32,
    start_opacity: f32,
    end_opacity: f32,
}

impl Default for TextTransformUiState {
    fn default() -> Self {
        Self {
            kind: OverlayTransformKind::Rotate,
            from_secs: 0.0,
            to_secs: 2.0,
            start_rot: 0.0,
            end_rot: 360.0,
            start_x: 0.2,
            start_y: 0.5,
            end_x: 0.8,
            end_y: 0.5,
            start_scale: 0.8,
            end_scale: 1.8,
            start_opacity: 1.0,
            end_opacity: 0.0,
        }
    }
}

pub(in crate::app) fn render_text_outline_controls(ui: &mut egui::Ui, outline: &mut TextOutlineSettings) {
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut outline.enabled, RichText::new("Outline").size(11.0));
        if outline.enabled {
            egui::color_picker::color_edit_button_srgb(ui, &mut outline.color);
            for (name, rgb) in [
                ("Black", [0u8, 0, 0]),
                ("White", [255u8, 255, 255]),
                ("Red", [235u8, 48, 48]),
            ] {
                let swatch = ui.add(
                    egui::Button::new("")
                        .fill(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                        .min_size(Vec2::new(14.0, 14.0)),
                );
                if swatch.on_hover_text(name).clicked() {
                    outline.color = rgb;
                }
            }
            ui.add(
                egui::DragValue::new(&mut outline.thickness)
                    .range(0.3..=2.5)
                    .speed(0.05)
                    .fixed_decimals(1)
                    .suffix("x"),
            )
            .on_hover_text("Outline thickness multiplier for this text block");
            ui.checkbox(&mut outline.outline_emojis, "Outline Emojis")
                .on_hover_text("Turn OFF to keep emojis clean without a thick outline around them");
        }
    });
}

#[allow(clippy::too_many_arguments)]
pub(in crate::app) fn render_text_block_style_controls(
    ui: &mut egui::Ui,
    id_salt: &str,
    bs: &mut crate::caption::TextBlockStyle,
    default_font: &mut FontChoice,
    default_emoji: &mut EmojiStyle,
    font_filter: &mut String,
    sys_fonts: &[FontChoice],
    font_picker_busy: bool,
    scan_clicked: &mut bool,
    file_clicked: &mut bool,
) {
    ui.add_space(3.0);
    // Single unified Font + Emoji dropdowns right next to the text controls (no duplicate menus, no "Default" option!)
    let mut active_font = bs.font.clone().unwrap_or_else(|| default_font.clone());
    let mut font_changed = false;
    let filter_lower = font_filter.trim().to_ascii_lowercase();
    let combo_w = (ui.available_width() - 48.0).clamp(110.0, 210.0);

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Font").size(11.0));
        egui::ComboBox::from_id_salt((id_salt, "font"))
            .width(combo_w)
            .truncate()
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .selected_text(active_font.label())
            .show_ui(ui, |ui| {
                ui.add(
                    egui::TextEdit::singleline(font_filter)
                        .desired_width(200.0)
                        .hint_text("Filter fonts..."),
                );
                ui.separator();
                let mut picked = false;
                for bf in BuiltinFont::ALL {
                    let choice = FontChoice::Builtin(bf);
                    if filter_lower.is_empty()
                        || choice.label().to_ascii_lowercase().contains(&filter_lower)
                    {
                        if ui
                            .selectable_value(&mut active_font, choice.clone(), choice.label())
                            .clicked()
                        {
                            font_changed = true;
                            picked = true;
                        }
                    }
                }
                if !sys_fonts.is_empty() {
                    ui.separator();
                    for choice in sys_fonts {
                        if filter_lower.is_empty()
                            || choice.label().to_ascii_lowercase().contains(&filter_lower)
                        {
                            if ui
                                .selectable_value(&mut active_font, choice.clone(), choice.label())
                                .clicked()
                            {
                                font_changed = true;
                                picked = true;
                            }
                        }
                    }
                }
                if picked {
                    ui.memory_mut(|m| m.close_popup());
                }
            });
        if ui
            .small_button("Scan")
            .on_hover_text("Scan installed OS system fonts")
            .clicked()
        {
            *scan_clicked = true;
        }
        if ui
            .add_enabled(!font_picker_busy, egui::Button::new("File...").small())
            .on_hover_text("Load custom .ttf / .otf font")
            .clicked()
        {
            *file_clicked = true;
        }
    });
    if font_changed {
        bs.font = Some(active_font);
    }

    let mut active_emoji = bs.emoji_style.unwrap_or(*default_emoji);
    let mut emoji_changed = false;
    let emoji_w = (ui.available_width() - 52.0).clamp(110.0, 175.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Emoji").size(11.0));
        egui::ComboBox::from_id_salt((id_salt, "emoji"))
            .width(emoji_w)
            .truncate()
            .selected_text(active_emoji.label())
            .show_ui(ui, |ui| {
                for es in EmojiStyle::ALL {
                    if ui
                        .selectable_value(&mut active_emoji, es, es.label())
                        .clicked()
                    {
                        emoji_changed = true;
                    }
                }
            });
    });
    if emoji_changed {
        bs.emoji_style = Some(active_emoji);
    }

    ui.horizontal_wrapped(|ui| {
        ui.toggle_value(&mut bs.style.bold, RichText::new("B").strong())
            .on_hover_text("Bold");
        ui.toggle_value(&mut bs.style.italic, RichText::new("I").italics())
            .on_hover_text("Italic");
        ui.toggle_value(&mut bs.style.underline, RichText::new("U").underline())
            .on_hover_text("Underline");
        ui.toggle_value(&mut bs.style.strikethrough, RichText::new("S").strikethrough())
            .on_hover_text("Strikethrough");
        ui.checkbox(&mut bs.uppercase, "CAPS");
        ui.separator();
        for al in crate::caption::TextAlign::ALL {
            ui.selectable_value(&mut bs.text_align, al, al.label());
        }
    });
}

pub(in crate::app) fn render_text_bg_and_anim_controls(
    ui: &mut egui::Ui,
    id_salt: &str,
    bg: &mut crate::caption::TextBackgroundSettings,
    anim: &mut crate::caption::TextAnimationKind,
    anim_dur: &mut f32,
) {
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut bg.enabled, "Background Box");
        if bg.enabled {
            egui::color_picker::color_edit_button_srgb(ui, &mut bg.color);
            ui.add(egui::Slider::new(&mut bg.opacity, 0.05..=1.0).show_value(false));
            ui.add(
                egui::DragValue::new(&mut bg.padding_px)
                    .range(0.0..=64.0)
                    .speed(0.5)
                    .suffix("px"),
            );
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Transition");
        egui::ComboBox::from_id_salt((id_salt, "anim"))
            .width(116.0)
            .truncate()
            .selected_text(anim.label())
            .show_ui(ui, |ui| {
                for kind in crate::caption::TextAnimationKind::ALL {
                    ui.selectable_value(anim, kind, kind.label());
                }
            });
        if *anim != crate::caption::TextAnimationKind::None {
            ui.add(
                egui::DragValue::new(anim_dur)
                    .range(0.05..=3600.0)
                    .speed(0.05)
                    .suffix("s"),
            )
            .on_hover_text("Transition duration in seconds");
        }
    });
}

pub(in crate::app) fn render_text_visual_fx_controls(ui: &mut egui::Ui, id_salt: &str, fx: &mut TextVisualFx) {
    ui.add_space(3.0);
    let tags = fx.active_tags();
    let header_text = if tags.is_empty() {
        "Text Effects".to_string()
    } else {
        format!("Text Effects ({})", tags.join(" • "))
    };
    egui::CollapsingHeader::new(
        RichText::new(header_text)
            .monospace()
            .size(10.0)
            .color(if tags.is_empty() {
                theme::cyan()
            } else {
                theme::emerald_bright()
            }),
    )
    .id_salt(id_salt)
    .default_open(fx.is_active())
    .show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.toggle_value(&mut fx.invert, RichText::new("Invert").size(10.5))
                .on_hover_text("Invert colors of this text block");
            ui.toggle_value(&mut fx.grayscale, RichText::new("Grayscale").size(10.5))
                .on_hover_text("Desaturate this text block to grayscale");
            if fx.is_active()
                && ui
                    .small_button("Reset")
                    .on_hover_text("Clear all visual effects on this text block")
                    .clicked()
            {
                *fx = TextVisualFx::default();
            }
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.add_sized([54.0, 18.0], egui::Label::new(RichText::new("Blur").size(10.5)));
            ui.spacing_mut().slider_width = (ui.available_width() - 68.0).max(52.0);
            ui.add(
                egui::Slider::new(&mut fx.blur, 0.0..=12.0)
                    .clamping(egui::SliderClamping::Never)
                    .show_value(false),
            );
            ui.add(
                egui::DragValue::new(&mut fx.blur)
                    .range(0.0..=80.0)
                    .speed(0.1)
                    .fixed_decimals(1),
            );
        });
        ui.horizontal(|ui| {
            ui.add_sized([54.0, 18.0], egui::Label::new(RichText::new("RGB Split").size(10.5)));
            ui.spacing_mut().slider_width = (ui.available_width() - 68.0).max(52.0);
            ui.add(
                egui::Slider::new(&mut fx.rgb_split, 0.0..=20.0)
                    .clamping(egui::SliderClamping::Never)
                    .show_value(false),
            );
            ui.add(
                egui::DragValue::new(&mut fx.rgb_split)
                    .range(0.0..=160.0)
                    .speed(0.5)
                    .fixed_decimals(0)
                    .suffix("px"),
            );
        });
        ui.horizontal(|ui| {
            ui.add_sized([54.0, 18.0], egui::Label::new(RichText::new("Shake").size(10.5)));
            ui.spacing_mut().slider_width = (ui.available_width() - 68.0).max(52.0);
            ui.add(
                egui::Slider::new(&mut fx.shake, 0.0..=2.5)
                    .clamping(egui::SliderClamping::Never)
                    .show_value(false),
            );
            ui.add(
                egui::DragValue::new(&mut fx.shake)
                    .range(0.0..=50.0)
                    .speed(0.05)
                    .fixed_decimals(2)
                    .suffix("x"),
            );
        });
    });
}

#[allow(clippy::too_many_arguments)]
pub(in crate::app) fn render_timed_text_transform_controls(
    ui: &mut egui::Ui,
    id_salt: &str,
    xf: &mut TextTransformUiState,
    fade_in_secs: &mut f64,
    fade_out_secs: &mut f64,
    keyframes: &mut Vec<OverlayKeyframe>,
    applied_transforms: &mut Vec<OverlayTransformEffect>,
    item_effects: &mut Vec<VideoEffect>,
    base_pose: EvaluatedOverlayPose,
    start_secs: Option<f64>,
    end_secs: Option<f64>,
    min_scale: f32,
    max_scale: f32,
    play_t: f64,
    dur_max: f64,
    clip_s: f64,
    clip_e: f64,
) -> Option<f64> {
    let mut jump_to: Option<f64> = None;
    ui.add_space(4.0);
    let active_tr_count = applied_transforms.iter().filter(|t| t.enabled).count();
    let has_any = active_tr_count > 0
        || !applied_transforms.is_empty()
        || !keyframes.is_empty()
        || *fade_in_secs > 0.005
        || *fade_out_secs > 0.005;
    let header_label = if !has_any {
        "Timed Transforms".to_string()
    } else {
        let mut parts = Vec::new();
        if !applied_transforms.is_empty() {
            parts.push(format!("{} tr", applied_transforms.len()));
        }
        if !keyframes.is_empty() {
            parts.push(format!("{} KFs", keyframes.len()));
        }
        if *fade_in_secs > 0.005 || *fade_out_secs > 0.005 {
            parts.push("Fade".to_string());
        }
        format!("Timed Transforms ({})", parts.join(", "))
    };
    egui::CollapsingHeader::new(
        RichText::new(header_label)
            .monospace()
            .size(10.0)
            .color(theme::violet()),
    )
    .id_salt(id_salt)
    .default_open(!applied_transforms.is_empty() || !keyframes.is_empty() || !item_effects.is_empty())
    .show(ui, |ui| {
        let tl_s = start_secs.unwrap_or(clip_s);
        let tl_e = end_secs.unwrap_or(clip_e).max(tl_s + 0.1);
        render_item_internal_timeline(
            ui,
            ("txt_mini_tl", id_salt),
            tl_s,
            tl_e,
            play_t,
            applied_transforms,
            item_effects,
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Fade In").size(10.5));
            ui.add(
                egui::DragValue::new(fade_in_secs)
                    .range(0.0..=30.0)
                    .speed(0.05)
                    .suffix("s")
                    .max_decimals(2),
            );
            ui.label(RichText::new("Fade Out").size(10.5));
            ui.add(
                egui::DragValue::new(fade_out_secs)
                    .range(0.0..=30.0)
                    .speed(0.05)
                    .suffix("s")
                    .max_decimals(2),
            );
        });

        // Tracked list of applied transforms on this text block (toggleable, editable, removable!)
        if !applied_transforms.is_empty() {
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("APPLIED TRANSFORMS ({})", applied_transforms.len()))
                        .monospace()
                        .strong()
                        .size(9.5)
                        .color(theme::cyan()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .small_button("Clear")
                        .on_hover_text("Remove all applied transforms on this text")
                        .clicked()
                    {
                        applied_transforms.clear();
                    }
                });
            });
            ui.add_space(2.0);
            let mut del_tr: Option<usize> = None;
            for (ti, tr) in applied_transforms.iter_mut().enumerate() {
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
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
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
                                    jump_to = Some(tr.from_secs);
                                }
                            });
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
                                tr.to_secs = (tr.from_secs + 0.05).min(dur_max);
                            }
                        });
                    });
                ui.add_space(2.0);
            }
            if let Some(ti) = del_tr {
                applied_transforms.remove(ti);
            }
        }

        ui.add_space(3.0);
        ui.horizontal_wrapped(|ui| {
            for k in OverlayTransformKind::ALL {
                ui.selectable_value(&mut xf.kind, k, k.label());
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("From").size(10.5));
            ui.add(
                egui::DragValue::new(&mut xf.from_secs)
                    .range(0.0..=dur_max)
                    .speed(0.05)
                    .suffix("s")
                    .max_decimals(2),
            );
            if ui.small_button("Start").on_hover_text("Set From to Clip Start").clicked() {
                xf.from_secs = clip_s;
                if xf.to_secs <= xf.from_secs + 0.05 {
                    xf.to_secs = clip_e.max(clip_s + 0.05);
                }
            }
            if ui.small_button("Now").clicked() {
                xf.from_secs = play_t;
                if xf.to_secs <= xf.from_secs + 0.05 {
                    xf.to_secs = (play_t + 2.0).min(dur_max);
                }
            }
            ui.label(RichText::new("To").size(10.5));
            ui.add(
                egui::DragValue::new(&mut xf.to_secs)
                    .range(0.0..=dur_max)
                    .speed(0.05)
                    .suffix("s")
                    .max_decimals(2),
            );
            if ui.small_button("Now").clicked() {
                xf.to_secs = play_t.max(xf.from_secs + 0.05);
            }
            if ui.small_button("End").on_hover_text("Set To to Clip End").clicked() {
                xf.to_secs = clip_e.max(xf.from_secs + 0.05);
            }
        });

        match xf.kind {
            OverlayTransformKind::Rotate => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Angle").size(10.5));
                    ui.add(
                        egui::DragValue::new(&mut xf.start_rot)
                            .range(-1440.0..=1440.0)
                            .speed(2.0)
                            .suffix("°")
                            .max_decimals(0),
                    );
                    ui.label("→");
                    ui.add(
                        egui::DragValue::new(&mut xf.end_rot)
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
                            xf.start_rot = base_pose.rotation_deg;
                            xf.end_rot = (base_pose.rotation_deg + delta).clamp(-1440.0, 1440.0);
                        }
                    }
                });
            }
            OverlayTransformKind::Move => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Start").size(10.5));
                    let mut sx = xf.start_x * 100.0;
                    let mut sy = xf.start_y * 100.0;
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
                        xf.start_x = sx / 100.0;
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
                        xf.start_y = sy / 100.0;
                    }
                    if ui.small_button("Cur").clicked() {
                        xf.start_x = base_pose.pos_x;
                        xf.start_y = base_pose.pos_y;
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("End  ").size(10.5));
                    let mut ex = xf.end_x * 100.0;
                    let mut ey = xf.end_y * 100.0;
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
                        xf.end_x = ex / 100.0;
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
                        xf.end_y = ey / 100.0;
                    }
                    if ui.small_button("Cur").clicked() {
                        xf.end_x = base_pose.pos_x;
                        xf.end_y = base_pose.pos_y;
                    }
                });
            }
            OverlayTransformKind::Scale => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Size").size(10.5));
                    ui.add(
                        egui::DragValue::new(&mut xf.start_scale)
                            .range(min_scale..=max_scale)
                            .speed(0.05)
                            .suffix("x")
                            .max_decimals(2),
                    );
                    ui.label("→");
                    ui.add(
                        egui::DragValue::new(&mut xf.end_scale)
                            .range(min_scale..=max_scale)
                            .speed(0.05)
                            .suffix("x")
                            .max_decimals(2),
                    );
                });
            }
            OverlayTransformKind::Fade => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Opacity").size(10.5));
                    let mut o0 = xf.start_opacity * 100.0;
                    let mut o1 = xf.end_opacity * 100.0;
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
                        xf.start_opacity = o0 / 100.0;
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
                        xf.end_opacity = o1 / 100.0;
                    }
                    if ui.small_button("In").clicked() {
                        xf.start_opacity = 0.0;
                        xf.end_opacity = 1.0;
                    }
                    if ui.small_button("Out").clicked() {
                        xf.start_opacity = 1.0;
                        xf.end_opacity = 0.0;
                    }
                });
            }
        }

        let (sa, sb, ea, eb) = match xf.kind {
            OverlayTransformKind::Rotate => (xf.start_rot, 0.0, xf.end_rot, 0.0),
            OverlayTransformKind::Move => (xf.start_x, xf.start_y, xf.end_x, xf.end_y),
            OverlayTransformKind::Scale => (xf.start_scale, 0.0, xf.end_scale, 0.0),
            OverlayTransformKind::Fade => (xf.start_opacity, 0.0, xf.end_opacity, 0.0),
        };
        ui.horizontal_wrapped(|ui| {
            let t0 = xf.from_secs.max(0.0);
            let t1 = xf.to_secs.max(t0 + 0.05);
            if ui
                .add(
                    egui::Button::new(
                        RichText::new(format!("+ Add {} ({:.2}s → {:.2}s)", xf.kind.label(), t0, t1))
                            .size(10.5)
                            .strong(),
                    )
                    .fill(theme::violet_dim_bg()),
                )
                .clicked()
            {
                let next_id = applied_transforms.iter().map(|t| t.id).max().unwrap_or(0) + 1;
                applied_transforms.push(OverlayTransformEffect {
                    id: next_id,
                    kind: xf.kind,
                    enabled: true,
                    from_secs: t0,
                    to_secs: t1,
                    start_a: sa,
                    start_b: sb,
                    end_a: ea,
                    end_b: eb,
                });
            }
            if ui
                .small_button("+ KF")
                .on_hover_text("Add keyframe at current playhead")
                .clicked()
            {
                let p = evaluate_keyframes_pose(
                    base_pose,
                    keyframes,
                    0.0,
                    0.0,
                    start_secs,
                    end_secs,
                    play_t,
                    clip_s,
                    clip_e,
                );
                upsert_keyframe_in(
                    keyframes,
                    OverlayKeyframe {
                        time_secs: play_t,
                        pos_x: p.pos_x,
                        pos_y: p.pos_y,
                        scale: p.scale,
                        rotation_deg: p.rotation_deg,
                        opacity: p.opacity,
                    },
                );
            }
            if !keyframes.is_empty() && ui.small_button("Clear KFs").clicked() {
                keyframes.clear();
            }
        });

        if !keyframes.is_empty() {
            ui.add_space(2.0);
            let mut del_kf: Option<usize> = None;
            let mut resort = false;
            for (ki, kf) in keyframes.iter_mut().enumerate() {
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
                        .changed()
                    {
                        resort = true;
                    }
                    ui.add(
                        egui::DragValue::new(&mut kf.rotation_deg)
                            .range(-1440.0..=1440.0)
                            .speed(2.0)
                            .suffix("°")
                            .max_decimals(0),
                    );
                    let mut op_pct = kf.opacity * 100.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut op_pct)
                                .range(0.0..=100.0)
                                .speed(1.0)
                                .suffix("%")
                                .max_decimals(0),
                        )
                        .changed()
                    {
                        kf.opacity = (op_pct / 100.0).clamp(0.0, 1.0);
                    }
                    if ui.small_button("Go").clicked() {
                        jump_to = Some(kf.time_secs);
                    }
                    if ui.small_button("×").clicked() {
                        del_kf = Some(ki);
                    }
                });
            }
            if let Some(ki) = del_kf {
                keyframes.remove(ki);
            }
            if resort {
                keyframes.sort_by(|a, b| {
                    a.time_secs
                        .partial_cmp(&b.time_secs)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            }
        }
    });
    jump_to
}

