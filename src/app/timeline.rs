use super::*;

impl ClipatronApp {
    pub(in crate::app) fn render_bottom_panel(&mut self, ctx: &egui::Context) {
        let mut ext_audios_dirty = false;
        let mut source_audio_dirty = false;
        let mut selected_audio_inputs_dirty = false;
        let mut selected_overlay_inputs_dirty = false;
        self.hovered_timeline_item = None;

        egui::TopBottomPanel::bottom("controls_and_meta_panel")
            .frame(
                Frame::new()
                    .fill(theme::bg_void())
                    .inner_margin(Margin::symmetric(14, 10)),
            )
            .show(ctx, |ui| {
                let panel_w = ui.available_width();
                let deck_resp = theme::deck_frame()
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_max_width((panel_w - 24.0).max(320.0));
                        let has_media = self.player.has_media();
                        let duration = self.player.duration_secs().max(0.0);
                        let (view_start, view_end) = self.timeline_view_window(duration);
                        let view_dur = (view_end - view_start).max(1e-6);

                        let displayed_pos = if self.scrubbing {
                            self.scrub_value
                        } else {
                            self.player.position_secs()
                        };
                        let displayed_frame = if self.scrubbing {
                            (self.scrub_value * self.player.fps()).round().max(0.0) as u64
                        } else {
                            self.player.current_frame()
                        };

                        // ---- ROW 1: LCD TIMECODE READOUT + ZOOM CONTROLS + HOVER TIMESTAMP ----
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if theme::is_kdenlive_ui() {
                                let sel_active =
                                    self.kdenlive_tool == KdenliveTimelineTool::Select;
                                let raz_active =
                                    self.kdenlive_tool == KdenliveTimelineTool::Razor;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Select (S)").strong().size(11.0).color(
                                                if sel_active {
                                                    Color32::WHITE
                                                } else {
                                                    theme::text_secondary()
                                                },
                                            ),
                                        )
                                        .small()
                                        .fill(if sel_active {
                                            theme::cyan_fill()
                                        } else {
                                            theme::bg_btn_idle()
                                        }),
                                    )
                                    .on_hover_text("Selection & scrub tool (S)")
                                    .clicked()
                                {
                                    self.kdenlive_tool = KdenliveTimelineTool::Select;
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Razor (X)").strong().size(11.0).color(
                                                if raz_active {
                                                    Color32::WHITE
                                                } else {
                                                    theme::text_secondary()
                                                },
                                            ),
                                        )
                                        .small()
                                        .fill(if raz_active {
                                            theme::crimson_fill()
                                        } else {
                                            theme::bg_btn_idle()
                                        }),
                                    )
                                    .on_hover_text("Razor / Cut tool (X) — click anywhere on the video track to split")
                                    .clicked()
                                {
                                    self.kdenlive_tool = KdenliveTimelineTool::Razor;
                                }
                                ui.separator();
                            }
                            theme::telemetry_badge_frame().show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(
                                        RichText::new(format!(
                                            "{}  f{}",
                                            format_timestamp(displayed_pos, true),
                                            displayed_frame
                                        ))
                                        .monospace()
                                        .strong()
                                        .color(theme::cyan_bright()),
                                    );
                                    ui.label(
                                        RichText::new(format!("/ {}", format_timestamp(duration, true)))
                                            .monospace()
                                            .size(11.5)
                                            .color(theme::text_secondary()),
                                    );
                                });
                            });

                            ui.separator();

                            // Timeline Zoom controls
                            ui.add_enabled_ui(has_media && duration > 0.0, |ui| {
                                ui.label(
                                    RichText::new("Zoom")
                                        .size(11.0)
                                        .color(theme::text_secondary()),
                                );
                                if ui
                                    .small_button("−")
                                    .on_hover_text("Zoom out timeline (or scroll down on timeline)")
                                    .clicked()
                                {
                                    self.zoom_timeline_around(
                                        self.timeline_zoom / 1.6,
                                        displayed_pos,
                                        duration,
                                    );
                                }
                                ui.label(
                                    RichText::new(format!("{:.1}×", self.timeline_zoom))
                                        .monospace()
                                        .size(11.0)
                                        .color(if self.timeline_zoom > 1.01 {
                                            theme::cyan_bright()
                                        } else {
                                            theme::text_secondary()
                                        }),
                                );
                                if ui
                                    .small_button("+")
                                    .on_hover_text("Zoom in timeline (or scroll up on timeline)")
                                    .clicked()
                                {
                                    self.zoom_timeline_around(
                                        self.timeline_zoom * 1.6,
                                        displayed_pos,
                                        duration,
                                    );
                                }
                                if self.timeline_zoom > 1.01
                                    && ui
                                        .small_button("Fit")
                                        .on_hover_text("Reset timeline zoom to 1.0×")
                                        .clicked()
                                {
                                    self.timeline_zoom = 1.0;
                                    self.timeline_view_start = 0.0;
                                }
                            });

                            ui.separator();

                            // Quick Speed controls (live preview + export speed + quick timed speed zone)
                            ui.add_enabled_ui(has_media && !self.is_exporting(), |ui| {
                                let cur_spd = self.parsed_speed().unwrap_or(1.0);
                                let spd_active = (cur_spd - 1.0).abs() > 0.005
                                    || self.speed_regions.iter().any(|r| r.enabled);
                                ui.label(
                                    RichText::new("Speed")
                                        .size(11.0)
                                        .color(if spd_active {
                                            theme::amber()
                                        } else {
                                            theme::text_secondary()
                                        }),
                                );
                                let mut spd_val = cur_spd;
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut spd_val)
                                            .range(0.05..=100.0)
                                            .speed(0.05)
                                            .fixed_decimals(2)
                                            .suffix("×"),
                                    )
                                    .on_hover_text("Main playback & export speed (previews live)")
                                    .changed()
                                {
                                    self.export_speed_input = format!("{spd_val:.2}");
                                }
                                for (lbl, val) in [("0.5×", "0.5"), ("1×", "1.0"), ("2×", "2.0")] {
                                    if ui.small_button(lbl).clicked() {
                                        self.export_speed_input = val.to_string();
                                    }
                                }
                            });

                            ui.separator();

                            // Clip editing tools: Split, Cut Out, Freeze Frame, Insert Clip, Snap Marker
                            ui.add_enabled_ui(has_media && !self.is_exporting(), |ui| {
                                if ui
                                    .small_button("Split")
                                    .on_hover_text("Split the main clip at the current playhead")
                                    .clicked()
                                {
                                    self.split_segment_at_playhead(ctx);
                                }
                                let cut_active =
                                    self.timeline_paint_target == Some(TimelinePaintTarget::CutOut);
                                let cut_btn = egui::Button::new(
                                    RichText::new(if cut_active {
                                        "Cut Out (Drag...)"
                                    } else {
                                        "Cut Out"
                                    })
                                    .size(11.0)
                                    .color(if cut_active {
                                        Color32::WHITE
                                    } else {
                                        theme::text_primary()
                                    }),
                                )
                                .small()
                                .fill(if cut_active {
                                    theme::crimson_fill()
                                } else {
                                    theme::bg_btn_idle()
                                })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if cut_active {
                                        theme::crimson()
                                    } else {
                                        theme::border_deck()
                                    },
                                ));
                                if ui
                                    .add(cut_btn)
                                    .on_hover_text(
                                        "Remove the [Start..Finish] selection if narrowed, or click then drag across the timeline to cut out any section",
                                    )
                                    .clicked()
                                {
                                    self.cut_out_selection(ctx);
                                }
                                let can_decouple_tl = !self.segments.is_empty()
                                    && self
                                        .segments
                                        .get(self.selected_segment_idx.min(self.segments.len() - 1))
                                        .is_some_and(|s| {
                                            !s.is_static_duration() && s.audio_track.is_some()
                                        });
                                if ui
                                    .add_enabled(
                                        can_decouple_tl,
                                        egui::Button::new("Decouple Audio").small(),
                                    )
                                    .on_hover_text(
                                        "Detach the main clip's audio onto its own editable timeline track so you can move, trim, pitch, or delete it",
                                    )
                                    .clicked()
                                {
                                    let idx = self
                                        .selected_segment_idx
                                        .min(self.segments.len().saturating_sub(1));
                                    self.decouple_segment_audio(idx, ctx);
                                }
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.freeze_duration_input)
                                        .desired_width(36.0)
                                        .hint_text("3.0"),
                                )
                                .on_hover_text("Freeze-frame hold duration in seconds (max 3600s)");
                                if ui
                                    .small_button("Freeze")
                                    .on_hover_text("Pause on the current frame and extend it for the specified duration")
                                    .clicked()
                                {
                                    let dur_hold = self
                                        .freeze_duration_input
                                        .trim()
                                        .parse::<f64>()
                                        .ok()
                                        .filter(|v| v.is_finite() && *v >= 0.05)
                                        .unwrap_or(3.0);
                                    self.insert_freeze_frame_at_playhead(dur_hold, ctx);
                                }
                                if ui
                                    .small_button(RichText::new("+ Marker").color(theme::amber()))
                                    .on_hover_text("Toggle a magnetic snap marker at the current playhead (shortcut: M)")
                                    .clicked()
                                {
                                    self.toggle_timeline_marker_at(displayed_pos);
                                }
                            });

                            ui.separator();

                            // Undo / Redo quick toolbar buttons
                            if ui
                                .add_enabled(
                                    !self.undo_stack.is_empty() && !self.is_exporting(),
                                    egui::Button::new("Undo").small(),
                                )
                                .on_hover_text("Undo (Ctrl+Z)")
                                .clicked()
                            {
                                self.perform_undo(ctx);
                            }
                            if ui
                                .add_enabled(
                                    !self.redo_stack.is_empty() && !self.is_exporting(),
                                    egui::Button::new("Redo").small(),
                                )
                                .on_hover_text("Redo (Ctrl+Y)")
                                .clicked()
                            {
                                self.perform_redo(ctx);
                            }

                            ui.separator();

                            // Timeline Grouping Mode toggle + Group/Ungroup actions
                            let grp_btn = ui.add_enabled(
                                has_media && !self.is_exporting(),
                                egui::Button::new(
                                    RichText::new(if self.group_mode {
                                        "Group: ON"
                                    } else {
                                        "Group"
                                    })
                                    .size(10.5)
                                    .strong()
                                    .color(if self.group_mode {
                                        Color32::WHITE
                                    } else {
                                        theme::text_secondary()
                                    }),
                                )
                                .fill(if self.group_mode {
                                    theme::violet_dim_bg()
                                } else {
                                    theme::bg_btn_idle()
                                })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if self.group_mode {
                                        theme::violet()
                                    } else {
                                        theme::border_well()
                                    },
                                ))
                                .small(),
                            );
                            if grp_btn
                                .on_hover_text(
                                    "Click track headers in the timeline to select multiple items, then Group them to move them all together at once",
                                )
                                .clicked()
                            {
                                self.group_mode = !self.group_mode;
                                if !self.group_mode {
                                    self.group_selection.clear();
                                }
                            }
                            if self.group_mode {
                                let sel_cnt = self.group_selection.len();
                                if ui
                                    .add_enabled(
                                        sel_cnt >= 2,
                                        egui::Button::new(format!("Group ({sel_cnt})")).small(),
                                    )
                                    .on_hover_text("Link selected timeline tracks so dragging any one moves all of them together")
                                    .clicked()
                                {
                                    self.push_undo_now();
                                    let gid = self.next_group_id;
                                    self.next_group_id += 1;
                                    for &m in &self.group_selection {
                                        self.timeline_groups.insert(m, gid);
                                    }
                                    self.group_selection.clear();
                                }
                                if ui
                                    .add_enabled(
                                        sel_cnt >= 1,
                                        egui::Button::new("Ungroup").small(),
                                    )
                                    .on_hover_text("Remove selected tracks from their group")
                                    .clicked()
                                {
                                    self.push_undo_now();
                                    for &m in &self.group_selection {
                                        self.timeline_groups.remove(&m);
                                    }
                                    self.group_selection.clear();
                                }
                            }

                            // Paint-area mode banner
                            if let Some(target) = self.timeline_paint_target {
                                ui.separator();
                                let msg = match target {
                                    TimelinePaintTarget::Audio(_) => {
                                        "Drag across timeline to select audio area"
                                    }
                                    TimelinePaintTarget::Overlay(_) => {
                                        "Drag across timeline to select image duration"
                                    }
                                    TimelinePaintTarget::MuteRegion(_) => {
                                        "Drag across timeline to select muted source audio section"
                                    }
                                    TimelinePaintTarget::Effect(_) => {
                                        "Drag across timeline to select effect duration"
                                    }
                                    TimelinePaintTarget::SpeedRegion(_) => {
                                        "Drag across timeline to select timed speed section"
                                    }
                                    TimelinePaintTarget::AudioEffect(_) => {
                                        "Drag across timeline to paint Audio FX section"
                                    }
                                    TimelinePaintTarget::CutOut => {
                                        "Drag across the video timeline to cut out a section"
                                    }
                                };
                                ui.label(
                                    RichText::new(msg)
                                        .strong()
                                        .size(11.0)
                                        .color(theme::amber()),
                                );
                                if ui.small_button("Cancel").clicked() {
                                    self.timeline_paint_target = None;
                                }
                            }

                            let hover_pill_width = 132.0;
                            let (badge_bg, badge_stroke, text_color, hover_text) =
                                if let Some(secs) = self.hovered_seek_secs {
                                    (
                                        theme::cyan_dim_bg(),
                                        theme::cyan(),
                                        theme::cyan_bright(),
                                        format!("Hover {}", format_timestamp(secs, true)),
                                    )
                                } else {
                                    (
                                        theme::bg_well(),
                                        theme::border_well(),
                                        theme::text_muted(),
                                        "Hover --:--.---".to_string(),
                                    )
                                };
                            let show_hover_pill = |ui: &mut egui::Ui| {
                                Frame::new()
                                    .fill(badge_bg)
                                    .stroke(Stroke::new(1.0_f32, badge_stroke))
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(Margin::symmetric(8, 2))
                                    .show(ui, |ui| {
                                        ui.add_sized(
                                            [hover_pill_width - 18.0, 16.0],
                                            egui::Label::new(
                                                RichText::new(&hover_text)
                                                    .monospace()
                                                    .size(11.5)
                                                    .color(text_color),
                                            ),
                                        );
                                    });
                            };
                            if ui.available_rect_before_wrap().width() >= hover_pill_width + 12.0 {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    show_hover_pill(ui);
                                });
                            } else {
                                show_hover_pill(ui);
                            }
                        });

                        ui.add_space(5.0);

                        // ---- ROW 2: ZOOMABLE VIDEO RULER + CLIP BAR + MULTI-TRACK LANES ----
                        let show_lanes = !self.external_audios.is_empty()
                            || !self.source_audio.mute_regions.is_empty()
                            || !self.effects.is_empty()
                            || !self.speed_regions.is_empty()
                            || !self.audio_effect_regions.is_empty()
                            || self.caption.has_any_timed_text()
                            || (self.images_enabled && !self.overlays.is_empty());
                        let show_video_gutter = show_lanes || has_media;
                        let gutter_w: f32 = if show_video_gutter { 112.0 } else { 0.0 };
                        let full_w = ui.available_width().max(180.0);
                        let rail_w = (full_w - gutter_w).max(120.0);

                        let mut current_hover_secs: Option<f64> = None;

                        // Helper closures for mapping between timestamp and X on the timeline rail
                        let time_to_x = |rail: egui::Rect, t: f64| -> f32 {
                            if duration <= 0.0 {
                                rail.left()
                            } else {
                                rail.left() + (((t - view_start) / view_dur) as f32) * rail.width()
                            }
                        };
                        let x_to_time = |rail: egui::Rect, x: f32| -> f64 {
                            if duration <= 0.0 || rail.width() <= 0.0 {
                                0.0
                            } else {
                                let frac = ((x - rail.left()) / rail.width()) as f64;
                                (view_start + frac * view_dur).clamp(0.0, duration)
                            }
                        };

                        // Main Video Ruler + Scrub/Clip Rail
                        let video_row_h = 38.0;
                        let (row_rect, _) =
                            ui.allocate_exact_size(Vec2::new(full_w, video_row_h), Sense::hover());
                        let mut timeline_overall_rect = row_rect;

                        let rail_rect = egui::Rect::from_min_max(
                            egui::pos2(row_rect.left() + gutter_w, row_rect.top()),
                            row_rect.max,
                        );
                        let video_rail_rect = rail_rect;

                        let mut vid_gutter_alt_seek: Option<f64> = None;
                        if show_video_gutter {
                            let gutter_rect = egui::Rect::from_min_max(
                                row_rect.min,
                                egui::pos2(rail_rect.left() - 6.0, row_rect.bottom()),
                            );
                            let vid_g_resp = ui
                                .interact(
                                    gutter_rect,
                                    Id::new("tl_video_top_left_deselect"),
                                    Sense::click(),
                                )
                                .on_hover_text(
                                    "Click to deselect all items • Alt+Click = Clip Start • Shift+Alt+Click = Clip End",
                                );
                            if vid_g_resp.hovered() {
                                ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if vid_g_resp.clicked() {
                                let (g_alt, g_shift) =
                                    ctx.input(|i| (i.modifiers.alt, i.modifiers.shift));
                                if g_alt && has_media && duration > 0.0 {
                                    let clip_e = if self.trim_end_secs > self.trim_start_secs {
                                        self.trim_end_secs
                                    } else {
                                        duration
                                    };
                                    vid_gutter_alt_seek = Some(if g_shift {
                                        clip_e
                                    } else {
                                        self.trim_start_secs
                                    });
                                } else {
                                    self.deselect_all_timeline_items(ctx);
                                }
                            }
                            ui.painter().rect(
                                gutter_rect,
                                CornerRadius::same(4),
                                if vid_g_resp.hovered() {
                                    theme::cyan_dim_bg()
                                } else {
                                    theme::bg_well()
                                },
                                Stroke::new(
                                    1.0_f32,
                                    if vid_g_resp.hovered() {
                                        theme::cyan()
                                    } else {
                                        theme::border_well()
                                    },
                                ),
                                egui::StrokeKind::Inside,
                            );
                            ui.painter().text(
                                egui::pos2(gutter_rect.left() + 8.0, gutter_rect.center().y),
                                Align2::LEFT_CENTER,
                                if theme::is_kdenlive_ui() {
                                    "V1  Video"
                                } else {
                                    "VIDEO"
                                },
                                egui::FontId::monospace(10.5),
                                if theme::is_kdenlive_ui() {
                                    Color32::from_rgb(132, 206, 245)
                                } else {
                                    theme::cyan_bright()
                                },
                            );
                        }

                        let video_resp = ui.interact(
                            rail_rect,
                            Id::new("main_video_timeline_rail"),
                            if has_media && duration > 0.0 {
                                Sense::click_and_drag()
                            } else {
                                Sense::hover()
                            },
                        );

                        // Paint video track background + ruler + clip range
                        {
                            let painter = ui.painter();
                            let ruler_h = 15.0;
                            let bar_rect = egui::Rect::from_min_max(
                                egui::pos2(rail_rect.left(), rail_rect.top() + ruler_h),
                                rail_rect.max,
                            );

                            painter.rect(
                                rail_rect,
                                CornerRadius::same(4),
                                theme::bg_monitor(),
                                Stroke::new(1.0_f32, theme::border_deck()),
                                egui::StrokeKind::Inside,
                            );

                            // Adaptive ruler ticks
                            if has_media && duration > 0.0 {
                                let step = nice_timeline_step(view_dur, rail_rect.width());
                                let first_tick = (view_start / step).ceil() * step;
                                let mut t = first_tick;
                                let clipped = painter.with_clip_rect(rail_rect);
                                while t <= view_end + step * 0.01 {
                                    let tx = time_to_x(rail_rect, t);
                                    if tx >= rail_rect.left() - 2.0 && tx <= rail_rect.right() + 2.0
                                    {
                                        clipped.line_segment(
                                            [
                                                egui::pos2(tx, rail_rect.top() + 1.0),
                                                egui::pos2(tx, bar_rect.top()),
                                            ],
                                            Stroke::new(
                                                1.0_f32,
                                                Color32::from_rgba_unmultiplied(120, 140, 175, 110),
                                            ),
                                        );
                                        let show_ms = step < 1.0;
                                        let lbl = if show_ms {
                                            let ts = format_timestamp(t, true);
                                            // Keep compact 1 decimal when step >= 0.1
                                            if step >= 0.1 && ts.len() >= 2 {
                                                ts[..ts.len() - 2].to_string()
                                            } else {
                                                ts
                                            }
                                        } else {
                                            format_timestamp(t, false)
                                        };
                                        clipped.text(
                                            egui::pos2(tx + 3.0, rail_rect.top() + 2.0),
                                            Align2::LEFT_TOP,
                                            lbl,
                                            egui::FontId::monospace(9.0),
                                            theme::text_muted(),
                                        );
                                    }
                                    t += step;
                                }

                                // Clip range fill + draggable [ ] handles
                                let inner_bar = bar_rect.shrink2(Vec2::new(1.0, 2.0));
                                clipped.rect_filled(
                                    inner_bar,
                                    CornerRadius::same(2),
                                    theme::bg_well(),
                                );

                                if self.trim_end_secs > self.trim_start_secs {
                                    let x0 = time_to_x(rail_rect, self.trim_start_secs);
                                    let x1 = time_to_x(rail_rect, self.trim_end_secs);
                                    let cx0 = x0.clamp(inner_bar.left(), inner_bar.right());
                                    let cx1 = x1.clamp(inner_bar.left(), inner_bar.right());
                                    if cx1 > cx0 {
                                        let clip_r = egui::Rect::from_min_max(
                                            egui::pos2(cx0, inner_bar.top()),
                                            egui::pos2(cx1.max(cx0 + 2.0), inner_bar.bottom()),
                                        );
                                        let (bar_fill, bar_stroke) = if theme::is_kdenlive_ui() {
                                            (
                                                Color32::from_rgb(42, 103, 137),
                                                Color32::from_rgb(92, 184, 230),
                                            )
                                        } else {
                                            (
                                                theme::with_alpha(theme::cyan(), 72),
                                                theme::cyan(),
                                            )
                                        };
                                        clipped.rect_filled(
                                            clip_r,
                                            CornerRadius::same(2),
                                            bar_fill,
                                        );
                                        clipped.rect_stroke(
                                            clip_r,
                                            CornerRadius::same(2),
                                            Stroke::new(1.0_f32, bar_stroke),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    // Start handle
                                    if x0 >= rail_rect.left() - 4.0 && x0 <= rail_rect.right() + 4.0
                                    {
                                        clipped.rect_filled(
                                            egui::Rect::from_center_size(
                                                egui::pos2(x0, inner_bar.center().y),
                                                Vec2::new(5.0, inner_bar.height() + 2.0),
                                            ),
                                            CornerRadius::same(2),
                                            theme::cyan_bright(),
                                        );
                                    }
                                    // End handle
                                    if x1 >= rail_rect.left() - 4.0 && x1 <= rail_rect.right() + 4.0
                                    {
                                        clipped.rect_filled(
                                            egui::Rect::from_center_size(
                                                egui::pos2(x1, inner_bar.center().y),
                                                Vec2::new(5.0, inner_bar.height() + 2.0),
                                            ),
                                            CornerRadius::same(2),
                                            theme::cyan_bright(),
                                        );
                                    }
                                }

                                // Clip boundary dividers for multi-clip sequences
                                if self.segments.len() > 1 {
                                    let spans = sequence_spans(&self.segments);
                                    for &(seg_idx, s_start, s_end) in &spans {
                                        let sx0 = time_to_x(rail_rect, s_start);
                                        let sx1 = time_to_x(rail_rect, s_end);
                                        if seg_idx > 0
                                            && sx0 >= rail_rect.left()
                                            && sx0 <= rail_rect.right()
                                        {
                                            clipped.line_segment(
                                                [
                                                    egui::pos2(sx0, bar_rect.top()),
                                                    egui::pos2(sx0, bar_rect.bottom()),
                                                ],
                                                Stroke::new(1.5_f32, theme::amber()),
                                            );
                                        }
                                        let vis_l = sx0.max(inner_bar.left());
                                        let vis_r = sx1.min(inner_bar.right());
                                        if vis_r - vis_l > 26.0 {
                                            clipped.text(
                                                egui::pos2(vis_l + 4.0, inner_bar.center().y),
                                                Align2::LEFT_CENTER,
                                                format!("#{}", seg_idx + 1),
                                                egui::FontId::monospace(9.0),
                                                if seg_idx == self.selected_segment_idx {
                                                    theme::amber()
                                                } else {
                                                    Color32::from_rgba_unmultiplied(
                                                        230, 240, 255, 175,
                                                    )
                                                },
                                            );
                                        }
                                    }
                                }

                                // Live crimson preview while dragging to Cut Out a section
                                if let Some(TimelineDragOp::CutOutPaint {
                                    anchor_secs,
                                    cur_secs,
                                }) = self.timeline_drag
                                {
                                    let cs = anchor_secs.min(cur_secs);
                                    let ce = anchor_secs.max(cur_secs);
                                    let x0 = time_to_x(rail_rect, cs)
                                        .clamp(rail_rect.left(), rail_rect.right());
                                    let x1 = time_to_x(rail_rect, ce)
                                        .clamp(rail_rect.left(), rail_rect.right());
                                    if x1 > x0 + 1.0 {
                                        let cut_rect = egui::Rect::from_min_max(
                                            egui::pos2(x0, bar_rect.top()),
                                            egui::pos2(x1, bar_rect.bottom()),
                                        );
                                        clipped.rect(
                                            cut_rect,
                                            CornerRadius::same(2),
                                            theme::with_alpha(theme::crimson(), 110),
                                            Stroke::new(1.5_f32, theme::crimson()),
                                            egui::StrokeKind::Inside,
                                        );
                                        if cut_rect.width() > 42.0 {
                                            clipped.text(
                                                cut_rect.center(),
                                                Align2::CENTER_CENTER,
                                                format!("CUT -{:.2}s", (ce - cs).max(0.0)),
                                                egui::FontId::monospace(10.0),
                                                Color32::WHITE,
                                            );
                                        }
                                    }
                                }

                                // Kdenlive Razor tool hover guide on main video track
                                if theme::is_kdenlive_ui()
                                    && self.kdenlive_tool == KdenliveTimelineTool::Razor
                                {
                                    if let Some(hp) = ctx.input(|i| i.pointer.hover_pos()) {
                                        if rail_rect.contains(hp) {
                                            ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                            clipped.line_segment(
                                                [
                                                    egui::pos2(hp.x, rail_rect.top()),
                                                    egui::pos2(hp.x, rail_rect.bottom()),
                                                ],
                                                Stroke::new(
                                                    1.8_f32,
                                                    Color32::from_rgb(218, 68, 83),
                                                ),
                                            );
                                        }
                                    }
                                }
                            }
                        }

                        // Handle interactions on the Main Video Rail
                        let (alt_held, shift_held, ctrl_held) =
                            ctx.input(|i| (i.modifiers.alt, i.modifiers.shift, i.modifiers.ctrl));
                        let _ = ctrl_held;
                        let mut alt_seek_target: Option<f64> = vid_gutter_alt_seek;
                        // Draw magnetic snap markers across main rail (right-click directly on a marker to remove it!)
                        let mut right_clicked_marker_idx: Option<usize> = None;
                        if has_media && duration > 0.0 && !self.timeline_markers.is_empty() {
                            let mp = ui.painter().with_clip_rect(rail_rect);
                            let hp_mk = ctx.input(|i| i.pointer.hover_pos());
                            let mut hovered_mk: Option<(usize, f64)> = None;
                            for (mi, &mk) in self.timeline_markers.iter().enumerate() {
                                let mx = time_to_x(rail_rect, mk);
                                if mx >= rail_rect.left() - 4.0 && mx <= rail_rect.right() + 4.0 {
                                    let is_hov = hp_mk.is_some_and(|p| {
                                        rail_rect.contains(p) && (p.x - mx).abs() <= 8.0
                                    });
                                    if is_hov && hovered_mk.is_none() {
                                        hovered_mk = Some((mi, mk));
                                    }
                                    let mk_col = if is_hov {
                                        Color32::WHITE
                                    } else {
                                        theme::amber()
                                    };
                                    mp.line_segment(
                                        [
                                            egui::pos2(mx, rail_rect.top()),
                                            egui::pos2(mx, rail_rect.bottom()),
                                        ],
                                        Stroke::new(if is_hov { 2.0 } else { 1.5_f32 }, mk_col),
                                    );
                                    let top_y = rail_rect.top() + 2.0;
                                    mp.add(egui::Shape::convex_polygon(
                                        vec![
                                            egui::pos2(mx, top_y),
                                            egui::pos2(mx + 4.5, top_y + 4.5),
                                            egui::pos2(mx, top_y + 9.0),
                                            egui::pos2(mx - 4.5, top_y + 4.5),
                                        ],
                                        mk_col,
                                        Stroke::new(0.8_f32, Color32::BLACK),
                                    ));
                                }
                            }
                            if let Some((mi, mk)) = hovered_mk {
                                if video_resp.secondary_clicked() {
                                    right_clicked_marker_idx = Some(mi);
                                } else {
                                    egui::show_tooltip_at_pointer(
                                        ctx,
                                        ui.layer_id(),
                                        Id::new("tl_marker_hover_tip"),
                                        |ui| {
                                            ui.label(format!(
                                                "Marker @ {} — Right-click to remove",
                                                format_timestamp(mk, true)
                                            ));
                                        },
                                    );
                                }
                            }
                        }
                        if let Some(mi) = right_clicked_marker_idx {
                            if mi < self.timeline_markers.len() {
                                self.push_undo_now();
                                self.timeline_markers.remove(mi);
                                ui.memory_mut(|m| m.close_popup());
                            }
                        }
                        if has_media && duration > 0.0 && right_clicked_marker_idx.is_none() {
                            let mut ctx_action: Option<&'static str> = None;
                            video_resp.context_menu(|ui| {
                                if ui.button("Split at Playhead").clicked() {
                                    ctx_action = Some("split");
                                    ui.close_menu();
                                }
                                if ui.button("Freeze Frame at Playhead").clicked() {
                                    ctx_action = Some("freeze");
                                    ui.close_menu();
                                }
                                if ui.button("Cut Out [Start..Finish] / Drag Cut").clicked() {
                                    ctx_action = Some("cut");
                                    ui.close_menu();
                                }
                                let can_decouple_ctx = !self.segments.is_empty()
                                    && self
                                        .segments
                                        .get(self.selected_segment_idx.min(self.segments.len() - 1))
                                        .is_some_and(|s| {
                                            !s.is_static_duration() && s.audio_track.is_some()
                                        });
                                if ui
                                    .add_enabled(
                                        can_decouple_ctx,
                                        egui::Button::new("Decouple Audio to Timeline"),
                                    )
                                    .clicked()
                                {
                                    ctx_action = Some("decouple");
                                    ui.close_menu();
                                }
                                if ui.button("Toggle Snap Marker at Playhead (M)").clicked() {
                                    ctx_action = Some("marker");
                                    ui.close_menu();
                                }
                                if !self.timeline_markers.is_empty()
                                    && ui.button("Clear All Markers").clicked()
                                {
                                    self.timeline_markers.clear();
                                    ui.close_menu();
                                }
                            });
                            match ctx_action {
                                Some("split") => self.split_segment_at_playhead(ctx),
                                Some("freeze") => {
                                    let dur_hold = self
                                        .freeze_duration_input
                                        .trim()
                                        .parse::<f64>()
                                        .ok()
                                        .filter(|v| v.is_finite() && *v >= 0.05)
                                        .unwrap_or(3.0);
                                    self.insert_freeze_frame_at_playhead(dur_hold, ctx);
                                }
                                Some("cut") => self.cut_out_selection(ctx),
                                Some("decouple") => {
                                    let idx = self
                                        .selected_segment_idx
                                        .min(self.segments.len().saturating_sub(1));
                                    self.decouple_segment_audio(idx, ctx);
                                }
                                Some("marker") => self.toggle_timeline_marker_at(displayed_pos),
                                _ => {}
                            }
                        }
                        if has_media && duration > 0.0 {
                            let pointer_pos = ctx.input(|i| i.pointer.interact_pos());
                            let hover_pos = ctx.input(|i| i.pointer.hover_pos());
                            let middle_down = ctx.input(|i| i.pointer.middle_down());

                            if let Some(hp) = hover_pos {
                                if rail_rect.contains(hp) && self.timeline_drag.is_none() {
                                    let sx = time_to_x(rail_rect, self.trim_start_secs);
                                    let ex = time_to_x(rail_rect, self.trim_end_secs);
                                    if alt_held {
                                        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                    } else if self.timeline_paint_target.is_some() {
                                        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                    } else if (hp.x - sx).abs() <= 7.0 || (hp.x - ex).abs() <= 7.0 {
                                        ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                                    }
                                }
                            }

                            if video_resp.clicked() && alt_held && self.timeline_drag.is_none() {
                                if let Some(pos) = pointer_pos {
                                    let click_t = x_to_time(rail_rect, pos.x);
                                    let target = if self.segments.len() > 1 {
                                        let spans = sequence_spans(&self.segments);
                                        if let Some((seg_idx, seg_s, seg_e)) = spans
                                            .iter()
                                            .copied()
                                            .find(|(_, s, e)| click_t >= *s - 1e-4 && click_t <= *e + 1e-4)
                                            .or_else(|| {
                                                spans.iter().copied().min_by(|(_, s1, e1), (_, s2, e2)| {
                                                    let d1 = if click_t < *s1 { *s1 - click_t } else { (click_t - *e1).max(0.0) };
                                                    let d2 = if click_t < *s2 { *s2 - click_t } else { (click_t - *e2).max(0.0) };
                                                    d1.total_cmp(&d2)
                                                })
                                            })
                                        {
                                            self.selected_segment_idx = seg_idx;
                                            if shift_held { seg_e } else { seg_s }
                                        } else if shift_held {
                                            if self.trim_end_secs > self.trim_start_secs {
                                                self.trim_end_secs
                                            } else {
                                                duration
                                            }
                                        } else {
                                            self.trim_start_secs
                                        }
                                    } else {
                                        let clip_e = if self.trim_end_secs > self.trim_start_secs {
                                            self.trim_end_secs
                                        } else {
                                            duration
                                        };
                                        let ex = time_to_x(rail_rect, clip_e);
                                        if shift_held || (pos.x - ex).abs() <= 10.0 {
                                            clip_e
                                        } else {
                                            self.trim_start_secs
                                        }
                                    };
                                    alt_seek_target = Some(target);
                                }
                            } else if video_resp.drag_started() && !alt_held {
                                if let Some(pos) = ctx
                                    .input(|i| i.pointer.press_origin())
                                    .or(pointer_pos)
                                {
                                    if middle_down {
                                        self.timeline_drag = Some(TimelineDragOp::Pan {
                                            anchor_x: pos.x,
                                            orig_view_start: view_start,
                                        });
                                    } else if let Some(target) = self.timeline_paint_target {
                                        let t = x_to_time(rail_rect, pos.x);
                                        match target {
                                            TimelinePaintTarget::Audio(id) => {
                                                self.timeline_drag =
                                                    Some(TimelineDragOp::AudioPaint {
                                                        id,
                                                        anchor_secs: t,
                                                    });
                                            }
                                            TimelinePaintTarget::Overlay(id) => {
                                                self.timeline_drag =
                                                    Some(TimelineDragOp::OverlayPaint {
                                                        id,
                                                        anchor_secs: t,
                                                    });
                                            }
                                            TimelinePaintTarget::MuteRegion(id) => {
                                                self.timeline_drag =
                                                    Some(TimelineDragOp::MutePaint {
                                                        id,
                                                        anchor_secs: t,
                                                    });
                                            }
                                            TimelinePaintTarget::Effect(id) => {
                                                self.timeline_drag =
                                                    Some(TimelineDragOp::EffectPaint {
                                                        id,
                                                        anchor_secs: t,
                                                    });
                                            }
                                            TimelinePaintTarget::SpeedRegion(id) => {
                                                self.timeline_drag =
                                                    Some(TimelineDragOp::SpeedPaint {
                                                        id,
                                                        anchor_secs: t,
                                                    });
                                            }
                                            TimelinePaintTarget::AudioEffect(id) => {
                                                self.timeline_drag =
                                                    Some(TimelineDragOp::AudioEffectPaint {
                                                        id,
                                                        anchor_secs: t,
                                                    });
                                            }
                                            TimelinePaintTarget::CutOut => {
                                                self.timeline_drag =
                                                    Some(TimelineDragOp::CutOutPaint {
                                                        anchor_secs: t,
                                                        cur_secs: t,
                                                    });
                                            }
                                        }
                                    } else {
                                        let sx = time_to_x(rail_rect, self.trim_start_secs);
                                        let ex = time_to_x(rail_rect, self.trim_end_secs);
                                        if (pos.x - sx).abs() <= 7.0 {
                                            self.timeline_drag = Some(TimelineDragOp::ClipStart);
                                        } else if (pos.x - ex).abs() <= 7.0 {
                                            self.timeline_drag = Some(TimelineDragOp::ClipEnd);
                                        } else {
                                            let t = x_to_time(rail_rect, pos.x);
                                            self.timeline_drag = Some(TimelineDragOp::Scrub);
                                            self.was_playing_before_scrub = self.player.is_playing();
                                            if self.was_playing_before_scrub {
                                                self.player.pause();
                                            }
                                            self.scrubbing = true;
                                            self.scrub_value = t;
                                            self.player.preview_scrub(t, ctx);
                                        }
                                    }
                                }
                            } else if video_resp.clicked() && self.timeline_drag.is_none() {
                                if theme::is_kdenlive_ui()
                                    && self.kdenlive_tool == KdenliveTimelineTool::Razor
                                {
                                    if let Some(pos) = pointer_pos {
                                        let t = x_to_time(rail_rect, pos.x);
                                        let old_total = sequence_total_duration(&self.segments);
                                        self.push_undo_now();
                                        if self.split_segment_at_global_time(t).is_some() {
                                            self.sync_segments_after_edit(old_total, ctx);
                                            self.banner = BannerState::Success(format!(
                                                "Razor split at {}",
                                                format_timestamp(t, true)
                                            ));
                                        }
                                    }
                                } else {
                                    self.deselect_all_timeline_items(ctx);
                                    if let Some(pos) = pointer_pos {
                                        let t = x_to_time(rail_rect, pos.x);
                                        self.player.seek_to(t, ctx);
                                    }
                                }
                            }

                            // Instant 0ms hover frame preview popup on main video rail
                            if video_resp.hovered()
                                || matches!(self.timeline_drag, Some(TimelineDragOp::Scrub))
                            {
                                let (hover_x, hover_secs) = if self.scrubbing {
                                    (
                                        time_to_x(rail_rect, self.scrub_value)
                                            .clamp(rail_rect.left(), rail_rect.right()),
                                        self.scrub_value,
                                    )
                                } else if let Some(hp) = hover_pos {
                                    let x = hp.x.clamp(rail_rect.left(), rail_rect.right());
                                    (x, x_to_time(rail_rect, x))
                                } else {
                                    (rail_rect.left(), view_start)
                                };
                                current_hover_secs = Some(hover_secs);
                                self.player.request_hover_thumb(hover_secs, ctx);

                                ui.painter().line_segment(
                                    [
                                        egui::pos2(hover_x, rail_rect.top() + 2.0),
                                        egui::pos2(hover_x, rail_rect.bottom() - 2.0),
                                    ],
                                    Stroke::new(1.5_f32, theme::cyan_bright()),
                                );

                                let (tw, th) = self.player.thumb_size();
                                let thumb_scale = (220.0 / tw.max(1) as f32)
                                    .min(126.0 / th.max(1) as f32)
                                    .min(1.0);
                                let disp_w = (tw as f32 * thumb_scale).max(110.0);
                                let disp_h = (th as f32 * thumb_scale).max(62.0);
                                let card_w = disp_w + 10.0;
                                let card_h = disp_h + 10.0;

                                let screen = ctx.screen_rect();
                                let popup_x = (hover_x - card_w * 0.5).clamp(
                                    screen.left() + 12.0,
                                    (screen.right() - card_w - 12.0).max(screen.left() + 12.0),
                                );
                                let popup_y =
                                    (rail_rect.top() - card_h - 10.0).max(screen.top() + 12.0);

                                egui::Area::new(Id::new("seekbar_hover_thumb_popup"))
                                    .order(egui::Order::Foreground)
                                    .interactable(false)
                                    .fixed_pos(egui::pos2(popup_x, popup_y))
                                    .show(ctx, |ui| {
                                        Frame::new()
                                            .fill(theme::bg_monitor())
                                            .stroke(Stroke::new(1.2_f32, theme::cyan()))
                                            .corner_radius(CornerRadius::same(5))
                                            .inner_margin(Margin::same(5))
                                            .shadow(egui::Shadow {
                                                offset: [0, 4],
                                                blur: 16,
                                                spread: 0,
                                                color: Color32::from_black_alpha(180),
                                            })
                                            .show(ui, |ui| {
                                                let (thumb_rect, _) = ui.allocate_exact_size(
                                                    Vec2::new(disp_w, disp_h),
                                                    Sense::hover(),
                                                );
                                                let p = ui.painter();
                                                p.rect_filled(
                                                    thumb_rect,
                                                    CornerRadius::same(3),
                                                    theme::bg_monitor(),
                                                );
                                                if let Some(tex) = self.player.hover_texture() {
                                                    p.image(
                                                        tex.id(),
                                                        thumb_rect,
                                                        egui::Rect::from_min_max(
                                                            egui::pos2(0.0, 0.0),
                                                            egui::pos2(1.0, 1.0),
                                                        ),
                                                        Color32::WHITE,
                                                    );
                                                } else {
                                                    p.text(
                                                        thumb_rect.center(),
                                                        Align2::CENTER_CENTER,
                                                        "Preview...",
                                                        egui::FontId::proportional(11.0),
                                                        theme::cyan(),
                                                    );
                                                }
                                            });
                                    });
                            }
                        }

                        // ---- MULTI-TRACK AUDIO & IMAGE OVERLAY LANES ----
                        let mut lanes_bottom = rail_rect.bottom();
                        if show_lanes && has_media && duration > 0.0 {
                            ui.add_space(4.0);
                            let lanes_area_resp = ScrollArea::vertical()
                                .id_salt("timeline_tracks_scroll")
                                .max_height(142.0)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    let hover_pos = ctx.input(|i| i.pointer.hover_pos());
                                    let pointer_pos = ctx.input(|i| i.pointer.interact_pos());

                                    // Source Clip Audio Mute Section lanes
                                    for idx in 0..self.source_audio.mute_regions.len() {
                                        let id = self.source_audio.mute_regions[idx].id;
                                        let enabled = self.source_audio.mute_regions[idx].enabled;
                                        let s = self.source_audio.mute_regions[idx]
                                            .start_secs
                                            .clamp(0.0, duration);
                                        let e = self.source_audio.mute_regions[idx]
                                            .end_secs
                                            .clamp((s + 0.05).min(duration), duration);
                                        let is_sel = self.selected_mute_region_id == Some(id);
                                        let is_paint = self.timeline_paint_target
                                            == Some(TimelinePaintTarget::MuteRegion(id));

                                        let lane_h = 20.0;
                                        let (lr, _) = ui.allocate_exact_size(
                                            Vec2::new(full_w, lane_h),
                                            Sense::hover(),
                                        );
                                        timeline_overall_rect = timeline_overall_rect.union(lr);
                                        lanes_bottom = lanes_bottom.max(lr.bottom());

                                        let g_rect = egui::Rect::from_min_max(
                                            lr.min,
                                            egui::pos2(lr.left() + gutter_w - 6.0, lr.bottom()),
                                        );
                                        let t_rect = egui::Rect::from_min_max(
                                            egui::pos2(lr.left() + gutter_w, lr.top()),
                                            egui::pos2(lr.left() + gutter_w + rail_w, lr.bottom()),
                                        );

                                        let g_resp = ui.interact(
                                            g_rect,
                                            Id::new(("tl_mute_gutter", id)),
                                            Sense::click(),
                                        );
                                        if g_resp.hovered() {
                                            self.hovered_timeline_item =
                                                Some(HoveredTimelineItem::MuteRegion(id));
                                        }
                                        let g_member = TimelineGroupMember::MuteRegion(id);
                                        let g_id_opt = self.timeline_groups.get(&g_member).copied();
                                        let g_sel = self.group_selection.contains(&g_member);
                                        if g_resp.clicked() {
                                            if self.group_mode {
                                                if !self.group_selection.remove(&g_member) {
                                                    self.group_selection.insert(g_member);
                                                }
                                            }
                                            self.selected_mute_region_id = Some(id);
                                            if alt_held {
                                                alt_seek_target = Some(if shift_held { e } else { s });
                                            }
                                        }
                                        {
                                            let p = ui.painter();
                                            p.rect(
                                                g_rect,
                                                CornerRadius::same(3),
                                                if g_sel {
                                                    theme::cyan_dim_bg()
                                                } else if is_sel || is_paint {
                                                    Color32::from_rgba_unmultiplied(220, 38, 68, 52)
                                                } else {
                                                    theme::bg_well()
                                                },
                                                Stroke::new(
                                                    if g_sel { 1.5 } else { 1.0_f32 },
                                                    if g_sel {
                                                        theme::cyan_bright()
                                                    } else if is_sel || is_paint {
                                                        theme::crimson()
                                                    } else {
                                                        theme::border_well()
                                                    },
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            let g_tag = g_id_opt
                                                .map(|g| format!("[G{g}] "))
                                                .unwrap_or_default();
                                            p.text(
                                                egui::pos2(g_rect.left() + 6.0, g_rect.center().y),
                                                Align2::LEFT_CENTER,
                                                format!("{g_tag}MUTE #{}", idx + 1),
                                                egui::FontId::monospace(9.5),
                                                if enabled {
                                                    Color32::from_rgb(255, 130, 148)
                                                } else {
                                                    theme::text_muted()
                                                },
                                            );
                                        }

                                        let l_resp = ui.interact(
                                            t_rect,
                                            Id::new(("tl_mute_lane", id)),
                                            Sense::click_and_drag(),
                                        );
                                        let x0 = time_to_x(t_rect, s);
                                        let x1 = time_to_x(t_rect, e);
                                        let bar_r = egui::Rect::from_min_max(
                                            egui::pos2(
                                                x0.clamp(t_rect.left(), t_rect.right()),
                                                t_rect.top() + 2.0,
                                            ),
                                            egui::pos2(
                                                x1.clamp(t_rect.left(), t_rect.right()).max(
                                                    x0.clamp(t_rect.left(), t_rect.right()) + 3.0,
                                                ),
                                                t_rect.bottom() - 2.0,
                                            ),
                                        );
                                        if l_resp.hovered() {
                                            self.hovered_timeline_item =
                                                Some(HoveredTimelineItem::MuteRegion(id));
                                            if let Some(hp) = hover_pos {
                                                current_hover_secs = Some(x_to_time(t_rect, hp.x));
                                                if alt_held {
                                                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                                } else if is_paint {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                                } else if (hp.x - x0).abs() <= 7.0
                                                    || (hp.x - x1).abs() <= 7.0
                                                {
                                                    ctx.set_cursor_icon(
                                                        egui::CursorIcon::ResizeHorizontal,
                                                    );
                                                } else if hp.x > x0 && hp.x < x1 {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                                } else {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                                }
                                            }
                                        }
                                        if l_resp.clicked() {
                                            self.selected_mute_region_id = Some(id);
                                            if self.group_mode {
                                                if !self.group_selection.remove(&g_member) {
                                                    self.group_selection.insert(g_member);
                                                }
                                            }
                                            if alt_held {
                                                alt_seek_target = Some(if shift_held { e } else { s });
                                            }
                                        } else if l_resp.drag_started() && !alt_held {
                                            self.selected_mute_region_id = Some(id);
                                            if let Some(pos) = ctx
                                                .input(|i| i.pointer.press_origin())
                                                .or(pointer_pos)
                                            {
                                                let t = x_to_time(t_rect, pos.x);
                                                if is_paint {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::MutePaint {
                                                            id,
                                                            anchor_secs: t,
                                                        });
                                                } else if (pos.x - x0).abs() <= 7.0 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::MuteResizeStart { id });
                                                } else if (pos.x - x1).abs() <= 7.0 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::MuteResizeEnd { id });
                                                } else if pos.x > x0 && pos.x < x1 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::MuteMove {
                                                            id,
                                                            grab_offset_secs: t - s,
                                                            span_secs: (e - s).max(0.05),
                                                        });
                                                } else {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::MutePaint {
                                                            id,
                                                            anchor_secs: t,
                                                        });
                                                }
                                            }
                                        }
                                        {
                                            let p = ui.painter();
                                            p.rect(
                                                t_rect,
                                                CornerRadius::same(3),
                                                theme::bg_monitor(),
                                                Stroke::new(
                                                    1.0_f32,
                                                    if is_paint {
                                                        theme::amber()
                                                    } else {
                                                        theme::border_well()
                                                    },
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            let clipped = p.with_clip_rect(t_rect);
                                            if x1 >= t_rect.left() && x0 <= t_rect.right() {
                                                let fill = if !enabled {
                                                    Color32::from_rgba_unmultiplied(120, 60, 70, 42)
                                                } else if is_sel {
                                                    Color32::from_rgba_unmultiplied(235, 55, 85, 138)
                                                } else {
                                                    Color32::from_rgba_unmultiplied(220, 38, 68, 96)
                                                };
                                                clipped.rect(
                                                    bar_r,
                                                    CornerRadius::same(3),
                                                    fill,
                                                    Stroke::new(1.2_f32, theme::crimson()),
                                                    egui::StrokeKind::Inside,
                                                );
                                                if bar_r.width() > 42.0 {
                                                    clipped.text(
                                                        egui::pos2(
                                                            bar_r.left() + 6.0,
                                                            bar_r.center().y,
                                                        ),
                                                        Align2::LEFT_CENTER,
                                                        format!("MUTED ({:.1}s)", (e - s).max(0.0)),
                                                        egui::FontId::monospace(9.5),
                                                        Color32::WHITE,
                                                    );
                                                }
                                            }
                                            let px = time_to_x(t_rect, displayed_pos);
                                            if px >= t_rect.left() && px <= t_rect.right() {
                                                clipped.line_segment(
                                                    [
                                                        egui::pos2(px, t_rect.top()),
                                                        egui::pos2(px, t_rect.bottom()),
                                                    ],
                                                    Stroke::new(1.4_f32, Color32::WHITE),
                                                );
                                            }
                                        }
                                        ui.add_space(2.0);
                                    }

                                    // Audio track lanes
                                    for idx in 0..self.external_audios.len() {
                                        let id = self.external_audios[idx].id;
                                        let enabled = self.external_audios[idx].enabled;
                                        let name = self.external_audios[idx].name.clone();
                                        let (s, e) = self.external_audios[idx]
                                            .resolved_timeline_span(
                                                self.trim_start_secs,
                                                self.trim_end_secs,
                                                duration,
                                            );
                                        let is_sel = self.selected_audio_id == Some(id);
                                        let is_paint = self.timeline_paint_target
                                            == Some(TimelinePaintTarget::Audio(id));

                                        let lane_h = 22.0;
                                        let (lr, _) = ui.allocate_exact_size(
                                            Vec2::new(full_w, lane_h),
                                            Sense::hover(),
                                        );
                                        timeline_overall_rect = timeline_overall_rect.union(lr);
                                        lanes_bottom = lanes_bottom.max(lr.bottom());

                                        let g_rect = egui::Rect::from_min_max(
                                            lr.min,
                                            egui::pos2(lr.left() + gutter_w - 6.0, lr.bottom()),
                                        );
                                        let t_rect = egui::Rect::from_min_max(
                                            egui::pos2(lr.left() + gutter_w, lr.top()),
                                            egui::pos2(lr.left() + gutter_w + rail_w, lr.bottom()),
                                        );

                                        // Gutter label (click to select track, Alt+Click to jump playhead to start frame)
                                        let g_resp = ui.interact(
                                            g_rect,
                                            Id::new(("tl_aud_gutter", id)),
                                            Sense::click(),
                                        );
                                        if g_resp.hovered() {
                                            self.hovered_timeline_item =
                                                Some(HoveredTimelineItem::ExternalAudio(id));
                                        }
                                        let g_member = TimelineGroupMember::Audio(id);
                                        let g_id_opt = self.timeline_groups.get(&g_member).copied();
                                        let g_sel = self.group_selection.contains(&g_member);
                                        if g_resp.clicked() {
                                            if self.group_mode {
                                                if !self.group_selection.remove(&g_member) {
                                                    self.group_selection.insert(g_member);
                                                }
                                            }
                                            self.selected_audio_id = Some(id);
                                            selected_audio_inputs_dirty = true;
                                            if alt_held {
                                                alt_seek_target = Some(if shift_held { e } else { s });
                                            }
                                        }
                                        {
                                            let p = ui.painter();
                                            p.rect(
                                                g_rect,
                                                CornerRadius::same(3),
                                                if g_sel {
                                                    theme::cyan_dim_bg()
                                                } else if is_sel || is_paint {
                                                    theme::violet_dim_bg()
                                                } else {
                                                    theme::bg_well()
                                                },
                                                Stroke::new(
                                                    if g_sel { 1.5 } else { 1.0_f32 },
                                                    if g_sel {
                                                        theme::cyan_bright()
                                                    } else if is_sel || is_paint {
                                                        theme::violet()
                                                    } else {
                                                        theme::border_well()
                                                    },
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            let g_tag = g_id_opt
                                                .map(|g| format!("[G{g}] "))
                                                .unwrap_or_default();
                                            let lbl = format!("{g_tag}♪ {}", truncate_middle(&name, 10));
                                            p.text(
                                                egui::pos2(g_rect.left() + 6.0, g_rect.center().y),
                                                Align2::LEFT_CENTER,
                                                lbl,
                                                egui::FontId::monospace(9.5),
                                                if enabled {
                                                    Color32::from_rgb(200, 175, 255)
                                                } else {
                                                    theme::text_muted()
                                                },
                                            );
                                        }

                                        // Interactive track lane
                                        let l_resp = ui.interact(
                                            t_rect,
                                            Id::new(("tl_aud_lane", id)),
                                            Sense::click_and_drag(),
                                        );

                                        let x0 = time_to_x(t_rect, s);
                                        let x1 = time_to_x(t_rect, e);
                                        let bar_r = egui::Rect::from_min_max(
                                            egui::pos2(
                                                x0.clamp(t_rect.left(), t_rect.right()),
                                                t_rect.top() + 2.0,
                                            ),
                                            egui::pos2(
                                                x1.clamp(t_rect.left(), t_rect.right())
                                                    .max(x0.clamp(t_rect.left(), t_rect.right()) + 3.0),
                                                t_rect.bottom() - 2.0,
                                            ),
                                        );

                                        if l_resp.hovered() {
                                            self.hovered_timeline_item =
                                                Some(HoveredTimelineItem::ExternalAudio(id));
                                            if let Some(hp) = hover_pos {
                                                current_hover_secs = Some(x_to_time(t_rect, hp.x));
                                                if alt_held {
                                                    ctx.set_cursor_icon(
                                                        egui::CursorIcon::PointingHand,
                                                    );
                                                } else if is_paint {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                                } else if (hp.x - x0).abs() <= 7.0
                                                    || (hp.x - x1).abs() <= 7.0
                                                {
                                                    ctx.set_cursor_icon(
                                                        egui::CursorIcon::ResizeHorizontal,
                                                    );
                                                } else if hp.x > x0 && hp.x < x1 {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                                } else {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                                }
                                            }
                                        }

                                        if l_resp.secondary_clicked() {
                                            if let Some(pos) = pointer_pos.or(hover_pos) {
                                                let ct = x_to_time(t_rect, pos.x);
                                                ctx.data_mut(|d| {
                                                    d.insert_temp(Id::new(("aud_ctx_click_t", id)), ct);
                                                });
                                            }
                                        }

                                        let mut aud_razor_split: Option<f64> = None;
                                        if l_resp.clicked() {
                                            if theme::is_kdenlive_ui()
                                                && self.kdenlive_tool == KdenliveTimelineTool::Razor
                                            {
                                                if let Some(pos) = pointer_pos.or(hover_pos) {
                                                    aud_razor_split = Some(x_to_time(t_rect, pos.x));
                                                }
                                            } else {
                                                self.selected_audio_id = Some(id);
                                                selected_audio_inputs_dirty = true;
                                                if alt_held {
                                                    alt_seek_target = Some(if shift_held { e } else { s });
                                                }
                                            }
                                        } else if l_resp.drag_started() && !alt_held {
                                            self.selected_audio_id = Some(id);
                                            selected_audio_inputs_dirty = true;
                                            if let Some(pos) = ctx
                                                .input(|i| i.pointer.press_origin())
                                                .or(pointer_pos)
                                            {
                                                let t = x_to_time(t_rect, pos.x);
                                                if is_paint {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::AudioPaint {
                                                            id,
                                                            anchor_secs: t,
                                                        });
                                                } else if (pos.x - x0).abs() <= 7.0 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::AudioResizeStart { id });
                                                } else if (pos.x - x1).abs() <= 7.0 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::AudioResizeEnd { id });
                                                } else if pos.x > x0 && pos.x < x1 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::AudioMove {
                                                            id,
                                                            grab_offset_secs: t - s,
                                                            span_secs: (e - s).max(0.05),
                                                        });
                                                } else {
                                                    // Dragging on empty lane area directly paints the audio region!
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::AudioPaint {
                                                            id,
                                                            anchor_secs: t,
                                                        });
                                                }
                                            }
                                        }

                                        // Right-click context menu for External Audio bar
                                        {
                                            let mut aud_split_at: Option<f64> = aud_razor_split;
                                            let mut aud_dup = false;
                                            let mut aud_del = false;
                                            let saved_click_t: Option<f64> = ctx.data(|d| {
                                                d.get_temp(Id::new(("aud_ctx_click_t", id)))
                                            });
                                            l_resp.context_menu(|ui| {
                                                if let Some(ext) = self.external_audios.iter_mut().find(|a| a.id == id) {
                                                    ui.label(RichText::new(format!("Audio: {}", ext.name)).strong().size(11.0));
                                                    ui.separator();
                                                    let (cur_s, cur_e) = ext.resolved_timeline_span(
                                                        self.trim_start_secs,
                                                        self.trim_end_secs,
                                                        duration,
                                                    );
                                                    let can_split_ph = displayed_pos > cur_s + 0.03
                                                        && displayed_pos < cur_e - 0.03;
                                                    if ui
                                                        .add_enabled(
                                                            can_split_ph,
                                                            egui::Button::new(format!(
                                                                "Split at Playhead ({})",
                                                                format_timestamp(displayed_pos, false)
                                                            )),
                                                        )
                                                        .on_hover_text(
                                                            "Split this audio track at the current playhead into two editable halves",
                                                        )
                                                        .clicked()
                                                    {
                                                        aud_split_at = Some(displayed_pos);
                                                        ui.close_menu();
                                                    }
                                                    if let Some(ct) = saved_click_t {
                                                        let can_split_click =
                                                            ct > cur_s + 0.03 && ct < cur_e - 0.03;
                                                        if ui
                                                            .add_enabled(
                                                                can_split_click,
                                                                egui::Button::new(format!(
                                                                    "Split Here ({})",
                                                                    format_timestamp(ct, false)
                                                                )),
                                                            )
                                                            .on_hover_text(
                                                                "Split this audio track where you right-clicked",
                                                            )
                                                            .clicked()
                                                        {
                                                            aud_split_at = Some(ct);
                                                            ui.close_menu();
                                                        }
                                                    }
                                                    ui.separator();
                                                    let mut st = cur_s;
                                                    let mut en = cur_e;
                                                    let mut len = (cur_e - cur_s).max(0.05);
                                                    ui.horizontal(|ui| {
                                                        ui.label("Timeline Start:");
                                                        if ui.add(egui::DragValue::new(&mut st).range(0.0..=duration.max(0.1)).speed(0.05).suffix("s")).changed() {
                                                            ext.play_at_secs = Some(st);
                                                            selected_audio_inputs_dirty = true;
                                                        }
                                                        if ui.small_button("Now").clicked() {
                                                            ext.play_at_secs = Some(displayed_pos);
                                                            selected_audio_inputs_dirty = true;
                                                        }
                                                    });
                                                    ui.horizontal(|ui| {
                                                        ui.label("Timeline End:");
                                                        if ui.add(egui::DragValue::new(&mut en).range(0.05..=duration.max(0.1)).speed(0.05).suffix("s")).changed() {
                                                            ext.end_at_secs = Some(en.max(st + 0.05));
                                                            selected_audio_inputs_dirty = true;
                                                        }
                                                        if ui.small_button("Now").clicked() {
                                                            ext.end_at_secs = Some(displayed_pos.max(cur_s + 0.05));
                                                            selected_audio_inputs_dirty = true;
                                                        }
                                                    });
                                                    ui.horizontal(|ui| {
                                                        ui.label("Length:");
                                                        if ui.add(egui::DragValue::new(&mut len).range(0.05..=3600.0).speed(0.05).suffix("s")).changed() {
                                                            ext.end_at_secs = Some((cur_s + len).min(duration.max(0.1)));
                                                            selected_audio_inputs_dirty = true;
                                                        }
                                                    });
                                                    ui.separator();
                                                    ui.horizontal(|ui| {
                                                        ui.label("Internal Start:");
                                                        if ui.add(egui::DragValue::new(&mut ext.offset_secs).range(0.0..=3600.0).speed(0.05).suffix("s")).changed() {
                                                            selected_audio_inputs_dirty = true;
                                                        }
                                                    });
                                                    let mut src_end = ext.source_end_secs.unwrap_or(ext.audio_duration_secs.unwrap_or(duration));
                                                    ui.horizontal(|ui| {
                                                        ui.label("Internal End:");
                                                        if ui.add(egui::DragValue::new(&mut src_end).range(0.05..=3600.0).speed(0.05).suffix("s")).changed() {
                                                            ext.source_end_secs = Some(src_end);
                                                            selected_audio_inputs_dirty = true;
                                                        }
                                                        if ui.small_button("Full").clicked() {
                                                            ext.source_end_secs = None;
                                                            selected_audio_inputs_dirty = true;
                                                        }
                                                    });
                                                    ui.horizontal(|ui| {
                                                        ui.label("Speed:");
                                                        if ui.add(egui::DragValue::new(&mut ext.playback_speed).range(0.05..=100.0).speed(0.05).suffix("×")).changed() {
                                                            selected_audio_inputs_dirty = true;
                                                        }
                                                    });
                                                    ui.separator();
                                                    if ui.button("Duplicate").clicked() {
                                                        aud_dup = true;
                                                        ui.close_menu();
                                                    }
                                                    if ui.button(RichText::new("Delete").color(Color32::from_rgb(239, 68, 68))).clicked() {
                                                        aud_del = true;
                                                        ui.close_menu();
                                                    }
                                                }
                                            });
                                            if let Some(st) = aud_split_at {
                                                if self.split_external_audio_at(id, st, ctx) {
                                                    selected_audio_inputs_dirty = true;
                                                    ext_audios_dirty = true;
                                                }
                                            }
                                            if aud_dup {
                                                if let Some(orig) = self.external_audios.iter().find(|a| a.id == id).cloned() {
                                                    self.push_undo_now();
                                                    let mut copy = orig;
                                                    let nid = self.next_audio_id;
                                                    self.next_audio_id += 1;
                                                    copy.id = nid;
                                                    copy.name = format!("{} (copy)", copy.name);
                                                    self.external_audios.push(copy);
                                                    self.selected_audio_id = Some(nid);
                                                    selected_audio_inputs_dirty = true;
                                                    ext_audios_dirty = true;
                                                }
                                            }
                                            if aud_del {
                                                self.push_undo_now();
                                                self.external_audios.retain(|a| a.id != id);
                                                if self.selected_audio_id == Some(id) {
                                                    self.selected_audio_id = self.external_audios.first().map(|a| a.id);
                                                }
                                                let member = TimelineGroupMember::Audio(id);
                                                self.timeline_groups.remove(&member);
                                                self.group_selection.remove(&member);
                                                if self.timeline_paint_target == Some(TimelinePaintTarget::Audio(id)) {
                                                    self.timeline_paint_target = None;
                                                }
                                                selected_audio_inputs_dirty = true;
                                                ext_audios_dirty = true;
                                            }
                                        }

                                        // Paint lane & bar
                                        {
                                            let p = ui.painter();
                                            p.rect(
                                                t_rect,
                                                CornerRadius::same(3),
                                                theme::bg_monitor(),
                                                Stroke::new(
                                                    1.0_f32,
                                                    if is_paint {
                                                        theme::amber()
                                                    } else {
                                                        theme::border_well()
                                                    },
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            let clipped = p.with_clip_rect(t_rect);
                                            if x1 >= t_rect.left() && x0 <= t_rect.right() {
                                                let fill = if !enabled {
                                                    Color32::from_rgba_unmultiplied(110, 90, 150, 40)
                                                } else if is_sel {
                                                    Color32::from_rgba_unmultiplied(156, 86, 255, 130)
                                                } else {
                                                    Color32::from_rgba_unmultiplied(138, 72, 235, 92)
                                                };
                                                let border = if !enabled {
                                                    theme::text_muted()
                                                } else if is_sel {
                                                    Color32::from_rgb(212, 168, 255)
                                                } else {
                                                    theme::violet()
                                                };
                                                clipped.rect(
                                                    bar_r,
                                                    CornerRadius::same(3),
                                                    fill,
                                                    Stroke::new(1.2_f32, border),
                                                    egui::StrokeKind::Inside,
                                                );
                                                if bar_r.width() > 46.0 {
                                                    let tag = format!(
                                                        "{} ({:.1}s)",
                                                        truncate_middle(&name, 14),
                                                        (e - s).max(0.0)
                                                    );
                                                    clipped.text(
                                                        egui::pos2(
                                                            bar_r.left() + 6.0,
                                                            bar_r.center().y,
                                                        ),
                                                        Align2::LEFT_CENTER,
                                                        tag,
                                                        egui::FontId::monospace(9.5),
                                                        Color32::WHITE,
                                                    );
                                                }
                                            }
                                            // Playhead continuation across this lane
                                            let px = time_to_x(t_rect, displayed_pos);
                                            if px >= t_rect.left() && px <= t_rect.right() {
                                                clipped.line_segment(
                                                    [
                                                        egui::pos2(px, t_rect.top()),
                                                        egui::pos2(px, t_rect.bottom()),
                                                    ],
                                                    Stroke::new(1.4_f32, Color32::WHITE),
                                                );
                                            }
                                        }
                                        ui.add_space(2.0);
                                    }

                                    // Image overlay lanes (when images enabled)
                                    if self.images_enabled {
                                        for idx in (0..self.overlays.len()).rev() {
                                            let id = self.overlays[idx].id;
                                            let enabled = self.overlays[idx].enabled;
                                            let name = self.overlays[idx].name.clone();
                                            let s = self.overlays[idx]
                                                .start_secs
                                                .unwrap_or(self.trim_start_secs)
                                                .clamp(0.0, duration);
                                            let clip_e = if self.trim_end_secs > self.trim_start_secs
                                            {
                                                self.trim_end_secs
                                            } else {
                                                duration
                                            };
                                            let e = self.overlays[idx]
                                                .end_secs
                                                .unwrap_or(clip_e)
                                                .clamp((s + 0.05).min(duration), duration);
                                            let is_sel = self.selected_overlay_id == Some(id);
                                            let is_paint = self.timeline_paint_target
                                                == Some(TimelinePaintTarget::Overlay(id));

                                            let lane_h = 20.0;
                                            let (lr, _) = ui.allocate_exact_size(
                                                Vec2::new(full_w, lane_h),
                                                Sense::hover(),
                                            );
                                            timeline_overall_rect = timeline_overall_rect.union(lr);
                                            lanes_bottom = lanes_bottom.max(lr.bottom());

                                            let g_rect = egui::Rect::from_min_max(
                                                lr.min,
                                                egui::pos2(lr.left() + gutter_w - 6.0, lr.bottom()),
                                            );
                                            let t_rect = egui::Rect::from_min_max(
                                                egui::pos2(lr.left() + gutter_w, lr.top()),
                                                egui::pos2(
                                                    lr.left() + gutter_w + rail_w,
                                                    lr.bottom(),
                                                ),
                                            );

                                            let g_resp = ui.interact(
                                                g_rect,
                                                Id::new(("tl_img_gutter", id)),
                                                Sense::click(),
                                            );
                                            if g_resp.hovered() {
                                                self.hovered_timeline_item =
                                                    Some(HoveredTimelineItem::Overlay(id));
                                            }
                                            let g_member = TimelineGroupMember::Overlay(id);
                                            let g_id_opt = self.timeline_groups.get(&g_member).copied();
                                            let g_sel = self.group_selection.contains(&g_member);
                                            if g_resp.clicked() {
                                                if self.group_mode {
                                                    if !self.group_selection.remove(&g_member) {
                                                        self.group_selection.insert(g_member);
                                                    }
                                                }
                                                self.selected_overlay_id = Some(id);
                                                self.side_tab = SideTab::Images;
                                                selected_overlay_inputs_dirty = true;
                                                if alt_held {
                                                    alt_seek_target = Some(if shift_held { e } else { s });
                                                }
                                            }
                                            {
                                                let p = ui.painter();
                                                p.rect(
                                                    g_rect,
                                                    CornerRadius::same(3),
                                                    if g_sel {
                                                        theme::cyan_dim_bg()
                                                    } else if is_sel || is_paint {
                                                        theme::emerald_fill()
                                                    } else {
                                                        theme::bg_well()
                                                    },
                                                    Stroke::new(
                                                        if g_sel { 1.5 } else { 1.0_f32 },
                                                        if g_sel {
                                                            theme::cyan_bright()
                                                        } else if is_sel || is_paint {
                                                            theme::emerald()
                                                        } else {
                                                            theme::border_well()
                                                        },
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let g_tag = g_id_opt
                                                    .map(|g| format!("[G{g}] "))
                                                    .unwrap_or_default();
                                                let lbl = format!(
                                                    "{g_tag}{} {}",
                                                    if self.overlays[idx].is_video { "[VID]" } else { "[IMG]" },
                                                    truncate_middle(&name, 10)
                                                );
                                                p.text(
                                                    egui::pos2(
                                                        g_rect.left() + 6.0,
                                                        g_rect.center().y,
                                                    ),
                                                    Align2::LEFT_CENTER,
                                                    lbl,
                                                    egui::FontId::monospace(9.5),
                                                    if enabled {
                                                        theme::emerald_bright()
                                                    } else {
                                                        theme::text_muted()
                                                    },
                                                );
                                            }

                                            let l_resp = ui.interact(
                                                t_rect,
                                                Id::new(("tl_img_lane", id)),
                                                Sense::click_and_drag(),
                                            );
                                            let x0 = time_to_x(t_rect, s);
                                            let x1 = time_to_x(t_rect, e);
                                            let bar_r = egui::Rect::from_min_max(
                                                egui::pos2(
                                                    x0.clamp(t_rect.left(), t_rect.right()),
                                                    t_rect.top() + 2.0,
                                                ),
                                                egui::pos2(
                                                    x1.clamp(t_rect.left(), t_rect.right()).max(
                                                        x0.clamp(t_rect.left(), t_rect.right())
                                                            + 3.0,
                                                    ),
                                                    t_rect.bottom() - 2.0,
                                                ),
                                            );

                                            if l_resp.hovered() {
                                                self.hovered_timeline_item =
                                                    Some(HoveredTimelineItem::Overlay(id));
                                                if let Some(hp) = hover_pos {
                                                    current_hover_secs =
                                                        Some(x_to_time(t_rect, hp.x));
                                                    if alt_held {
                                                        ctx.set_cursor_icon(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    } else if is_paint {
                                                        ctx.set_cursor_icon(
                                                            egui::CursorIcon::Crosshair,
                                                        );
                                                    } else if (hp.x - x0).abs() <= 7.0
                                                        || (hp.x - x1).abs() <= 7.0
                                                    {
                                                        ctx.set_cursor_icon(
                                                            egui::CursorIcon::ResizeHorizontal,
                                                        );
                                                    } else if hp.x > x0 && hp.x < x1 {
                                                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                                    } else {
                                                        ctx.set_cursor_icon(
                                                            egui::CursorIcon::Crosshair,
                                                        );
                                                    }
                                                }
                                            }

                                            if l_resp.secondary_clicked() {
                                                if let Some(pos) = pointer_pos.or(hover_pos) {
                                                    let ct = x_to_time(t_rect, pos.x);
                                                    ctx.data_mut(|d| {
                                                        d.insert_temp(
                                                            Id::new(("ov_ctx_click_t", id)),
                                                            ct,
                                                        );
                                                    });
                                                }
                                            }

                                            let mut ov_razor_split: Option<f64> = None;
                                            if l_resp.clicked() {
                                                if theme::is_kdenlive_ui()
                                                    && self.kdenlive_tool
                                                        == KdenliveTimelineTool::Razor
                                                {
                                                    if let Some(pos) = pointer_pos.or(hover_pos) {
                                                        ov_razor_split =
                                                            Some(x_to_time(t_rect, pos.x));
                                                    }
                                                } else {
                                                    self.selected_overlay_id = Some(id);
                                                    self.side_tab = SideTab::Images;
                                                    selected_overlay_inputs_dirty = true;
                                                    if alt_held {
                                                        alt_seek_target =
                                                            Some(if shift_held { e } else { s });
                                                    }
                                                }
                                            } else if l_resp.drag_started() && !alt_held {
                                                self.selected_overlay_id = Some(id);
                                                selected_overlay_inputs_dirty = true;
                                                if let Some(pos) = ctx
                                                    .input(|i| i.pointer.press_origin())
                                                    .or(pointer_pos)
                                                {
                                                    let t = x_to_time(t_rect, pos.x);
                                                    if is_paint {
                                                        self.timeline_drag =
                                                            Some(TimelineDragOp::OverlayPaint {
                                                                id,
                                                                anchor_secs: t,
                                                            });
                                                    } else if (pos.x - x0).abs() <= 7.0 {
                                                        self.timeline_drag = Some(
                                                            TimelineDragOp::OverlayResizeStart {
                                                                id,
                                                            },
                                                        );
                                                    } else if (pos.x - x1).abs() <= 7.0 {
                                                        self.timeline_drag = Some(
                                                            TimelineDragOp::OverlayResizeEnd { id },
                                                        );
                                                    } else if pos.x > x0 && pos.x < x1 {
                                                        self.timeline_drag =
                                                            Some(TimelineDragOp::OverlayMove {
                                                                id,
                                                                grab_offset_secs: t - s,
                                                                span_secs: (e - s).max(0.05),
                                                            });
                                                    } else {
                                                        self.timeline_drag =
                                                            Some(TimelineDragOp::OverlayPaint {
                                                                id,
                                                                anchor_secs: t,
                                                            });
                                                    }
                                                }
                                            }

                                            // Right-click context menu for Overlay bar
                                            {
                                                let mut ov_split_at: Option<f64> = ov_razor_split;
                                                let mut ov_dup = false;
                                                let mut ov_del = false;
                                                let saved_click_t: Option<f64> = ctx.data(|d| {
                                                    d.get_temp(Id::new(("ov_ctx_click_t", id)))
                                                });
                                                l_resp.context_menu(|ui| {
                                                    if let Some(ov) = self.overlays.iter_mut().find(|o| o.id == id) {
                                                        ui.label(RichText::new(format!("Overlay: {}", ov.name)).strong().size(11.0));
                                                        ui.separator();
                                                        let (cur_s, cur_e) = (
                                                            ov.start_secs.unwrap_or(self.trim_start_secs),
                                                            ov.end_secs
                                                                .unwrap_or(self.trim_end_secs.max(duration))
                                                                .max(ov.start_secs.unwrap_or(self.trim_start_secs) + 0.05),
                                                        );
                                                        let can_split_ph = displayed_pos
                                                            > cur_s + 0.03
                                                            && displayed_pos < cur_e - 0.03;
                                                        if ui
                                                            .add_enabled(
                                                                can_split_ph,
                                                                egui::Button::new(format!(
                                                                    "Split at Playhead ({})",
                                                                    format_timestamp(
                                                                        displayed_pos,
                                                                        false
                                                                    )
                                                                )),
                                                            )
                                                            .on_hover_text(
                                                                "Split this overlay clip / GIF at the current playhead into two editable halves",
                                                            )
                                                            .clicked()
                                                        {
                                                            ov_split_at = Some(displayed_pos);
                                                            ui.close_menu();
                                                        }
                                                        if let Some(ct) = saved_click_t {
                                                            let can_split_click = ct > cur_s + 0.03
                                                                && ct < cur_e - 0.03;
                                                            if ui
                                                                .add_enabled(
                                                                    can_split_click,
                                                                    egui::Button::new(format!(
                                                                        "Split Here ({})",
                                                                        format_timestamp(ct, false)
                                                                    )),
                                                                )
                                                                .on_hover_text(
                                                                    "Split this overlay clip / GIF where you right-clicked",
                                                                )
                                                                .clicked()
                                                            {
                                                                ov_split_at = Some(ct);
                                                                ui.close_menu();
                                                            }
                                                        }
                                                        ui.separator();
                                                        let mut st = cur_s;
                                                        let mut en = cur_e;
                                                        let mut len = (cur_e - cur_s).max(0.05);
                                                        ui.horizontal(|ui| {
                                                            ui.label("Timeline Start:");
                                                            if ui.add(egui::DragValue::new(&mut st).range(0.0..=duration.max(0.1)).speed(0.05).suffix("s")).changed() {
                                                                ov.start_secs = Some(st);
                                                                selected_overlay_inputs_dirty = true;
                                                            }
                                                            if ui.small_button("Now").clicked() {
                                                                ov.start_secs = Some(displayed_pos);
                                                                selected_overlay_inputs_dirty = true;
                                                            }
                                                        });
                                                        ui.horizontal(|ui| {
                                                            ui.label("Timeline End:");
                                                            if ui.add(egui::DragValue::new(&mut en).range(0.05..=duration.max(0.1)).speed(0.05).suffix("s")).changed() {
                                                                ov.end_secs = Some(en.max(st + 0.05));
                                                                selected_overlay_inputs_dirty = true;
                                                            }
                                                            if ui.small_button("Now").clicked() {
                                                                ov.end_secs = Some(displayed_pos.max(cur_s + 0.05));
                                                                selected_overlay_inputs_dirty = true;
                                                            }
                                                        });
                                                        ui.horizontal(|ui| {
                                                            ui.label("Length:");
                                                            if ui.add(egui::DragValue::new(&mut len).range(0.05..=3600.0).speed(0.05).suffix("s")).changed() {
                                                                ov.end_secs = Some((cur_s + len).min(duration.max(0.1)));
                                                                selected_overlay_inputs_dirty = true;
                                                            }
                                                        });
                                                        if ov.is_animated() {
                                                            ui.separator();
                                                            ui.horizontal(|ui| {
                                                                ui.label("Internal Start:");
                                                                ui.add(egui::DragValue::new(&mut ov.source_start_secs).range(0.0..=3600.0).speed(0.05).suffix("s"));
                                                            });
                                                            let mut se = ov.source_end_secs.unwrap_or(ov.anim_duration_secs.max(0.1));
                                                            ui.horizontal(|ui| {
                                                                ui.label("Internal End:");
                                                                if ui.add(egui::DragValue::new(&mut se).range(0.05..=3600.0).speed(0.05).suffix("s")).changed() {
                                                                    ov.source_end_secs = Some(se.max(ov.source_start_secs + 0.05));
                                                                }
                                                                if ui.small_button("Full").clicked() {
                                                                    ov.source_end_secs = None;
                                                                }
                                                            });
                                                            ui.horizontal(|ui| {
                                                                ui.label("Speed:");
                                                                ui.add(egui::DragValue::new(&mut ov.playback_speed).range(0.05..=100.0).speed(0.05).suffix("×"));
                                                            });
                                                        }
                                                        ui.separator();
                                                        if ui
                                                            .button(
                                                                RichText::new("Open Item Timeline (Effects)...")
                                                                    .strong()
                                                                    .color(theme::cyan_bright()),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.selected_overlay_id = Some(id);
                                                            self.item_timeline_target = Some(ItemTimelineTarget::Overlay(id));
                                                            self.side_tab = SideTab::Images;
                                                            ui.close_menu();
                                                        }
                                                        if ui.button("Duplicate").clicked() {
                                                            ov_dup = true;
                                                            ui.close_menu();
                                                        }
                                                        if ui.button(RichText::new("Delete").color(Color32::from_rgb(239, 68, 68))).clicked() {
                                                            ov_del = true;
                                                            ui.close_menu();
                                                        }
                                                    }
                                                });
                                                if let Some(st) = ov_split_at {
                                                    if self.split_overlay_at(id, st, ctx) {
                                                        selected_overlay_inputs_dirty = true;
                                                        ext_audios_dirty = true;
                                                    }
                                                }
                                                if ov_dup {
                                                    if let Some(orig) = self.overlays.iter().find(|o| o.id == id).cloned() {
                                                        self.push_undo_now();
                                                        let mut copy = orig;
                                                        let nid = self.next_overlay_id;
                                                        self.next_overlay_id += 1;
                                                        copy.id = nid;
                                                        copy.name = format!("{} (copy)", copy.name);
                                                        copy.pos_x = (copy.pos_x + 0.04).clamp(0.05, 0.95);
                                                        copy.pos_y = (copy.pos_y + 0.04).clamp(0.05, 0.95);
                                                        let cimg = ColorImage::from_rgba_unmultiplied(
                                                            [copy.image.width() as usize, copy.image.height() as usize],
                                                            copy.image.as_raw(),
                                                        );
                                                        let tex = ctx.load_texture(
                                                            format!("image_overlay_{nid}"),
                                                            cimg,
                                                            TextureOptions::LINEAR,
                                                        );
                                                        self.overlay_textures.insert(nid, tex);
                                                        self.overlays.push(copy);
                                                        self.images_enabled = true;
                                                        self.selected_overlay_id = Some(nid);
                                                        selected_overlay_inputs_dirty = true;
                                                        ext_audios_dirty = true;
                                                    }
                                                }
                                                if ov_del {
                                                    self.push_undo_now();
                                                    self.overlays.retain(|o| o.id != id);
                                                    self.overlay_textures.remove(&id);
                                                    self.overlay_fx_keys.remove(&id);
                                                    if self.selected_overlay_id == Some(id) {
                                                        self.selected_overlay_id = self.overlays.first().map(|o| o.id);
                                                    }
                                                    if self.dragging_overlay_id == Some(id) {
                                                        self.dragging_overlay_id = None;
                                                    }
                                                    if self.item_timeline_target == Some(ItemTimelineTarget::Overlay(id)) {
                                                        self.item_timeline_target = None;
                                                    }
                                                    let member = TimelineGroupMember::Overlay(id);
                                                    self.timeline_groups.remove(&member);
                                                    self.group_selection.remove(&member);
                                                    if self.timeline_paint_target == Some(TimelinePaintTarget::Overlay(id)) {
                                                        self.timeline_paint_target = None;
                                                    }
                                                    selected_overlay_inputs_dirty = true;
                                                    ext_audios_dirty = true;
                                                }
                                            }

                                            {
                                                let p = ui.painter();
                                                p.rect(
                                                    t_rect,
                                                    CornerRadius::same(3),
                                                    theme::bg_monitor(),
                                                    Stroke::new(
                                                        1.0_f32,
                                                        if is_paint {
                                                            theme::amber()
                                                        } else {
                                                            theme::border_well()
                                                        },
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let clipped = p.with_clip_rect(t_rect);
                                                if x1 >= t_rect.left() && x0 <= t_rect.right() {
                                                    let fill = if !enabled {
                                                        Color32::from_rgba_unmultiplied(
                                                            80, 120, 110, 40,
                                                        )
                                                    } else if is_sel {
                                                        Color32::from_rgba_unmultiplied(
                                                            16, 214, 150, 125,
                                                        )
                                                    } else {
                                                        Color32::from_rgba_unmultiplied(
                                                            16, 185, 130, 82,
                                                        )
                                                    };
                                                    let border = if !enabled {
                                                        theme::text_muted()
                                                    } else if is_sel {
                                                        theme::emerald_bright()
                                                    } else {
                                                        theme::emerald()
                                                    };
                                                    clipped.rect(
                                                        bar_r,
                                                        CornerRadius::same(3),
                                                        fill,
                                                        Stroke::new(1.2_f32, border),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                    if bar_r.width() > 46.0 {
                                                        let tag = format!(
                                                            "{} ({:.1}s)",
                                                            truncate_middle(&name, 14),
                                                            (e - s).max(0.0)
                                                        );
                                                        clipped.text(
                                                            egui::pos2(
                                                                bar_r.left() + 6.0,
                                                                bar_r.center().y,
                                                            ),
                                                            Align2::LEFT_CENTER,
                                                            tag,
                                                            egui::FontId::monospace(9.5),
                                                            Color32::WHITE,
                                                        );
                                                    }
                                                }
                                                let px = time_to_x(t_rect, displayed_pos);
                                                if px >= t_rect.left() && px <= t_rect.right() {
                                                    clipped.line_segment(
                                                        [
                                                            egui::pos2(px, t_rect.top()),
                                                            egui::pos2(px, t_rect.bottom()),
                                                        ],
                                                        Stroke::new(1.4_f32, Color32::WHITE),
                                                    );
                                                }
                                            }
                                            ui.add_space(2.0);
                                        }
                                    }

                                    // Timed Text lanes (only shown for texts with 'On Timeline' toggled ON)
                                    if self.caption.has_any_timed_text() {
                                        let clip_e = if self.trim_end_secs > self.trim_start_secs {
                                            self.trim_end_secs
                                        } else {
                                            duration
                                        };
                                        let mut timed_texts: Vec<(TimedTextTarget, String, f64, f64)> =
                                            Vec::new();
                                        if self.caption.is_top_bottom_enabled()
                                            && (self.caption.top_bottom_timed
                                                || self.caption.top_bottom_start_secs.is_some()
                                                || self.caption.top_bottom_end_secs.is_some()
                                                || self.caption.has_top_bottom_motion())
                                        {
                                            let s = self
                                                .caption
                                                .top_bottom_start_secs
                                                .unwrap_or(self.trim_start_secs)
                                                .clamp(0.0, duration);
                                            let e = self
                                                .caption
                                                .top_bottom_end_secs
                                                .unwrap_or(clip_e)
                                                .clamp((s + 0.05).min(duration), duration);
                                            timed_texts.push((
                                                TimedTextTarget::TopBottom,
                                                "Top/Bottom".to_string(),
                                                s,
                                                e,
                                            ));
                                        }
                                        if self.caption.is_free_enabled()
                                            && (self.caption.free_primary_timed
                                                || self.caption.free_primary_start_secs.is_some()
                                                || self.caption.free_primary_end_secs.is_some()
                                                || self.caption.has_free_primary_motion())
                                        {
                                            let s = self
                                                .caption
                                                .free_primary_start_secs
                                                .unwrap_or(self.trim_start_secs)
                                                .clamp(0.0, duration);
                                            let e = self
                                                .caption
                                                .free_primary_end_secs
                                                .unwrap_or(clip_e)
                                                .clamp((s + 0.05).min(duration), duration);
                                            let lbl = if self.caption.free_text.trim().is_empty() {
                                                "Text #1".to_string()
                                            } else {
                                                truncate_middle(self.caption.free_text.trim(), 12)
                                            };
                                            timed_texts.push((
                                                TimedTextTarget::FreePrimary,
                                                lbl,
                                                s,
                                                e,
                                            ));
                                        }
                                        for it in &self.caption.extra_free_texts {
                                            if it.enabled
                                                && (it.timed
                                                    || it.start_secs.is_some()
                                                    || it.end_secs.is_some()
                                                    || it.has_motion_animation())
                                            {
                                                let s = it
                                                    .start_secs
                                                    .unwrap_or(self.trim_start_secs)
                                                    .clamp(0.0, duration);
                                                let e = it
                                                    .end_secs
                                                    .unwrap_or(clip_e)
                                                    .clamp((s + 0.05).min(duration), duration);
                                                let lbl = if it.text.trim().is_empty() {
                                                    format!("Text #{}", it.id + 1)
                                                } else {
                                                    truncate_middle(it.text.trim(), 12)
                                                };
                                                timed_texts.push((
                                                    TimedTextTarget::ExtraFree(it.id),
                                                    lbl,
                                                    s,
                                                    e,
                                                ));
                                            }
                                        }

                                        for (target, name, s, e) in timed_texts {
                                            let lane_h = 20.0;
                                            let (lr, _) = ui.allocate_exact_size(
                                                Vec2::new(full_w, lane_h),
                                                Sense::hover(),
                                            );
                                            timeline_overall_rect = timeline_overall_rect.union(lr);
                                            lanes_bottom = lanes_bottom.max(lr.bottom());

                                            let g_rect = egui::Rect::from_min_max(
                                                lr.min,
                                                egui::pos2(lr.left() + gutter_w - 6.0, lr.bottom()),
                                            );
                                            let t_rect = egui::Rect::from_min_max(
                                                egui::pos2(lr.left() + gutter_w, lr.top()),
                                                egui::pos2(
                                                    lr.left() + gutter_w + rail_w,
                                                    lr.bottom(),
                                                ),
                                            );

                                            let g_resp = ui.interact(
                                                g_rect,
                                                Id::new(("tl_txt_gutter", target)),
                                                Sense::click(),
                                            );
                                            if g_resp.hovered() {
                                                self.hovered_timeline_item =
                                                    Some(HoveredTimelineItem::TimedText(target));
                                            }
                                            let g_member = TimelineGroupMember::TimedText(target);
                                            let g_id_opt = self.timeline_groups.get(&g_member).copied();
                                            let g_sel = self.group_selection.contains(&g_member);
                                            if g_resp.clicked() {
                                                if self.group_mode {
                                                    if !self.group_selection.remove(&g_member) {
                                                        self.group_selection.insert(g_member);
                                                    }
                                                }
                                                self.side_tab = SideTab::Text;
                                                match target {
                                                    TimedTextTarget::FreePrimary => {
                                                        self.selected_free_text_id = 0;
                                                    }
                                                    TimedTextTarget::ExtraFree(id) => {
                                                        self.selected_free_text_id = id;
                                                    }
                                                    TimedTextTarget::TopBottom => {}
                                                }
                                                if alt_held {
                                                    alt_seek_target = Some(if shift_held { e } else { s });
                                                }
                                            }
                                            {
                                                let p = ui.painter();
                                                p.rect(
                                                    g_rect,
                                                    CornerRadius::same(3),
                                                    if g_sel {
                                                        theme::cyan_dim_bg()
                                                    } else {
                                                        Color32::from_rgba_unmultiplied(
                                                            245, 158, 11, 34,
                                                        )
                                                    },
                                                    Stroke::new(
                                                        if g_sel { 1.5 } else { 1.0_f32 },
                                                        if g_sel {
                                                            theme::cyan_bright()
                                                        } else {
                                                            theme::amber()
                                                        },
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let g_tag = g_id_opt
                                                    .map(|g| format!("[G{g}] "))
                                                    .unwrap_or_default();
                                                p.text(
                                                    egui::pos2(
                                                        g_rect.left() + 6.0,
                                                        g_rect.center().y,
                                                    ),
                                                    Align2::LEFT_CENTER,
                                                    format!(
                                                        "{g_tag}T {}",
                                                        truncate_middle(&name, 9)
                                                    ),
                                                    egui::FontId::monospace(9.5),
                                                    theme::amber(),
                                                );
                                            }

                                            let l_resp = ui.interact(
                                                t_rect,
                                                Id::new(("tl_txt_lane", target)),
                                                Sense::click_and_drag(),
                                            );
                                            let x0 = time_to_x(t_rect, s);
                                            let x1 = time_to_x(t_rect, e);
                                            let bar_r = egui::Rect::from_min_max(
                                                egui::pos2(
                                                    x0.clamp(t_rect.left(), t_rect.right()),
                                                    t_rect.top() + 2.0,
                                                ),
                                                egui::pos2(
                                                    x1.clamp(t_rect.left(), t_rect.right()).max(
                                                        x0.clamp(t_rect.left(), t_rect.right())
                                                            + 3.0,
                                                    ),
                                                    t_rect.bottom() - 2.0,
                                                ),
                                            );
                                            if l_resp.hovered() {
                                                self.hovered_timeline_item =
                                                    Some(HoveredTimelineItem::TimedText(target));
                                                if let Some(hp) = hover_pos {
                                                    current_hover_secs =
                                                        Some(x_to_time(t_rect, hp.x));
                                                    if alt_held {
                                                        ctx.set_cursor_icon(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    } else if (hp.x - x0).abs() <= 7.0
                                                        || (hp.x - x1).abs() <= 7.0
                                                    {
                                                        ctx.set_cursor_icon(
                                                            egui::CursorIcon::ResizeHorizontal,
                                                        );
                                                    } else if hp.x > x0 && hp.x < x1 {
                                                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                                    }
                                                }
                                            }
                                            if l_resp.clicked() {
                                                self.side_tab = SideTab::Text;
                                                match target {
                                                    TimedTextTarget::FreePrimary => {
                                                        self.selected_free_text_id = 0;
                                                    }
                                                    TimedTextTarget::ExtraFree(id) => {
                                                        self.selected_free_text_id = id;
                                                    }
                                                    TimedTextTarget::TopBottom => {}
                                                }
                                                if self.group_mode {
                                                    if !self.group_selection.remove(&g_member) {
                                                        self.group_selection.insert(g_member);
                                                    }
                                                }
                                                if alt_held {
                                                    alt_seek_target = Some(if shift_held { e } else { s });
                                                }
                                            } else if l_resp.drag_started() && !alt_held {
                                                if let Some(pos) = ctx
                                                    .input(|i| i.pointer.press_origin())
                                                    .or(pointer_pos)
                                                {
                                                    let t = x_to_time(t_rect, pos.x);
                                                    if (pos.x - x0).abs() <= 7.0 {
                                                        self.timeline_drag = Some(
                                                            TimelineDragOp::TextResizeStart {
                                                                target,
                                                            },
                                                        );
                                                    } else if (pos.x - x1).abs() <= 7.0 {
                                                        self.timeline_drag = Some(
                                                            TimelineDragOp::TextResizeEnd {
                                                                target,
                                                            },
                                                        );
                                                    } else if pos.x > x0 && pos.x < x1 {
                                                        self.timeline_drag =
                                                            Some(TimelineDragOp::TextMove {
                                                                target,
                                                                grab_offset_secs: t - s,
                                                                span_secs: (e - s).max(0.05),
                                                            });
                                                    }
                                                }
                                            }
                                            {
                                                let p = ui.painter();
                                                p.rect(
                                                    t_rect,
                                                    CornerRadius::same(3),
                                                    theme::bg_monitor(),
                                                    Stroke::new(1.0_f32, theme::border_well()),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let clipped = p.with_clip_rect(t_rect);
                                                if x1 >= t_rect.left() && x0 <= t_rect.right() {
                                                    clipped.rect(
                                                        bar_r,
                                                        CornerRadius::same(3),
                                                        Color32::from_rgba_unmultiplied(
                                                            245, 158, 11, 108,
                                                        ),
                                                        Stroke::new(1.2_f32, theme::amber()),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                    if bar_r.width() > 42.0 {
                                                        clipped.text(
                                                            egui::pos2(
                                                                bar_r.left() + 6.0,
                                                                bar_r.center().y,
                                                            ),
                                                            Align2::LEFT_CENTER,
                                                            format!(
                                                                "{} ({:.1}s)",
                                                                name,
                                                                (e - s).max(0.0)
                                                            ),
                                                            egui::FontId::monospace(9.5),
                                                            Color32::WHITE,
                                                        );
                                                    }
                                                }
                                                let px = time_to_x(t_rect, displayed_pos);
                                                if px >= t_rect.left() && px <= t_rect.right() {
                                                    clipped.line_segment(
                                                        [
                                                            egui::pos2(px, t_rect.top()),
                                                            egui::pos2(px, t_rect.bottom()),
                                                        ],
                                                        Stroke::new(1.4_f32, Color32::WHITE),
                                                    );
                                                }
                                            }
                                            // Right-click context menu for Text bar (matching Image/Video Overlays!)
                                            {
                                                let mut txt_dup = false;
                                                let mut txt_del = false;
                                                l_resp.context_menu(|ui| {
                                                    ui.label(
                                                        RichText::new(format!("Text: {}", name))
                                                            .strong()
                                                            .size(11.0),
                                                    );
                                                    ui.separator();
                                                    let mut st = s;
                                                    let mut en = e;
                                                    let mut len = (e - s).max(0.05);
                                                    let apply_bounds = |cap: &mut CaptionConfig, ns: f64, ne: f64| {
                                                        match target {
                                                            TimedTextTarget::TopBottom => {
                                                                cap.top_bottom_timed = true;
                                                                cap.top_bottom_start_secs = Some(ns);
                                                                cap.top_bottom_end_secs = Some(ne.max(ns + 0.05));
                                                            }
                                                            TimedTextTarget::FreePrimary => {
                                                                cap.free_primary_timed = true;
                                                                cap.free_primary_start_secs = Some(ns);
                                                                cap.free_primary_end_secs = Some(ne.max(ns + 0.05));
                                                            }
                                                            TimedTextTarget::ExtraFree(tid) => {
                                                                if let Some(it) = cap.extra_free_texts.iter_mut().find(|t| t.id == tid) {
                                                                    it.timed = true;
                                                                    it.start_secs = Some(ns);
                                                                    it.end_secs = Some(ne.max(ns + 0.05));
                                                                }
                                                            }
                                                        }
                                                    };
                                                    ui.horizontal(|ui| {
                                                        ui.label("Timeline Start:");
                                                        if ui.add(egui::DragValue::new(&mut st).range(0.0..=duration.max(0.1)).speed(0.05).suffix("s")).changed() {
                                                            apply_bounds(&mut self.caption, st, en);
                                                        }
                                                        if ui.small_button("Now").clicked() {
                                                            apply_bounds(&mut self.caption, displayed_pos, en.max(displayed_pos + 0.05));
                                                        }
                                                    });
                                                    ui.horizontal(|ui| {
                                                        ui.label("Timeline End:");
                                                        if ui.add(egui::DragValue::new(&mut en).range(0.05..=duration.max(0.1)).speed(0.05).suffix("s")).changed() {
                                                            apply_bounds(&mut self.caption, st, en.max(st + 0.05));
                                                        }
                                                        if ui.small_button("Now").clicked() {
                                                            apply_bounds(&mut self.caption, st, displayed_pos.max(st + 0.05));
                                                        }
                                                    });
                                                    ui.horizontal(|ui| {
                                                        ui.label("Length:");
                                                        if ui.add(egui::DragValue::new(&mut len).range(0.05..=3600.0).speed(0.05).suffix("s")).changed() {
                                                            apply_bounds(&mut self.caption, st, (st + len).min(duration.max(0.1)));
                                                        }
                                                    });
                                                    if !matches!(target, TimedTextTarget::TopBottom) {
                                                        ui.separator();
                                                        if ui
                                                            .button(
                                                                RichText::new("Open Item Timeline (Effects)...")
                                                                    .strong()
                                                                    .color(theme::cyan_bright()),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.side_tab = SideTab::Text;
                                                            match target {
                                                                TimedTextTarget::FreePrimary => {
                                                                    self.selected_free_text_id = 0;
                                                                    self.item_timeline_target =
                                                                        Some(ItemTimelineTarget::FreePrimaryText);
                                                                }
                                                                TimedTextTarget::ExtraFree(tid) => {
                                                                    self.selected_free_text_id = tid;
                                                                    self.item_timeline_target =
                                                                        Some(ItemTimelineTarget::ExtraFreeText(tid));
                                                                }
                                                                TimedTextTarget::TopBottom => {}
                                                            }
                                                            ui.close_menu();
                                                        }
                                                        if ui.button("Duplicate").clicked() {
                                                            txt_dup = true;
                                                            ui.close_menu();
                                                        }
                                                    }
                                                    if ui.button(RichText::new("Delete").color(Color32::from_rgb(239, 68, 68))).clicked() {
                                                        txt_del = true;
                                                        ui.close_menu();
                                                    }
                                                });
                                                if txt_dup {
                                                    self.push_undo_now();
                                                    let new_id = self.next_free_text_id;
                                                    self.next_free_text_id += 1;
                                                    let cloned = match target {
                                                        TimedTextTarget::FreePrimary => Some(FloatingTextItem {
                                                            id: new_id,
                                                            text: self.caption.free_text.clone(),
                                                            pos_x: (self.caption.pos_x + 0.04).clamp(0.05, 0.95),
                                                            pos_y: (self.caption.pos_y + 0.04).clamp(0.05, 0.95),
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
                                                            fade_in_secs: self.caption.free_primary_fade_in_secs,
                                                            fade_out_secs: self.caption.free_primary_fade_out_secs,
                                                            visual_fx: self.caption.free_primary_fx,
                                                            item_effects: self.caption.free_primary_item_effects.clone(),
                                                            block_style: self.caption.free_primary_block_style.clone(),
                                                            background: self.caption.free_primary_bg,
                                                            animation: self.caption.free_primary_anim,
                                                            anim_duration_secs: self.caption.free_primary_anim_duration,
                                                        }),
                                                        TimedTextTarget::ExtraFree(tid) => self
                                                            .caption
                                                            .extra_free_texts
                                                            .iter()
                                                            .find(|t| t.id == tid)
                                                            .cloned()
                                                            .map(|mut c| {
                                                                c.id = new_id;
                                                                c.pos_x = (c.pos_x + 0.04).clamp(0.05, 0.95);
                                                                c.pos_y = (c.pos_y + 0.04).clamp(0.05, 0.95);
                                                                c
                                                            }),
                                                        TimedTextTarget::TopBottom => None,
                                                    };
                                                    if let Some(ft) = cloned {
                                                        self.caption.extra_free_texts.push(ft);
                                                        self.selected_free_text_id = new_id;
                                                    }
                                                }
                                                if txt_del {
                                                    self.delete_hovered_timeline_item(
                                                        HoveredTimelineItem::TimedText(target),
                                                        ctx,
                                                    );
                                                }
                                            }
                                            ui.add_space(2.0);
                                        }
                                    }

                                    // Timed Video Effects lanes
                                    for idx in 0..self.effects.len() {
                                        let id = self.effects[idx].id;
                                        let enabled = self.effects[idx].enabled;
                                        let label_name = self.effects[idx].kind.label();
                                        let s = self.effects[idx].start_secs.clamp(0.0, duration);
                                        let e = self.effects[idx]
                                            .end_secs
                                            .clamp((s + 0.05).min(duration), duration);
                                        let is_sel = self.selected_effect_id == Some(id);
                                        let is_paint = self.timeline_paint_target
                                            == Some(TimelinePaintTarget::Effect(id));

                                        let lane_h = 20.0;
                                        let (lr, _) = ui.allocate_exact_size(
                                            Vec2::new(full_w, lane_h),
                                            Sense::hover(),
                                        );
                                        timeline_overall_rect = timeline_overall_rect.union(lr);
                                        lanes_bottom = lanes_bottom.max(lr.bottom());

                                        let g_rect = egui::Rect::from_min_max(
                                            lr.min,
                                            egui::pos2(lr.left() + gutter_w - 6.0, lr.bottom()),
                                        );
                                        let t_rect = egui::Rect::from_min_max(
                                            egui::pos2(lr.left() + gutter_w, lr.top()),
                                            egui::pos2(lr.left() + gutter_w + rail_w, lr.bottom()),
                                        );

                                        let g_resp = ui.interact(
                                            g_rect,
                                            Id::new(("tl_fx_gutter", id)),
                                            Sense::click(),
                                        );
                                        if g_resp.hovered() {
                                            self.hovered_timeline_item =
                                                Some(HoveredTimelineItem::Effect(id));
                                        }
                                        let g_member = TimelineGroupMember::Effect(id);
                                        let g_id_opt = self.timeline_groups.get(&g_member).copied();
                                        let g_sel = self.group_selection.contains(&g_member);
                                        if g_resp.clicked() {
                                            if self.group_mode {
                                                if !self.group_selection.remove(&g_member) {
                                                    self.group_selection.insert(g_member);
                                                }
                                            }
                                            self.selected_effect_id = Some(id);
                                            self.side_tab = SideTab::Effects;
                                            if alt_held {
                                                alt_seek_target = Some(if shift_held { e } else { s });
                                            }
                                        }
                                        {
                                            let p = ui.painter();
                                            p.rect(
                                                g_rect,
                                                CornerRadius::same(3),
                                                if g_sel {
                                                    theme::cyan_dim_bg()
                                                } else if is_sel || is_paint {
                                                    Color32::from_rgba_unmultiplied(236, 72, 153, 52)
                                                } else {
                                                    theme::bg_well()
                                                },
                                                Stroke::new(
                                                    if g_sel { 1.5 } else { 1.0_f32 },
                                                    if g_sel {
                                                        theme::cyan_bright()
                                                    } else if is_sel || is_paint {
                                                        Color32::from_rgb(244, 114, 182)
                                                    } else {
                                                        theme::border_well()
                                                    },
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            let g_tag = g_id_opt
                                                .map(|g| format!("[G{g}] "))
                                                .unwrap_or_default();
                                            p.text(
                                                egui::pos2(g_rect.left() + 6.0, g_rect.center().y),
                                                Align2::LEFT_CENTER,
                                                format!(
                                                    "{g_tag}FX {}",
                                                    truncate_middle(label_name, 8)
                                                ),
                                                egui::FontId::monospace(9.5),
                                                if enabled {
                                                    Color32::from_rgb(249, 168, 212)
                                                } else {
                                                    theme::text_muted()
                                                },
                                            );
                                        }

                                        let l_resp = ui.interact(
                                            t_rect,
                                            Id::new(("tl_fx_lane", id)),
                                            Sense::click_and_drag(),
                                        );
                                        let x0 = time_to_x(t_rect, s);
                                        let x1 = time_to_x(t_rect, e);
                                        let bar_r = egui::Rect::from_min_max(
                                            egui::pos2(
                                                x0.clamp(t_rect.left(), t_rect.right()),
                                                t_rect.top() + 2.0,
                                            ),
                                            egui::pos2(
                                                x1.clamp(t_rect.left(), t_rect.right()).max(
                                                    x0.clamp(t_rect.left(), t_rect.right()) + 3.0,
                                                ),
                                                t_rect.bottom() - 2.0,
                                            ),
                                        );
                                        if l_resp.hovered() {
                                            self.hovered_timeline_item =
                                                Some(HoveredTimelineItem::Effect(id));
                                            if let Some(hp) = hover_pos {
                                                current_hover_secs = Some(x_to_time(t_rect, hp.x));
                                                if alt_held {
                                                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                                } else if is_paint {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                                } else if (hp.x - x0).abs() <= 7.0
                                                    || (hp.x - x1).abs() <= 7.0
                                                {
                                                    ctx.set_cursor_icon(
                                                        egui::CursorIcon::ResizeHorizontal,
                                                    );
                                                } else if hp.x > x0 && hp.x < x1 {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                                } else {
                                                    ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                                }
                                            }
                                        }
                                        if l_resp.clicked() {
                                            self.selected_effect_id = Some(id);
                                            self.side_tab = SideTab::Effects;
                                            if self.group_mode {
                                                if !self.group_selection.remove(&g_member) {
                                                    self.group_selection.insert(g_member);
                                                }
                                            }
                                            if alt_held {
                                                alt_seek_target = Some(if shift_held { e } else { s });
                                            }
                                        } else if l_resp.drag_started() && !alt_held {
                                            self.selected_effect_id = Some(id);
                                            self.side_tab = SideTab::Effects;
                                            if let Some(pos) = ctx
                                                .input(|i| i.pointer.press_origin())
                                                .or(pointer_pos)
                                            {
                                                let t = x_to_time(t_rect, pos.x);
                                                if is_paint {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::EffectPaint {
                                                            id,
                                                            anchor_secs: t,
                                                        });
                                                } else if (pos.x - x0).abs() <= 7.0 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::EffectResizeStart {
                                                            id,
                                                        });
                                                } else if (pos.x - x1).abs() <= 7.0 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::EffectResizeEnd {
                                                            id,
                                                        });
                                                } else if pos.x > x0 && pos.x < x1 {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::EffectMove {
                                                            id,
                                                            grab_offset_secs: t - s,
                                                            span_secs: (e - s).max(0.05),
                                                        });
                                                } else {
                                                    self.timeline_drag =
                                                        Some(TimelineDragOp::EffectPaint {
                                                            id,
                                                            anchor_secs: t,
                                                        });
                                                }
                                            }
                                        }
                                        {
                                            let p = ui.painter();
                                            p.rect(
                                                t_rect,
                                                CornerRadius::same(3),
                                                theme::bg_monitor(),
                                                Stroke::new(
                                                    1.0_f32,
                                                    if is_paint {
                                                        theme::amber()
                                                    } else {
                                                        theme::border_well()
                                                    },
                                                ),
                                                egui::StrokeKind::Inside,
                                            );
                                            let clipped = p.with_clip_rect(t_rect);
                                            if x1 >= t_rect.left() && x0 <= t_rect.right() {
                                                let fill = if !enabled {
                                                    Color32::from_rgba_unmultiplied(120, 70, 100, 40)
                                                } else if is_sel {
                                                    Color32::from_rgba_unmultiplied(236, 72, 153, 138)
                                                } else {
                                                    Color32::from_rgba_unmultiplied(219, 39, 119, 96)
                                                };
                                                clipped.rect(
                                                    bar_r,
                                                    CornerRadius::same(3),
                                                    fill,
                                                    Stroke::new(
                                                        1.2_f32,
                                                        Color32::from_rgb(244, 114, 182),
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                                if bar_r.width() > 42.0 {
                                                    clipped.text(
                                                        egui::pos2(
                                                            bar_r.left() + 6.0,
                                                            bar_r.center().y,
                                                        ),
                                                        Align2::LEFT_CENTER,
                                                        format!(
                                                            "{} ({:.1}s)",
                                                            label_name,
                                                            (e - s).max(0.0)
                                                        ),
                                                        egui::FontId::monospace(9.5),
                                                        Color32::WHITE,
                                                    );
                                                }
                                            }
                                                let px = time_to_x(t_rect, displayed_pos);
                                                if px >= t_rect.left() && px <= t_rect.right() {
                                                    clipped.line_segment(
                                                        [
                                                            egui::pos2(px, t_rect.top()),
                                                            egui::pos2(px, t_rect.bottom()),
                                                        ],
                                                        Stroke::new(1.4_f32, Color32::WHITE),
                                                    );
                                                }
                                            }
                                            ui.add_space(2.0);
                                        }

                                        // Timed Speed Region lanes
                                        for idx in 0..self.speed_regions.len() {
                                            let id = self.speed_regions[idx].id;
                                            let enabled = self.speed_regions[idx].enabled;
                                            let spd = self.speed_regions[idx].speed;
                                            let s = self.speed_regions[idx].start_secs.clamp(0.0, duration);
                                            let e = self.speed_regions[idx]
                                                .end_secs
                                                .clamp((s + 0.05).min(duration), duration);
                                            let is_sel = self.selected_speed_region_id == Some(id);
                                            let is_paint = self.timeline_paint_target
                                                == Some(TimelinePaintTarget::SpeedRegion(id));

                                            let lane_h = 20.0;
                                            let (lr, _) = ui.allocate_exact_size(
                                                Vec2::new(full_w, lane_h),
                                                Sense::hover(),
                                            );
                                            timeline_overall_rect = timeline_overall_rect.union(lr);
                                            lanes_bottom = lanes_bottom.max(lr.bottom());

                                            let g_rect = egui::Rect::from_min_max(
                                                lr.min,
                                                egui::pos2(lr.left() + gutter_w - 6.0, lr.bottom()),
                                            );
                                            let t_rect = egui::Rect::from_min_max(
                                                egui::pos2(lr.left() + gutter_w, lr.top()),
                                                egui::pos2(lr.left() + gutter_w + rail_w, lr.bottom()),
                                            );

                                            let g_resp = ui.interact(
                                                g_rect,
                                                Id::new(("tl_spd_gutter", id)),
                                                Sense::click(),
                                            );
                                            if g_resp.hovered() {
                                                self.hovered_timeline_item =
                                                    Some(HoveredTimelineItem::SpeedRegion(id));
                                            }
                                            let g_member = TimelineGroupMember::SpeedRegion(id);
                                            let g_id_opt = self.timeline_groups.get(&g_member).copied();
                                            let g_sel = self.group_selection.contains(&g_member);
                                            if g_resp.clicked() {
                                                if self.group_mode {
                                                    if !self.group_selection.remove(&g_member) {
                                                        self.group_selection.insert(g_member);
                                                    }
                                                }
                                                self.selected_speed_region_id = Some(id);
                                                self.side_tab = SideTab::Effects;
                                                if alt_held {
                                                    alt_seek_target = Some(if shift_held { e } else { s });
                                                }
                                            }
                                            {
                                                let p = ui.painter();
                                                p.rect(
                                                    g_rect,
                                                    CornerRadius::same(3),
                                                    if g_sel {
                                                        theme::cyan_dim_bg()
                                                    } else if is_sel || is_paint {
                                                        Color32::from_rgba_unmultiplied(245, 158, 11, 52)
                                                    } else {
                                                        theme::bg_well()
                                                    },
                                                    Stroke::new(
                                                        if g_sel { 1.5 } else { 1.0_f32 },
                                                        if g_sel {
                                                            theme::cyan_bright()
                                                        } else if is_sel || is_paint {
                                                            theme::amber()
                                                        } else {
                                                            theme::border_well()
                                                        },
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let g_tag = g_id_opt
                                                    .map(|g| format!("[G{g}] "))
                                                    .unwrap_or_default();
                                                p.text(
                                                    egui::pos2(g_rect.left() + 6.0, g_rect.center().y),
                                                    Align2::LEFT_CENTER,
                                                    format!("{g_tag}SPD {spd:.2}×"),
                                                    egui::FontId::monospace(9.5),
                                                    if enabled {
                                                        theme::amber()
                                                    } else {
                                                        theme::text_muted()
                                                    },
                                                );
                                            }

                                            let l_resp = ui.interact(
                                                t_rect,
                                                Id::new(("tl_spd_lane", id)),
                                                Sense::click_and_drag(),
                                            );
                                            let x0 = time_to_x(t_rect, s);
                                            let x1 = time_to_x(t_rect, e).max(x0 + 6.0);
                                            let bar_r = egui::Rect::from_min_max(
                                                egui::pos2(x0.max(t_rect.left()), t_rect.top() + 2.0),
                                                egui::pos2(x1.min(t_rect.right()), t_rect.bottom() - 2.0),
                                            );

                                            if l_resp.hovered() {
                                                if let Some(hp) = hover_pos {
                                                    current_hover_secs = Some(x_to_time(t_rect, hp.x));
                                                    if hp.x >= x0 - 4.0 && hp.x <= x1 + 4.0 {
                                                        self.hovered_timeline_item =
                                                            Some(HoveredTimelineItem::SpeedRegion(id));
                                                    }
                                                    if is_paint {
                                                        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                                    } else if (hp.x - x0).abs() <= 6.0 || (hp.x - x1).abs() <= 6.0 {
                                                        ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                                                    } else if hp.x >= x0 && hp.x <= x1 {
                                                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                                    }
                                                }
                                            }

                                            if l_resp.is_pointer_button_down_on()
                                                && ctx.input(|i| i.pointer.primary_pressed())
                                                && self.timeline_drag.is_none()
                                            {
                                                if let Some(pos) = pointer_pos {
                                                    self.selected_speed_region_id = Some(id);
                                                    self.side_tab = SideTab::Effects;
                                                    if alt_held {
                                                        alt_seek_target = Some(if shift_held { e } else { s });
                                                    } else {
                                                        let t = x_to_time(t_rect, pos.x);
                                                        if is_paint {
                                                            self.timeline_drag =
                                                                Some(TimelineDragOp::SpeedPaint {
                                                                    id,
                                                                    anchor_secs: t,
                                                                });
                                                        } else if (pos.x - x0).abs() <= 6.0 {
                                                            self.timeline_drag =
                                                                Some(TimelineDragOp::SpeedResizeStart { id });
                                                        } else if (pos.x - x1).abs() <= 6.0 {
                                                            self.timeline_drag =
                                                                Some(TimelineDragOp::SpeedResizeEnd { id });
                                                        } else if pos.x >= x0 && pos.x <= x1 {
                                                            self.timeline_drag =
                                                                Some(TimelineDragOp::SpeedMove {
                                                                    id,
                                                                    grab_offset_secs: (t - s).max(0.0),
                                                                    span_secs: (e - s).max(0.05),
                                                                });
                                                        } else {
                                                            self.timeline_drag =
                                                                Some(TimelineDragOp::SpeedPaint {
                                                                    id,
                                                                    anchor_secs: t,
                                                                });
                                                        }
                                                    }
                                                }
                                            }

                                            {
                                                let p = ui.painter();
                                                p.rect(
                                                    t_rect,
                                                    CornerRadius::same(3),
                                                    theme::bg_monitor(),
                                                    Stroke::new(
                                                        1.0_f32,
                                                        if is_paint {
                                                            theme::amber()
                                                        } else {
                                                            theme::border_well()
                                                        },
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let clipped = p.with_clip_rect(t_rect);
                                                if x1 >= t_rect.left() && x0 <= t_rect.right() {
                                                    let fill = if !enabled {
                                                        Color32::from_rgba_unmultiplied(120, 95, 45, 40)
                                                    } else if is_sel {
                                                        Color32::from_rgba_unmultiplied(245, 158, 11, 148)
                                                    } else {
                                                        Color32::from_rgba_unmultiplied(217, 119, 6, 108)
                                                    };
                                                    clipped.rect(
                                                        bar_r,
                                                        CornerRadius::same(3),
                                                        fill,
                                                        Stroke::new(1.2_f32, theme::amber()),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                    if bar_r.width() > 42.0 {
                                                        clipped.text(
                                                            egui::pos2(
                                                                bar_r.left() + 6.0,
                                                                bar_r.center().y,
                                                            ),
                                                            Align2::LEFT_CENTER,
                                                            format!(
                                                                "{:.2}× ({:.1}s)",
                                                                spd,
                                                                (e - s).max(0.0)
                                                            ),
                                                            egui::FontId::monospace(9.5),
                                                            Color32::WHITE,
                                                        );
                                                    }
                                                }
                                                let px = time_to_x(t_rect, displayed_pos);
                                                if px >= t_rect.left() && px <= t_rect.right() {
                                                    clipped.line_segment(
                                                        [
                                                            egui::pos2(px, t_rect.top()),
                                                            egui::pos2(px, t_rect.bottom()),
                                                        ],
                                                        Stroke::new(1.4_f32, Color32::WHITE),
                                                    );
                                                }
                                            }
                                            ui.add_space(2.0);
                                        }

                                        // Timed Paintable Audio FX Region lanes (Main Clip Only / All Audio / Sub-Clips)
                                        let mut ar_dup_id: Option<u64> = None;
                                        let mut ar_del_id: Option<u64> = None;
                                        for idx in 0..self.audio_effect_regions.len() {
                                            let id = self.audio_effect_regions[idx].id;
                                            let enabled = self.audio_effect_regions[idx].enabled;
                                            let summary = self.audio_effect_regions[idx].summary_label();
                                            let target_lbl = self.audio_effect_target_label(
                                                self.audio_effect_regions[idx].target,
                                            );
                                            let s = self.audio_effect_regions[idx]
                                                .start_secs
                                                .clamp(0.0, duration);
                                            let e = self.audio_effect_regions[idx]
                                                .end_secs
                                                .clamp((s + 0.05).min(duration), duration);
                                            let is_sel = self.selected_audio_effect_id == Some(id);
                                            let is_paint = self.timeline_paint_target
                                                == Some(TimelinePaintTarget::AudioEffect(id));

                                            let lane_h = 20.0;
                                            let (lr, _) = ui.allocate_exact_size(
                                                Vec2::new(full_w, lane_h),
                                                Sense::hover(),
                                            );
                                            timeline_overall_rect = timeline_overall_rect.union(lr);
                                            lanes_bottom = lanes_bottom.max(lr.bottom());

                                            let g_rect = egui::Rect::from_min_max(
                                                lr.min,
                                                egui::pos2(lr.left() + gutter_w - 6.0, lr.bottom()),
                                            );
                                            let t_rect = egui::Rect::from_min_max(
                                                egui::pos2(lr.left() + gutter_w, lr.top()),
                                                egui::pos2(lr.left() + gutter_w + rail_w, lr.bottom()),
                                            );

                                            let g_resp = ui.interact(
                                                g_rect,
                                                Id::new(("tl_afx_gutter", id)),
                                                Sense::click(),
                                            );
                                            if g_resp.hovered() {
                                                self.hovered_timeline_item =
                                                    Some(HoveredTimelineItem::AudioEffect(id));
                                            }
                                            let g_member = TimelineGroupMember::AudioEffect(id);
                                            let g_id_opt = self.timeline_groups.get(&g_member).copied();
                                            let g_sel = self.group_selection.contains(&g_member);
                                            if g_resp.clicked() {
                                                if self.group_mode {
                                                    if !self.group_selection.remove(&g_member) {
                                                        self.group_selection.insert(g_member);
                                                    }
                                                }
                                                self.selected_audio_effect_id = Some(id);
                                                self.side_tab = SideTab::Effects;
                                                if alt_held {
                                                    alt_seek_target = Some(if shift_held { e } else { s });
                                                }
                                            }
                                            {
                                                let p = ui.painter();
                                                p.rect(
                                                    g_rect,
                                                    CornerRadius::same(3),
                                                    if g_sel {
                                                        theme::cyan_dim_bg()
                                                    } else if is_sel || is_paint {
                                                        theme::with_alpha(theme::cyan(), 56)
                                                    } else {
                                                        theme::bg_well()
                                                    },
                                                    Stroke::new(
                                                        if g_sel { 1.5 } else { 1.0_f32 },
                                                        if g_sel || is_sel || is_paint {
                                                            theme::cyan()
                                                        } else {
                                                            theme::border_well()
                                                        },
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let g_tag = g_id_opt
                                                    .map(|g| format!("[G{g}] "))
                                                    .unwrap_or_default();
                                                p.text(
                                                    egui::pos2(g_rect.left() + 6.0, g_rect.center().y),
                                                    Align2::LEFT_CENTER,
                                                    truncate_middle(&format!("{g_tag}AFX {summary}"), 14),
                                                    egui::FontId::monospace(9.5),
                                                    if enabled {
                                                        theme::cyan_bright()
                                                    } else {
                                                        theme::text_muted()
                                                    },
                                                );
                                            }

                                            let l_resp = ui.interact(
                                                t_rect,
                                                Id::new(("tl_afx_lane", id)),
                                                Sense::click_and_drag(),
                                            );
                                            let x0 = time_to_x(t_rect, s);
                                            let x1 = time_to_x(t_rect, e).max(x0 + 6.0);
                                            let bar_r = egui::Rect::from_min_max(
                                                egui::pos2(x0.max(t_rect.left()), t_rect.top() + 2.0),
                                                egui::pos2(x1.min(t_rect.right()), t_rect.bottom() - 2.0),
                                            );

                                            if l_resp.hovered() {
                                                if let Some(hp) = hover_pos {
                                                    current_hover_secs = Some(x_to_time(t_rect, hp.x));
                                                    if hp.x >= x0 - 4.0 && hp.x <= x1 + 4.0 {
                                                        self.hovered_timeline_item =
                                                            Some(HoveredTimelineItem::AudioEffect(id));
                                                    }
                                                    if is_paint {
                                                        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
                                                    } else if (hp.x - x0).abs() <= 6.0 || (hp.x - x1).abs() <= 6.0 {
                                                        ctx.set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                                                    } else if hp.x >= x0 && hp.x <= x1 {
                                                        ctx.set_cursor_icon(egui::CursorIcon::Grab);
                                                    }
                                                }
                                            }
                                            if l_resp.clicked() {
                                                self.selected_audio_effect_id = Some(id);
                                                self.side_tab = SideTab::Effects;
                                                if alt_held {
                                                    alt_seek_target = Some(if shift_held { e } else { s });
                                                }
                                            } else if l_resp.drag_started() && !alt_held {
                                                if let Some(pos) = ctx
                                                    .input(|i| i.pointer.press_origin())
                                                    .or(pointer_pos)
                                                {
                                                    self.selected_audio_effect_id = Some(id);
                                                    self.side_tab = SideTab::Effects;
                                                    if is_paint {
                                                        let t = x_to_time(t_rect, pos.x);
                                                        self.timeline_drag =
                                                            Some(TimelineDragOp::AudioEffectPaint {
                                                                id,
                                                                anchor_secs: t,
                                                            });
                                                    } else if (pos.x - x0).abs() <= 6.0 {
                                                        self.timeline_drag =
                                                            Some(TimelineDragOp::AudioEffectResizeStart { id });
                                                    } else if (pos.x - x1).abs() <= 6.0 {
                                                        self.timeline_drag =
                                                            Some(TimelineDragOp::AudioEffectResizeEnd { id });
                                                    } else if pos.x >= x0 && pos.x <= x1 {
                                                        let click_t = x_to_time(t_rect, pos.x);
                                                        self.timeline_drag =
                                                            Some(TimelineDragOp::AudioEffectMove {
                                                                id,
                                                                grab_offset_secs: (click_t - s).max(0.0),
                                                                span_secs: (e - s).max(0.05),
                                                            });
                                                    } else {
                                                        let t = x_to_time(t_rect, pos.x);
                                                        self.timeline_drag =
                                                            Some(TimelineDragOp::AudioEffectPaint {
                                                                id,
                                                                anchor_secs: t,
                                                            });
                                                    }
                                                }
                                            }
                                            l_resp.context_menu(|ui| {
                                                ui.label(
                                                    RichText::new(format!("Audio FX: {summary}"))
                                                        .strong()
                                                        .color(theme::cyan_bright()),
                                                );
                                                ui.label(
                                                    RichText::new(format!("Target: {target_lbl}"))
                                                        .size(10.0)
                                                        .color(theme::text_secondary()),
                                                );
                                                ui.separator();
                                                if ui.button("Duplicate").clicked() {
                                                    ar_dup_id = Some(id);
                                                    ui.close_menu();
                                                }
                                                if ui
                                                    .button(
                                                        RichText::new("Delete")
                                                            .color(Color32::from_rgb(239, 68, 68)),
                                                    )
                                                    .clicked()
                                                {
                                                    ar_del_id = Some(id);
                                                    ui.close_menu();
                                                }
                                            });
                                            {
                                                let p = ui.painter();
                                                p.rect(
                                                    t_rect,
                                                    CornerRadius::same(3),
                                                    theme::bg_monitor(),
                                                    Stroke::new(
                                                        1.0_f32,
                                                        if is_paint {
                                                            theme::cyan()
                                                        } else {
                                                            theme::border_well()
                                                        },
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );
                                                let clipped = p.with_clip_rect(t_rect);
                                                if x1 >= t_rect.left() && x0 <= t_rect.right() {
                                                    let fill = if !enabled {
                                                        Color32::from_rgba_unmultiplied(110, 75, 45, 42)
                                                    } else if is_sel {
                                                        theme::with_alpha(theme::cyan(), 148)
                                                    } else {
                                                        Color32::from_rgba_unmultiplied(212, 98, 12, 108)
                                                    };
                                                    clipped.rect(
                                                        bar_r,
                                                        CornerRadius::same(3),
                                                        fill,
                                                        Stroke::new(1.2_f32, theme::cyan()),
                                                        egui::StrokeKind::Inside,
                                                    );
                                                    if bar_r.width() > 48.0 {
                                                        clipped.text(
                                                            egui::pos2(
                                                                bar_r.left() + 6.0,
                                                                bar_r.center().y,
                                                            ),
                                                            Align2::LEFT_CENTER,
                                                            format!("{summary} [{target_lbl}]"),
                                                            egui::FontId::monospace(9.5),
                                                            Color32::WHITE,
                                                        );
                                                    }
                                                }
                                                let px = time_to_x(t_rect, displayed_pos);
                                                if px >= t_rect.left() && px <= t_rect.right() {
                                                    clipped.line_segment(
                                                        [
                                                            egui::pos2(px, t_rect.top()),
                                                            egui::pos2(px, t_rect.bottom()),
                                                        ],
                                                        Stroke::new(1.4_f32, Color32::WHITE),
                                                    );
                                                }
                                            }
                                            ui.add_space(2.0);
                                        }
                                        if let Some(did) = ar_dup_id {
                                            if let Some(orig) = self
                                                .audio_effect_regions
                                                .iter()
                                                .find(|r| r.id == did)
                                                .cloned()
                                            {
                                                self.push_undo_now();
                                                let mut copy = orig;
                                                let nid = self.next_audio_effect_id;
                                                self.next_audio_effect_id += 1;
                                                copy.id = nid;
                                                self.audio_effect_regions.push(copy);
                                                self.selected_audio_effect_id = Some(nid);
                                            }
                                        }
                                        if let Some(did) = ar_del_id {
                                            self.push_undo_now();
                                            self.audio_effect_regions.retain(|r| r.id != did);
                                            if self.selected_audio_effect_id == Some(did) {
                                                self.selected_audio_effect_id =
                                                    self.audio_effect_regions.first().map(|r| r.id);
                                            }
                                            if self.timeline_paint_target
                                                == Some(TimelinePaintTarget::AudioEffect(did))
                                            {
                                                self.timeline_paint_target = None;
                                            }
                                        }
                                    });
                            timeline_overall_rect =
                                timeline_overall_rect.union(lanes_area_resp.inner_rect);
                        }

                        // Paint playhead needle on the main video rail on top
                        if has_media && duration > 0.0 {
                            let px = time_to_x(video_rail_rect, displayed_pos);
                            if px >= video_rail_rect.left() && px <= video_rail_rect.right() {
                                let p = ui.painter();
                                let ph_col = if theme::is_kdenlive_ui() {
                                    Color32::from_rgb(218, 68, 83)
                                } else {
                                    Color32::WHITE
                                };
                                p.line_segment(
                                    [
                                        egui::pos2(px, video_rail_rect.top()),
                                        egui::pos2(px, video_rail_rect.bottom()),
                                    ],
                                    Stroke::new(2.0_f32, ph_col),
                                );
                                // Crisp top playhead triangle cap
                                p.add(egui::Shape::convex_polygon(
                                    vec![
                                        egui::pos2(px - 6.0, video_rail_rect.top()),
                                        egui::pos2(px + 6.0, video_rail_rect.top()),
                                        egui::pos2(px, video_rail_rect.top() + 8.0),
                                    ],
                                    ph_col,
                                    Stroke::NONE,
                                ));
                            }
                        }

                        // ---- ACTIVE DRAG UPDATES (processed smoothly regardless of pointer leaving track) ----
                        if let Some(op) = self.timeline_drag {
                            let pointer_down = ctx.input(|i| {
                                i.pointer.primary_down() || i.pointer.middle_down()
                            });
                            if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                                let raw_t = x_to_time(video_rail_rect, pos.x);
                                let px_per_sec = video_rail_rect.width().max(1.0) as f64 / view_dur.max(1e-4);
                                let t = if matches!(op, TimelineDragOp::Scrub | TimelineDragOp::Pan { .. }) {
                                    raw_t
                                } else {
                                    self.snap_timeline_secs(raw_t, px_per_sec, ctrl_held)
                                };
                                current_hover_secs = Some(raw_t);
                                match op {
                                    TimelineDragOp::Scrub => {
                                        self.scrubbing = true;
                                        self.scrub_value = t;
                                        self.player.preview_scrub(t, ctx);
                                    }
                                    TimelineDragOp::Pan {
                                        anchor_x,
                                        orig_view_start,
                                    } => {
                                        let dx = (pos.x - anchor_x) as f64;
                                        let dt = (dx / video_rail_rect.width().max(1.0) as f64)
                                            * view_dur;
                                        let max_s = (duration - view_dur).max(0.0);
                                        self.timeline_view_start =
                                            (orig_view_start - dt).clamp(0.0, max_s);
                                    }
                                    TimelineDragOp::ClipStart => {
                                        let max_s = (self.trim_end_secs - 0.05).max(0.0);
                                        self.set_trim_start(t.clamp(0.0, max_s));
                                    }
                                    TimelineDragOp::ClipEnd => {
                                        let min_e = (self.trim_start_secs + 0.05).min(duration);
                                        self.set_trim_end(t.clamp(min_e, duration));
                                    }
                                    TimelineDragOp::AudioMove {
                                        id,
                                        grab_offset_secs,
                                        span_secs,
                                    } => {
                                        let (ns, ne) = self.snap_timeline_span(
                                            raw_t - grab_offset_secs,
                                            span_secs,
                                            duration,
                                            px_per_sec,
                                            ctrl_held,
                                        );
                                        let mut delta = 0.0;
                                        if let Some(ext) =
                                            self.external_audios.iter_mut().find(|e| e.id == id)
                                        {
                                            let old_s =
                                                ext.play_at_secs.unwrap_or(self.trim_start_secs);
                                            delta = ns - old_s;
                                            ext.play_at_secs = Some(ns);
                                            ext.end_at_secs = Some(ne);
                                            selected_audio_inputs_dirty = true;
                                        }
                                        let (ed, sd) = self.shift_grouped_peers(
                                            TimelineGroupMember::Audio(id),
                                            delta,
                                            duration,
                                        );
                                        if ed {
                                            selected_overlay_inputs_dirty = true;
                                        }
                                        if sd {
                                            source_audio_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::AudioResizeStart { id } => {
                                        if let Some(ext) =
                                            self.external_audios.iter_mut().find(|e| e.id == id)
                                        {
                                            let (_, cur_e) = ext.resolved_timeline_span(
                                                self.trim_start_secs,
                                                self.trim_end_secs,
                                                duration,
                                            );
                                            let ns = t.clamp(0.0, (cur_e - 0.05).max(0.0));
                                            ext.play_at_secs = Some(ns);
                                            selected_audio_inputs_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::AudioResizeEnd { id } => {
                                        if let Some(ext) =
                                            self.external_audios.iter_mut().find(|e| e.id == id)
                                        {
                                            let cur_s =
                                                ext.play_at_secs.unwrap_or(self.trim_start_secs);
                                            let ne = t.clamp((cur_s + 0.05).min(duration), duration);
                                            ext.end_at_secs = Some(ne);
                                            selected_audio_inputs_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::AudioPaint { id, anchor_secs } => {
                                        if let Some(ext) =
                                            self.external_audios.iter_mut().find(|e| e.id == id)
                                        {
                                            let ns = anchor_secs.min(t);
                                            let ne = anchor_secs.max(t).max(ns + 0.05).min(duration);
                                            ext.play_at_secs = Some(ns);
                                            ext.end_at_secs = Some(ne);
                                            selected_audio_inputs_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::OverlayMove {
                                        id,
                                        grab_offset_secs,
                                        span_secs,
                                    } => {
                                        let (ns, ne) = self.snap_timeline_span(
                                            raw_t - grab_offset_secs,
                                            span_secs,
                                            duration,
                                            px_per_sec,
                                            ctrl_held,
                                        );
                                        let mut delta = 0.0;
                                        if let Some(ov) =
                                            self.overlays.iter_mut().find(|o| o.id == id)
                                        {
                                            let old_s =
                                                ov.start_secs.unwrap_or(self.trim_start_secs);
                                            delta = ns - old_s;
                                            ov.start_secs = Some(ns);
                                            ov.end_secs = Some(ne);
                                            selected_overlay_inputs_dirty = true;
                                        }
                                        let (ed, sd) = self.shift_grouped_peers(
                                            TimelineGroupMember::Overlay(id),
                                            delta,
                                            duration,
                                        );
                                        if ed {
                                            selected_audio_inputs_dirty = true;
                                        }
                                        if sd {
                                            source_audio_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::OverlayResizeStart { id } => {
                                        if let Some(ov) =
                                            self.overlays.iter_mut().find(|o| o.id == id)
                                        {
                                            let clip_e = if self.trim_end_secs > self.trim_start_secs
                                            {
                                                self.trim_end_secs
                                            } else {
                                                duration
                                            };
                                            let cur_e = ov.end_secs.unwrap_or(clip_e);
                                            let ns = t.clamp(0.0, (cur_e - 0.05).max(0.0));
                                            ov.start_secs = Some(ns);
                                            selected_overlay_inputs_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::OverlayResizeEnd { id } => {
                                        if let Some(ov) =
                                            self.overlays.iter_mut().find(|o| o.id == id)
                                        {
                                            let cur_s =
                                                ov.start_secs.unwrap_or(self.trim_start_secs);
                                            let ne = t.clamp((cur_s + 0.05).min(duration), duration);
                                            ov.end_secs = Some(ne);
                                            selected_overlay_inputs_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::OverlayPaint { id, anchor_secs } => {
                                        if let Some(ov) =
                                            self.overlays.iter_mut().find(|o| o.id == id)
                                        {
                                            let ns = anchor_secs.min(t);
                                            let ne = anchor_secs.max(t).max(ns + 0.05).min(duration);
                                            ov.start_secs = Some(ns);
                                            ov.end_secs = Some(ne);
                                            selected_overlay_inputs_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::MuteMove {
                                        id,
                                        grab_offset_secs,
                                        span_secs,
                                    } => {
                                        let (ns, ne) = self.snap_timeline_span(
                                            raw_t - grab_offset_secs,
                                            span_secs,
                                            duration,
                                            px_per_sec,
                                            ctrl_held,
                                        );
                                        let mut delta = 0.0;
                                        if let Some(m) = self
                                            .source_audio
                                            .mute_regions
                                            .iter_mut()
                                            .find(|r| r.id == id)
                                        {
                                            let old_s = m.start_secs;
                                            delta = ns - old_s;
                                            m.start_secs = ns;
                                            m.end_secs = ne;
                                        }
                                        let (ed, _) = self.shift_grouped_peers(
                                            TimelineGroupMember::MuteRegion(id),
                                            delta,
                                            duration,
                                        );
                                        if ed {
                                            ext_audios_dirty = true;
                                            selected_audio_inputs_dirty = true;
                                            selected_overlay_inputs_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::MuteResizeStart { id } => {
                                        if let Some(m) = self
                                            .source_audio
                                            .mute_regions
                                            .iter_mut()
                                            .find(|r| r.id == id)
                                        {
                                            m.start_secs =
                                                t.clamp(0.0, (m.end_secs - 0.05).max(0.0));
                                        }
                                    }
                                    TimelineDragOp::MuteResizeEnd { id } => {
                                        if let Some(m) = self
                                            .source_audio
                                            .mute_regions
                                            .iter_mut()
                                            .find(|r| r.id == id)
                                        {
                                            m.end_secs = t
                                                .clamp((m.start_secs + 0.05).min(duration), duration);
                                        }
                                    }
                                    TimelineDragOp::MutePaint { id, anchor_secs } => {
                                        if let Some(m) = self
                                            .source_audio
                                            .mute_regions
                                            .iter_mut()
                                            .find(|r| r.id == id)
                                        {
                                            let ns = anchor_secs.min(t);
                                            let ne = anchor_secs.max(t).max(ns + 0.05).min(duration);
                                            m.start_secs = ns;
                                            m.end_secs = ne;
                                        }
                                    }
                                    TimelineDragOp::TextMove {
                                        target,
                                        grab_offset_secs,
                                        span_secs,
                                    } => {
                                        let (ns, ne) = self.snap_timeline_span(
                                            raw_t - grab_offset_secs,
                                            span_secs,
                                            duration,
                                            px_per_sec,
                                            ctrl_held,
                                        );
                                        let old_s = match target {
                                            TimedTextTarget::TopBottom => self
                                                .caption
                                                .top_bottom_start_secs
                                                .unwrap_or(self.trim_start_secs),
                                            TimedTextTarget::FreePrimary => self
                                                .caption
                                                .free_primary_start_secs
                                                .unwrap_or(self.trim_start_secs),
                                            TimedTextTarget::ExtraFree(id) => self
                                                .caption
                                                .extra_free_texts
                                                .iter()
                                                .find(|x| x.id == id)
                                                .and_then(|x| x.start_secs)
                                                .unwrap_or(self.trim_start_secs),
                                        };
                                        let delta = ns - old_s;
                                        match target {
                                            TimedTextTarget::TopBottom => {
                                                self.caption.top_bottom_start_secs = Some(ns);
                                                self.caption.top_bottom_end_secs = Some(ne);
                                            }
                                            TimedTextTarget::FreePrimary => {
                                                self.caption.free_primary_start_secs = Some(ns);
                                                self.caption.free_primary_end_secs = Some(ne);
                                            }
                                            TimedTextTarget::ExtraFree(id) => {
                                                if let Some(it) = self
                                                    .caption
                                                    .extra_free_texts
                                                    .iter_mut()
                                                    .find(|x| x.id == id)
                                                {
                                                    it.start_secs = Some(ns);
                                                    it.end_secs = Some(ne);
                                                }
                                            }
                                        }
                                        let (ed, sd) = self.shift_grouped_peers(
                                            TimelineGroupMember::TimedText(target),
                                            delta,
                                            duration,
                                        );
                                        if ed {
                                            ext_audios_dirty = true;
                                            selected_audio_inputs_dirty = true;
                                            selected_overlay_inputs_dirty = true;
                                        }
                                        if sd {
                                            source_audio_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::TextResizeStart { target } => {
                                        let clip_e = if self.trim_end_secs > self.trim_start_secs {
                                            self.trim_end_secs
                                        } else {
                                            duration
                                        };
                                        match target {
                                            TimedTextTarget::TopBottom => {
                                                let ce =
                                                    self.caption.top_bottom_end_secs.unwrap_or(clip_e);
                                                self.caption.top_bottom_start_secs =
                                                    Some(t.clamp(0.0, (ce - 0.05).max(0.0)));
                                            }
                                            TimedTextTarget::FreePrimary => {
                                                let ce = self
                                                    .caption
                                                    .free_primary_end_secs
                                                    .unwrap_or(clip_e);
                                                self.caption.free_primary_start_secs =
                                                    Some(t.clamp(0.0, (ce - 0.05).max(0.0)));
                                            }
                                            TimedTextTarget::ExtraFree(id) => {
                                                if let Some(it) = self
                                                    .caption
                                                    .extra_free_texts
                                                    .iter_mut()
                                                    .find(|x| x.id == id)
                                                {
                                                    let ce = it.end_secs.unwrap_or(clip_e);
                                                    it.start_secs =
                                                        Some(t.clamp(0.0, (ce - 0.05).max(0.0)));
                                                }
                                            }
                                        }
                                    }
                                    TimelineDragOp::TextResizeEnd { target } => {
                                        match target {
                                            TimedTextTarget::TopBottom => {
                                                let cs = self
                                                    .caption
                                                    .top_bottom_start_secs
                                                    .unwrap_or(self.trim_start_secs);
                                                self.caption.top_bottom_end_secs = Some(
                                                    t.clamp((cs + 0.05).min(duration), duration),
                                                );
                                            }
                                            TimedTextTarget::FreePrimary => {
                                                let cs = self
                                                    .caption
                                                    .free_primary_start_secs
                                                    .unwrap_or(self.trim_start_secs);
                                                self.caption.free_primary_end_secs = Some(
                                                    t.clamp((cs + 0.05).min(duration), duration),
                                                );
                                            }
                                            TimedTextTarget::ExtraFree(id) => {
                                                if let Some(it) = self
                                                    .caption
                                                    .extra_free_texts
                                                    .iter_mut()
                                                    .find(|x| x.id == id)
                                                {
                                                    let cs =
                                                        it.start_secs.unwrap_or(self.trim_start_secs);
                                                    it.end_secs = Some(
                                                        t.clamp((cs + 0.05).min(duration), duration),
                                                    );
                                                }
                                            }
                                        }
                                    }
                                    TimelineDragOp::EffectMove {
                                        id,
                                        grab_offset_secs,
                                        span_secs,
                                    } => {
                                        let (ns, ne) = self.snap_timeline_span(
                                            raw_t - grab_offset_secs,
                                            span_secs,
                                            duration,
                                            px_per_sec,
                                            ctrl_held,
                                        );
                                        let mut delta = 0.0;
                                        if let Some(fx) =
                                            self.effects.iter_mut().find(|e| e.id == id)
                                        {
                                            let old_s = fx.start_secs;
                                            delta = ns - old_s;
                                            fx.start_secs = ns;
                                            fx.end_secs = ne;
                                        }
                                        let (ed, sd) = self.shift_grouped_peers(
                                            TimelineGroupMember::Effect(id),
                                            delta,
                                            duration,
                                        );
                                        if ed {
                                            ext_audios_dirty = true;
                                            selected_audio_inputs_dirty = true;
                                            selected_overlay_inputs_dirty = true;
                                        }
                                        if sd {
                                            source_audio_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::EffectResizeStart { id } => {
                                        if let Some(fx) =
                                            self.effects.iter_mut().find(|e| e.id == id)
                                        {
                                            fx.start_secs =
                                                t.clamp(0.0, (fx.end_secs - 0.05).max(0.0));
                                        }
                                    }
                                    TimelineDragOp::EffectResizeEnd { id } => {
                                        if let Some(fx) =
                                            self.effects.iter_mut().find(|e| e.id == id)
                                        {
                                            fx.end_secs = t.clamp(
                                                (fx.start_secs + 0.05).min(duration),
                                                duration,
                                            );
                                        }
                                    }
                                    TimelineDragOp::EffectPaint { id, anchor_secs } => {
                                        if let Some(fx) =
                                            self.effects.iter_mut().find(|e| e.id == id)
                                        {
                                            let ns = anchor_secs.min(t);
                                            let ne = anchor_secs.max(t).max(ns + 0.05).min(duration);
                                            fx.start_secs = ns;
                                            fx.end_secs = ne;
                                        }
                                    }
                                    TimelineDragOp::SpeedMove {
                                        id,
                                        grab_offset_secs,
                                        span_secs,
                                    } => {
                                        let (ns, ne) = self.snap_timeline_span(
                                            raw_t - grab_offset_secs,
                                            span_secs,
                                            duration,
                                            px_per_sec,
                                            ctrl_held,
                                        );
                                        let mut delta = 0.0;
                                        if let Some(sr) =
                                            self.speed_regions.iter_mut().find(|r| r.id == id)
                                        {
                                            let old_s = sr.start_secs;
                                            delta = ns - old_s;
                                            sr.start_secs = ns;
                                            sr.end_secs = ne;
                                        }
                                        let (ed, sd) = self.shift_grouped_peers(
                                            TimelineGroupMember::SpeedRegion(id),
                                            delta,
                                            duration,
                                        );
                                        if ed {
                                            ext_audios_dirty = true;
                                            selected_audio_inputs_dirty = true;
                                            selected_overlay_inputs_dirty = true;
                                        }
                                        if sd {
                                            source_audio_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::SpeedResizeStart { id } => {
                                        if let Some(sr) =
                                            self.speed_regions.iter_mut().find(|r| r.id == id)
                                        {
                                            sr.start_secs =
                                                t.clamp(0.0, (sr.end_secs - 0.05).max(0.0));
                                        }
                                    }
                                    TimelineDragOp::SpeedResizeEnd { id } => {
                                        if let Some(sr) =
                                            self.speed_regions.iter_mut().find(|r| r.id == id)
                                        {
                                            sr.end_secs = t.clamp(
                                                (sr.start_secs + 0.05).min(duration),
                                                duration,
                                            );
                                        }
                                    }
                                    TimelineDragOp::SpeedPaint { id, anchor_secs } => {
                                        if let Some(sr) =
                                            self.speed_regions.iter_mut().find(|r| r.id == id)
                                        {
                                            let ns = anchor_secs.min(t);
                                            let ne = anchor_secs.max(t).max(ns + 0.05).min(duration);
                                            sr.start_secs = ns;
                                            sr.end_secs = ne;
                                        }
                                    }
                                    TimelineDragOp::AudioEffectMove {
                                        id,
                                        grab_offset_secs,
                                        span_secs,
                                    } => {
                                        let (ns, ne) = self.snap_timeline_span(
                                            raw_t - grab_offset_secs,
                                            span_secs,
                                            duration,
                                            px_per_sec,
                                            ctrl_held,
                                        );
                                        let mut delta = 0.0;
                                        if let Some(ar) = self
                                            .audio_effect_regions
                                            .iter_mut()
                                            .find(|r| r.id == id)
                                        {
                                            let old_s = ar.start_secs;
                                            delta = ns - old_s;
                                            ar.start_secs = ns;
                                            ar.end_secs = ne;
                                        }
                                        let (ed, sd) = self.shift_grouped_peers(
                                            TimelineGroupMember::AudioEffect(id),
                                            delta,
                                            duration,
                                        );
                                        if ed {
                                            ext_audios_dirty = true;
                                            selected_audio_inputs_dirty = true;
                                            selected_overlay_inputs_dirty = true;
                                        }
                                        if sd {
                                            source_audio_dirty = true;
                                        }
                                    }
                                    TimelineDragOp::AudioEffectResizeStart { id } => {
                                        if let Some(ar) = self
                                            .audio_effect_regions
                                            .iter_mut()
                                            .find(|r| r.id == id)
                                        {
                                            ar.start_secs =
                                                t.clamp(0.0, (ar.end_secs - 0.05).max(0.0));
                                        }
                                    }
                                    TimelineDragOp::AudioEffectResizeEnd { id } => {
                                        if let Some(ar) = self
                                            .audio_effect_regions
                                            .iter_mut()
                                            .find(|r| r.id == id)
                                        {
                                            ar.end_secs = t.clamp(
                                                (ar.start_secs + 0.05).min(duration),
                                                duration,
                                            );
                                        }
                                    }
                                    TimelineDragOp::AudioEffectPaint { id, anchor_secs } => {
                                        if let Some(ar) = self
                                            .audio_effect_regions
                                            .iter_mut()
                                            .find(|r| r.id == id)
                                        {
                                            let ns = anchor_secs.min(t);
                                            let ne = anchor_secs.max(t).max(ns + 0.05).min(duration);
                                            ar.start_secs = ns;
                                            ar.end_secs = ne;
                                        }
                                    }
                                    TimelineDragOp::CutOutPaint { anchor_secs, .. } => {
                                        self.timeline_drag = Some(TimelineDragOp::CutOutPaint {
                                            anchor_secs,
                                            cur_secs: t,
                                        });
                                    }
                                }
                            }
                            let mut pending_cut_out_range: Option<(f64, f64)> = None;
                            if !pointer_down {
                                match op {
                                    TimelineDragOp::Scrub => {
                                        self.scrubbing = false;
                                        let resume = self.was_playing_before_scrub;
                                        self.was_playing_before_scrub = false;
                                        self.player.seek_to(self.scrub_value, ctx);
                                        if resume {
                                            self.player.play(ctx);
                                        }
                                    }
                                    TimelineDragOp::AudioMove { .. }
                                    | TimelineDragOp::AudioResizeStart { .. }
                                    | TimelineDragOp::AudioResizeEnd { .. }
                                    | TimelineDragOp::AudioPaint { .. } => {
                                        ext_audios_dirty = true;
                                        if matches!(op, TimelineDragOp::AudioPaint { .. }) {
                                            self.timeline_paint_target = None;
                                        }
                                    }
                                    TimelineDragOp::OverlayMove { .. }
                                    | TimelineDragOp::OverlayResizeStart { .. }
                                    | TimelineDragOp::OverlayResizeEnd { .. }
                                    | TimelineDragOp::OverlayPaint { .. } => {
                                        ext_audios_dirty = true;
                                        if matches!(op, TimelineDragOp::OverlayPaint { .. }) {
                                            self.timeline_paint_target = None;
                                        }
                                    }
                                    TimelineDragOp::MuteMove { .. }
                                    | TimelineDragOp::MuteResizeStart { .. }
                                    | TimelineDragOp::MuteResizeEnd { .. }
                                    | TimelineDragOp::MutePaint { .. } => {
                                        source_audio_dirty = true;
                                        if matches!(op, TimelineDragOp::MutePaint { .. }) {
                                            self.timeline_paint_target = None;
                                        }
                                    }
                                    TimelineDragOp::EffectPaint { .. }
                                    | TimelineDragOp::SpeedPaint { .. }
                                    | TimelineDragOp::AudioEffectPaint { .. } => {
                                        self.timeline_paint_target = None;
                                    }
                                    TimelineDragOp::CutOutPaint {
                                        anchor_secs,
                                        cur_secs,
                                    } => {
                                        self.timeline_paint_target = None;
                                        pending_cut_out_range = Some((anchor_secs, cur_secs));
                                    }
                                    _ => {}
                                }
                                self.timeline_drag = None;
                            }
                            if let Some((cs, ce)) = pending_cut_out_range {
                                self.cut_out_range(cs, ce, ctx);
                            }
                        }

                        // Clicking anywhere on the timeline immediately surrenders keyboard focus from
                        // sidebar TextEdits so Backspace/Delete deletes the clicked/hovered timeline item
                        // instead of editing text inside a sidebar input box.
                        if ctx.input(|i| i.pointer.primary_pressed() || i.pointer.secondary_pressed())
                            && ctx
                                .input(|i| i.pointer.interact_pos())
                                .is_some_and(|p| timeline_overall_rect.contains(p))
                        {
                            ctx.memory_mut(|m| {
                                if let Some(fid) = m.focused() {
                                    m.surrender_focus(fid);
                                }
                            });
                        }

                        // Mouse-wheel zoom ONLY when hovering the main video clip rail (or holding Ctrl),
                        // so scrolling vertically over the multi-track lanes smoothly scrolls the tracks!
                        if has_media && duration > 0.0 {
                            if let Some(hp) = ctx.input(|i| i.pointer.hover_pos()) {
                                let (scroll_delta, shift, ctrl) = ctx.input(|i| {
                                    (i.raw_scroll_delta, i.modifiers.shift, i.modifiers.command || i.modifiers.ctrl)
                                });
                                let over_clip_rail = video_rail_rect.contains(hp);
                                let over_any_timeline = timeline_overall_rect.contains(hp);
                                if (over_clip_rail || (ctrl && over_any_timeline))
                                    && scroll_delta.y.abs() > 0.5
                                    && !shift
                                {
                                    let factor = if scroll_delta.y > 0.0 {
                                        1.25
                                    } else {
                                        1.0 / 1.25
                                    };
                                    let anchor = x_to_time(video_rail_rect, hp.x);
                                    self.zoom_timeline_around(
                                        self.timeline_zoom * factor,
                                        anchor,
                                        duration,
                                    );
                                } else if over_any_timeline
                                    && (scroll_delta.x.abs() > 0.5
                                        || (shift && scroll_delta.y.abs() > 0.5))
                                {
                                    let delta = if scroll_delta.x.abs() > 0.5 {
                                        scroll_delta.x
                                    } else {
                                        scroll_delta.y
                                    };
                                    let max_s = (duration - view_dur).max(0.0);
                                    self.timeline_view_start = (self.timeline_view_start
                                        - (delta as f64 / video_rail_rect.width().max(1.0) as f64)
                                            * view_dur)
                                        .clamp(0.0, max_s);
                                }
                            }
                        }

                        // ---- OVERVIEW PAN SCROLLBAR (when zoomed in > 1x) ----
                        if has_media && duration > 0.0 && self.timeline_zoom > 1.01 {
                            ui.add_space(3.0);
                            let (pan_row, _) = ui.allocate_exact_size(
                                Vec2::new(full_w, 10.0),
                                Sense::hover(),
                            );
                            let pan_rect = egui::Rect::from_min_max(
                                egui::pos2(pan_row.left() + gutter_w, pan_row.top()),
                                pan_row.max,
                            );
                            let pan_resp = ui.interact(
                                pan_rect,
                                Id::new("timeline_zoom_pan_bar"),
                                Sense::click_and_drag(),
                            );
                            if pan_resp.dragged() || pan_resp.clicked() {
                                if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                                    let frac = ((pos.x - pan_rect.left())
                                        / pan_rect.width().max(1.0))
                                    .clamp(0.0, 1.0) as f64;
                                    let center = frac * duration;
                                    let max_s = (duration - view_dur).max(0.0);
                                    self.timeline_view_start =
                                        (center - view_dur * 0.5).clamp(0.0, max_s);
                                }
                            }
                            let p = ui.painter();
                            p.rect(
                                pan_rect,
                                CornerRadius::same(4),
                                theme::bg_well(),
                                Stroke::new(0.8_f32, theme::border_well()),
                                egui::StrokeKind::Inside,
                            );
                            let tx0 = pan_rect.left()
                                + (view_start / duration) as f32 * pan_rect.width();
                            let tx1 = pan_rect.left()
                                + (view_end / duration) as f32 * pan_rect.width();
                            let thumb_r = egui::Rect::from_min_max(
                                egui::pos2(tx0, pan_rect.top() + 1.0),
                                egui::pos2(tx1.max(tx0 + 14.0).min(pan_rect.right()), pan_rect.bottom() - 1.0),
                            );
                            p.rect_filled(
                                thumb_r,
                                CornerRadius::same(3),
                                theme::with_alpha(theme::cyan(), 145),
                            );
                        }

                        if let Some(target_secs) = alt_seek_target {
                            let snapped = snap_to_exact_frame(target_secs, self.player.fps())
                                .clamp(0.0, duration);
                            self.player.seek_to(snapped, ctx);
                        }

                        self.hovered_seek_secs = current_hover_secs;

                        // ---- MULTI-CLIP SEQUENCE STRIP (when >1 clip or still/freeze duration editable) ----
                        let show_seq_strip = self.segments.len() > 1
                            || self
                                .segments
                                .first()
                                .map(|s| s.is_static_duration() || (s.effective_speed() - 1.0).abs() > 0.005)
                                .unwrap_or(false);
                        if show_seq_strip {
                            ui.add_space(5.0);
                            let spans = sequence_spans(&self.segments);
                            let mut pending_move: Option<(usize, isize)> = None;
                            let mut pending_remove: Option<usize> = None;
                            let mut pending_still_dur: Option<(usize, f64)> = None;
                            let mut pending_seek: Option<f64> = None;
                            let active_play_seg = self.player.active_segment_index();
                            let seg_count = self.segments.len();

                            ScrollArea::horizontal()
                                .id_salt("sequence_clip_strip_scroll")
                                .max_height(32.0)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!("CLIPS ({seg_count})"))
                                                .monospace()
                                                .size(10.0)
                                                .color(theme::amber()),
                                        );
                                        for idx in 0..seg_count {
                                            let seg = &self.segments[idx];
                                            let is_sel = idx == self.selected_segment_idx;
                                            let is_active = idx == active_play_seg;
                                            let seg_start = spans.get(idx).map(|s| s.1).unwrap_or(0.0);
                                            let seg_dur = seg.duration_secs();
                                            let bg = if is_sel {
                                                Color32::from_rgba_unmultiplied(245, 158, 11, 48)
                                            } else if is_active {
                                                theme::cyan_dim_bg()
                                            } else {
                                                theme::bg_well()
                                            };
                                            let border = if is_sel {
                                                theme::amber()
                                            } else if is_active {
                                                theme::cyan()
                                            } else {
                                                theme::border_well()
                                            };

                                            let chip_resp = Frame::new()
                                                .fill(bg)
                                                .stroke(Stroke::new(1.0_f32, border))
                                                .corner_radius(CornerRadius::same(4))
                                                .inner_margin(Margin::symmetric(6, 2))
                                                .show(ui, |ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.spacing_mut().item_spacing.x = 4.0;
                                                        let kind = if seg.is_freeze_frame() {
                                                            "FRZ"
                                                        } else if seg.is_still_image {
                                                            "IMG"
                                                        } else if crate::media::is_animated_image_codec(
                                                            &seg.media.video_codec,
                                                        ) {
                                                            "GIF"
                                                        } else {
                                                            "VID"
                                                        };
                                                        let spd_mark = if (seg.effective_speed() - 1.0).abs() > 0.005 {
                                                            format!(" [{:.2}×]", seg.effective_speed())
                                                        } else {
                                                            String::new()
                                                        };
                                                        let trim_mark = if seg.is_trimmed() { " [trim]" } else { "" };
                                                        let label = format!(
                                                            "#{} [{}] {} ({:.1}s){spd_mark}{trim_mark}",
                                                            idx + 1,
                                                            kind,
                                                            truncate_middle(&seg.display_name(), 16),
                                                            seg_dur
                                                        );
                                                        let btn = ui
                                                            .add(
                                                                egui::Button::new(
                                                                    RichText::new(label)
                                                                        .monospace()
                                                                        .size(10.0)
                                                                        .color(if is_sel {
                                                                            Color32::WHITE
                                                                        } else {
                                                                            theme::text_primary()
                                                                        }),
                                                                )
                                                                .frame(false),
                                                            )
                                                            .on_hover_text(
                                                                "Click to select • Alt+Click = jump to start • Shift+Alt+Click = jump to end",
                                                            );
                                                        if btn.clicked() {
                                                            self.selected_segment_idx = idx;
                                                            if alt_held {
                                                                pending_seek = Some(if shift_held {
                                                                    seg_start + seg_dur
                                                                } else {
                                                                    seg_start
                                                                });
                                                            }
                                                        }

                                                        if seg.is_static_duration() {
                                                            let mut dur_val = seg.still_duration_secs;
                                                            let dv = ui.add(
                                                                egui::DragValue::new(&mut dur_val)
                                                                    .range(0.05..=3600.0)
                                                                    .speed(0.1)
                                                                    .suffix("s")
                                                                    .max_decimals(2),
                                                            );
                                                            if dv.changed() {
                                                                pending_still_dur = Some((idx, dur_val));
                                                            }
                                                        }

                                                        if seg_count > 1 {
                                                            if idx > 0
                                                                && ui
                                                                    .small_button("<")
                                                                    .on_hover_text("Move clip earlier")
                                                                    .clicked()
                                                            {
                                                                pending_move = Some((idx, -1));
                                                            }
                                                            if idx + 1 < seg_count
                                                                && ui
                                                                    .small_button(">")
                                                                    .on_hover_text("Move clip later")
                                                                    .clicked()
                                                            {
                                                                pending_move = Some((idx, 1));
                                                            }
                                                            if ui
                                                                .small_button("x")
                                                                .on_hover_text("Remove clip from sequence")
                                                                .clicked()
                                                            {
                                                                pending_remove = Some(idx);
                                                            }
                                                        }
                                                    });
                                                });
                                            if seg_count > 1 && chip_resp.response.hovered() {
                                                self.hovered_timeline_item =
                                                    Some(HoveredTimelineItem::Segment(idx));
                                            }
                                        }
                                    });
                                });

                            if let Some((idx, new_dur)) = pending_still_dur {
                                let old_total = sequence_total_duration(&self.segments);
                                if let Some(seg) = self.segments.get_mut(idx) {
                                    seg.still_duration_secs = new_dur.clamp(0.1, 600.0);
                                }
                                self.sync_segments_after_edit(old_total, ctx);
                            }
                            if let Some((idx, delta)) = pending_move {
                                self.move_segment(idx, delta, ctx);
                            }
                            if let Some(idx) = pending_remove {
                                self.remove_segment_at(idx, ctx);
                            }
                            if let Some(t) = pending_seek {
                                let snapped = snap_to_exact_frame(t, self.player.fps())
                                    .clamp(0.0, self.player.duration_secs());
                                self.player.seek_to(snapped, ctx);
                            }

                            // Per-clip Start / End trim bar for the selected clip when sequencing 2+ clips
                            if self.segments.len() > 1 {
                                self.refresh_selected_segment_trim_inputs(false);
                                let sel_idx =
                                    self.selected_segment_idx.min(self.segments.len() - 1);
                                let sel_seg = &self.segments[sel_idx];
                                let sel_is_still = sel_seg.is_still_image;
                                let sel_raw_dur = sel_seg.media.duration_secs.max(0.05);
                                let (sel_s, sel_e) = sel_seg.resolved_trim_bounds();
                                let sel_is_trimmed = sel_seg.is_trimmed();
                                let sel_span = sequence_spans(&self.segments)
                                    .get(sel_idx)
                                    .copied()
                                    .unwrap_or((sel_idx, 0.0, sel_seg.duration_secs()));
                                // Playhead's corresponding timestamp inside the selected clip's source file (if playhead is inside this clip)
                                let playhead_in_sel_src = if displayed_pos >= sel_span.1 - 0.02
                                    && displayed_pos <= sel_span.2 + 0.02
                                {
                                    Some(
                                        (sel_s + (displayed_pos - sel_span.1).max(0.0))
                                            .clamp(0.0, sel_raw_dur),
                                    )
                                } else {
                                    None
                                };

                                if !sel_is_still {
                                    ui.add_space(4.0);
                                    let mut apply_start: Option<(f64, bool)> = None;
                                    let mut apply_end: Option<(Option<f64>, bool)> = None;
                                    let mut reset_full = false;
                                    let mut jump_to_clip = false;

                                    Frame::new()
                                        .fill(theme::bg_well())
                                        .stroke(Stroke::new(1.0_f32, theme::border_well()))
                                        .corner_radius(CornerRadius::same(4))
                                        .inner_margin(Margin::symmetric(8, 3))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                ui.label(
                                                    RichText::new(format!("Clip #{} Trim", sel_idx + 1))
                                                        .monospace()
                                                        .strong()
                                                        .size(10.5)
                                                        .color(theme::amber()),
                                                );

                                                ui.label(
                                                    RichText::new("Start")
                                                        .size(11.0)
                                                        .color(theme::text_secondary()),
                                                );
                                                let mut s_edit = egui::TextEdit::singleline(
                                                    &mut self.seg_trim_start_input,
                                                )
                                                .desired_width(78.0)
                                                .font(egui::TextStyle::Monospace)
                                                .hint_text("00:00.000");
                                                if !self.seg_trim_start_valid {
                                                    s_edit = s_edit.text_color(theme::crimson());
                                                }
                                                let s_resp = ui.add(s_edit).on_hover_text(
                                                    "Start timestamp inside this clip's source file (MM:SS.mmm or seconds)",
                                                );
                                                if s_resp.changed() {
                                                    match parse_timestamp(&self.seg_trim_start_input) {
                                                        Ok(v) => {
                                                            self.seg_trim_start_valid = true;
                                                            apply_start = Some((v, false));
                                                        }
                                                        Err(_) => {
                                                            self.seg_trim_start_valid = false;
                                                        }
                                                    }
                                                }
                                                if s_resp.lost_focus() {
                                                    if let Ok(v) =
                                                        parse_timestamp(&self.seg_trim_start_input)
                                                    {
                                                        apply_start = Some((v, true));
                                                    }
                                                }
                                                if ui
                                                    .add_enabled(
                                                        playhead_in_sel_src.is_some(),
                                                        egui::Button::new("Now").small(),
                                                    )
                                                    .on_hover_text(
                                                        "Set this clip's Start to the current playhead position (scrub inside this clip first)",
                                                    )
                                                    .clicked()
                                                {
                                                    if let Some(t) = playhead_in_sel_src {
                                                        apply_start = Some((t, true));
                                                    }
                                                }

                                                ui.label(
                                                    RichText::new("End")
                                                        .size(11.0)
                                                        .color(theme::text_secondary()),
                                                );
                                                let mut e_edit = egui::TextEdit::singleline(
                                                    &mut self.seg_trim_end_input,
                                                )
                                                .desired_width(78.0)
                                                .font(egui::TextStyle::Monospace)
                                                .hint_text(format_timestamp(sel_raw_dur, true));
                                                if !self.seg_trim_end_valid {
                                                    e_edit = e_edit.text_color(theme::crimson());
                                                }
                                                let e_resp = ui.add(e_edit).on_hover_text(
                                                    "End timestamp inside this clip's source file (MM:SS.mmm or seconds)",
                                                );
                                                if e_resp.changed() {
                                                    let tr = self.seg_trim_end_input.trim();
                                                    if tr.is_empty() {
                                                        self.seg_trim_end_valid = true;
                                                        apply_end = Some((None, false));
                                                    } else {
                                                        match parse_timestamp(tr) {
                                                            Ok(v) => {
                                                                self.seg_trim_end_valid = true;
                                                                apply_end = Some((Some(v), false));
                                                            }
                                                            Err(_) => {
                                                                self.seg_trim_end_valid = false;
                                                            }
                                                        }
                                                    }
                                                }
                                                if e_resp.lost_focus() {
                                                    let tr = self.seg_trim_end_input.trim();
                                                    if tr.is_empty() {
                                                        apply_end = Some((None, true));
                                                    } else if let Ok(v) = parse_timestamp(tr) {
                                                        apply_end = Some((Some(v), true));
                                                    }
                                                }
                                                if ui
                                                    .add_enabled(
                                                        playhead_in_sel_src.is_some(),
                                                        egui::Button::new("Now").small(),
                                                    )
                                                    .on_hover_text(
                                                        "Set this clip's End to the current playhead position (scrub inside this clip first)",
                                                    )
                                                    .clicked()
                                                {
                                                    if let Some(t) = playhead_in_sel_src {
                                                        apply_end = Some((Some(t), true));
                                                    }
                                                }

                                                if sel_is_trimmed
                                                    && ui
                                                        .small_button("Full")
                                                        .on_hover_text("Reset this clip to its full untrimmed length")
                                                        .clicked()
                                                {
                                                    reset_full = true;
                                                }
                                                if ui
                                                    .small_button("Go")
                                                    .on_hover_text("Jump playhead to start of this clip")
                                                    .clicked()
                                                {
                                                    jump_to_clip = true;
                                                }

                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(format!(
                                                                "{:.2}s / {:.2}s src",
                                                                (sel_e - sel_s).max(0.0),
                                                                sel_raw_dur
                                                            ))
                                                            .monospace()
                                                            .size(10.0)
                                                            .color(theme::text_muted()),
                                                        );
                                                    },
                                                );
                                            });
                                        });

                                    if reset_full {
                                        let old_total = sequence_total_duration(&self.segments);
                                        if let Some(seg) = self.segments.get_mut(sel_idx) {
                                            seg.trim_start_secs = 0.0;
                                            seg.trim_end_secs = None;
                                        }
                                        self.refresh_selected_segment_trim_inputs(true);
                                        self.sync_segments_after_edit(old_total, ctx);
                                    } else if let Some((v, reformat)) = apply_start {
                                        self.set_selected_segment_trim_start(v, reformat, ctx);
                                    } else if let Some((v, reformat)) = apply_end {
                                        self.set_selected_segment_trim_end(v, reformat, ctx);
                                    }
                                    if jump_to_clip {
                                        let snapped = snap_to_exact_frame(
                                            sel_span.1,
                                            self.player.fps(),
                                        )
                                        .clamp(0.0, self.player.duration_secs());
                                        self.player.seek_to(snapped, ctx);
                                    }
                                }
                            }
                        }

                        ui.add_space(6.0);

                        // Buttons + per-clip track selectors + volume row
                        let target_seg_idx = if self.segments.is_empty() {
                            0
                        } else {
                            self.selected_segment_idx.min(self.segments.len() - 1)
                        };
                        let audio_tracks = self
                            .segments
                            .get(target_seg_idx)
                            .map(|s| s.media.audio_tracks.clone())
                            .or_else(|| {
                                self.player
                                    .media_info()
                                    .map(|m| m.audio_tracks.clone())
                            })
                            .unwrap_or_default();
                        let subtitle_tracks = self
                            .segments
                            .get(target_seg_idx)
                            .map(|s| s.media.subtitle_tracks.clone())
                            .or_else(|| {
                                self.player
                                    .media_info()
                                    .map(|m| m.subtitle_tracks.clone())
                            })
                            .unwrap_or_default();

                        let current_seg_audio = self
                            .segments
                            .get(target_seg_idx)
                            .map(|s| s.audio_track)
                            .unwrap_or_else(|| self.player.selected_audio_track());
                        let current_seg_sub = self
                            .segments
                            .get(target_seg_idx)
                            .map(|s| s.subtitle_track)
                            .unwrap_or_else(|| self.player.selected_subtitle_track());
                        let mut next_audio = current_seg_audio;
                        let mut next_subtitle = current_seg_sub;
                        let multi_clip = self.segments.len() > 1;

                        let avail_row_w = ui.available_width();
                        let vol_cluster_w = 160.0_f32;
                        let left_cluster_w = (avail_row_w - vol_cluster_w - 8.0).max(180.0);
                        ui.horizontal(|ui| {
                            ui.allocate_ui_with_layout(
                                Vec2::new(left_cluster_w, 28.0),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new("-5s").min_size(Vec2::new(42.0, 28.0)),
                                )
                                .on_hover_text("Seek backward 5s (Left Arrow)")
                                .clicked()
                            {
                                self.player.seek_relative(-5.0, ctx);
                            }

                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new("-1f").min_size(Vec2::new(40.0, 28.0)),
                                )
                                .on_hover_text("Previous frame (,)")
                                .clicked()
                            {
                                self.player.step_frames(-1, ctx);
                            }

                            let play_label = if self.player.is_playing() {
                                "Pause"
                            } else {
                                "Play"
                            };
                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new(RichText::new(play_label).strong())
                                        .min_size(Vec2::new(62.0, 28.0)),
                                )
                                .on_hover_text("Play / Pause (Space)")
                                .clicked()
                            {
                                self.toggle_play_pause_in_clip(ctx);
                            }

                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new("+1f").min_size(Vec2::new(40.0, 28.0)),
                                )
                                .on_hover_text("Next frame (.)")
                                .clicked()
                            {
                                self.player.step_frames(1, ctx);
                            }

                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new("+5s").min_size(Vec2::new(42.0, 28.0)),
                                )
                                .on_hover_text("Seek forward 5s (Right Arrow)")
                                .clicked()
                            {
                                self.player.seek_relative(5.0, ctx);
                            }

                            ui.separator();

                            // Audio track selector
                            let audio_lbl = if multi_clip {
                                format!("Clip #{} Audio", target_seg_idx + 1)
                            } else {
                                "Audio".to_string()
                            };
                            ui.label(
                                RichText::new(audio_lbl)
                                    .size(12.0)
                                    .color(if multi_clip {
                                        theme::amber()
                                    } else {
                                        Color32::from_rgb(154, 163, 178)
                                    }),
                            );
                            let audio_selected_label = match next_audio {
                                Some(idx) => audio_tracks
                                    .get(idx)
                                    .map(|t| t.label())
                                    .unwrap_or_else(|| "None".to_string()),
                                None => "None".to_string(),
                            };
                            ui.add_enabled_ui(has_media && !audio_tracks.is_empty(), |ui| {
                                egui::ComboBox::from_id_salt("audio_track_combo")
                                    .width(114.0)
                                    .selected_text(audio_selected_label)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut next_audio, None, "None");
                                        for track in &audio_tracks {
                                            ui.selectable_value(
                                                &mut next_audio,
                                                Some(track.track_index),
                                                track.label(),
                                            );
                                        }
                                    });
                            });

                            let ext_count = self.external_audios.len();
                            let ext_audio_active = ext_count > 0;
                            let ext_btn_text = if ext_audio_active {
                                format!("+ Audio ({ext_count})")
                            } else {
                                "+ Audio".to_string()
                            };
                            let ext_audio_btn = ui.add_enabled(
                                has_media && !self.is_exporting() && self.audio_dialog_rx.is_none(),
                                egui::Button::new(
                                    RichText::new(ext_btn_text)
                                        .size(11.5)
                                        .color(if ext_audio_active {
                                            Color32::WHITE
                                        } else {
                                            theme::text_primary()
                                        }),
                                )
                                .fill(if ext_audio_active {
                                    theme::cyan_fill()
                                } else {
                                    theme::bg_btn_idle()
                                })
                                .stroke(if ext_audio_active {
                                    Stroke::new(1.0_f32, theme::cyan())
                                } else {
                                    Stroke::new(1.0_f32, theme::border_well())
                                })
                                .min_size(Vec2::new(72.0, 26.0)),
                            );
                            let ext_hover = if ext_audio_active {
                                format!(
                                    "{ext_count} external audio track(s) loaded.\nClick to add another audio track"
                                )
                            } else {
                                "Add one or more external audio tracks (mix or mute original)"
                                    .to_string()
                            };
                            if ext_audio_btn.on_hover_text(ext_hover).clicked() {
                                self.open_external_audio_picker(ctx);
                            }

                            ui.add_space(4.0);

                            // Subtitle track selector
                            let subs_lbl = if multi_clip {
                                format!("Clip #{} Subs", target_seg_idx + 1)
                            } else {
                                "Subs".to_string()
                            };
                            ui.label(
                                RichText::new(subs_lbl)
                                    .size(12.0)
                                    .color(if multi_clip {
                                        theme::amber()
                                    } else {
                                        Color32::from_rgb(154, 163, 178)
                                    }),
                            );
                            let sub_selected_label = match next_subtitle {
                                Some(idx) => subtitle_tracks
                                    .get(idx)
                                    .map(|t| t.label())
                                    .unwrap_or_else(|| "Off".to_string()),
                                None => "Off".to_string(),
                            };
                            ui.add_enabled_ui(has_media && !subtitle_tracks.is_empty(), |ui| {
                                egui::ComboBox::from_id_salt("subtitle_track_combo")
                                    .width(124.0)
                                    .selected_text(sub_selected_label)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut next_subtitle, None, "Off");
                                        for track in &subtitle_tracks {
                                            ui.selectable_value(
                                                &mut next_subtitle,
                                                Some(track.track_index),
                                                track.label(),
                                            );
                                        }
                                    });
                            });

                            ui.separator();

                            // + Add Clip (append) and Insert Clip (at playhead) right beside Audio & Subs controls
                            let add_btn = ui
                                .add_enabled(
                                    !self.is_loading()
                                        && !self.is_exporting()
                                        && self.add_clips_dialog_rx.is_none(),
                                    egui::Button::new(
                                        RichText::new("+ Add Clip")
                                            .strong()
                                            .size(11.5)
                                            .color(theme::cyan_bright()),
                                    )
                                    .fill(theme::cyan_dim_bg())
                                    .stroke(Stroke::new(1.0_f32, theme::cyan()))
                                    .min_size(Vec2::new(80.0, 26.0)),
                                )
                                .on_hover_text(
                                    "Append video(s), GIF(s), or image(s) after the last clip",
                                );
                            if add_btn.clicked() {
                                self.open_add_clips_picker(ctx);
                            }

                            let ins_btn = ui
                                .add_enabled(
                                    has_media
                                        && !self.is_exporting()
                                        && self.insert_clips_dialog_rx.is_none(),
                                    egui::Button::new(
                                        RichText::new("Insert Clip")
                                            .strong()
                                            .size(11.5)
                                            .color(theme::text_primary()),
                                    )
                                    .fill(theme::bg_btn_idle())
                                    .stroke(Stroke::new(1.0_f32, theme::border_well()))
                                    .min_size(Vec2::new(78.0, 26.0)),
                                )
                                .on_hover_text(
                                    "Insert video(s), GIF(s), or image(s) at the current playhead (splits active clip)",
                                );
                            if ins_btn.clicked() {
                                let initial_dir = self.last_browse_dir.clone();
                                self.insert_clips_dialog_rx = Some(run_file_dialog(ctx, move || {
                                    let mut dialog = rfd::FileDialog::new()
                                        .set_title("Insert Clip(s) at Playhead (Videos, GIFs, or Images)")
                                        .add_filter("Media", OVERLAY_MEDIA_EXTENSIONS)
                                        .add_filter("All Files", &["*"]);
                                    if let Some(dir) = initial_dir {
                                        if dir.is_dir() {
                                            dialog = dialog.set_directory(dir);
                                        }
                                    }
                                    dialog.pick_files()
                                }));
                            }
                                    });
                                },
                            );

                            // Right-aligned Mute button + Volume slider
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let mut vol = self.player.volume() * 100.0;
                                ui.spacing_mut().slider_width = 86.0;
                                if ui
                                    .add(
                                        egui::Slider::new(&mut vol, 0.0..=100.0)
                                            .show_value(false),
                                    )
                                    .on_hover_text(format!("Volume: {:.0}%", vol))
                                    .changed()
                                {
                                    self.player.set_volume(vol / 100.0);
                                }
                                let mute_label =
                                    if self.player.is_muted() || self.player.volume() == 0.0 {
                                        "Unmute"
                                    } else {
                                        "Mute"
                                    };
                                if ui
                                    .add(
                                        egui::Button::new(mute_label)
                                            .min_size(Vec2::new(56.0, 26.0)),
                                    )
                                    .on_hover_text("Mute / Unmute (M)")
                                    .clicked()
                                {
                                    self.player.toggle_mute();
                                }
                            });
                        });

                        if next_audio != current_seg_audio {
                            if let Some(seg) = self.segments.get_mut(target_seg_idx) {
                                seg.audio_track = next_audio;
                            }
                            self.player
                                .set_segment_audio_track(target_seg_idx, next_audio, ctx);
                        }
                        if next_subtitle != current_seg_sub {
                            if let Some(seg) = self.segments.get_mut(target_seg_idx) {
                                seg.subtitle_track = next_subtitle;
                            }
                            self.player
                                .set_segment_subtitle_track(target_seg_idx, next_subtitle, ctx);
                        }
                    });

                theme::paint_top_glow_line(
                    ui.painter(),
                    deck_resp.response.rect,
                    theme::cyan(),
                    theme::violet(),
                );

                if !theme::is_kdenlive_ui() {
                    ui.add_space(7.0);

                    // Lower metadata / shortcut status strip
                    theme::deck_frame()
                        .inner_margin(Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if let Some(info) = self.player.media_info() {
                                    ui.label(
                                        RichText::new(&info.title)
                                            .strong()
                                            .color(theme::text_primary()),
                                    )
                                    .on_hover_text(info.path.display().to_string());
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(info.summary())
                                                .monospace()
                                                .size(11.5)
                                                .color(theme::cyan_bright()),
                                        );
                                    });
                                } else {
                                    ui.label(
                                        RichText::new("Ready")
                                            .monospace()
                                            .strong()
                                            .size(11.5)
                                            .color(theme::cyan_bright()),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(
                                                "Space: Play/Pause  •  , / .: ±1f  •  I / O: Set Start/End  •  M: Marker  •  Ctrl+O: Open",
                                            )
                                            .size(11.0)
                                            .color(theme::text_secondary()),
                                        );
                                    });
                                }
                            });
                        });
                }
            });

        if selected_audio_inputs_dirty {
            self.refresh_selected_audio_inputs(true);
        }
        if selected_overlay_inputs_dirty {
            self.refresh_selected_overlay_time_inputs(true);
        }
        if ext_audios_dirty {
            self.sync_external_audios_to_player(ctx);
        }
        if source_audio_dirty {
            self.sync_source_audio_to_player(ctx);
        }
    }
}

