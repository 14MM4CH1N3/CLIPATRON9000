use super::super::*;

impl ClipatronApp {
    pub(in crate::app) fn render_effects_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        exporting: bool,
    ) {
        let dur_max = self.player.duration_secs().max(0.1);
        let cur_pos = self.player.position_secs().clamp(0.0, dur_max);
        let mut jump_to: Option<f64> = None;
        let mut remove_id: Option<u64> = None;

        ui.add_enabled_ui(!exporting, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::section_heading("VIDEO EFFECTS"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !self.effects.is_empty() && ui.small_button("Clear All").clicked() {
                        self.effects.clear();
                        self.selected_effect_id = None;
                        if matches!(
                            self.timeline_paint_target,
                            Some(TimelinePaintTarget::Effect(_))
                        ) {
                            self.timeline_paint_target = None;
                        }
                    }
                });
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new("Add timed effects at the current playhead and drag them on the timeline:")
                    .size(11.0)
                    .color(theme::text_secondary()),
            );
            ui.add_space(5.0);

            // Quick-add effect palette
            ui.horizontal_wrapped(|ui| {
                for kind in EffectKind::ALL {
                    if ui
                        .small_button(format!("+ {}", kind.label()))
                        .clicked()
                    {
                        let id = self.next_effect_id;
                        self.next_effect_id += 1;
                        let fx = VideoEffect::new(id, kind, cur_pos, dur_max);
                        self.effects.push(fx);
                        self.selected_effect_id = Some(id);
                    }
                }
            });

            if self.effects.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("No effects added yet. Click any effect above to drop it at the playhead.")
                        .size(11.0)
                        .color(theme::text_muted()),
                );
            } else {
            ui.add_space(8.0);
            theme::well_frame().show(ui, |ui| {
                for idx in 0..self.effects.len() {
                    let id = self.effects[idx].id;
                    let is_sel = self.selected_effect_id == Some(id);
                    let is_paint = self.timeline_paint_target
                        == Some(TimelinePaintTarget::Effect(id));
                    Frame::new()
                        .fill(if is_paint || is_sel {
                            theme::violet_dim_bg()
                        } else {
                            theme::bg_monitor()
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if is_paint || is_sel {
                                theme::violet()
                            } else {
                                theme::border_well()
                            },
                        ))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(5, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.effects[idx].enabled, "");
                                let lbl = format!(
                                    "{}  ({:.1}s–{:.1}s)",
                                    self.effects[idx].kind.label(),
                                    self.effects[idx].start_secs,
                                    self.effects[idx].end_secs
                                );
                                if ui.selectable_label(is_sel, RichText::new(lbl).size(11.0)).clicked() {
                                    self.selected_effect_id = Some(id);
                                }
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if ui.small_button("×").on_hover_text("Remove effect").clicked() {
                                        remove_id = Some(id);
                                    }
                                    if ui.small_button("Go").on_hover_text("Jump playhead to start").clicked() {
                                        jump_to = Some(self.effects[idx].start_secs);
                                    }
                                });
                            });
                        });
                    ui.add_space(2.0);
                }

                if let Some(sel_id) = self.selected_effect_id {
                    if let Some(fx) = self.effects.iter_mut().find(|e| e.id == sel_id) {
                        ui.add_space(4.0);
                        ui.separator();
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("{} SETTINGS", fx.kind.label().to_uppercase()))
                                .monospace()
                                .strong()
                                .size(10.5)
                                .color(theme::violet()),
                        );
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            ui.add_sized([58.0, 18.0], egui::Label::new("Strength"));
                            let mut pct = fx.intensity * 100.0;
                            ui.spacing_mut().slider_width = (ui.available_width() - 74.0).max(56.0);
                            let sl = ui.add(
                                egui::Slider::new(&mut pct, 10.0..=500.0)
                                    .clamping(egui::SliderClamping::Never)
                                    .show_value(false),
                            );
                            let dv = ui
                                .add(
                                    egui::DragValue::new(&mut pct)
                                        .range(1.0..=10000.0)
                                        .speed(2.0)
                                        .fixed_decimals(0)
                                        .suffix("%"),
                                )
                                .on_hover_text("Click to type any strength (1%–10000%)");
                            if sl.changed() || dv.changed() {
                                fx.intensity = (pct / 100.0).clamp(0.01, 100.0);
                            }
                        });
                        if fx.kind.uses_focus_point() {
                            ui.horizontal_wrapped(|ui| {
                                ui.add_sized([58.0, 18.0], egui::Label::new("Focus X/Y"));
                                let mut cx = fx.center_x * 100.0;
                                let mut cy = fx.center_y * 100.0;
                                if ui
                                    .add(egui::DragValue::new(&mut cx).range(0.0..=100.0).suffix("%").max_decimals(0))
                                    .changed()
                                {
                                    fx.center_x = (cx / 100.0).clamp(0.0, 1.0);
                                }
                                if ui
                                    .add(egui::DragValue::new(&mut cy).range(0.0..=100.0).suffix("%").max_decimals(0))
                                    .changed()
                                {
                                    fx.center_y = (cy / 100.0).clamp(0.0, 1.0);
                                }
                                let picking = self.viewport_focus_pick_effect_id == Some(sel_id);
                                if ui
                                    .selectable_label(
                                        picking,
                                        if picking { "Click Video..." } else { "Pick on Video" },
                                    )
                                    .on_hover_text("Click directly on the video preview to set the zoom focus point")
                                    .clicked()
                                {
                                    self.viewport_focus_pick_effect_id = if picking { None } else { Some(sel_id) };
                                    self.viewport_zone_select_effect_id = None;
                                    self.viewport_zone_drag_start = None;
                                }
                            });
                        }
                        if fx.kind == EffectKind::Zoom {
                            ui.horizontal_wrapped(|ui| {
                                ui.checkbox(&mut fx.instant_zoom, "Instant Zoom")
                                    .on_hover_text("Jump immediately to zoomed scale instead of ramping in/out");
                                if !fx.instant_zoom {
                                    ui.label("In");
                                    ui.add(egui::DragValue::new(&mut fx.zoom_in_secs).range(0.0..=30.0).speed(0.05).suffix("s"));
                                    ui.label("Out");
                                    ui.add(egui::DragValue::new(&mut fx.zoom_out_secs).range(0.0..=30.0).speed(0.05).suffix("s"));
                                }
                            });
                        }
                        if fx.kind == EffectKind::ColorShift {
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Temp");
                                ui.add(egui::Slider::new(&mut fx.color_temp, -1.0..=1.0).show_value(true));
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Hue");
                                ui.add(egui::Slider::new(&mut fx.hue_deg, -180.0..=180.0).suffix("°"));
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label("Tint");
                                ui.add(egui::Slider::new(&mut fx.tint_strength, 0.0..=1.0));
                            });
                        }
                        if fx.kind == EffectKind::Shake {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("Shake Speed:")
                                        .size(11.0)
                                        .color(theme::text_secondary()),
                                );
                                ui.spacing_mut().slider_width = 112.0;
                                ui.add(
                                    egui::Slider::new(&mut fx.shake_speed, 0.05..=3.0)
                                        .logarithmic(true)
                                        .clamping(egui::SliderClamping::Never)
                                        .suffix("×")
                                        .max_decimals(2),
                                )
                                .on_hover_text(
                                    "Slow down (< 1.0×) or speed up (> 1.0×) the screen shake oscillation speed",
                                );
                                fx.shake_speed = fx.shake_speed.clamp(0.02, 20.0);
                                for (lbl, val) in [
                                    ("0.15×", 0.15_f32),
                                    ("0.35×", 0.35_f32),
                                    ("0.6×", 0.6_f32),
                                    ("1.0×", 1.0_f32),
                                ] {
                                    if ui.small_button(lbl).clicked() {
                                        fx.shake_speed = val;
                                    }
                                }
                            });
                        }
                        if fx.kind == EffectKind::LostMedia {
                            ui.horizontal_wrapped(|ui| {
                                ui.checkbox(&mut fx.lost_media_scanlines, "Scanlines")
                                    .on_hover_text("Toggle CRT / interlace horizontal scanlines");
                                ui.checkbox(&mut fx.lost_media_tracking_bar, "Rolling Line")
                                    .on_hover_text("Toggle the horizontal VHS tracking tear line scrolling down the screen");
                                ui.checkbox(&mut fx.lost_media_bottom_bar, "Bottom Noise Bar")
                                    .on_hover_text("Toggle the bottom VHS head-switching skew and static noise bar");
                                ui.checkbox(&mut fx.lost_media_glitch_lines, "Glitch Lines")
                                    .on_hover_text("Toggle random flashing white/black horizontal tape dropout glitch lines");
                                ui.checkbox(&mut fx.lost_media_noise, "Random Noise")
                                    .on_hover_text("Toggle analog luminance snow and multicolored chroma noise");
                            });
                        }
                        if fx.kind == EffectKind::Phonk {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new("Beat Pump:")
                                        .size(11.0)
                                        .color(theme::text_secondary()),
                                );
                                let cur_mode = fx.effective_phonk_pulse_mode();
                                for m in PhonkPulseMode::ALL {
                                    if ui.selectable_label(cur_mode == m, m.label()).clicked() {
                                        fx.phonk_pulse_mode = m;
                                        fx.phonk_pulse = m != PhonkPulseMode::Off;
                                        if m == PhonkPulseMode::Fixed130Bpm {
                                            fx.phonk_custom_beats = None;
                                        }
                                    }
                                }
                                if cur_mode == PhonkPulseMode::Fixed130Bpm {
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut fx.phonk_bpm)
                                                .range(10.0..=1000.0)
                                                .speed(0.5)
                                                .max_decimals(1)
                                                .suffix(" BPM"),
                                        )
                                        .on_hover_text("Click to type or drag the Phonk beat tempo in BPM (10–1000)")
                                        .changed()
                                    {
                                        fx.phonk_custom_beats = None;
                                    }
                                }
                                if let Some(custom) = &fx.phonk_custom_beats {
                                    ui.label(
                                        RichText::new(format!("{} custom beats", custom.len()))
                                            .monospace()
                                            .size(10.0)
                                            .color(theme::amber()),
                                    );
                                } else if cur_mode == PhonkPulseMode::AudioBeatSync {
                                    let status = if self.phonk_beat_rx.is_some() {
                                        "Analyzing beats...".to_string()
                                    } else if let Some(env) = &self.phonk_beat_envelope {
                                        format!("{} beats synced", env.beat_times.len())
                                    } else {
                                        "Syncing audio...".to_string()
                                    };
                                    ui.label(
                                        RichText::new(status)
                                            .monospace()
                                            .size(10.0)
                                            .color(theme::emerald_bright()),
                                    );
                                }
                            });
                            if fx.effective_phonk_pulse_mode() != PhonkPulseMode::Off {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("Beat Bump:")
                                            .size(11.0)
                                            .color(theme::text_secondary()),
                                    );
                                    let mut bump_pct = fx.phonk_bump_strength * 100.0;
                                    ui.spacing_mut().slider_width = 115.0;
                                    if ui
                                        .add(
                                            egui::Slider::new(&mut bump_pct, 0.0..=300.0)
                                                .clamping(egui::SliderClamping::Never)
                                                .suffix("%")
                                                .max_decimals(0),
                                        )
                                        .on_hover_text(
                                            "Beat Bump Strength (independent of overall Phonk filter strength; double-click to type any value up to 1000%)",
                                        )
                                        .changed()
                                    {
                                        fx.phonk_bump_strength =
                                            (bump_pct / 100.0).clamp(0.0, 10.0);
                                    }
                                    let editor_open =
                                        self.phonk_beat_editor_effect_id == Some(fx.id);
                                    let edit_btn = ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(if fx.phonk_custom_beats.is_some() {
                                                    "Edit Beats (Custom)"
                                                } else {
                                                    "Edit Beats..."
                                                })
                                                .size(10.5)
                                                .strong()
                                                .color(if editor_open {
                                                    Color32::WHITE
                                                } else {
                                                    theme::cyan_bright()
                                                }),
                                            )
                                            .fill(if editor_open {
                                                theme::cyan_fill()
                                            } else {
                                                theme::cyan_dim_bg()
                                            })
                                            .stroke(Stroke::new(1.0_f32, theme::cyan())),
                                        )
                                        .on_hover_text(
                                            "Open the audio waveform Beat Bump Editor to add, drag, or remove beat bumps manually",
                                        );
                                    if edit_btn.clicked() {
                                        if editor_open {
                                            self.phonk_beat_editor_effect_id = None;
                                        } else {
                                            self.phonk_beat_editor_effect_id = Some(fx.id);
                                            self.phonk_beat_editor_dragging_idx = None;
                                            self.phonk_beat_editor_zoom = 1.0;
                                            self.phonk_beat_editor_view_start = 0.0;
                                        }
                                    }
                                });
                            }
                            ui.horizontal_wrapped(|ui| {
                                ui.checkbox(&mut fx.phonk_rgb_split, "RGB Split")
                                    .on_hover_text("Toggle chromatic aberration RGB channel split");
                                ui.checkbox(&mut fx.phonk_grain, "Grain & Vignette")
                                    .on_hover_text("Toggle gritty drift-phonk grain and moody dark vignette");
                                ui.checkbox(&mut fx.phonk_color_flash, "Color Flash")
                                    .on_hover_text("Flash the Phonk tint color on every beat or at a custom BPM in both preview and export (off by default)");
                                if fx.phonk_color_flash {
                                    ui.label(
                                        RichText::new("Flash:")
                                            .size(11.0)
                                            .color(theme::text_secondary()),
                                    );
                                    let mut flash_pct = fx.phonk_flash_strength * 100.0;
                                    ui.spacing_mut().slider_width = 88.0;
                                    if ui
                                        .add(
                                            egui::Slider::new(&mut flash_pct, 0.0..=300.0)
                                                .clamping(egui::SliderClamping::Never)
                                                .suffix("%")
                                                .max_decimals(0),
                                        )
                                        .on_hover_text(
                                            "Color Flash strength (independent of Beat Bump and overall Phonk strength; double-click to type up to 1000%)",
                                        )
                                        .changed()
                                    {
                                        fx.phonk_flash_strength =
                                            (flash_pct / 100.0).clamp(0.0, 10.0);
                                    }
                                    for fm in PhonkFlashMode::ALL {
                                        if ui
                                            .selectable_label(fx.phonk_flash_mode == fm, fm.label())
                                            .on_hover_text(match fm {
                                                PhonkFlashMode::FollowBeat => {
                                                    "Flash in sync with Beat Pump (BPM, Audio Beat Sync, or Custom Beats)"
                                                }
                                                PhonkFlashMode::Bpm => {
                                                    "Flash to its own BPM independently of Beat Pump"
                                                }
                                            })
                                            .clicked()
                                        {
                                            fx.phonk_flash_mode = fm;
                                            if fm == PhonkFlashMode::Bpm
                                                && (fx.phonk_flash_bpm - 130.0).abs() < 0.01
                                            {
                                                fx.phonk_flash_bpm = fx.phonk_bpm;
                                            }
                                        }
                                    }
                                    if fx.phonk_flash_mode == PhonkFlashMode::Bpm {
                                        ui.add(
                                            egui::DragValue::new(&mut fx.phonk_flash_bpm)
                                                .range(10.0..=1000.0)
                                                .speed(0.5)
                                                .max_decimals(1)
                                                .suffix(" BPM"),
                                        )
                                        .on_hover_text("Click to type or drag the Color Flash BPM (10–1000)");
                                    }
                                }
                                if ui.small_button("Purple").clicked() {
                                    fx.color = [196, 48, 255];
                                }
                                if ui.small_button("Crimson").clicked() {
                                    fx.color = [235, 28, 64];
                                }
                                if ui.small_button("B&W").clicked() {
                                    fx.color = [215, 215, 222];
                                }
                            });
                        }
                        if fx.kind == EffectKind::Tuff {
                            ui.horizontal_wrapped(|ui| {
                                ui.checkbox(&mut fx.tuff_color_shift, "Color Shifter")
                                    .on_hover_text(
                                        "Enable a dedicated color-shift tint grade over the high-clarity Tuff filter",
                                    );
                                if fx.tuff_color_shift {
                                    if ui.small_button("Steel").clicked() {
                                        fx.color = [140, 195, 255];
                                    }
                                    if ui.small_button("Crimson").clicked() {
                                        fx.color = [235, 42, 64];
                                    }
                                    if ui.small_button("Gold").clicked() {
                                        fx.color = [255, 196, 56];
                                    }
                                    if ui.small_button("Purple").clicked() {
                                        fx.color = [188, 72, 255];
                                    }
                                    if ui.small_button("B&W").clicked() {
                                        fx.color = [210, 215, 220];
                                    }
                                }
                            });
                            if fx.tuff_color_shift {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new("Shift Strength")
                                            .size(11.0)
                                            .color(theme::text_secondary()),
                                    );
                                    ui.add(
                                        egui::Slider::new(
                                            &mut fx.tuff_color_shift_strength,
                                            0.0..=3.0,
                                        )
                                        .clamping(egui::SliderClamping::Never)
                                        .custom_formatter(|v, _| format!("{:.0}%", v * 100.0))
                                        .custom_parser(|s| {
                                            s.trim()
                                                .trim_end_matches('%')
                                                .parse::<f64>()
                                                .ok()
                                                .map(|v| v / 100.0)
                                        }),
                                    );
                                    fx.tuff_color_shift_strength =
                                        fx.tuff_color_shift_strength.clamp(0.0, 10.0);
                                });
                            }
                        }
                        if fx.kind.affects_audio() {
                            ui.horizontal_wrapped(|ui| {
                                ui.checkbox(&mut fx.audio_enabled, "Apply Audio Filter")
                                    .on_hover_text(
                                        "Uncheck to disable the audio filter for this effect and keep only the visual video filter",
                                    );
                            });
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(&mut fx.main_clip_only, "Main clip only")
                                .on_hover_text(
                                    "Checked: applies ONLY to the main clip (and main clip audio if audio filter is enabled), leaving overlays, sub-clips, and text untouched. Unchecked: applies over ALL layers.",
                                );
                            let scope_lbl = if fx.main_clip_only {
                                if fx.has_active_audio_filter() {
                                    "MAIN CLIP + AUDIO"
                                } else {
                                    "MAIN CLIP ONLY"
                                }
                            } else if fx.has_active_audio_filter() {
                                "ALL LAYERS + AUDIO"
                            } else {
                                "ALL LAYERS (VIDEO ONLY)"
                            };
                            ui.label(
                                RichText::new(scope_lbl)
                                    .monospace()
                                    .size(9.5)
                                    .color(if fx.main_clip_only {
                                        theme::cyan_bright()
                                    } else {
                                        theme::violet()
                                    }),
                            );
                        });
                        if fx.kind.supports_region() {
                            ui.horizontal_wrapped(|ui| {
                                let mut use_reg = fx.region.is_some();
                                if ui
                                    .checkbox(&mut use_reg, "Targeted Area")
                                    .on_hover_text("Restrict this effect to a specific rectangle on screen")
                                    .changed()
                                {
                                    fx.region = if use_reg {
                                        Some([0.25, 0.25, 0.5, 0.5])
                                    } else {
                                        if self.viewport_zone_select_effect_id == Some(sel_id) {
                                            self.viewport_zone_select_effect_id = None;
                                            self.viewport_zone_drag_start = None;
                                        }
                                        None
                                    };
                                }
                                let selecting = self.viewport_zone_select_effect_id == Some(sel_id);
                                if ui
                                    .selectable_label(
                                        selecting,
                                        if selecting {
                                            "Drag Zone on Video..."
                                        } else {
                                            "Select Zone"
                                        },
                                    )
                                    .on_hover_text("Click and drag a box directly on the video preview to pick the exact area")
                                    .clicked()
                                {
                                    if selecting {
                                        self.viewport_zone_select_effect_id = None;
                                        self.viewport_zone_drag_start = None;
                                    } else {
                                        if fx.region.is_none() {
                                            fx.region = Some([0.25, 0.25, 0.5, 0.5]);
                                        }
                                        self.viewport_zone_select_effect_id = Some(sel_id);
                                        self.viewport_zone_drag_start = None;
                                        self.viewport_focus_pick_effect_id = None;
                                    }
                                }
                            });
                            if let Some(ref mut r) = fx.region {
                                ui.horizontal_wrapped(|ui| {
                                    let mut x = r[0] * 100.0;
                                    let mut y = r[1] * 100.0;
                                    let mut w = r[2] * 100.0;
                                    let mut h = r[3] * 100.0;
                                    ui.label("X");
                                    if ui.add(egui::DragValue::new(&mut x).range(0.0..=98.0).suffix("%").max_decimals(0)).changed() {
                                        r[0] = (x / 100.0).clamp(0.0, 0.98);
                                    }
                                    ui.label("Y");
                                    if ui.add(egui::DragValue::new(&mut y).range(0.0..=98.0).suffix("%").max_decimals(0)).changed() {
                                        r[1] = (y / 100.0).clamp(0.0, 0.98);
                                    }
                                    ui.label("W");
                                    if ui.add(egui::DragValue::new(&mut w).range(2.0..=100.0).suffix("%").max_decimals(0)).changed() {
                                        r[2] = (w / 100.0).clamp(0.02, 1.0);
                                    }
                                    ui.label("H");
                                    if ui.add(egui::DragValue::new(&mut h).range(2.0..=100.0).suffix("%").max_decimals(0)).changed() {
                                        r[3] = (h / 100.0).clamp(0.02, 1.0);
                                    }
                                });
                            }
                        }
                        if fx.kind.uses_color() {
                            ui.horizontal(|ui| {
                                ui.add_sized([58.0, 18.0], egui::Label::new("Color"));
                                ui.color_edit_button_srgb(&mut fx.color);
                            });
                        }
                        if fx.kind == EffectKind::FadeIn {
                            ui.checkbox(
                                &mut fx.hold_color_outside,
                                "Black out video before fade starts",
                            )
                            .on_hover_text(
                                "OFF (default): video plays normally until the fade-in start time, then fades in.\n\
                                 ON: holds the fade color solid from clip start until the fade-in begins.",
                            );
                        } else if fx.kind == EffectKind::FadeOut {
                            ui.checkbox(
                                &mut fx.hold_color_outside,
                                "Keep video blacked out after fade ends",
                            )
                            .on_hover_text(
                                "OFF (default): video returns to normal after the fade-out end time.\n\
                                 ON: holds the fade color solid from fade-out end through the rest of the clip.",
                            );
                        }
                        let clip_s = self.trim_start_secs.clamp(0.0, dur_max);
                        let clip_e = if self.trim_end_secs > clip_s + 0.05 {
                            self.trim_end_secs.min(dur_max)
                        } else {
                            dur_max
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.add_sized([58.0, 18.0], egui::Label::new("Timing"));
                            ui.add(
                                egui::DragValue::new(&mut fx.start_secs)
                                    .range(0.0..=(fx.end_secs - 0.05).max(0.0))
                                    .speed(0.05)
                                    .suffix("s")
                                    .max_decimals(2),
                            );
                            if ui.small_button("Start").on_hover_text("Set effect start to Clip Start").clicked() {
                                fx.start_secs = clip_s;
                                if fx.end_secs <= fx.start_secs + 0.05 {
                                    fx.end_secs = clip_e.max(clip_s + 0.05);
                                }
                            }
                            ui.label("→");
                            ui.add(
                                egui::DragValue::new(&mut fx.end_secs)
                                    .range((fx.start_secs + 0.05).min(dur_max)..=dur_max)
                                    .speed(0.05)
                                    .suffix("s")
                                    .max_decimals(2),
                            );
                            if ui.small_button("End").on_hover_text("Set effect end to Clip End").clicked() {
                                fx.end_secs = clip_e.max(fx.start_secs + 0.05);
                            }
                        });
                        ui.add_space(3.0);
                        let is_painting = self.timeline_paint_target
                            == Some(TimelinePaintTarget::Effect(sel_id));
                        if ui
                            .small_button(if is_painting {
                                "Drag on timeline... (Cancel)"
                            } else {
                                "Paint Range on Timeline"
                            })
                            .clicked()
                        {
                            self.timeline_paint_target = if is_painting {
                                None
                            } else {
                                Some(TimelinePaintTarget::Effect(sel_id))
                            };
                        }
                    }
                }
            });
            }

            // Timed Speed Regions (speed up / slow down specific portions of the clip; previews live)
            ui.add_space(8.0);
            theme::well_frame().show(ui, |ui| {
                let dur_max = self.player.duration_secs().max(0.1);
                let cur_pos = self.player.position_secs().clamp(0.0, dur_max);
                let clip_s = self.trim_start_secs.clamp(0.0, dur_max);
                let clip_e = if self.trim_end_secs > clip_s + 0.05 {
                    self.trim_end_secs.min(dur_max)
                } else {
                    dur_max
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("TIMED SPEED ZONES")
                            .monospace()
                            .strong()
                            .size(10.5)
                            .color(theme::amber()),
                    );
                    if ui
                        .small_button("+ Speed Up (2×)")
                        .on_hover_text("Speed up a portion of the clip starting at the current playhead")
                        .clicked()
                    {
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
                    if ui
                        .small_button("+ Slow-Mo (0.5×)")
                        .on_hover_text("Slow down a portion of the clip starting at the current playhead")
                        .clicked()
                    {
                        let id = self.next_speed_region_id;
                        self.next_speed_region_id += 1;
                        let s = cur_pos.clamp(0.0, (dur_max - 0.1).max(0.0));
                        let e = (s + 2.0).min(dur_max).max((s + 0.1).min(dur_max));
                        self.speed_regions.push(SpeedRegion {
                            id,
                            start_secs: s,
                            end_secs: e,
                            speed: 0.5,
                            enabled: true,
                        });
                        self.selected_speed_region_id = Some(id);
                    }
                });
                if self.speed_regions.is_empty() {
                    ui.label(
                        RichText::new("Speed up or slow down specific sections of the clip (previews live & exports).")
                            .size(10.5)
                            .color(theme::text_muted()),
                    );
                } else {
                    ui.add_space(3.0);
                    let mut remove_sr: Option<u64> = None;
                    let mut apply_main_only_sr: Option<u64> = None;
                    for sr in &mut self.speed_regions {
                        let is_painting_sr = self.timeline_paint_target
                            == Some(TimelinePaintTarget::SpeedRegion(sr.id));
                        Frame::new()
                            .fill(if is_painting_sr {
                                Color32::from_rgba_unmultiplied(245, 158, 11, 46)
                            } else if sr.enabled {
                                Color32::from_rgba_unmultiplied(245, 158, 11, 22)
                            } else {
                                theme::bg_monitor()
                            })
                            .stroke(Stroke::new(
                                if is_painting_sr { 1.5_f32 } else { 1.0_f32 },
                                if sr.enabled || is_painting_sr {
                                    theme::amber()
                                } else {
                                    theme::border_well()
                                },
                            ))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(6, 4))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.checkbox(&mut sr.enabled, "");
                                    ui.add(
                                        egui::DragValue::new(&mut sr.speed)
                                            .range(0.05..=100.0)
                                            .speed(0.05)
                                            .fixed_decimals(2)
                                            .suffix("×"),
                                    );
                                    for (lbl, v) in [("0.5×", 0.5), ("1.5×", 1.5), ("2×", 2.0), ("4×", 4.0)] {
                                        if ui.small_button(lbl).clicked() {
                                            sr.speed = v;
                                        }
                                    }
                                    if ui
                                        .small_button(if is_painting_sr { "Painting..." } else { "Paint" })
                                        .on_hover_text("Drag directly across the timeline to paint this speed region's range")
                                        .clicked()
                                    {
                                        self.timeline_paint_target = if is_painting_sr {
                                            None
                                        } else {
                                            Some(TimelinePaintTarget::SpeedRegion(sr.id))
                                        };
                                    }
                                    if ui.small_button("Go").on_hover_text("Jump playhead to start").clicked() {
                                        jump_to = Some(sr.start_secs);
                                    }
                                    if ui.small_button("×").on_hover_text("Remove speed region").clicked() {
                                        remove_sr = Some(sr.id);
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut sr.start_secs)
                                            .range(0.0..=(sr.end_secs - 0.05).max(0.0))
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    );
                                    if ui.small_button("Start").on_hover_text("Set to Clip Start").clicked() {
                                        sr.start_secs = clip_s;
                                        if sr.end_secs <= sr.start_secs + 0.05 {
                                            sr.end_secs = clip_e.max(clip_s + 0.05);
                                        }
                                    }
                                    if ui.small_button("Now").on_hover_text("Set start to playhead").clicked() {
                                        sr.start_secs = cur_pos.min((sr.end_secs - 0.05).max(0.0));
                                    }
                                    ui.label("→");
                                    ui.add(
                                        egui::DragValue::new(&mut sr.end_secs)
                                            .range((sr.start_secs + 0.05).min(dur_max)..=dur_max)
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    );
                                    if ui.small_button("Now").on_hover_text("Set end to playhead").clicked() {
                                        sr.end_secs = cur_pos.max(sr.start_secs + 0.05).min(dur_max);
                                    }
                                    if ui.small_button("End").on_hover_text("Set to Clip End").clicked() {
                                        sr.end_secs = clip_e.max(sr.start_secs + 0.05);
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .small_button(RichText::new("Bake into Segment").strong().color(theme::amber()))
                                        .on_hover_text("Split the main clip at [start, end], create a separate sped-up/slowed-down segment, and remove this speed zone from the timeline")
                                        .clicked()
                                    {
                                        apply_main_only_sr = Some(sr.id);
                                    }
                                });
                            });
                        ui.add_space(2.0);
                    }
                    if let Some(rid) = apply_main_only_sr {
                        self.apply_speed_region_to_main_clip(rid, ctx);
                    }
                    if let Some(rid) = remove_sr {
                        self.speed_regions.retain(|r| r.id != rid);
                        if self.selected_speed_region_id == Some(rid) {
                            self.selected_speed_region_id = self.speed_regions.first().map(|r| r.id);
                        }
                        if self.timeline_paint_target == Some(TimelinePaintTarget::SpeedRegion(rid)) {
                            self.timeline_paint_target = None;
                        }
                    }
                }

                // ---- TIMED PAINTABLE AUDIO FX SECTIONS (Main Clip Only / All Audio / Sub-Clips) ----
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("TIMED AUDIO FX (TIMELINE)")
                            .monospace()
                            .strong()
                            .size(10.5)
                            .color(theme::cyan_bright()),
                    );
                    if ui
                        .small_button("+ Bass")
                        .on_hover_text("Add a paintable Bass Boost audio section on the timeline")
                        .clicked()
                    {
                        let mut fx = AudioFxSettings::default();
                        fx.bass_db = 14.0;
                        self.add_audio_effect_region(AudioEffectTarget::MainClipOnly, 0.0, fx, true);
                    }
                    if ui
                        .small_button("+ Distort")
                        .on_hover_text("Add a paintable Distortion audio section on the timeline")
                        .clicked()
                    {
                        let mut fx = AudioFxSettings::default();
                        fx.distortion = 0.75;
                        self.add_audio_effect_region(AudioEffectTarget::MainClipOnly, 0.0, fx, true);
                    }
                    if ui
                        .small_button("+ Bitcrush")
                        .on_hover_text("Add a paintable Bitcrush audio section on the timeline")
                        .clicked()
                    {
                        let mut fx = AudioFxSettings::default();
                        fx.bitcrush = 0.65;
                        self.add_audio_effect_region(AudioEffectTarget::MainClipOnly, 0.0, fx, true);
                    }
                    if ui
                        .small_button("+ Echo")
                        .on_hover_text("Add a paintable Echo audio section on the timeline")
                        .clicked()
                    {
                        let mut fx = AudioFxSettings::default();
                        fx.echo_mix = 0.55;
                        self.add_audio_effect_region(AudioEffectTarget::MainClipOnly, 0.0, fx, true);
                    }
                    if ui
                        .small_button("+ Radio")
                        .on_hover_text("Add a paintable Radio bandpass section on the timeline")
                        .clicked()
                    {
                        let mut fx = AudioFxSettings::default();
                        fx.radio_filter = true;
                        self.add_audio_effect_region(AudioEffectTarget::MainClipOnly, 0.0, fx, true);
                    }
                    if ui
                        .small_button("+ Pitch")
                        .on_hover_text("Add a paintable Pitch shift section on the timeline")
                        .clicked()
                    {
                        self.add_audio_effect_region(
                            AudioEffectTarget::MainClipOnly,
                            5.0,
                            AudioFxSettings::default(),
                            true,
                        );
                    }
                    if ui
                        .small_button("+ Reverse")
                        .on_hover_text("Add a paintable Reverse audio section on the timeline")
                        .clicked()
                    {
                        let mut fx = AudioFxSettings::default();
                        fx.reverse = true;
                        self.add_audio_effect_region(AudioEffectTarget::MainClipOnly, 0.0, fx, true);
                    }
                });

                if self.audio_effect_regions.is_empty() {
                    ui.label(
                        RichText::new(
                            "Paint audio effects onto specific timeline sections for Main Clip Only, All Audio, or any sub-clip.",
                        )
                        .size(10.5)
                        .color(theme::text_muted()),
                    );
                } else {
                    ui.add_space(3.0);
                    let target_choices: Vec<(AudioEffectTarget, String)> = {
                        let mut v = vec![
                            (AudioEffectTarget::MainClipOnly, "Main Clip Only".to_string()),
                            (AudioEffectTarget::AllAudio, "All Audio".to_string()),
                        ];
                        for a in &self.external_audios {
                            v.push((
                                AudioEffectTarget::ExternalAudio(a.id),
                                format!("Audio: {}", truncate_middle(&a.name, 16)),
                            ));
                        }
                        for o in &self.overlays {
                            if o.is_video && o.has_audio {
                                v.push((
                                    AudioEffectTarget::OverlayAudio(o.id),
                                    format!("Sub-clip: {}", truncate_middle(&o.name, 14)),
                                ));
                            }
                        }
                        v
                    };
                    let mut remove_ar: Option<u64> = None;
                    for ar in &mut self.audio_effect_regions {
                        let is_painting_ar = self.timeline_paint_target
                            == Some(TimelinePaintTarget::AudioEffect(ar.id));
                        let is_sel_ar = self.selected_audio_effect_id == Some(ar.id);
                        Frame::new()
                            .fill(if is_painting_ar {
                                theme::with_alpha(theme::cyan(), 48)
                            } else if is_sel_ar {
                                theme::cyan_dim_bg()
                            } else {
                                theme::bg_monitor()
                            })
                            .stroke(Stroke::new(
                                if is_painting_ar || is_sel_ar { 1.4_f32 } else { 1.0_f32 },
                                if ar.enabled && (is_painting_ar || is_sel_ar) {
                                    theme::cyan()
                                } else {
                                    theme::border_well()
                                },
                            ))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(6, 4))
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.checkbox(&mut ar.enabled, "");
                                    if ui
                                        .selectable_label(
                                            is_sel_ar,
                                            RichText::new(ar.summary_label())
                                                .strong()
                                                .size(10.5)
                                                .color(theme::cyan_bright()),
                                        )
                                        .clicked()
                                    {
                                        self.selected_audio_effect_id = Some(ar.id);
                                    }
                                    if ui
                                        .small_button(if is_painting_ar { "Painting..." } else { "Paint" })
                                        .on_hover_text("Drag directly across the timeline to paint this Audio FX section")
                                        .clicked()
                                    {
                                        self.selected_audio_effect_id = Some(ar.id);
                                        self.timeline_paint_target = if is_painting_ar {
                                            None
                                        } else {
                                            Some(TimelinePaintTarget::AudioEffect(ar.id))
                                        };
                                    }
                                    if ui.small_button("Go").on_hover_text("Jump playhead to start").clicked() {
                                        jump_to = Some(ar.start_secs);
                                    }
                                    if ui.small_button("×").on_hover_text("Remove audio FX section").clicked() {
                                        remove_ar = Some(ar.id);
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Target").size(10.0).color(theme::text_secondary()));
                                    let cur_lbl = target_choices
                                        .iter()
                                        .find(|(t, _)| *t == ar.target)
                                        .map(|(_, l)| l.clone())
                                        .unwrap_or_else(|| "Main Clip Only".to_string());
                                    egui::ComboBox::from_id_salt(("ar_target_combo", ar.id))
                                        .width(142.0)
                                        .truncate()
                                        .selected_text(cur_lbl)
                                        .show_ui(ui, |ui| {
                                            for (t, lbl) in &target_choices {
                                                ui.selectable_value(&mut ar.target, *t, lbl);
                                            }
                                        });
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut ar.start_secs)
                                            .range(0.0..=(ar.end_secs - 0.05).max(0.0))
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    );
                                    if ui.small_button("Start").on_hover_text("Set to Clip Start").clicked() {
                                        ar.start_secs = clip_s;
                                        if ar.end_secs <= ar.start_secs + 0.05 {
                                            ar.end_secs = clip_e.max(clip_s + 0.05);
                                        }
                                    }
                                    if ui.small_button("Now").on_hover_text("Set start to playhead").clicked() {
                                        ar.start_secs = cur_pos.min((ar.end_secs - 0.05).max(0.0));
                                    }
                                    ui.label("→");
                                    ui.add(
                                        egui::DragValue::new(&mut ar.end_secs)
                                            .range((ar.start_secs + 0.05).min(dur_max)..=dur_max)
                                            .speed(0.05)
                                            .suffix("s")
                                            .max_decimals(2),
                                    );
                                    if ui.small_button("Now").on_hover_text("Set end to playhead").clicked() {
                                        ar.end_secs = cur_pos.max(ar.start_secs + 0.05).min(dur_max);
                                    }
                                    if ui.small_button("End").on_hover_text("Set to Clip End").clicked() {
                                        ar.end_secs = clip_e.max(ar.start_secs + 0.05);
                                    }
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(RichText::new("Pitch").size(10.0).color(theme::text_secondary()));
                                    ui.add(
                                        egui::DragValue::new(&mut ar.pitch_semitones)
                                            .range(-24.0..=24.0)
                                            .speed(0.25)
                                            .suffix(" st")
                                            .max_decimals(1),
                                    );
                                    if ar.pitch_semitones.abs() > 0.05 && ui.small_button("0").clicked() {
                                        ar.pitch_semitones = 0.0;
                                    }
                                });
                                render_audio_fx_controls(ui, &mut ar.fx, ("timed_ar_fx", ar.id));
                            });
                        ui.add_space(2.0);
                    }
                    if let Some(rid) = remove_ar {
                        self.audio_effect_regions.retain(|r| r.id != rid);
                        if self.selected_audio_effect_id == Some(rid) {
                            self.selected_audio_effect_id =
                                self.audio_effect_regions.first().map(|r| r.id);
                        }
                        if self.timeline_paint_target == Some(TimelinePaintTarget::AudioEffect(rid)) {
                            self.timeline_paint_target = None;
                        }
                    }
                }
            });
        });

        if let Some(id) = remove_id {
            self.effects.retain(|e| e.id != id);
            if self.selected_effect_id == Some(id) {
                self.selected_effect_id = self.effects.first().map(|e| e.id);
            }
            if self.timeline_paint_target == Some(TimelinePaintTarget::Effect(id)) {
                self.timeline_paint_target = None;
            }
        }
        if let Some(t) = jump_to {
            self.player.seek_to(t, ctx);
        }
    }

    pub(in crate::app) fn render_phonk_beat_editor_window(&mut self, ctx: &egui::Context) {
        let Some(target_fx_id) = self.phonk_beat_editor_effect_id else {
            return;
        };
        let Some(fx_idx) = self
            .effects
            .iter()
            .position(|f| f.id == target_fx_id && f.kind == EffectKind::Phonk)
        else {
            self.phonk_beat_editor_effect_id = None;
            self.phonk_beat_editor_dragging_idx = None;
            return;
        };

        let mut open = true;
        let mut close_clicked = false;
        let mut toggle_play = false;
        let mut seek_to_time: Option<f64> = None;
        let mut need_undo = false;

        let is_playing = self.player.is_playing();
        let playhead = self.player.position_secs();
        let beat_env = self.phonk_beat_envelope.clone();
        let analyzing = self.phonk_beat_rx.is_some();

        let fx_start = self.effects[fx_idx].start_secs;
        let fx_end = self.effects[fx_idx].end_secs.max(fx_start + 0.1);
        let span = (fx_end - fx_start).max(0.1);
        let fx_color = self.effects[fx_idx].color;
        let fx_mode = self.effects[fx_idx].effective_phonk_pulse_mode();

        // Zoom & visible window state
        self.phonk_beat_editor_zoom = self.phonk_beat_editor_zoom.clamp(1.0, 50.0);
        let mut zoom = self.phonk_beat_editor_zoom;
        let vis_span_init = (span / zoom as f64).clamp(0.05, span);
        let mut view_offset = self
            .phonk_beat_editor_view_start
            .clamp(0.0, (span - vis_span_init).max(0.0));
        // Auto-follow playhead while playing when zoomed in
        if is_playing && zoom > 1.01 && playhead >= fx_start && playhead <= fx_end {
            let rel_ph = playhead - fx_start;
            if rel_ph < view_offset || rel_ph > view_offset + vis_span_init {
                view_offset = (rel_ph - vis_span_init * 0.2)
                    .clamp(0.0, (span - vis_span_init).max(0.0));
            }
        }

        let mut fx_bpm = self.effects[fx_idx].phonk_bpm.clamp(10.0, 1000.0);
        // Build current visible beat list (custom if present, else auto/BPM preview)
        let is_custom = self.effects[fx_idx].phonk_custom_beats.is_some();
        let mut working_beats: Vec<f64> = if let Some(custom) = &self.effects[fx_idx].phonk_custom_beats {
            custom.clone()
        } else if fx_mode == PhonkPulseMode::AudioBeatSync {
            beat_env
                .as_ref()
                .map(|env| {
                    env.beat_times
                        .iter()
                        .copied()
                        .filter(|&t| t >= fx_start - 0.01 && t <= fx_end + 0.01)
                        .collect()
                })
                .unwrap_or_default()
        } else {
            bpm_grid_beats(fx_start, fx_end, fx_bpm as f64)
        };
        let mut beats_mutated = false;
        let mut reset_to_auto = false;
        let mut bump_strength = self.effects[fx_idx].phonk_bump_strength;
        let mut color_flash_enabled = self.effects[fx_idx].phonk_color_flash;
        let mut flash_strength = self.effects[fx_idx].phonk_flash_strength;
        let mut flash_mode = self.effects[fx_idx].phonk_flash_mode;
        let mut flash_bpm = self.effects[fx_idx].phonk_flash_bpm.clamp(10.0, 1000.0);

        egui::Window::new("Phonk Beat Bump Editor")
            .id(egui::Id::new("phonk_beat_bump_editor_win"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(720.0)
            .min_width(480.0)
            .show(ctx, |ui| {
                // Helper to adjust zoom while keeping an anchor time fixed on screen
                let apply_zoom = |cur_zoom: &mut f32,
                                  cur_off: &mut f64,
                                  new_zoom: f32,
                                  anchor_frac: f64| {
                    let old_vis = (span / (*cur_zoom as f64)).clamp(0.05, span);
                    let anchor_rel = (*cur_off + anchor_frac.clamp(0.0, 1.0) * old_vis)
                        .clamp(0.0, span);
                    *cur_zoom = new_zoom.clamp(1.0, 50.0);
                    let new_vis = (span / (*cur_zoom as f64)).clamp(0.05, span);
                    *cur_off = (anchor_rel - anchor_frac.clamp(0.0, 1.0) * new_vis)
                        .clamp(0.0, (span - new_vis).max(0.0));
                };

                // Top transport + strength + zoom controls bar
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(if is_playing { "Pause" } else { "Play" })
                                    .strong()
                                    .color(Color32::WHITE),
                            )
                            .fill(theme::cyan_fill())
                            .stroke(Stroke::new(1.0_f32, theme::cyan())),
                        )
                        .clicked()
                    {
                        toggle_play = true;
                    }
                    ui.label(
                        RichText::new(format!(
                            "Playhead: {:.2}s  |  Range: {:.2}s – {:.2}s",
                            playhead, fx_start, fx_end
                        ))
                        .monospace()
                        .size(11.0)
                        .color(theme::text_secondary()),
                    );
                    ui.separator();
                    ui.label(
                        RichText::new("Bump:")
                            .size(11.0)
                            .color(theme::text_secondary()),
                    );
                    let mut bump_pct = bump_strength * 100.0;
                    ui.spacing_mut().slider_width = 88.0;
                    if ui
                        .add(
                            egui::Slider::new(&mut bump_pct, 0.0..=300.0)
                                .clamping(egui::SliderClamping::Never)
                                .suffix("%")
                                .max_decimals(0),
                        )
                        .changed()
                    {
                        bump_strength = (bump_pct / 100.0).clamp(0.0, 10.0);
                    }
                    ui.checkbox(&mut color_flash_enabled, "Flash");
                    if color_flash_enabled {
                        let mut fl_pct = flash_strength * 100.0;
                        ui.spacing_mut().slider_width = 72.0;
                        if ui
                            .add(
                                egui::Slider::new(&mut fl_pct, 0.0..=300.0)
                                    .clamping(egui::SliderClamping::Never)
                                    .suffix("%")
                                    .max_decimals(0),
                            )
                            .on_hover_text("Color Flash strength")
                            .changed()
                        {
                            flash_strength = (fl_pct / 100.0).clamp(0.0, 10.0);
                        }
                        for fm in PhonkFlashMode::ALL {
                            if ui.selectable_label(flash_mode == fm, fm.label()).clicked() {
                                flash_mode = fm;
                            }
                        }
                        if flash_mode == PhonkFlashMode::Bpm {
                            ui.add(
                                egui::DragValue::new(&mut flash_bpm)
                                    .range(10.0..=1000.0)
                                    .speed(0.5)
                                    .max_decimals(1)
                                    .suffix(" BPM"),
                            );
                        }
                    }
                    ui.separator();
                    ui.label(
                        RichText::new("Zoom:")
                            .size(11.0)
                            .color(theme::text_secondary()),
                    );
                    let ph_anchor = {
                        let vis = (span / zoom as f64).clamp(0.05, span);
                        let rel = playhead - fx_start;
                        if rel >= view_offset && rel <= view_offset + vis {
                            ((rel - view_offset) / vis).clamp(0.0, 1.0)
                        } else {
                            0.5
                        }
                    };
                    if ui
                        .small_button("-")
                        .on_hover_text("Zoom out timeline")
                        .clicked()
                    {
                        let next_zoom = zoom / 1.45;
                        apply_zoom(&mut zoom, &mut view_offset, next_zoom, ph_anchor);
                    }
                    let mut slider_zoom = zoom;
                    ui.spacing_mut().slider_width = 76.0;
                    if ui
                        .add(
                            egui::Slider::new(&mut slider_zoom, 1.0..=30.0)
                                .logarithmic(true)
                                .clamping(egui::SliderClamping::Never)
                                .suffix("x")
                                .max_decimals(1),
                        )
                        .on_hover_text("Zoom the beat timeline (or scroll mouse wheel over the waveform)")
                        .changed()
                    {
                        apply_zoom(&mut zoom, &mut view_offset, slider_zoom, ph_anchor);
                    }
                    if ui
                        .small_button("+")
                        .on_hover_text("Zoom in timeline")
                        .clicked()
                    {
                        let next_zoom = zoom * 1.45;
                        apply_zoom(&mut zoom, &mut view_offset, next_zoom, ph_anchor);
                    }
                    if zoom > 1.01
                        && ui
                            .small_button("Fit")
                            .on_hover_text("Reset zoom to full effect range")
                            .clicked()
                    {
                        zoom = 1.0;
                        view_offset = 0.0;
                    }
                });

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .small_button("+ Beat at Playhead")
                        .on_hover_text("Drop a beat bump marker at the current playhead time")
                        .clicked()
                    {
                        let t = playhead.clamp(fx_start, fx_end);
                        working_beats.push((t * 1000.0).round() / 1000.0);
                        beats_mutated = true;
                        need_undo = true;
                    }
                    let auto_lbl = if analyzing {
                        "Analyzing Audio..."
                    } else {
                        "Auto-Detect Audio"
                    };
                    if ui
                        .add_enabled(!analyzing, egui::Button::new(auto_lbl).small())
                        .on_hover_text("Detect bass/kick hits from the audio tracks and load them as editable markers")
                        .clicked()
                    {
                        if let Some(env) = &beat_env {
                            working_beats = env
                                .beat_times
                                .iter()
                                .copied()
                                .filter(|&t| t >= fx_start - 0.01 && t <= fx_end + 0.01)
                                .collect();
                            beats_mutated = true;
                            need_undo = true;
                        }
                    }
                    ui.add(
                        egui::DragValue::new(&mut fx_bpm)
                            .range(10.0..=1000.0)
                            .speed(0.5)
                            .max_decimals(1)
                            .suffix(" BPM"),
                    )
                    .on_hover_text("Click to type BPM for the grid fill or fixed-BPM mode");
                    if ui
                        .small_button("Fill BPM Grid")
                        .on_hover_text("Fill an even beat bump grid at the entered BPM across this effect")
                        .clicked()
                    {
                        working_beats = bpm_grid_beats(fx_start, fx_end, fx_bpm as f64);
                        beats_mutated = true;
                        need_undo = true;
                    }
                    if ui
                        .small_button("Clear All")
                        .on_hover_text("Remove all beat bumps so you can place them from scratch")
                        .clicked()
                    {
                        working_beats.clear();
                        beats_mutated = true;
                        need_undo = true;
                    }
                    if is_custom {
                        if ui
                            .small_button("Reset to Auto")
                            .on_hover_text("Discard manual markers and return to automatic Beat Pump mode")
                            .clicked()
                        {
                            reset_to_auto = true;
                            need_undo = true;
                        }
                    }
                    ui.label(
                        RichText::new(if is_custom {
                            format!("Mode: Manual ({} beats)", working_beats.len())
                        } else {
                            format!("Mode: Auto {} ({} beats)", fx_mode.label(), working_beats.len())
                        })
                        .monospace()
                        .size(10.5)
                        .color(if is_custom {
                            theme::amber()
                        } else {
                            theme::emerald_bright()
                        }),
                    );
                });

                ui.add_space(6.0);

                // Interactive Audio Waveform + Beat Marker Timeline Canvas
                let canvas_w = ui.available_width().max(380.0);
                let canvas_h = 148.0_f32;
                let (rect, resp) = ui.allocate_exact_size(
                    Vec2::new(canvas_w, canvas_h),
                    Sense::click_and_drag(),
                );

                // Mouse-wheel zoom (centered on cursor!) & horizontal pan when hovering canvas
                if resp.hovered() {
                    let scroll = ctx.input(|i| i.smooth_scroll_delta);
                    let raw_scroll = ctx.input(|i| i.raw_scroll_delta);
                    let dy = if scroll.y.abs() > 0.01 {
                        scroll.y
                    } else {
                        raw_scroll.y
                    };
                    let dx = if scroll.x.abs() > 0.01 {
                        scroll.x
                    } else {
                        raw_scroll.x
                    };
                    if dy.abs() > 0.1 {
                        let inner_w = (rect.width() - 16.0).max(1.0);
                        let anchor_frac = resp
                            .hover_pos()
                            .map(|hp| ((hp.x - (rect.min.x + 8.0)) / inner_w).clamp(0.0, 1.0) as f64)
                            .unwrap_or(0.5);
                        let factor = (1.0 + dy * 0.0045).clamp(0.65, 1.55);
                        let next_zoom = zoom * factor;
                        apply_zoom(&mut zoom, &mut view_offset, next_zoom, anchor_frac);
                    }
                    if dx.abs() > 0.1 && zoom > 1.01 {
                        let vis = (span / zoom as f64).clamp(0.05, span);
                        let dt = -(dx as f64 / rect.width().max(1.0) as f64) * vis * 1.5;
                        view_offset = (view_offset + dt).clamp(0.0, (span - vis).max(0.0));
                    }
                }
                // Middle-mouse drag or Shift+Left-drag pans zoomed timeline smoothly
                let shift_held = ctx.input(|i| i.modifiers.shift);
                if (resp.dragged_by(PointerButton::Middle)
                    || (shift_held && resp.dragged_by(PointerButton::Primary)))
                    && zoom > 1.01
                {
                    let delta_x = resp.drag_delta().x;
                    if delta_x.abs() > 0.01 {
                        let vis = (span / zoom as f64).clamp(0.05, span);
                        let dt = -(delta_x as f64 / (rect.width() - 16.0).max(1.0) as f64) * vis;
                        view_offset = (view_offset + dt).clamp(0.0, (span - vis).max(0.0));
                    }
                }

                let vis_span = (span / zoom as f64).clamp(0.05, span);
                view_offset = view_offset.clamp(0.0, (span - vis_span).max(0.0));
                let view_start = fx_start + view_offset;
                let view_end = (view_start + vis_span).min(fx_end);

                let painter = ui.painter_at(rect);

                let ruler_h = 24.0_f32;
                let ruler_rect =
                    Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + ruler_h));
                let wave_rect =
                    Rect::from_min_max(pos2(rect.min.x, rect.min.y + ruler_h), rect.max);

                // Background & ruler
                painter.rect(
                    rect,
                    CornerRadius::same(5),
                    theme::bg_well(),
                    Stroke::new(1.0_f32, theme::border_deck()),
                    egui::StrokeKind::Inside,
                );
                painter.rect_filled(
                    ruler_rect,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 10),
                );
                painter.line_segment(
                    [pos2(rect.min.x, wave_rect.min.y), pos2(rect.max.x, wave_rect.min.y)],
                    Stroke::new(1.0_f32, theme::border_well()),
                );

                let time_to_x = |t: f64| -> f32 {
                    let u = ((t - view_start) / vis_span) as f32;
                    rect.min.x + 8.0 + u * (rect.width() - 16.0).max(1.0)
                };
                let x_to_time = |x: f32| -> f64 {
                    let u = ((x - (rect.min.x + 8.0)) / (rect.width() - 16.0).max(1.0))
                        .clamp(0.0, 1.0) as f64;
                    (view_start + u * vis_span).clamp(fx_start, fx_end)
                };

                // Adaptive time grid ticks based on zoomed visible span
                let tick_step = if vis_span <= 0.45 {
                    0.05
                } else if vis_span <= 1.2 {
                    0.1
                } else if vis_span <= 2.5 {
                    0.25
                } else if vis_span <= 6.0 {
                    0.5
                } else if vis_span <= 20.0 {
                    1.0
                } else if vis_span <= 60.0 {
                    5.0
                } else {
                    10.0
                };
                let first_tick = (view_start / tick_step).ceil() * tick_step;
                let mut tk = first_tick;
                while tk <= view_end + 1e-4 {
                    let tx = time_to_x(tk);
                    if tx >= rect.min.x && tx <= rect.max.x {
                        painter.line_segment(
                            [pos2(tx, wave_rect.min.y), pos2(tx, wave_rect.max.y)],
                            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 14)),
                        );
                        let lbl = if tick_step < 0.25 {
                            format!("{tk:.2}s")
                        } else {
                            format!("{tk:.1}s")
                        };
                        painter.text(
                            pos2(tx + 2.0, ruler_rect.center().y),
                            Align2::LEFT_CENTER,
                            lbl,
                            FontId::monospace(9.5),
                            theme::text_muted(),
                        );
                    }
                    tk += tick_step;
                }

                // Draw bass/kick audio waveform bars from BeatEnvelope.rms across [view_start..view_end]
                let mid_y = wave_rect.center().y;
                painter.line_segment(
                    [pos2(wave_rect.min.x, mid_y), pos2(wave_rect.max.x, mid_y)],
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(255, 255, 255, 18)),
                );
                if let Some(env) = &beat_env {
                    if !env.rms.is_empty() && env.sample_rate_hz > 0.0 {
                        let bar_cols = ((wave_rect.width() - 16.0) / 3.0).floor().max(16.0) as usize;
                        let half_h = (wave_rect.height() * 0.44).max(8.0);
                        let wf_col = Color32::from_rgba_unmultiplied(
                            theme::cyan().r(),
                            theme::cyan().g(),
                            theme::cyan().b(),
                            135,
                        );
                        let pk_col = Color32::from_rgba_unmultiplied(
                            theme::cyan_bright().r(),
                            theme::cyan_bright().g(),
                            theme::cyan_bright().b(),
                            210,
                        );
                        for col in 0..bar_cols {
                            let u0 = col as f64 / bar_cols as f64;
                            let u1 = (col + 1) as f64 / bar_cols as f64;
                            let t0 = view_start + u0 * vis_span;
                            let t1 = view_start + u1 * vis_span;
                            let i0 = ((t0 * env.sample_rate_hz as f64).floor() as usize)
                                .min(env.rms.len().saturating_sub(1));
                            let i1 = ((t1 * env.sample_rate_hz as f64).ceil() as usize)
                                .clamp(i0 + 1, env.rms.len());
                            let mut amp = 0.0_f32;
                            for &v in &env.rms[i0..i1] {
                                amp = amp.max(v);
                            }
                            let h = (amp * half_h).max(1.5);
                            let bx = wave_rect.min.x
                                + 8.0
                                + (col as f32 + 0.5) * ((wave_rect.width() - 16.0) / bar_cols as f32);
                            painter.line_segment(
                                [pos2(bx, mid_y - h), pos2(bx, mid_y + h)],
                                Stroke::new(2.0_f32, if amp > 0.65 { pk_col } else { wf_col }),
                            );
                        }
                    } else {
                        painter.text(
                            wave_rect.center(),
                            Align2::CENTER_CENTER,
                            "No audio energy detected — click anywhere on the track to place beat bumps",
                            FontId::proportional(11.5),
                            theme::text_muted(),
                        );
                    }
                } else {
                    painter.text(
                        wave_rect.center(),
                        Align2::CENTER_CENTER,
                        if analyzing {
                            "Analyzing audio waveform..."
                        } else {
                            "Click anywhere on the track to place beat bumps"
                        },
                        FontId::proportional(11.5),
                        theme::text_muted(),
                    );
                }

                // Hover detection for visible beat markers
                let hover_pos = resp.hover_pos();
                let mut hovered_beat_idx: Option<usize> = None;
                if let Some(hp) = hover_pos {
                    if wave_rect.contains(hp) || ruler_rect.contains(hp) {
                        let mut best_dist = 9.0_f32;
                        for (bi, &bt) in working_beats.iter().enumerate() {
                            if bt < view_start - 0.05 || bt > view_end + 0.05 {
                                continue;
                            }
                            let bx = time_to_x(bt);
                            let d = (hp.x - bx).abs();
                            if d < best_dist {
                                best_dist = d;
                                hovered_beat_idx = Some(bi);
                            }
                        }
                    }
                }

                // Interaction: scrub ruler, drag beat handle, right-click delete beat, left-click add beat
                if !shift_held && resp.drag_started_by(PointerButton::Primary) {
                    if let Some(p) = resp.interact_pointer_pos() {
                        if ruler_rect.contains(p) {
                            self.phonk_beat_editor_dragging_idx = None;
                            seek_to_time = Some(x_to_time(p.x));
                        } else if let Some(bi) = hovered_beat_idx {
                            self.phonk_beat_editor_dragging_idx = Some(bi);
                            need_undo = true;
                        }
                    }
                }
                if !shift_held && resp.dragged_by(PointerButton::Primary) {
                    if let Some(p) = resp.interact_pointer_pos() {
                        if let Some(bi) = self.phonk_beat_editor_dragging_idx {
                            if let Some(slot) = working_beats.get_mut(bi) {
                                *slot = (x_to_time(p.x) * 1000.0).round() / 1000.0;
                                beats_mutated = true;
                            }
                        } else if ruler_rect.expand2(Vec2::new(0.0, 24.0)).contains(p) {
                            seek_to_time = Some(x_to_time(p.x));
                        }
                    }
                }
                if resp.drag_stopped() {
                    self.phonk_beat_editor_dragging_idx = None;
                }
                if !shift_held && resp.clicked_by(PointerButton::Primary) {
                    if let Some(p) = resp.interact_pointer_pos() {
                        if ruler_rect.contains(p) {
                            seek_to_time = Some(x_to_time(p.x));
                        } else if wave_rect.contains(p) && hovered_beat_idx.is_none() {
                            let t = (x_to_time(p.x) * 1000.0).round() / 1000.0;
                            working_beats.push(t);
                            beats_mutated = true;
                            need_undo = true;
                        }
                    }
                }
                if resp.secondary_clicked() {
                    if let Some(bi) = hovered_beat_idx {
                        if bi < working_beats.len() {
                            working_beats.remove(bi);
                            beats_mutated = true;
                            need_undo = true;
                        }
                    }
                }

                // Draw beat bump stems + diamond handles + decay preview shadow
                let beat_col = Color32::from_rgb(fx_color[0], fx_color[1], fx_color[2]);
                for (bi, &bt) in working_beats.iter().enumerate() {
                    if bt + 0.16 < view_start || bt > view_end + 0.05 {
                        continue;
                    }
                    let bx = time_to_x(bt);
                    let active = hovered_beat_idx == Some(bi)
                        || self.phonk_beat_editor_dragging_idx == Some(bi);
                    let decay_x = time_to_x((bt + 0.14).min(fx_end));
                    painter.rect_filled(
                        Rect::from_min_max(
                            pos2(bx.max(wave_rect.min.x), wave_rect.min.y + 1.0),
                            pos2(decay_x.max(bx + 2.0).min(wave_rect.max.x), wave_rect.max.y - 1.0),
                        ),
                        CornerRadius::ZERO,
                        Color32::from_rgba_unmultiplied(
                            beat_col.r(),
                            beat_col.g(),
                            beat_col.b(),
                            if active { 72 } else { 36 },
                        ),
                    );
                    if bx >= wave_rect.min.x && bx <= wave_rect.max.x {
                        painter.line_segment(
                            [pos2(bx, wave_rect.min.y), pos2(bx, wave_rect.max.y)],
                            Stroke::new(
                                if active { 2.6_f32 } else { 1.8_f32 },
                                if active { Color32::WHITE } else { beat_col },
                            ),
                        );
                        // Diamond handle at top of waveform lane
                        let hy = wave_rect.min.y + 8.0;
                        let r = if active { 6.5_f32 } else { 5.0_f32 };
                        painter.add(egui::Shape::convex_polygon(
                            vec![
                                pos2(bx, hy - r),
                                pos2(bx + r, hy),
                                pos2(bx, hy + r),
                                pos2(bx - r, hy),
                            ],
                            if active { theme::amber() } else { beat_col },
                            Stroke::new(1.2_f32, Color32::WHITE),
                        ));
                        if active {
                            painter.text(
                                pos2(bx + 8.0, wave_rect.min.y + 18.0),
                                Align2::LEFT_CENTER,
                                format!("{bt:.2}s"),
                                FontId::monospace(10.0),
                                Color32::WHITE,
                            );
                        }
                    }
                }

                // Draw live playhead needle
                if playhead >= view_start - 0.01 && playhead <= view_end + 0.01 {
                    let px = time_to_x(playhead);
                    let live_hit = BeatEnvelope::sample_from_beat_times(&working_beats, playhead);
                    let ph_col = if live_hit > 0.25 {
                        theme::amber()
                    } else {
                        Color32::WHITE
                    };
                    painter.line_segment(
                        [pos2(px, ruler_rect.min.y), pos2(px, wave_rect.max.y)],
                        Stroke::new(1.6 + live_hit * 1.4, ph_col),
                    );
                    painter.add(egui::Shape::convex_polygon(
                        vec![
                            pos2(px - 5.0, ruler_rect.min.y + 1.0),
                            pos2(px + 5.0, ruler_rect.min.y + 1.0),
                            pos2(px, ruler_rect.min.y + 9.0),
                        ],
                        ph_col,
                        Stroke::NONE,
                    ));
                }

                // Minimap pan scrollbar when zoomed in
                if zoom > 1.01 {
                    ui.add_space(4.0);
                    let (sb_rect, sb_resp) = ui.allocate_exact_size(
                        Vec2::new(canvas_w, 16.0),
                        Sense::click_and_drag(),
                    );
                    let sb_p = ui.painter_at(sb_rect);
                    sb_p.rect(
                        sb_rect,
                        CornerRadius::same(4),
                        theme::bg_well(),
                        Stroke::new(1.0_f32, theme::border_well()),
                        egui::StrokeKind::Inside,
                    );
                    // Draw tiny beat overview ticks on the minimap
                    for &bt in &working_beats {
                        let u = ((bt - fx_start) / span).clamp(0.0, 1.0) as f32;
                        let mx = sb_rect.min.x + 2.0 + u * (sb_rect.width() - 4.0);
                        sb_p.line_segment(
                            [pos2(mx, sb_rect.min.y + 3.0), pos2(mx, sb_rect.max.y - 3.0)],
                            Stroke::new(
                                1.2_f32,
                                Color32::from_rgba_unmultiplied(
                                    beat_col.r(),
                                    beat_col.g(),
                                    beat_col.b(),
                                    160,
                                ),
                            ),
                        );
                    }
                    let u0 = (view_offset / span).clamp(0.0, 1.0) as f32;
                    let u1 = ((view_offset + vis_span) / span).clamp(0.0, 1.0) as f32;
                    let thumb_min = sb_rect.min.x + u0 * sb_rect.width();
                    let thumb_max = (sb_rect.min.x + u1 * sb_rect.width()).max(thumb_min + 18.0).min(sb_rect.max.x);
                    let thumb_rect = Rect::from_min_max(
                        pos2(thumb_min, sb_rect.min.y + 1.5),
                        pos2(thumb_max, sb_rect.max.y - 1.5),
                    );
                    sb_p.rect(
                        thumb_rect,
                        CornerRadius::same(3),
                        Color32::from_rgba_unmultiplied(
                            theme::cyan().r(),
                            theme::cyan().g(),
                            theme::cyan().b(),
                            95,
                        ),
                        Stroke::new(1.2_f32, theme::cyan_bright()),
                        egui::StrokeKind::Inside,
                    );
                    if (sb_resp.clicked() || sb_resp.dragged()) && sb_rect.width() > 4.0 {
                        if let Some(p) = sb_resp.interact_pointer_pos() {
                            let click_u = ((p.x - sb_rect.min.x) / sb_rect.width()).clamp(0.0, 1.0) as f64;
                            view_offset = (click_u * span - vis_span * 0.5)
                                .clamp(0.0, (span - vis_span).max(0.0));
                        }
                    }
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(
                            "Click waveform: Add  •  Drag diamond: Move  •  Right-click: Delete  •  Scroll: Zoom  •  Shift+Drag / Middle-Drag: Pan",
                        )
                        .size(10.5)
                        .color(theme::text_muted()),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Done").clicked() {
                            close_clicked = true;
                        }
                    });
                });
            });

        self.phonk_beat_editor_zoom = zoom;
        self.phonk_beat_editor_view_start = view_offset;

        if close_clicked {
            open = false;
        }

        if need_undo {
            self.push_undo_now();
        }
        if let Some(fx) = self.effects.get_mut(fx_idx) {
            fx.phonk_bpm = fx_bpm.clamp(10.0, 1000.0);
            fx.phonk_bump_strength = bump_strength;
            fx.phonk_color_flash = color_flash_enabled;
            fx.phonk_flash_strength = flash_strength;
            fx.phonk_flash_mode = flash_mode;
            fx.phonk_flash_bpm = flash_bpm.clamp(10.0, 1000.0);
            if reset_to_auto {
                fx.phonk_custom_beats = None;
            } else if beats_mutated {
                working_beats.sort_by(|a, b| a.total_cmp(b));
                let mut deduped: Vec<f64> = Vec::with_capacity(working_beats.len());
                for t in working_beats {
                    let tc = t.clamp(fx_start, fx_end);
                    if deduped.last().is_none_or(|&prev| (tc - prev).abs() >= 0.025) {
                        deduped.push(tc);
                    }
                }
                fx.phonk_custom_beats = Some(deduped);
                if fx.effective_phonk_pulse_mode() == PhonkPulseMode::Off {
                    fx.phonk_pulse = true;
                    fx.phonk_pulse_mode = PhonkPulseMode::AudioBeatSync;
                }
            }
        }
        if toggle_play {
            self.toggle_play_pause_in_clip(ctx);
        }
        if let Some(t) = seek_to_time {
            self.player.seek_to(t, ctx);
        }
        if !open {
            self.phonk_beat_editor_effect_id = None;
            self.phonk_beat_editor_dragging_idx = None;
        }
    }
}