/// Interactive visual mini-timeline rendered inside a selected Overlay or Text card so users
/// can directly view, drag, resize, toggle, add, and remove that item's own transforms & FX.
pub(super) fn render_item_internal_timeline(
    ui: &mut egui::Ui,
    id_salt: impl std::hash::Hash,
    item_start: f64,
    item_end: f64,
    playhead: f64,
    transforms: &mut Vec<crate::overlay::OverlayTransformEffect>,
    item_effects: &mut Vec<VideoEffect>,
) {
    let span = (item_end - item_start).max(0.1);
    let base_id = Id::new(id_salt);
    let total_rows = transforms.len() + item_effects.len();

    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("ITEM TIMELINE ({total_rows})"))
                .monospace()
                .strong()
                .size(9.5)
                .color(theme::amber()),
        );
        ui.label(
            RichText::new(format!("{item_start:.2}s – {item_end:.2}s"))
                .monospace()
                .size(9.0)
                .color(theme::text_muted()),
        );
        if ui
            .small_button("+ FX")
            .on_hover_text("Add a per-item visual effect on this item's timeline")
            .clicked()
        {
            let next_id = item_effects.iter().map(|e| e.id).max().unwrap_or(0) + 1;
            let s = playhead.clamp(item_start, (item_end - 0.1).max(item_start));
            let mut fx = VideoEffect::new(next_id, EffectKind::Blur, s, item_end.max(s + 0.1));
            fx.end_secs = (s + (span * 0.4).max(0.25)).min(item_end);
            item_effects.push(fx);
        }
    });

    if total_rows == 0 {
        return;
    }

    let row_h = 16.0_f32;
    let avail_w = ui.available_width().max(120.0);
    let to_x = |rect: egui::Rect, t: f64| -> f32 {
        rect.left() + (((t - item_start) / span).clamp(0.0, 1.0) as f32) * rect.width()
    };
    let to_t = |rect: egui::Rect, x: f32| -> f64 {
        let u = ((x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0) as f64;
        item_start + u * span
    };

    // Transform rows
    let mut del_tr: Option<usize> = None;
    for (ti, tr) in transforms.iter_mut().enumerate() {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, row_h), Sense::click_and_drag());
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(3), theme::bg_monitor());
        let x0 = to_x(rect, tr.from_secs);
        let x1 = to_x(rect, tr.to_secs).max(x0 + 8.0);
        let bar = egui::Rect::from_min_max(
            egui::pos2(x0, rect.top() + 1.0),
            egui::pos2(x1.min(rect.right()), rect.bottom() - 1.0),
        );
        let fill = if tr.enabled {
            Color32::from_rgba_unmultiplied(24, 144, 255, 165)
        } else {
            Color32::from_rgba_unmultiplied(90, 96, 110, 100)
        };
        p.rect_filled(bar, CornerRadius::same(2), fill);
        p.rect_stroke(bar, CornerRadius::same(2), Stroke::new(1.0_f32, theme::cyan_bright()), egui::StrokeKind::Inside);
        p.text(
            bar.center(),
            Align2::CENTER_CENTER,
            tr.summary(),
            egui::FontId::monospace(8.5),
            Color32::WHITE,
        );
        if playhead >= item_start && playhead <= item_end {
            let px = to_x(rect, playhead);
            p.line_segment([egui::pos2(px, rect.top()), egui::pos2(px, rect.bottom())], Stroke::new(1.2_f32, theme::amber()));
        }
        let drag_key = base_id.with(("tr", ti));
        if resp.drag_started() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let mode: u8 = if (pos.x - x0).abs() <= 8.0 {
                    1
                } else if (pos.x - x1).abs() <= 8.0 {
                    2
                } else {
                    3
                };
                ui.ctx().data_mut(|d| d.insert_temp(drag_key, mode));
            }
        }
        if resp.dragged() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let mode = ui.ctx().data(|d| d.get_temp::<u8>(drag_key)).unwrap_or(3);
                let dt = to_t(rect, pos.x) - to_t(rect, pos.x - resp.drag_delta().x);
                match mode {
                    1 => {
                        tr.from_secs = (tr.from_secs + dt).clamp(item_start, (tr.to_secs - 0.05).max(item_start));
                    }
                    2 => {
                        tr.to_secs = (tr.to_secs + dt).clamp((tr.from_secs + 0.05).min(item_end), item_end);
                    }
                    _ => {
                        let w = (tr.to_secs - tr.from_secs).max(0.05);
                        let ns = (tr.from_secs + dt).clamp(item_start, (item_end - w).max(item_start));
                        tr.from_secs = ns;
                        tr.to_secs = ns + w;
                    }
                }
            }
        }
        if resp.drag_stopped() {
            ui.ctx().data_mut(|d| d.remove::<u8>(drag_key));
        }
        resp.context_menu(|ui| {
            ui.checkbox(&mut tr.enabled, "Enabled");
            if ui.button(RichText::new("Delete").color(Color32::from_rgb(239, 68, 68))).clicked() {
                del_tr = Some(ti);
                ui.close_menu();
            }
        });
    }
    if let Some(ti) = del_tr {
        transforms.remove(ti);
    }

    // Per-item visual FX rows
    let mut del_fx: Option<usize> = None;
    for (fi, fx) in item_effects.iter_mut().enumerate() {
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, row_h), Sense::click_and_drag());
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(3), theme::bg_monitor());
        let x0 = to_x(rect, fx.start_secs);
        let x1 = to_x(rect, fx.end_secs).max(x0 + 8.0);
        let bar = egui::Rect::from_min_max(
            egui::pos2(x0, rect.top() + 1.0),
            egui::pos2(x1.min(rect.right()), rect.bottom() - 1.0),
        );
        let fill = if fx.enabled {
            Color32::from_rgba_unmultiplied(229, 25, 55, 165)
        } else {
            Color32::from_rgba_unmultiplied(90, 96, 110, 100)
        };
        p.rect_filled(bar, CornerRadius::same(2), fill);
        p.rect_stroke(bar, CornerRadius::same(2), Stroke::new(1.0_f32, theme::violet()), egui::StrokeKind::Inside);
        p.text(
            bar.center(),
            Align2::CENTER_CENTER,
            fx.kind.label(),
            egui::FontId::monospace(8.5),
            Color32::WHITE,
        );
        if playhead >= item_start && playhead <= item_end {
            let px = to_x(rect, playhead);
            p.line_segment([egui::pos2(px, rect.top()), egui::pos2(px, rect.bottom())], Stroke::new(1.2_f32, theme::amber()));
        }
        let drag_key = base_id.with(("fx", fi));
        if resp.drag_started() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let mode: u8 = if (pos.x - x0).abs() <= 8.0 {
                    1
                } else if (pos.x - x1).abs() <= 8.0 {
                    2
                } else {
                    3
                };
                ui.ctx().data_mut(|d| d.insert_temp(drag_key, mode));
            }
        }
        if resp.dragged() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let mode = ui.ctx().data(|d| d.get_temp::<u8>(drag_key)).unwrap_or(3);
                let dt = to_t(rect, pos.x) - to_t(rect, pos.x - resp.drag_delta().x);
                match mode {
                    1 => {
                        fx.start_secs = (fx.start_secs + dt).clamp(item_start, (fx.end_secs - 0.05).max(item_start));
                    }
                    2 => {
                        fx.end_secs = (fx.end_secs + dt).clamp((fx.start_secs + 0.05).min(item_end), item_end);
                    }
                    _ => {
                        let w = (fx.end_secs - fx.start_secs).max(0.05);
                        let ns = (fx.start_secs + dt).clamp(item_start, (item_end - w).max(item_start));
                        fx.start_secs = ns;
                        fx.end_secs = ns + w;
                    }
                }
            }
        }
        if resp.drag_stopped() {
            ui.ctx().data_mut(|d| d.remove::<u8>(drag_key));
        }
        resp.context_menu(|ui| {
            ui.checkbox(&mut fx.enabled, "Enabled");
            egui::ComboBox::from_id_salt(("item_fx_kind", fx.id, fi))
                .selected_text(fx.kind.label())
                .show_ui(ui, |ui| {
                    for k in EffectKind::ALL {
                        ui.selectable_value(&mut fx.kind, k, k.label());
                    }
                });
            ui.add(
                egui::Slider::new(&mut fx.intensity, 0.1..=5.0)
                    .clamping(egui::SliderClamping::Never)
                    .text("Strength"),
            );
            fx.intensity = fx.intensity.clamp(0.01, 100.0);
            if fx.kind == EffectKind::Shake {
                ui.add(
                    egui::Slider::new(&mut fx.shake_speed, 0.05..=3.0)
                        .logarithmic(true)
                        .clamping(egui::SliderClamping::Never)
                        .suffix("×")
                        .text("Shake Speed"),
                );
                fx.shake_speed = fx.shake_speed.clamp(0.02, 20.0);
            }
            if fx.kind == EffectKind::LostMedia {
                ui.checkbox(&mut fx.lost_media_scanlines, "Scanlines");
                ui.checkbox(&mut fx.lost_media_tracking_bar, "Rolling Line");
                ui.checkbox(&mut fx.lost_media_bottom_bar, "Bottom Noise Bar");
                ui.checkbox(&mut fx.lost_media_glitch_lines, "Glitch Lines");
                ui.checkbox(&mut fx.lost_media_noise, "Random Noise");
            }
            if fx.kind == EffectKind::Phonk {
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
                    ui.add(
                        egui::Slider::new(&mut fx.phonk_bump_strength, 0.0..=3.0)
                            .clamping(egui::SliderClamping::Never)
                            .text("Beat Bump"),
                    );
                    fx.phonk_bump_strength = fx.phonk_bump_strength.clamp(0.0, 10.0);
                }
                ui.checkbox(&mut fx.phonk_rgb_split, "RGB Split");
                ui.checkbox(&mut fx.phonk_grain, "Grain & Vignette");
                ui.checkbox(&mut fx.phonk_color_flash, "Color Flash");
                if fx.phonk_color_flash {
                    ui.add(
                        egui::Slider::new(&mut fx.phonk_flash_strength, 0.0..=3.0)
                            .clamping(egui::SliderClamping::Never)
                            .text("Flash"),
                    );
                    fx.phonk_flash_strength = fx.phonk_flash_strength.clamp(0.0, 10.0);
                    for fm in PhonkFlashMode::ALL {
                        if ui
                            .selectable_label(fx.phonk_flash_mode == fm, fm.label())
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
            }
            if fx.kind == EffectKind::Tuff {
                ui.checkbox(&mut fx.tuff_color_shift, "Color Shifter");
                if fx.tuff_color_shift {
                    ui.add(
                        egui::Slider::new(&mut fx.tuff_color_shift_strength, 0.0..=3.0)
                            .clamping(egui::SliderClamping::Never)
                            .text("Shift Strength"),
                    );
                    fx.tuff_color_shift_strength =
                        fx.tuff_color_shift_strength.clamp(0.0, 10.0);
                }
            }
            if fx.kind.affects_audio() {
                ui.checkbox(&mut fx.audio_enabled, "Apply Audio Filter");
            }
            if ui.button(RichText::new("Delete").color(Color32::from_rgb(239, 68, 68))).clicked() {
                del_fx = Some(fi);
                ui.close_menu();
            }
        });
    }
    if let Some(fi) = del_fx {
        item_effects.remove(fi);
    }
    ui.add_space(3.0);
}
